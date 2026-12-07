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

    /// Alive: written within the last minute (the agent writes every few seconds).
    var fresh: Bool { modified.map { Date().timeIntervalSince($0) < 60 } ?? false }

    var onUSB: Bool { self["board"] == "present" }
    var route: String? { self["transport"] }

    /// "pause Artist - Title" or "play  Artist - Title" or "none".
    var nowPlaying: (playing: Bool, text: String)? {
        guard let t = self["media_last_text"], t != "none", !t.hasPrefix("none") else { return nil }
        if t.hasPrefix("play ") { return (true, t.dropFirst(5).trimmingCharacters(in: .whitespaces)) }
        if t.hasPrefix("pause ") { return (false, t.dropFirst(6).trimmingCharacters(in: .whitespaces)) }
        return (false, t)
    }

    /// The last sync's residual from `clock_last_line` ("... after -4.3 ms, ...").
    var clockOffsetMs: Double? {
        guard let line = self["clock_last_line"], let r = line.range(of: "after ") else { return nil }
        let rest = line[r.upperBound...]
        return Double(rest.prefix { "+-.0123456789".contains($0) })
    }
}
