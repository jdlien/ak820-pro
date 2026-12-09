import Foundation

/// The agent's status file (`ak820-agent/src/status.rs`): one `key=value` a
/// line, written every few seconds while the agent runs.
struct AgentStatus: Equatable {
    var values: [String: String] = [:]
    var modified: Date?

    static let path = FileManager.default.homeDirectoryForCurrentUser
        .appendingPathComponent("Library/Application Support/ak820pro/ak820-agent.status")

    static func read() -> AgentStatus {
        guard let text = try? String(contentsOf: path, encoding: .utf8) else { return AgentStatus() }
        var s = AgentStatus()
        for line in text.split(separator: "\n") {
            guard let eq = line.firstIndex(of: "=") else { continue }
            s.values[String(line[..<eq])] = String(line[line.index(after: eq)...])
        }
        s.modified = (try? FileManager.default.attributesOfItem(atPath: path.path))?[.modificationDate] as? Date
        return s
    }

    subscript(key: String) -> String? { values[key] }

    /// Alive: written within the last minute (the agent writes every few
    /// seconds) by a process that still exists. A dead agent's file stays
    /// behind, so the time alone isn't enough.
    var fresh: Bool {
        guard let m = modified, Date().timeIntervalSince(m) < 60 else { return false }
        guard let pid = self["pid"].flatMap({ Int32($0) }) else { return true } // an agent before 0.6
        return kill(pid, 0) == 0 || errno == EPERM
    }

    /// The agent's process runs, by the PID it wrote, whatever its heartbeat:
    /// a live agent whose status writes fail is still running an update
    /// (F2's second verify, 9). The process must be the agent, so a PID
    /// reused after it died isn't taken for it.
    var alive: Bool {
        guard let pid = self["pid"].flatMap({ Int32($0) }), pid > 0 else { return fresh }
        guard kill(pid, 0) == 0 || errno == EPERM else { return false }
        var buf = [CChar](repeating: 0, count: 4096)
        guard proc_pidpath(pid, &buf, UInt32(buf.count)) > 0 else { return false }
        return String(cString: buf).hasSuffix("/ak820-agent")
    }

    /// An agent of this account runs: the status file's PID, or, when that
    /// names a dead predecessor or none (a replacement recovering before its
    /// first status write), any process running an `ak820-agent` executable
    /// as this user (F2's seventh verify, 6).
    var agentRunning: Bool {
        alive || AgentStatus.anyAgentProcess()
    }

    static func anyAgentProcess() -> Bool {
        let count = proc_listallpids(nil, 0)
        guard count > 0 else { return true } // can't be told: assume it runs
        var pids = [pid_t](repeating: 0, count: Int(count) + 64)
        let n = proc_listallpids(&pids, Int32(pids.count * MemoryLayout<pid_t>.size))
        guard n > 0 else { return true }
        let me = getuid()
        for pid in pids.prefix(Int(n)) where pid > 0 {
            var buf = [CChar](repeating: 0, count: 4096)
            guard proc_pidpath(pid, &buf, UInt32(buf.count)) > 0, String(cString: buf).hasSuffix("/ak820-agent") else { continue }
            // An agent: this account's, or one whose owner can't be read
            // (counted: it may be).
            var info = proc_bsdinfo()
            let size = Int32(MemoryLayout<proc_bsdinfo>.size)
            if proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &info, size) != size || info.pbi_uid == me { return true }
        }
        return false
    }

    /// The firmware build token, only if it was read from the board on USB now
    /// (after the board last appeared), not left from an earlier board.
    var currentBuildToken: String? {
        guard onUSB, let token = self["health_build_token"], let read = self["health_read_at"] else { return nil }
        if let changed = self["board_changed_at"], read < changed { return nil }
        return token
    }

    var onUSB: Bool { self["board"] == "present" }

    /// A status-file time ("2026-12-07 13:50:00", local).
    static func time(_ s: String) -> Date? {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = "yyyy-MM-dd HH:mm:ss"
        return f.date(from: s)
    }
    var route: String? { self["transport"] }

    /// `media_last_text`: "play  Artist - Title", "pause Artist - Title" or
    /// "none". Split at the first " - " (the agent writes artist, then title).
    var nowPlaying: (playing: Bool, title: String, artist: String)? {
        guard let t = self["media_last_text"], !t.hasPrefix("none") else { return nil }
        var playing = false
        var rest = t
        if t.hasPrefix("play ") { playing = true; rest = String(t.dropFirst(5)) }
        else if t.hasPrefix("pause ") { rest = String(t.dropFirst(6)) }
        rest = rest.trimmingCharacters(in: .whitespaces)
        guard let dash = rest.range(of: " - ") else { return (playing, rest, "") }
        return (playing, String(rest[dash.upperBound...]), String(rest[..<dash.lowerBound]))
    }

    /// The last successful sync's residual: `clock_last_offset_ms`, else
    /// parsed from `clock_last_line` (an agent before 0.6).
    var clockOffsetMs: Double? {
        if let v = self["clock_last_offset_ms"] { return Double(v) }
        guard let line = self["clock_last_line"], let r = line.range(of: "after ") else { return nil }
        let rest = line[r.upperBound...]
        return Double(rest.prefix { "+-.0123456789".contains($0) })
    }
}
