import AppKit
import IOKit.hid
import ServiceManagement

/// What the window shows and does. The agent runs as a login item the app
/// registers; the app only reads its status file and switches it.
@MainActor
final class Model: ObservableObject {
    static let label = "com.jdlien.ak820pro.app.agent"
    let agent = SMAppService.agent(plistName: "\(Model.label).plist")

    @Published var status = AgentStatus.read()
    @Published var service: SMAppService.Status
    @Published var appInputMonitoring = IOHIDCheckAccess(kIOHIDRequestTypeListenEvent)
    @Published var warning: String?

    private var timer: Timer?
    private var repaired = false

    /// The firmware builds each release shipped, by health page 6's token:
    /// ak820-agent/firmware-releases.json, copied into the bundle at build time.
    static let releases: [String: String] = {
        struct Table: Decodable { struct Build: Decodable { let tag, flavor, token: String }; let builds: [Build] }
        guard let url = Bundle.main.url(forResource: "firmware-releases", withExtension: "json"),
              let data = try? Data(contentsOf: url),
              let table = try? JSONDecoder().decode(Table.self, from: data) else { return [:] }
        return Dictionary(table.builds.map { ($0.token, $0.tag) }, uniquingKeysWith: { a, _ in a })
    }()

    /// The same table's flavour of each build: `daily`, or `fpb` for the
    /// other panel revision.
    static let flavors: [String: String] = {
        struct Table: Decodable { struct Build: Decodable { let flavor, token: String }; let builds: [Build] }
        guard let url = Bundle.main.url(forResource: "firmware-releases", withExtension: "json"),
              let data = try? Data(contentsOf: url),
              let table = try? JSONDecoder().decode(Table.self, from: data) else { return [:] }
        return Dictionary(table.builds.map { ($0.token, $0.flavor) }, uniquingKeysWith: { a, _ in a })
    }()

    /// Set once the app has switched the agent on by itself, or the user has
    /// used the switch: after that the switch is the user's alone.
    static let decidedKey = "AgentSwitchDecided"

    /// Running from the disk image (or a translocated copy of it): the agent
    /// would be registered there and die at the eject (S1: a moved app breaks
    /// its agent). So nothing is switched on until the app is in Applications.
    @Published var misplaced = Model.runningFromDiskImage()

