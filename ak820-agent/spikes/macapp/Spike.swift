// S1 of plans/MAC-APP-PLAN.md: register the real ak820-agent through
// SMAppService from a signed app, and see what macOS does with it and with
// TCC. A throwaway: the real app replaces it.
//
//   open -a "/Applications/AK820 Agent.app" --args --register   (and --unregister,
//   --status, --request-input-monitoring, --check-input-monitoring)
//
// Each scripted action appends a line to ~/Library/Application Support/
// ak820pro/app-spike.txt and quits. With no argument, a window with buttons.
import AppKit
import IOKit.hid
import ServiceManagement
import SwiftUI

let agent = SMAppService.agent(plistName: "com.jdlien.ak820pro.app.agent.plist")

func statusWord(_ s: SMAppService.Status) -> String {
    switch s {
    case .notRegistered: return "notRegistered"
    case .enabled: return "enabled"
    case .requiresApproval: return "requiresApproval"
    case .notFound: return "notFound"
    @unknown default: return "unknown(\(s.rawValue))"
    }
}

func accessWord(_ a: IOHIDAccessType) -> String {
    switch a {
    case kIOHIDAccessTypeGranted: return "granted"
    case kIOHIDAccessTypeDenied: return "denied"
    default: return "unknown"
    }
}

func record(_ line: String) {
    let dir = FileManager.default.homeDirectoryForCurrentUser
        .appendingPathComponent("Library/Application Support/ak820pro")
    try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let f = dir.appendingPathComponent("app-spike.txt")
    let stamp = ISO8601DateFormatter().string(from: Date())
    let text = "\(stamp) \(line)\n"
    if let h = try? FileHandle(forWritingTo: f) {
        h.seekToEndOfFile()
        h.write(text.data(using: .utf8)!)
        try? h.close()
    } else {
        try? text.write(to: f, atomically: true, encoding: .utf8)
    }
    print(line)
}

func perform(_ action: String) -> String {
    switch action {
    case "--register":
        do { try agent.register(); return "register: ok, status \(statusWord(agent.status))" }
        catch { return "register: error \(error), status \(statusWord(agent.status))" }
    case "--unregister":
        do { try agent.unregister(); return "unregister: ok, status \(statusWord(agent.status))" }
        catch { return "unregister: error \(error), status \(statusWord(agent.status))" }
    case "--status":
        return "status: \(statusWord(agent.status)); app input monitoring \(accessWord(IOHIDCheckAccess(kIOHIDRequestTypeListenEvent))); bundle \(Bundle.main.bundlePath)"
    case "--request-input-monitoring":
        let r = IOHIDRequestAccess(kIOHIDRequestTypeListenEvent)
        return "request input monitoring (in the app): \(r); now \(accessWord(IOHIDCheckAccess(kIOHIDRequestTypeListenEvent)))"
    case "--check-input-monitoring":
        return "app input monitoring: \(accessWord(IOHIDCheckAccess(kIOHIDRequestTypeListenEvent)))"
    case "--login-items":
        SMAppService.openSystemSettingsLoginItems()
        return "opened Login Items"
    default:
        return "unknown action \(action)"
    }
}

@main
struct SpikeApp: App {
    init() {
        let args = CommandLine.arguments.dropFirst().filter { $0.hasPrefix("--") && !$0.hasPrefix("--NS") }
        if let action = args.first {
            record(perform(action))
            // Let a TCC prompt or the Settings pane come up before quitting.
            let linger = action == "--request-input-monitoring" ? 60.0 : 0.5
            DispatchQueue.main.asyncAfter(deadline: .now() + linger) { NSApp.terminate(nil) }
        }
    }

    var body: some Scene {
        WindowGroup("AK820 Agent (S1 spike)") { SpikeView() }
    }
}

struct SpikeView: View {
    @State private var log: [String] = [perform("--status")]
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                ForEach(["--register", "--unregister", "--status", "--request-input-monitoring", "--login-items"], id: \.self) { a in
                    Button(a.dropFirst(2).replacingOccurrences(of: "-", with: " ")) {
                        let line = perform(a); record(line); log.append(line)
                    }
                }
            }
            ScrollView { Text(log.joined(separator: "\n")).font(.system(.body, design: .monospaced)).frame(maxWidth: .infinity, alignment: .leading) }
        }
        .padding().frame(minWidth: 760, minHeight: 300)
    }
}
