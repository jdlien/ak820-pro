import AppKit
import CryptoKit
import Foundation
import IOKit

/// The keyboard's firmware, updated from the app (plans/FIRMWARE-UPDATE-PLAN.md,
/// F3). The app finds the latest release's signed feed, downloads and checks
/// the image, and hands the agent a request; the agent verifies the feed's
/// signature itself, backs up, flashes and restores. The app only shows where
/// it stands, and offers Cancel until the erase is decided.
struct FirmwareFeed: Decodable {
    struct Build: Decodable {
        let flavor, file, token: String
        let length: Int
        let sha256: String
    }
    struct Released: Decodable { let tag, flavor, token: String }
    let tag: String
    let builds: [Build]
    let history: [Released]
}

/// What the agent's journal says (ak820-agent/src/firmware/txn.rs).
struct FirmwareJournal: Decodable {
    let phase: Phase
    let notes: [String]
    enum Phase: Decodable {
        case word(String)
        case failed(at: String, why: String)
        case held(why: String)
        init(from decoder: Decoder) throws {
            if let s = try? decoder.singleValueContainer().decode(String.self) { self = .word(s); return }
            struct Failed: Decodable { let at, why: String }
            struct Held: Decodable { let why: String }
            struct Wrapped: Decodable { let failed: Failed?; let held: Held? }
            let w = try Wrapped(from: decoder)
            if let f = w.failed { self = .failed(at: f.at, why: f.why) } else if let h = w.held { self = .held(why: h.why) } else { self = .word("unknown") }
        }
    }
    private enum CodingKeys: String, CodingKey { case phase, notes }
}

@MainActor
final class FirmwareUpdater: ObservableObject {
    static let shared = FirmwareUpdater()

    static let feedURL = URL(string: "https://github.com/jdlien/ak820-pro/releases/latest/download/firmware-release.json")!
    static let releasesURL = "https://github.com/jdlien/ak820-pro/releases/download"

    static let stateDir = FileManager.default.homeDirectoryForCurrentUser
        .appendingPathComponent("Library/Application Support/ak820pro/firmware")

    enum Step: Equatable {
        case idle
        case downloading
        case waiting(id: String)          // handed to the agent
        case finished(id: String, ok: Bool)
        case failed(String)               // before the agent had it
    }

    @Published var feed: FirmwareFeed?
    @Published var feedText: String?
    @Published var feedSig: String?
    @Published var step: Step = .idle
    @Published var phase = ""
    @Published var progress = ""
    @Published var notes: [String] = []
    @Published var cancelling = false
    /// The furthest step reached: a failure or a hold is shown at it.
    @Published var reached = 0

    private var lastCheck: Date?
    private var timer: Timer?

    /// The latest release's feed, at most every 6 hours (or now when asked).
    func checkFeed(force: Bool = false) {
        if !force, let d = lastCheck, Date().timeIntervalSince(d) < 6 * 3600 { return }
        lastCheck = Date()
        Task {
            do {
                let (data, r1) = try await URLSession.shared.data(from: Self.feedURL)
                let (sig, r2) = try await URLSession.shared.data(from: Self.feedURL.appendingPathExtension("sig"))
                guard (r1 as? HTTPURLResponse)?.statusCode == 200, (r2 as? HTTPURLResponse)?.statusCode == 200 else { return }
                let feed = try JSONDecoder().decode(FirmwareFeed.self, from: data)
                self.feed = feed
                self.feedText = String(data: data, encoding: .utf8)
                self.feedSig = String(data: sig, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines)
            } catch {
                NSLog("AK820 Agent: the firmware feed: \(error)")
            }
        }
    }

    /// The running build as a release names it: the feed's history, then the
    /// bundled table.
    func release(of token: String) -> (tag: String, flavor: String)? {
        if let r = feed?.history.first(where: { $0.token.lowercased() == token.lowercased() }) { return (r.tag, r.flavor) }
        if let tag = Model.releases[token] { return (tag, Model.flavors[token] ?? "daily") }
        return nil
    }

    /// What can be offered for this keyboard: a newer release in its flavour,
    /// or, for a build no release names, the latest (the owner picks the
    /// panel and confirms).
    func offer(for token: String?) -> (tag: String, unknown: Bool)? {
        guard let feed, let token else { return nil }
        if let running = release(of: token) {
            guard Updates.compare(running.tag, feed.tag) < 0, feed.builds.contains(where: { $0.flavor == running.flavor }) else { return nil }
            return (feed.tag, false)
        }
        return (feed.tag, true)
    }

