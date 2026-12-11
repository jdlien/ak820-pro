import AppKit

/// The keyboard's settings as the agent describes them
/// (plans/SETTINGS-WINDOW-PLAN.md): the app never opens the keyboard. It asks
/// the agent over its socket beside the status file, and draws whatever the
/// agent's field table says.
struct SettingsDescription: Decodable {
    let ok: Bool
    let editable: Bool?
    let not_editable: String?
    let sections: [SettingsSection]?
    let why: String?
    let busy: Bool?
    /// A look asked of a firmware without one: nothing was read.
    let skipped: Bool?
    /// The Win/Mac switch's side: 1 Windows, 2 the Mac.
    let side: Int?
    /// The firmware saves, renames and deletes profiles (sub 11).
    let profile_writes: Bool?
}

struct SettingsSection: Decodable, Identifiable {
    let title: String
    let fields: [SettingsField]
    /// A line under the section (the profiles').
    let note: String?
    /// The profiles': all seven saved.
    let full: Bool?
    var id: String { title }
}

struct SettingsField: Decodable, Identifiable {
    let key: String
    let name: String
    /// toggle, choice, percent, hue, hue-offset, level.
    let kind: String
    let raw: Int
    let display: String
    let explain: String
    let choices: [SettingsChoice]?
    let min: Int?
    let max: Int?
    /// A hue (0-255) for the field's swatch when it isn't the raw value: the
    /// second colour's.
    let swatch: Int?
    /// A profile's: the switch's side uses it, and its settings changed since.
    let active: Bool?
    let modified: Bool?
    /// The other side of the switch uses this profile: its name.
    let other_side: String?
    /// A profile's crc, sent back with a write to it.
    let crc: Int?
    var id: String { key }
}

struct SettingsChoice: Decodable, Identifiable, Hashable {
    let value: Int
    let label: String
    var id: Int { value }
}

enum AgentSocket {
    static var path: String {
        FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Application Support/ak820pro/settings.sock").path
    }

    struct Failure: LocalizedError {
        let message: String
        var errorDescription: String? { message }
    }

    /// One request line and its answer, off the main thread.
    static func ask(_ request: String) async throws -> Data {
        try await withCheckedThrowingContinuation { cont in
            DispatchQueue.global(qos: .userInitiated).async {
                do { cont.resume(returning: try askNow(request)) } catch { cont.resume(throwing: error) }
            }
        }
    }

    private static func askNow(_ request: String) throws -> Data {
        let fd = socket(AF_UNIX, SOCK_STREAM, 0)
        guard fd >= 0 else { throw Failure(message: "No socket: \(String(cString: strerror(errno)))") }
        defer { close(fd) }
        // The agent answers within 10 s (a clock sync in progress is the
        // longest it waits); a little more here.
        var tv = timeval(tv_sec: 12, tv_usec: 0)
        setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, socklen_t(MemoryLayout<timeval>.size))
        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        let bytes = Array(path.utf8)
        guard bytes.count < MemoryLayout.size(ofValue: addr.sun_path) else { throw Failure(message: "The agent's socket path is too long.") }
        withUnsafeMutableBytes(of: &addr.sun_path) { buf in
            buf.copyBytes(from: bytes)
            buf[bytes.count] = 0
        }
        let connected = withUnsafePointer(to: &addr) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                connect(fd, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        guard connected == 0 else {
            throw Failure(message: "AK820 Agent's background agent isn't answering. Is it switched on?")
        }
        let line = Array((request + "\n").utf8)
        guard line.withUnsafeBytes({ write(fd, $0.baseAddress, $0.count) }) == line.count else {
            throw Failure(message: "The request couldn't be sent.")
        }
        var answer = Data()
        var chunk = [UInt8](repeating: 0, count: 4096)
        while !answer.contains(0x0A) {
            let n = read(fd, &chunk, chunk.count)
            if n <= 0 { break }
            answer.append(chunk, count: n)
        }
        guard let end = answer.firstIndex(of: 0x0A) else {
            throw Failure(message: "The agent didn't answer in time.")
        }
        return answer.prefix(upTo: end)
    }
}

