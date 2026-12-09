import AppKit
import Sparkle

/// Sparkle, the updater (plans/MAC-APP-PLAN.md). It runs only while the app
/// does, and the app mostly sits closed; so once a week the agent opens it
/// hidden with `--check-updates` (`agent`'s weekly nudge). Then nothing shows
/// unless there's an update, and the app quits when the check is over.
@MainActor
final class Updates: NSObject, SPUUpdaterDelegate {
    static let shared = Updates()
    /// Opened by the agent for a background check, not by a person.
    let background = CommandLine.arguments.contains("--check-updates")

    private(set) lazy var controller = SPUStandardUpdaterController(
        startingUpdater: true, updaterDelegate: self, userDriverDelegate: nil)

    var updater: SPUUpdater { controller.updater }

    /// Sparkle holds an update it will install when the app quits.
    var pendingInstall = false

    func check() { controller.checkForUpdates(nil) }

    func checkInBackground() { updater.checkForUpdatesInBackground() }

    /// "Checked today", "Checked 3 days ago", "Not checked yet".
    var lastCheckText: String {
        guard let d = updater.lastUpdateCheckDate else { return "Not checked yet" }
        if Calendar.current.isDateInToday(d) { return "Checked today" }
        let f = RelativeDateTimeFormatter()
        f.unitsStyle = .full
        return "Checked " + f.localizedString(for: d, relativeTo: Date())
    }

    /// The firmware guard (plans/MAC-APP-PLAN.md): the agent and the firmware
    /// move together, so an item names the oldest firmware it needs
    /// (`<ak820:minimumFirmware>`). Over an older or unidentified keyboard it
    /// asks; it never decides on its own. Declining skips the item this time.
    nonisolated func updater(_ updater: SPUUpdater, shouldProceedWithUpdate item: SUAppcastItem, updateCheck: SPUUpdateCheck) throws {
        // Never under a firmware update, this account's or another's: the
        // bundle is shared, and replacing it would restart the agent that
        // runs it, or pull the flasher from under it.
        let busy: Bool = MainActor.assumeIsolated { FirmwareUpdater.bundleBusy() }
        if busy {
            throw NSError(domain: "com.jdlien.ak820pro.app", code: 2,
                          userInfo: [NSLocalizedDescriptionKey: "Not now: the keyboard's firmware is being updated."])
        }
        let needed = (item.propertiesDictionary["ak820:minimumFirmware"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let needed, !needed.isEmpty else { return }
        let proceed: Bool = MainActor.assumeIsolated {
            let status = AgentStatus.read()
            let running = status.currentBuildToken.flatMap { Model.releases[$0] }
            if let running, Updates.compare(running, needed) >= 0 { return true }
            let alert = NSAlert()
            alert.messageText = "This update needs keyboard firmware \(needed) or later"
            alert.informativeText = running.map { "Your keyboard runs \($0). Flash \(needed) first, or the clock and now playing may stop working until you do." }
                ?? "AK820 Agent can't tell which firmware your keyboard runs (connect it by USB to check). With older firmware, the clock and now playing may stop working until you flash \(needed)."
            alert.addButton(withTitle: "Not Now")
            alert.addButton(withTitle: "Show the Update")
            NSApp.activate(ignoringOtherApps: true)
            return alert.runModal() == .alertSecondButtonReturn
        }
        if !proceed {
            throw NSError(domain: "com.jdlien.ak820pro.app", code: 1,
                          userInfo: [NSLocalizedDescriptionKey: "Skipped: this update needs keyboard firmware \(needed) or later."])
        }
    }

    /// -1, 0 or 1 for two release tags ("v0.5.0", "0.6.1"), by their numbers.
    static func compare(_ a: String, _ b: String) -> Int {
        let parts = { (s: String) in s.trimmingCharacters(in: CharacterSet(charactersIn: "v")).split(separator: ".").map { Int($0) ?? 0 } }
        let x = parts(a), y = parts(b)
        for i in 0..<max(x.count, y.count) {
            let p = i < x.count ? x[i] : 0, q = i < y.count ? y[i] : 0
            if p != q { return p < q ? -1 : 1 }
        }
        return 0
    }

    /// An installation chosen before a firmware update started waits for it
    /// to end: replacing the app restarts the agent that runs it (F2's
    /// review, 12).
    nonisolated func updater(_ updater: SPUUpdater, shouldPostponeRelaunchForUpdate item: SUAppcastItem, untilInvokingBlock installHandler: @escaping () -> Void) -> Bool {
        let busy: Bool = MainActor.assumeIsolated { FirmwareUpdater.bundleBusy() }
        guard busy else { return false }
        Task { @MainActor in
            while FirmwareUpdater.bundleBusy() {
                try? await Task.sleep(nanoseconds: 2_000_000_000)
            }
            installHandler()
        }
        return true
    }

    /// Extracted: from here Sparkle's installer finishes when the app quits
    /// (a "Ready to Install" left open, a dismissal), so the quit waits for
    /// any firmware update (F2's sixth verify, 6).
    nonisolated func updater(_ updater: SPUUpdater, didExtractUpdate item: SUAppcastItem) {
        // On the main thread already (Sparkle calls its delegate there): set
        // now, not on a later turn a quit could beat.
        MainActor.assumeIsolated { self.pendingInstall = true }
    }



    /// Dismissed while installing: Sparkle still installs it at quit (its
    /// header says so), so the quit waits as for an automatic one.
    nonisolated func updater(_ updater: SPUUpdater, userDidMake choice: SPUUserUpdateChoice, forUpdate updateItem: SUAppcastItem, state: SPUUserUpdateState) {
        if choice == .dismiss && state.stage == .installing {
            MainActor.assumeIsolated { self.pendingInstall = true }
        }
        // Skipped: Sparkle cancels its installer. An error, by contrast,
        // establishes nothing about a waiting install, so it never clears
        // the flag (F2's eighth verify, 4).
        if choice == .skip {
            MainActor.assumeIsolated { self.pendingInstall = false }
        }
    }

    /// Sparkle installs this when the app quits: the quit waits for any
    /// firmware update, so the bundle isn't replaced under one.
    nonisolated func updater(_ updater: SPUUpdater, willInstallUpdateOnQuit item: SUAppcastItem, immediateInstallationBlock immediateInstallHandler: @escaping () -> Void) -> Bool {
        MainActor.assumeIsolated { self.pendingInstall = true }
        return false
    }

    nonisolated func updater(_ updater: SPUUpdater, didFinishUpdateCycleFor updateCheck: SPUUpdateCheck, error: (any Error)?) {
        Task { @MainActor in
            if self.background { NSApp.terminate(nil) }
        }
    }
}