    /// The keyboard's USB location as the registry has it (`locationID`),
    /// opening nothing: exactly one, or none.
    static func keyboardLocation() -> String? {
        guard let matching = IOServiceMatching("IOUSBHostDevice") as NSMutableDictionary? else { return nil }
        matching["idVendor"] = 0x0C45
        matching["idProduct"] = 0x8009
        var iter: io_iterator_t = 0
        guard IOServiceGetMatchingServices(kIOMainPortDefault, matching, &iter) == KERN_SUCCESS else { return nil }
        defer { IOObjectRelease(iter) }
        var found: [Int] = []
        while case let s = IOIteratorNext(iter), s != 0 {
            if let v = IORegistryEntryCreateCFProperty(s, "locationID" as CFString, kCFAllocatorDefault, 0)?.takeRetainedValue() as? Int {
                found.append(v)
            }
            IOObjectRelease(s)
        }
        return found.count == 1 ? String(found[0]) : nil
    }

    /// Download and check the image, then hand the agent its request.
    func start(token: String, flavor: String, unknownConfirmed: Bool) {
        guard let feed, let feedText, let feedSig, let build = feed.builds.first(where: { $0.flavor == flavor }) else {
            step = .failed("The firmware release couldn't be read. Try again later.")
            return
        }
        guard let location = Self.keyboardLocation() else {
            step = .failed("Connect exactly one AK820 Pro by USB, then try again.")
            return
        }
        step = .downloading
        notes = []
        phase = ""
        progress = "Downloading \(build.file)…"
        Task {
            do {
                let url = URL(string: "\(Self.releasesURL)/\(feed.tag)/\(build.file)")!
                let (data, resp) = try await URLSession.shared.data(from: url)
                guard (resp as? HTTPURLResponse)?.statusCode == 200 else { throw Failure("The download failed (\(url.lastPathComponent)).") }
                let digest = SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
                guard data.count == build.length, digest == build.sha256.lowercased() else {
                    throw Failure("The downloaded firmware doesn't match the release. Nothing was changed.")
                }
                // Outside the agent's transactions (firmware/<id>/): a folder
                // there would read as one.
                let staged = Self.stateDir.deletingLastPathComponent().appendingPathComponent("firmware-staged")
                try FileManager.default.createDirectory(at: staged, withIntermediateDirectories: true)
                let image = staged.appendingPathComponent("\(feed.tag)-\(flavor).bin")
                try data.write(to: image, options: .atomic)

                let id = "app-\(Int(Date().timeIntervalSince1970))-\(UInt32.random(in: 0...UInt32.max))"
                let request: [String: Any] = [
                    "id": id, "source_token": token, "location": location, "tag": feed.tag, "flavor": flavor,
                    "unknown_confirmed": unknownConfirmed, "expires": Int(Date().timeIntervalSince1970) + 600,
                    "image": image.path, "feed": feedText, "feed_sig": feedSig,
                ]
                let inbox = Self.stateDir.appendingPathComponent("requests")
                try FileManager.default.createDirectory(at: inbox, withIntermediateDirectories: true)
                let tmp = inbox.appendingPathComponent(".\(id).json.tmp")
                try JSONSerialization.data(withJSONObject: request).write(to: tmp)
                try FileManager.default.moveItem(at: tmp, to: inbox.appendingPathComponent("\(id).json"))
                self.progress = "Handed to the agent…"
                self.step = .waiting(id: id)
                self.follow(id)
            } catch let f as Failure {
                self.step = .failed(f.message)
            } catch {
                self.step = .failed(error.localizedDescription)
            }
        }
    }

    struct Failure: Error { let message: String; init(_ m: String) { message = m } }