@MainActor
final class KeyboardSettings: ObservableObject {
    static let shared = KeyboardSettings()

    enum State {
        case loading
        case unavailable(String)
        case loaded(SettingsDescription)
    }

    @Published var state: State = .loading
    /// The last change the keyboard didn't take, and why.
    @Published var lastError: String?
    /// Changes waiting to go: the latest value of each setting. One request
    /// is in flight at a time, so a slider dragged quickly sends only what
    /// it's at when the keyboard is ready for more.
    /// In the order of the user's actions, a setting moved to the end when
    /// it changes again: a slider's last value still waiting can't be sent
    /// after a Load and undo part of it (codex, P1's review, 3).
    /// Each with its request as the user made it: a load's or a profile
    /// write's side is the one seen at the click, not at the send.
    private var pending: [(key: String, body: [String: Any], at: Int)] = []
    private var writes = 0
    /// A setting's earlier value still waiting is dropped, but never across
    /// a Load or a profile's write queued after it: that one takes the
    /// settings as they were when it was asked for (codex, P2's review, 2).
    private func queue(_ key: String, _ body: [String: Any]) {
        let barrier = pending.lastIndex { $0.key.hasPrefix("\u{0}") } ?? -1
        pending = pending.enumerated().filter { i, p in p.key != key || i <= barrier }.map(\.element)
        pending.append((key, body, Int(Date().timeIntervalSince1970 * 1000)))
    }
    /// The switch's side the window last saw, sent with a load: the keyboard
    /// refuses one for a side it has left (codex, P1's review, 1).
    private var side = 0
    private var inFlight = false
    /// The window closed with changes made: the keyboard's deferred saves
    /// now, once every change has gone (codex, the code's review, 5).
    private var flushOwed = false
    /// A change was made since the window opened. Only then does closing it
    /// flush: a flush cancels an edit open on the knob, which a window that
    /// only looked must leave alone (codex, the code's second review, 1).
    private var changed = false
    /// A slider held: the periodic read waits, so it can't move it.
    var dragging = 0
    /// Changes or the closing flush still to go: the app's quit waits for
    /// them (AppDelegate).
    var busy: Bool { inFlight || !pending.isEmpty || flushOwed }
    private var timer: Timer?

