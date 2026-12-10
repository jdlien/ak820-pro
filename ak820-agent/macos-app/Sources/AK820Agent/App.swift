import AppKit
import ServiceManagement
import SwiftUI

final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        !Updates.shared.background
    }

    /// Never quit under a firmware update: Sparkle installs a pending update
    /// at termination, and that restarts the agent running the flash. The
    /// app waits for the update to end, then quits. Another account's update
    /// holds the quit only when Sparkle would replace the shared bundle.
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        let firmware: () -> Bool = {
            MainActor.assumeIsolated {
                FirmwareUpdater.busy() || Model.restartsPending > 0 || (Updates.shared.pendingInstall && FirmwareUpdater.bundleBusy())
            }
        }
        // The settings window's last change and its flush (12-10): moments,
        // each bounded by the socket's 12 s.
        let settings: () -> Bool = { MainActor.assumeIsolated { KeyboardSettings.shared.busy } }
        guard firmware() || settings() else { return .terminateNow }
        Task { @MainActor in
            while true {
                if firmware() {
                    try? await Task.sleep(nanoseconds: 2_000_000_000)
                } else if settings() {
                    try? await Task.sleep(nanoseconds: 100_000_000)
                } else {
                    break
                }
            }
            NSApp.reply(toApplicationShouldTerminate: true)
        }
        return .terminateLater
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        let args = CommandLine.arguments
        // The F2 gate's teardown (plans/FIRMWARE-UPDATE-PLAN.md): the agent's
        // job unregistered and registered again by SMAppService, as the
        // switch does, deliberately past the hands-off rule the switch keeps.
        // A test route, run from Terminal; it prints the outcome and quits.
        if args.contains("--test-reregister") {
            let agent = SMAppService.agent(plistName: "\(Model.label).plist")
            var out = "before: \(agent.status.rawValue)"
            do { try agent.unregister(); out += "; unregistered" } catch { out += "; unregister failed: \(error)" }
            do { try agent.register(); out += "; registered" } catch { out += "; register failed: \(error)" }
            out += "; after: \(agent.status.rawValue)"
            FileHandle.standardError.write((out + "\n").data(using: .utf8)!)
            exit(out.contains("failed") ? 1 : 0)
        }
        // The keyboard as a firmware update's request names it (its location
        // and registry entry ID), printed for a test against the agent's own
        // USB snapshot; quits.
        if args.contains("--test-keyboard-identity") {
            let k = FirmwareUpdater.keyboardIdentity()
            print(k.map { "location \($0.location) id \($0.id)" } ?? "no single keyboard")
            exit(k == nil ? 1 : 0)
        }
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
            // With --settings, the settings window, once it has read the
            // keyboard.
            let settings = args.contains("--settings")
            DispatchQueue.main.asyncAfter(deadline: .now() + (settings ? 1.5 : 0.5)) {
                // In front and key, as a user sees it: a background window
                // greys its controls (the switch read as off).
                NSApp.activate(ignoringOtherApps: true)
                let shown = NSApp.windows.filter { $0.isVisible }
                ((settings ? shown.first(where: { $0.title == "Keyboard Settings" }) : nil) ?? shown.first)?
                    .makeKeyAndOrderFront(nil)
            }
            DispatchQueue.main.asyncAfter(deadline: .now() + (settings ? 4 : 1.5)) {
                let shown = NSApp.windows.filter { $0.isVisible }
                if let w = (settings ? shown.first(where: { $0.title == "Keyboard Settings" }) : nil) ?? shown.first,
                   let view = w.contentView?.superview,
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
        // The firmware update: its own window, so it moves (a sheet over the
        // small main window couldn't), opened from the Firmware row.
        Window("Update Keyboard Firmware", id: "firmware") {
            FirmwareSheet(model: model)
        }
        .windowResizability(.contentSize)
        // The keyboard's settings (plans/SETTINGS-WINDOW-PLAN.md), opened
        // from the Keyboard row.
        Window("Keyboard Settings", id: "settings") {
            SettingsWindow()
        }
        .defaultSize(width: 500, height: 820)
        .windowResizability(.contentMinSize)
    }
}