    /// Follow the agent: its status file while it runs, then the journal.
    private func follow(_ id: String) {
        timer?.invalidate()
        timer = Timer.scheduledTimer(withTimeInterval: 0.5, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.poll(id) }
        }
    }

    private func poll(_ id: String) {
        let status = AgentStatus.read()
        if status["firmware_id"] == id {
            phase = status["firmware_phase"] ?? phase
            progress = status["firmware_progress"] ?? progress
        }
        let journalURL = Self.stateDir.appendingPathComponent(id).appendingPathComponent("journal.json")
        if let data = try? Data(contentsOf: journalURL), let j = try? JSONDecoder().decode(FirmwareJournal.self, from: data) {
            notes = j.notes
            switch j.phase {
            case .word(let w):
                phase = w
            case .failed(let at, let why):
                phase = "failed"
                progress = "Stopped (\(at)): \(why)"
            case .held(let why):
                phase = "held"
                progress = why
            }
        }
        if let i = Self.steps.firstIndex(where: { $0.phases.contains(phase) }) { reached = max(reached, i) }
        // Refused before the agent claimed it: its answer beside the request.
        let refusedURL = Self.stateDir.appendingPathComponent("requests/\(id).refused")
        if let why = try? String(contentsOf: refusedURL, encoding: .utf8) {
            phase = "refused"
            progress = why.trimmingCharacters(in: .whitespacesAndNewlines)
            try? FileManager.default.removeItem(at: refusedURL)
        }
        let active = status["firmware_id"] == id && status["firmware_active"] == "true"
        let ended = ["done", "failed", "held", "cancelled", "refused"].contains(phase)
        // The request file stays until the agent's run ends.
        let pending = FileManager.default.fileExists(atPath: Self.stateDir.appendingPathComponent("requests/\(id).json").path)
        if ended && !active && !pending {
            timer?.invalidate()
            step = .finished(id: id, ok: phase == "done")
        }
    }

    /// Cancel, while the erase isn't decided: the bundled `ak820 firmware
    /// cancel`, through the same exclusive decision the agent uses.
    func cancel() {
        guard case .waiting(let id) = step else { return }
        cancelling = true
        let p = Process()
        p.executableURL = Bundle.main.bundleURL.appendingPathComponent("Contents/MacOS/ak820")
        p.arguments = ["firmware", "cancel", id]
        p.terminationHandler = { _ in Task { @MainActor in FirmwareUpdater.shared.cancelling = false } }
        try? p.run()
    }

    var canCancel: Bool {
        guard case .waiting = step else { return false }
        return ["", "claimed", "verified", "backed-up", "awaiting-bootloader"].contains(phase)
    }

    /// An update runs in a live agent (its status fresh, so a dead one's
    /// stale word doesn't hold the app forever).
    static func active(_ status: AgentStatus) -> Bool {
        status.fresh && status["firmware_active"] == "true"
    }

    /// An update not ended, by its journal on disk: claimed and not yet done,
    /// failed, cancelled or held. The agent settles it; the app leaves it be.
    static func unfinishedOnDisk() -> Bool {
        let fm = FileManager.default
        guard let ids = try? fm.contentsOfDirectory(atPath: stateDir.path) else { return false }
        for id in ids where id != "requests" && id != "staged" {
            let url = stateDir.appendingPathComponent(id).appendingPathComponent("journal.json")
            guard let data = try? Data(contentsOf: url), let j = try? JSONDecoder().decode(FirmwareJournal.self, from: data) else { continue }
            if case .word(let w) = j.phase, !["done", "cancelled"].contains(w) { return true }
        }
        return false
    }

    /// The one test for every operation that could interrupt an update: the
    /// switch, a restart, a repair, an installation and quitting. It needs a
    /// live agent: one that's gone isn't interrupted (the flasher outlives
    /// it, and its restart resumes from the evidence), and the app must stay
    /// able to quit and to repair it.
    static func busy() -> Bool {
        let status = AgentStatus.read()
        return status.fresh && (status["firmware_active"] == "true" || unfinishedOnDisk())
    }

    /// A keyboard in update mode on USB (and none on its firmware), read
    /// from the registry with nothing opened.
    static func inUpdateMode() -> Bool {
        func count(_ product: Int) -> Int {
            guard let matching = IOServiceMatching("IOUSBHostDevice") as NSMutableDictionary? else { return 0 }
            matching["idVendor"] = 0x0C45
            matching["idProduct"] = product
            var iter: io_iterator_t = 0
            guard IOServiceGetMatchingServices(kIOMainPortDefault, matching, &iter) == KERN_SUCCESS else { return 0 }
            defer { IOObjectRelease(iter) }
            var n = 0
            while case let s = IOIteratorNext(iter), s != 0 { n += 1; IOObjectRelease(s) }
            return n
        }
        return count(0x7140) > 0 && count(0x8009) == 0
    }

    /// Reattach to an update the agent runs (the window reopened).
    func reattach(_ status: AgentStatus) {
        guard case .idle = step, Self.active(status), let id = status["firmware_id"], id.hasPrefix("app-") else { return }
        step = .waiting(id: id)
        follow(id)
    }

    /// Try Again (a hold) or Restore Again (a failed restore): the agent
    /// checks it as recovery would, then finishes from the evidence.
    func retry() {
        guard case .finished(let id, _) = step else { return }
        let inbox = Self.stateDir.appendingPathComponent("requests")
        try? FileManager.default.createDirectory(at: inbox, withIntermediateDirectories: true)
        let tmp = inbox.appendingPathComponent(".\(id).retry.tmp")
        guard (try? Data().write(to: tmp)) != nil,
              (try? FileManager.default.moveItem(at: tmp, to: inbox.appendingPathComponent("\(id).retry"))) != nil else { return }
        phase = "retrying"
        progress = "Trying again…"
        step = .waiting(id: id)
        follow(id)
    }

    /// Whether the agent can try the ended update again.
    var canRetry: Bool {
        guard case .finished(_, let ok) = step, !ok else { return false }
        return phase == "held" || progress.hasPrefix("Stopped (restoring)")
    }

    func reset() {
        timer?.invalidate()
        reached = 0
        step = .idle
        phase = ""
        progress = ""
        notes = []
    }

    /// The steps the window lists, and where the update stands among them.
    static let steps: [(title: String, phases: [String])] = [
        ("Checking the firmware", ["", "claimed", "verified"]),
        ("Backing up your settings", ["backed-up"]),
        ("Update mode", ["awaiting-bootloader", "authorized"]),
        ("Flashing", ["flashing", "flashed"]),
        ("Restoring your settings", ["restoring"]),
        ("Done", ["done"]),
    ]

    var stepIndex: Int { reached }
}
