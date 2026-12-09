import AppKit
import SwiftUI

final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        !Updates.shared.background
    }

    /// Never quit under a firmware update: Sparkle installs a pending update
    /// at termination, and that restarts the agent running the flash. The
    /// app waits for the update to end, then quits.
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        let busy: Bool = MainActor.assumeIsolated { FirmwareUpdater.busy() }
        guard busy else { return .terminateNow }
        Task { @MainActor in
            while FirmwareUpdater.busy() {
                try? await Task.sleep(nanoseconds: 2_000_000_000)
            }
            NSApp.reply(toApplicationShouldTerminate: true)
        }
        return .terminateLater
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        let args = CommandLine.arguments
        if Updates.shared.background {
            // The agent's weekly nudge: no window, a background check, and
            // Sparkle's own window only if there's an update.
            NSApp.windows.forEach { $0.close() }
            Updates.shared.checkInBackground()
            return
        }
        _ = Updates.shared.controller
        if args.contains("--dark") { NSApp.appearance = NSAppearance(named: .darkAqua) }
        if args.contains("--light") { NSApp.appearance = NSAppearance(named: .aqua) }
        // --snapshot PATH: draw the window into a PNG and quit (for design review).
        if let i = args.firstIndex(of: "--snapshot"), i + 1 < args.count {
            let path = args[i + 1]
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) {
                // In front and key, as a user sees it: a background window
                // greys its controls (the switch read as off).
                NSApp.activate(ignoringOtherApps: true)
                NSApp.windows.first(where: { $0.isVisible })?.makeKeyAndOrderFront(nil)
            }
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) {
                if let w = NSApp.windows.first(where: { $0.isVisible }), let view = w.contentView?.superview,
                   let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) {
                    view.cacheDisplay(in: view.bounds, to: rep)
                    try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: path))
                }
                NSApp.terminate(nil)
            }
        }
    }
}

@main
struct AK820AgentApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) var delegate
    @StateObject private var model = Model()

    var body: some Scene {
        Window("AK820 Agent", id: "main") {
            MainView(model: model)
        }
        .windowResizability(.contentSize)
        .windowStyle(.hiddenTitleBar)
    }
}