    init() {
        service = agent.status
        warning = Model.olderAgent()
        enableOnFirstLaunch()
        if misplaced && !Updates.shared.background {
            // The LetsMove pattern: ask once at launch, plainly; the banner and
            // its button stay for anyone who says no.
            DispatchQueue.main.async { [weak self] in self?.askToMove() }
        }
        timer = Timer.scheduledTimer(withTimeInterval: 2, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.refresh() }
        }
        // An agent registered from where the app used to be can't start after
        // a move (S1): give it a few seconds, then register again from here.
        DispatchQueue.main.asyncAfter(deadline: .now() + 8) { [weak self] in self?.repairIfStale() }
        DispatchQueue.main.asyncAfter(deadline: .now() + 4) { [weak self] in self?.restartIfOutdated() }
    }

    /// This app's version, as the header shows it.
    static let appVersion = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String

    /// An update replaces the bundle under a running agent, and launchd keeps
    /// the old process: after the update to 0.6.0 the 0.5.0 agent ran on
    /// (12-08). At launch, an agent whose version isn't this app's is
    /// restarted once, from the bundle as it is now.
    private func restartIfOutdated() {
        refresh()
        guard service == .enabled, status.fresh, !FirmwareUpdater.busy(),
              let line = status["version"], let mine = Model.appVersion else { return }
        let words = line.split(separator: " ")
        guard words.count > 1, words[0] == "ak820-agent", words[1] != mine else { return }
        NSLog("AK820 Agent: the running agent is \(words[1]), this app \(mine): restarting it")
        restartAgent()
    }

    func refresh() {
        status = AgentStatus.read()
        FirmwareUpdater.shared.checkFeed()
        service = agent.status
        appInputMonitoring = IOHIDCheckAccess(kIOHIDRequestTypeListenEvent)
        warning = Model.olderAgent()
    }

    // MARK: - The switch

    var on: Bool { service == .enabled || service == .requiresApproval }

    /// Nobody installs this to leave it off (12-07): the first launch switches
    /// the agent on by itself, unless an older hand-installed agent is there
    /// (the window says why instead). Turned off later, it stays off.
    private func enableOnFirstLaunch() {
        let defaults = UserDefaults.standard
        guard !Updates.shared.background, !misplaced, !defaults.bool(forKey: Model.decidedKey), warning == nil else { return }
        defaults.set(true, forKey: Model.decidedKey)
        guard service != .enabled else { return }
        do { try agent.register() } catch { NSLog("AK820 Agent: first-launch register failed: \(error)") }
        service = agent.status
    }

    /// An update of the keyboard's firmware runs in the agent: the app
    /// doesn't repair, restart or switch it off until it ends.
    var firmwareBusy: Bool { FirmwareUpdater.active(status) }

    func setOn(_ wanted: Bool) {
        // Read now, not the last refresh's: an unregister mid-update is the
        // teardown the plan rules out.
        if !wanted && FirmwareUpdater.busy() { return }
        UserDefaults.standard.set(true, forKey: Model.decidedKey)
        let change = {
            do {
                if wanted { try self.agent.register() } else { try self.agent.unregister() }
            } catch {
                NSLog("AK820 Agent: \(wanted ? "register" : "unregister") failed: \(error)")
            }
        }
        // Off: under the board lock, so no update can be claimed meanwhile.
        if wanted { change() } else if !FirmwareUpdater.underBoardLock(change) { NSLog("AK820 Agent: not switched off: the keyboard is busy") }
        refresh()
    }

    private func repairIfStale() {
        guard !repaired, service == .enabled, !status.fresh else { return }
        // An update not ended on disk, even with the agent silent: the agent
        // settles it at its start, and an unregister mid-flash would be the
        // teardown the plan rules out.
        if FirmwareUpdater.busy() { return }
        let done = FirmwareUpdater.underBoardLock {
            try? self.agent.unregister()
            try? self.agent.register()
        }
        if done { repaired = true }
        refresh()
    }

    /// Restart the agent so it sees a new permission (it doesn't, running).
    func openLoginItems() { SMAppService.openSystemSettingsLoginItems() }

    /// On a read-only volume (a mounted disk image) or translocated by
    /// Gatekeeper (opened from a quarantined image without being moved).
    static func runningFromDiskImage() -> Bool {
        let path = Bundle.main.bundlePath
        if path.contains("/AppTranslocation/") { return true }
        let readOnly = try? URL(fileURLWithPath: path).resourceValues(forKeys: [.volumeIsReadOnlyKey]).volumeIsReadOnly
        return readOnly == true
    }

    func askToMove() {
        let a = NSAlert()
        a.messageText = "Move AK820 Agent to Applications?"
        a.informativeText = "It's running from its disk image. To keep your keyboard's clock and now playing going after you eject it, AK820 Agent needs to be in the Applications folder."
        a.addButton(withTitle: "Move to Applications")
        a.addButton(withTitle: "Not Now")
        NSApp.activate(ignoringOtherApps: true)
        if a.runModal() == .alertFirstButtonReturn { moveToApplications() }
    }

    /// Copy the app into /Applications (or ~/Applications where /Applications
    /// isn't writable), an older copy there to the Trash first, open the copy
    /// and quit. The copy's first launch then switches the agent on.
    func moveToApplications() {
        // It trashes and replaces the installed bundle, whose agent (this
        // account's or another's) may be running an update.
        let wait = {
            let a = NSAlert()
            a.messageText = "Wait for the keyboard's update to finish"
            a.informativeText = "AK820 Agent is updating the keyboard's firmware. Move it to Applications once the update is done."
            a.runModal()
        }
        if FirmwareUpdater.bundleBusy() { wait(); return }
        // The replacement under the board lock: no update can be claimed
        // while the bundle it would run is swapped (F2's tenth verify, 5).
        var moved: Result<URL, Error>?
        // Checked again under the lock, as the bundle's users: another
        // account's update too (F2's eleventh verify, 7).
        let ran = FirmwareUpdater.underBoardLock(unless: { FirmwareUpdater.bundleBusy() }) {
            moved = Result { try self.replaceInApplications() }
        }
        guard ran, let moved else { wait(); return }
        switch moved {
        case .success(let dest):
            NSWorkspace.shared.openApplication(at: dest, configuration: NSWorkspace.OpenConfiguration()) { _, _ in
                DispatchQueue.main.async { NSApp.terminate(nil) }
            }
        case .failure(let error):
            let a = NSAlert()
            a.messageText = "AK820 Agent couldn't be moved"
            a.informativeText = "\(error.localizedDescription)\n\nDrag it to the Applications folder yourself, then open it from there."
            a.runModal()
        }
    }

    /// The copy into /Applications (or ~/Applications), an older one to the
    /// Trash first: the new copy's URL.
    private func replaceInApplications() throws -> URL {
        let fm = FileManager.default
        let src = URL(fileURLWithPath: Bundle.main.bundlePath)
        var dir = URL(fileURLWithPath: "/Applications")
        if !fm.isWritableFile(atPath: dir.path) {
            dir = fm.homeDirectoryForCurrentUser.appendingPathComponent("Applications")
            try? fm.createDirectory(at: dir, withIntermediateDirectories: true)
        }
        let dest = dir.appendingPathComponent("AK820 Agent.app")
        if fm.fileExists(atPath: dest.path) { try fm.trashItem(at: dest, resultingItemURL: nil) }
        try fm.copyItem(at: src, to: dest)
        return dest
    }

    /// Restarts whose launchctl hasn't answered yet: the app doesn't quit
    /// under one.
    static var restartsPending = 0

    func restartAgent() {
        // Never under a firmware update: the agent runs it.
        if FirmwareUpdater.busy() { return }
        // Under the board lock until launchd has answered: no update can be
        // claimed before the restart lands (F2's ninth and eleventh verifies).
        let fd = FirmwareUpdater.takeBoardLock()
        guard fd >= 0 else { return }
        if FirmwareUpdater.busy() { FirmwareUpdater.releaseBoardLock(fd); return }
        let p = Process()
        p.executableURL = URL(fileURLWithPath: "/bin/launchctl")
        p.arguments = ["kickstart", "-k", "gui/\(getuid())/\(Model.label)"]
        guard (try? p.run()) != nil else { FirmwareUpdater.releaseBoardLock(fd); return }
        // This thread waits 5 s at most; past that, the lock is kept, off
        // this thread, until launchctl ends (its answer known), however long
        // that is: the keyboard stays the restart's, never an update's.
        let until = Date().addingTimeInterval(5)
        while p.isRunning && Date() < until { usleep(50_000) }
        if !p.isRunning {
            FirmwareUpdater.releaseBoardLock(fd)
            return
        }
        // Quit waits for it too: its answer is what releases the lock
        // (F2's twelfth verify).
        Model.restartsPending += 1
        Thread.detachNewThread {
            p.waitUntilExit()
            FirmwareUpdater.releaseBoardLock(fd)
            DispatchQueue.main.async { Model.restartsPending -= 1 }
        }
    }

    // MARK: - Texts

    var serviceText: String {
        switch service {
        case .enabled: return status.fresh ? "Running" : "Starting…"
        case .requiresApproval: return "Allow it in Login Items"
        default: return "Off"
        }
    }

    var keyboardText: String {
        guard status.fresh else { return "—" }
        if status.onUSB { return "USB" }
        if status.route == "radio" { return "2.4G dongle" }
        if status["lockchan_granted"] == "yes" { return "Bluetooth" }
        return "Not connected"
    }

    var nowPlaying: (playing: Bool, title: String, artist: String)? {
        status.fresh ? status.nowPlaying : nil
    }

    var clockText: String {
        guard status.fresh, status["clock"] != nil else { return "Not syncing" }
        // On the dongle the USB residual is stale: the radio's own last
        // correction, which is not a residual (plans/RADIO-CLOCK-PLAN.md, A7).
        if status.route == "radio" {
            guard let state = status["radio_clock"] else { return "Not syncing" }
            guard state == "on" else { return "Not on the dongle" }
            guard let ms = status["radio_clock_correction_ms"].flatMap(Int.init),
                  let at = status["radio_clock_correction_at"].flatMap(AgentStatus.time) else { return "Waiting for the dongle" }
            let mins = max(0, Int(Date().timeIntervalSince(at) / 60))
            return "Corrected \(abs(ms)) ms, " + (mins == 0 ? "just now" : "\(mins) min ago")
        }
        guard let ms = status.clockOffsetMs else { return "Waiting for a sync" }
        return String(format: "In sync (%.0f ms)", abs(ms))
    }

    /// Stalls outside a settings write: a flash write's blocking stall is
    /// expected and counted apart by the firmware.
    var healthy: Bool {
        let stalls = status["health_stall_ge_25ms_nonflash"] ?? status["health_stall_ge_25ms"] ?? "0"
        return stalls == "0" && (status["health_wdt_consecutive_resets"] ?? "0") == "0"
    }

    var firmwareText: String {
        if !firmwareBusy && FirmwareUpdater.inUpdateMode() {
            // Never "unplug" while an update's writer may run, or its agent
            // will finish it (F2's second verify, 4).
            if FirmwareUpdater.inFlightOnDisk() || FirmwareUpdater.otherAccountUpdating() { return "Updating: keep it plugged in" }
            if FirmwareUpdater.claimed() { return "Update unfinished: keep it plugged in" }
            return "In update mode: slider to cable, unplug 10 s"
        }
        if !firmwareBusy, FirmwareUpdater.recoverable() != nil { return "Update unfinished" }
        guard let token = status.currentBuildToken else { return status.onUSB ? "Reading…" : "Connect by USB to check" }
        let release = Model.releases[token] ?? "build \(token.dropFirst(2))"
        return release + (healthy ? " · healthy" : " · stalling")
    }

    var bluetoothAllowed: Bool {
        appInputMonitoring == kIOHIDAccessTypeGranted || status["input_monitoring"] == "granted"
    }

    var updateText: String { Updates.shared.lastCheckText }

    // MARK: - Actions

    func allowBluetooth() {
        _ = IOHIDRequestAccess(kIOHIDRequestTypeListenEvent)
        // The user flips the switch in System Settings; restart the agent
        // once it's granted, since a running one won't see it (S1).
        var tries = 0
        Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] t in
            tries += 1
            if IOHIDCheckAccess(kIOHIDRequestTypeListenEvent) == kIOHIDAccessTypeGranted {
                t.invalidate()
                Task { @MainActor in self?.restartAgent(); self?.refresh() }
            } else if tries > 300 {
                t.invalidate()
            }
        }
    }

    func checkForUpdates() { Updates.shared.check() }

    func openLog() {
        let log = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Logs/ak820pro/ak820-agent.log")
        NSWorkspace.shared.open(log)
    }

    func openEditor(_ kind: String) { runHostCommand(["studio", "gui", kind]) }
    func syncClock() { runHostCommand(["studio", "sync"]) }

    private func runHostCommand(_ arguments: [String]) {
        let executable = Bundle.main.bundleURL.appendingPathComponent("Contents/MacOS/ak820")
        Task {
            let error = await Task.detached { () -> String? in
                let process = Process()
                let output = Pipe()
                process.executableURL = executable
                process.arguments = arguments
                process.standardOutput = output
                process.standardError = output
                do {
                    try process.run()
                    let text = String(decoding: output.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
                    process.waitUntilExit()
                    return process.terminationStatus == 0 ? nil : text
                } catch { return error.localizedDescription }
            }.value
            if let error { warning = error }
        }
    }

    // MARK: - Older agents

    /// An agent installed by hand from the repository, or a leftover of the
    /// retired bash and Python agents: the app won't run beside any of them
    /// (plans/MAC-APP-PLAN.md, the review's P0 1). The command named is this
    /// app's own copy of ak820: an older installed copy's uninstall starts the
    /// retired agents again.
    static func olderAgent() -> String? {
        let agents = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/LaunchAgents")
        let labels = ["com.jdlien.ak820pro.agent", "com.jdlien.ak820pro.nowplaying", "com.jdlien.ak820pro.timekeeper"]
        let found = labels.contains { FileManager.default.fileExists(atPath: agents.appendingPathComponent("\($0).plist").path) }
        guard found else { return nil }
        let cli = Bundle.main.bundleURL.appendingPathComponent("Contents/MacOS/ak820").path
        let quoted = "'" + cli.replacingOccurrences(of: "'", with: "'\\''") + "'"
        return "An agent installed from the repository is still there. Remove it first: \(quoted) uninstall"
    }
}