    /// Read now, then every second while the window can be seen, so a change
    /// made on the keyboard (its keys, its menu, a profile, a flip of the
    /// Win/Mac switch) shows up here within a second: at 4 s JD saw the lag. A
    /// read is two small requests the agent fits between its own. Only from
    /// a firmware that takes changes, whose read leaves an edit open on the
    /// knob alone (an older one's cancels it; codex, the code's review, 2).
    /// The window reads again whenever the app comes to the front.
    var visible = true
    func start() {
        changed = false
        visible = true
        refresh()
        timer?.invalidate()
        timer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
            Task { @MainActor in
                guard let self, self.visible, !self.busy, self.dragging == 0 else { return }
                guard case .loaded(let d) = self.state, d.editable == true else { return }
                self.refresh(look: true)
            }
        }
    }

    /// The window closed: the keyboard's deferred saves now, not in a second
    /// or five, after the last change has gone.
    func stop() {
        timer?.invalidate()
        timer = nil
        if changed {
            flushOwed = true
            pump()
        }
    }

    /// One setting changed: queued, and sent when nothing else is in flight.
    /// The change's time is the user's, kept while it waits: the agent
    /// refuses one older than 8 s, so a change made before a pause (a flash's)
    /// never lands after it (codex, the code's third review, 2).
    func set(_ key: String, _ value: Int) {
        queue(key, ["op": "set", "key": key, "value": max(0, min(255, value))])
        changed = true
        pump()
    }

    /// A saved profile loaded, queued as a change (its own key, so a second
    /// click replaces a first still waiting).
    func load(_ slot: Int) {
        queue("\u{0}load", ["op": "load", "slot": slot, "side": side])
        changed = true
        pump()
    }

    /// A profile saved (a slot; none, a new one, with its name if given),
    /// renamed, deleted, or Reset settings: each its own request, in order.
    /// The switch's side as the window last saw it: a dialog takes it at the
    /// click that opens it, not when its button runs (a poll moves it).
    var currentSide: Int { side }

    func profile(_ op: String, slot: Int? = nil, name: String? = nil, crc: Int? = nil, side seen: Int? = nil) {
        writes += 1
        var body: [String: Any] = ["op": op, "side": seen ?? side]
        if let slot { body["slot"] = slot }
        if let name { body["name"] = name }
        if let crc { body["crc"] = crc }   // the profile as shown: refused if its slot has changed since
        queue("\u{0}w\(writes)", body)
        changed = true
        pump()
    }

    /// The settings again when the app comes to the front: only from a
    /// firmware whose read leaves an edit open on the knob alone.
    func refreshIfQuiet() {
        guard !busy, dragging == 0, case .loaded(let d) = state, d.editable == true else { return }
        refresh(look: true)
    }

    private func pump() {
        guard !inFlight else { return }
        guard let change = pending.first else {
            if flushOwed {
                inFlight = true
                Task {
                    // A save that failed is said, not swallowed: the change
                    // would be gone at the keyboard's next start (codex, the
                    // code's second review, 3).
                    var why: String?
                    do {
                        // A look: skipped by a keyboard without one, a
                        // different keyboard plugged in since the change.
                        let data = try await AgentSocket.ask(#"{"op":"flush","look":true}"#)
                        let d = try JSONDecoder().decode(SettingsDescription.self, from: data)
                        if !d.ok && d.skipped != true { why = Self.sentence(d.why ?? "The keyboard couldn't save.") }
                    } catch {
                        why = error.localizedDescription
                    }
                    flushOwed = false
                    inFlight = false
                    if let why { Self.saveFailed(why) }
                    pump()
                }
            }
            return
        }
        pending.removeFirst()
        inFlight = true
        Task {
            do {
                var body = change.body
                body["at"] = change.at
                let req = try JSONSerialization.data(withJSONObject: body)
                let data = try await AgentSocket.ask(String(decoding: req, as: UTF8.self))
                let d = try JSONDecoder().decode(SettingsDescription.self, from: data)
                if d.ok {
                    state = .loaded(d)
                    side = d.side ?? 0
                    lastError = nil
                } else {
                    // A refusal that read the settings anyway (a Save as New
                    // saved but not named) shows them.
                    if d.sections != nil { state = .loaded(d); side = d.side ?? 0 }
                    lastError = Self.sentence(d.why ?? "The keyboard didn't take the change.")
                }
            } catch {
                lastError = error.localizedDescription
            }
            inFlight = false
            pump()
        }
    }

    /// `look`: the window's own reads after the first: skipped, the window
    /// left as it is, by a keyboard whose read would cancel an edit on its
    /// knob (codex, the code's third review, 4).
    func refresh(look: Bool = false) {
        Task {
            do {
                let data = try await AgentSocket.ask(look ? #"{"op":"describe","look":true}"# : #"{"op":"describe"}"#)
                let d = try JSONDecoder().decode(SettingsDescription.self, from: data)
                if d.skipped == true { return }
                if d.ok {
                    state = .loaded(d)
                    side = d.side ?? 0
                } else {
                    state = .unavailable(Self.sentence(d.why ?? "The keyboard's settings can't be read right now."))
                }
            } catch {
                state = .unavailable(error.localizedDescription)
            }
        }
    }

    /// The window is closed by now: an alert of its own.
    private static func saveFailed(_ why: String) {
        let a = NSAlert()
        a.messageText = "The keyboard didn't save your last change"
        a.informativeText = why + " It may be undone when the keyboard next starts. Open Keyboard Settings to check it."
        a.alertStyle = .warning
        a.runModal()
    }

    /// The agent's reasons begin in lower case, for its log.
    static func sentence(_ s: String) -> String {
        guard let first = s.first else { return s }
        let t = first.uppercased() + s.dropFirst()
        return t.hasSuffix(".") ? t : t + "."
    }
}
