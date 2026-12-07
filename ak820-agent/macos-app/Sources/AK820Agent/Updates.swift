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

    nonisolated func updater(_ updater: SPUUpdater, didFinishUpdateCycleFor updateCheck: SPUUpdateCheck, error: (any Error)?) {
        Task { @MainActor in
            if self.background { NSApp.terminate(nil) }
        }
    }
}
