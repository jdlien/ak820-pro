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

    /// Set once the app has switched the agent on by itself, or the user has
    /// used the switch: after that the switch is the user's alone.
    static let decidedKey = "AgentSwitchDecided"

    init() {
        service = agent.status
        warning = Model.olderAgent()
        enableOnFirstLaunch()
        timer = Timer.scheduledTimer(withTimeInterval: 2, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.refresh() }
        }
        // An agent registered from where the app used to be can't start after
        // a move (S1): give it a few seconds, then register again from here.
        DispatchQueue.main.asyncAfter(deadline: .now() + 8) { [weak self] in self?.repairIfStale() }
    }

    func refresh() {
        status = AgentStatus.read()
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
        guard !Updates.shared.background, !defaults.bool(forKey: Model.decidedKey), warning == nil else { return }
        defaults.set(true, forKey: Model.decidedKey)
        guard service != .enabled else { return }
        do { try agent.register() } catch { NSLog("AK820 Agent: first-launch register failed: \(error)") }
        service = agent.status
    }

    func setOn(_ wanted: Bool) {
        UserDefaults.standard.set(true, forKey: Model.decidedKey)
        do {
            if wanted { try agent.register() } else { try agent.unregister() }
        } catch {
            NSLog("AK820 Agent: \(wanted ? "register" : "unregister") failed: \(error)")
        }
        refresh()
    }

    private func repairIfStale() {
        guard !repaired, service == .enabled, !status.fresh else { return }
        repaired = true
        try? agent.unregister()
        try? agent.register()
        refresh()
    }

    /// Restart the agent so it sees a new permission (it doesn't, running).
    func openLoginItems() { SMAppService.openSystemSettingsLoginItems() }

    func restartAgent() {
        let p = Process()
        p.executableURL = URL(fileURLWithPath: "/bin/launchctl")
        p.arguments = ["kickstart", "-k", "gui/\(getuid())/\(Model.label)"]
        try? p.run()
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
        guard let ms = status.clockOffsetMs else { return "Waiting for a sync" }
        return String(format: "In sync (%.0f ms)", abs(ms))
    }

    var healthy: Bool {
        (status["health_stall_ge_25ms"] ?? "0") == "0" && (status["health_wdt_consecutive_resets"] ?? "0") == "0"
    }

    var firmwareText: String {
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

    // MARK: - Older agents

    /// An agent installed by hand from the repository: the app won't run
    /// beside it (plans/MAC-APP-PLAN.md, the review's P0 1).
    static func olderAgent() -> String? {
        let agents = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/LaunchAgents")
        let manual = agents.appendingPathComponent("com.jdlien.ak820pro.agent.plist")
        if FileManager.default.fileExists(atPath: manual.path) {
            return "An agent installed from the repository is running. Remove it first: ak820 uninstall"
        }
        return nil
    }
}
