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
    /// The request it ran: its keyboard's build, the target and flavour.
    let request: Request?
    /// When its run began (wall-clock ns) and the attempts it made.
    let claimed_ns: UInt64?
    let attempts: Int?
    /// Done but for the macros, never agreed to (a partial result).
    let macros_skipped: Bool?
    /// Earlier runs' [start, end] (Restore Again keeps them).
    let earlier_runs: [[UInt64]]?
    /// When its first run began.
    var firstRun: UInt64 { earlier_runs?.first?.first ?? claimed_ns ?? 0 }
    struct Request: Decodable { let source_token: String; let tag: String; let flavor: String }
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
    private enum CodingKeys: String, CodingKey { case phase, notes, request, claimed_ns, attempts, macros_skipped, earlier_runs }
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
    /// The release being installed, for the window's own lines.
    @Published var tag = ""
    /// A failed update's stage and reason, from its journal: decisions are
    /// made on these, never on the window's wording (which changed once and
    /// silently hid Restore Again).
    @Published var failedAt: String?
    private var failedWhy = ""
    @Published var notes: [String] = []
    @Published var cancelling = false
    /// The offer (keyboard build, target, flavour) whose last update stopped
    /// because the macros won't fit: the sheet offers to go on without them
    /// for that offer only (kept through a reset).
    @Published var macrosWontFitFor: String?
    private var startedFor: String?

    static func offerKey(token: String, tag: String, flavor: String) -> String { "\(token)|\(tag)|\(flavor)" }
    /// The furthest step reached: a failure or a hold is shown at it.
    @Published var reached = 0

    private var lastCheck: Date?
    private var timer: Timer?
    /// A Try Again sent: the journal as it stood, and when. Followed until
    /// the journal moves, the agent refuses it, or a minute passes, since
    /// the agent takes the request before it reopens the journal (F2's
    /// fourth verify, should-fix 1).
    private var retrySent: (phase: String, notes: Int, at: Date)?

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
        // Switched off, nothing is offered; an update already under way,
        // queued or to finish is still shown.
        guard Self.updatesEnabled else { return nil }
        guard let feed, let token else { return nil }
        if let running = release(of: token) {
            guard Updates.compare(running.tag, feed.tag) < 0, feed.builds.contains(where: { $0.flavor == running.flavor }) else { return nil }
            return (feed.tag, false)
        }
        return (feed.tag, true)
    }

    /// Firmware updates offered from the app: on (the F2 and F3 gates passed
    /// on white, 12-09) unless switched off, `defaults write <the app's
    /// bundle ID> FirmwareUpdatesEnabled -bool NO`.
    static var updatesEnabled: Bool { UserDefaults.standard.object(forKey: "FirmwareUpdatesEnabled") as? Bool ?? true }

    /// The keyboard's USB location as the registry has it (`locationID`),
    /// opening nothing: exactly one, or none.
    /// The keyboard as the agent's own USB snapshot sees it: its location and
    /// its registry entry ID (which a replugged or replaced keyboard doesn't
    /// keep). The request names both, so the agent updates this very
    /// keyboard or none (as Windows' requests do).
    static func keyboardIdentity() -> (location: String, id: UInt64)? {
        guard let matching = IOServiceMatching("IOUSBHostDevice") as NSMutableDictionary? else { return nil }
        matching["idVendor"] = 0x0C45
        matching["idProduct"] = 0x8009
        var iter: io_iterator_t = 0
        guard IOServiceGetMatchingServices(kIOMainPortDefault, matching, &iter) == KERN_SUCCESS else { return nil }
        defer { IOObjectRelease(iter) }
        var found: [(location: String, id: UInt64)] = []
        while case let s = IOIteratorNext(iter), s != 0 {
            var id: UInt64 = 0
            if let v = IORegistryEntryCreateCFProperty(s, "locationID" as CFString, kCFAllocatorDefault, 0)?.takeRetainedValue() as? Int,
               IORegistryEntryGetRegistryEntryID(s, &id) == KERN_SUCCESS, id != 0 {
                found.append((String(v), id))
            } else {
                // A keyboard that can't be read counts, so one alone is
                // never assumed.
                found.append(("", 0))
            }
            IOObjectRelease(s)
        }
        guard found.count == 1, let only = found.first, only.id != 0 else { return nil }
        return only
    }

    /// Download and check the image, then hand the agent its request.
    func start(token: String, flavor: String, unknownConfirmed: Bool, macrosDroppedOK: Bool = false) {
        guard let feed, let feedText, let feedSig, let build = feed.builds.first(where: { $0.flavor == flavor }) else {
            step = .failed("The firmware release couldn't be read. Try again later.")
            return
        }
        guard let keyboard = Self.keyboardIdentity() else {
            step = .failed("Connect exactly one AK820 Pro by USB, then try again.")
            return
        }
        startedFor = Self.offerKey(token: token, tag: feed.tag, flavor: flavor)
        tag = feed.tag
        step = .downloading
        notes = []
        phase = ""
        progress = "Downloading \(feed.tag)…"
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
                    "id": id, "source_token": token, "location": keyboard.location, "source_id": keyboard.id,
                    "tag": feed.tag, "flavor": flavor,
                    "unknown_confirmed": unknownConfirmed, "macros_dropped_ok": macrosDroppedOK,
                    "expires": Int(Date().timeIntervalSince1970) + 600,
                    "image": image.path, "feed": feedText, "feed_sig": feedSig,
                ]
                let inbox = Self.stateDir.appendingPathComponent("requests")
                try FileManager.default.createDirectory(at: inbox, withIntermediateDirectories: true)
                let tmp = inbox.appendingPathComponent(".\(id).json.tmp")
                try JSONSerialization.data(withJSONObject: request).write(to: tmp)
                // The rename is its publication, and moves its status-change
                // time, which the agent takes as its arrival (busy by arrival).
                try FileManager.default.moveItem(at: tmp, to: inbox.appendingPathComponent("\(id).json"))
                self.progress = "Starting…"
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
        var journalRead = false
        var macrosSkipped = false
        if let data = try? Data(contentsOf: journalURL), let j = try? JSONDecoder().decode(FirmwareJournal.self, from: data) {
            journalRead = true
            // A journal from before the flag says it in its notes.
            macrosSkipped = j.macros_skipped ?? j.notes.contains { $0.hasPrefix("the macros weren't restored") }
            notes = j.notes
            // The offer it ran, from its own record: kept after a relaunch,
            // so a stop on the macros still offers to go on without them.
            if startedFor == nil, let r = j.request {
                startedFor = Self.offerKey(token: r.source_token, tag: r.tag, flavor: r.flavor)
            }
            if let r = j.request { tag = r.tag }
            switch j.phase {
            case .word(let w):
                phase = w
            case .failed(let at, let why):
                phase = "failed"
                failedAt = at
                failedWhy = why
                progress = "The update stopped: \(why)"
            case .held(let why):
                phase = "held"
                progress = why
            }
        }
        if let i = Self.steps.firstIndex(where: { $0.phases.contains(phase) }) { reached = max(reached, i) }
        // Answered without a transaction (refused, busy, or cancelled before
        // its claim): the answer beside the request. Removed only once the
        // request is gone, so the agent never runs an answered one.
        let inbox = Self.stateDir.appendingPathComponent("requests")
        // Gone only on a definite absence: an answer is never dropped on a
        // look that failed (F2's twelfth verify, 3).
        let requestGone = Self.definitelyAbsent(inbox.appendingPathComponent("\(id).json").path)
        let refusedURL = inbox.appendingPathComponent("\(id).refused")
        if let why = try? String(contentsOf: refusedURL, encoding: .utf8) {
            var text = why.trimmingCharacters(in: .whitespacesAndNewlines)
            // The durable decision wins: a Cancel that took the request's
            // claim is the answer, whatever was published beside it.
            if Self.cancelledBeforeClaim(id) { text = "cancelled before it started: nothing was opened" }
            phase = text.hasPrefix("cancelled") ? "cancelled" : "refused"
            progress = phase == "cancelled" ? Self.cancelledText : "The update didn't start: \(text)"
            if requestGone { try? FileManager.default.removeItem(at: refusedURL) }
        }
        let active = status["firmware_id"] == id && status["firmware_active"] == "true"
        if let r = retrySent, phase != "refused", phase == r.phase, notes.count == r.notes {
            if Date().timeIntervalSince(r.at) < 60 { return }
            if FileManager.default.fileExists(atPath: inbox.appendingPathComponent("\(id).retry").path) {
                progress = "Waiting for AK820 Agent. Is it switched on?"
                return
            }
        }
        retrySent = nil
        let ended = ["done", "failed", "held", "cancelled", "refused"].contains(phase)
        // The request (or the owner's retry) stays until the agent answers it.
        let retrying = FileManager.default.fileExists(atPath: inbox.appendingPathComponent("\(id).retry").path)
        let pending = !requestGone || retrying
        // Never while its own Cancel is still running: its answer may be the
        // one that stands (F2's eleventh verify).
        // Done is said only from the journal itself, read on this look: a
        // partial result (the macros) is in it, not in the heartbeat.
        let doneUnread = phase == "done" && !journalRead
        if ended && !active && !pending && !cancelling && !doneUnread {
            // The durable decision, read at the end itself: a Cancel that won
            // the claim after a busy answer was taken is the answer.
            if phase == "refused" && Self.cancelledBeforeClaim(id) {
                phase = "cancelled"
                progress = Self.cancelledText
            }
            if phase == "failed" && failedWhy.contains("the macros use") { macrosWontFitFor = startedFor }
            if phase == "done" { macrosWontFitFor = nil }
            timer?.invalidate()
            // Done, but with the macros skipped though the owner never agreed:
            // a partial result, said as one.
            let macrosLost = macrosSkipped
            if phase == "done" && macrosLost { progress = "Updated to \(tag), but your macros couldn't be restored. They're in the backup." }
            step = .finished(id: id, ok: phase == "done" && !macrosLost)
        }
    }

    /// Not there, by the file system's own answer (ENOENT), not by a look
    /// that failed.
    static func definitelyAbsent(_ path: String) -> Bool {
        var st = stat()
        return lstat(path, &st) != 0 && errno == ENOENT
    }

    /// The owner's Cancel took this request's claim: its decision is Cancel,
    /// and no journal was ever written beside it.
    static func cancelledBeforeClaim(_ id: String) -> Bool {
        let dir = stateDir.appendingPathComponent(id)
        let decision = (try? String(contentsOf: dir.appendingPathComponent("decision"), encoding: .utf8))?
            .trimmingCharacters(in: .whitespacesAndNewlines)
        return decision == "cancel" && !FileManager.default.fileExists(atPath: dir.appendingPathComponent("journal.json").path)
    }

    /// Cancel, while the erase isn't decided: the bundled `ak820 firmware
    /// cancel`, through the same exclusive decision the agent uses.
    /// Before the claim too: the command makes the update's directory with
    /// the Cancel in it, and the agent answers it cancelled. A Cancel that
    /// didn't take is said, never ignored (F2's second verify, 7).
    func cancel() {
        guard case .waiting(let id) = step else { return }
        cancelling = true
        let p = Process()
        let err = Pipe()
        p.executableURL = Bundle.main.bundleURL.appendingPathComponent("Contents/MacOS/ak820")
        p.arguments = ["firmware", "cancel", id]
        p.standardError = err
        p.standardOutput = FileHandle.nullDevice
        p.terminationHandler = { proc in
            let text = String(data: err.fileHandleForReading.readDataToEndOfFile(), encoding: .utf8) ?? ""
            let ok = proc.terminationStatus == 0
            Task { @MainActor in
                let fw = FirmwareUpdater.shared
                fw.cancelling = false
                if !ok {
                    fw.progress = "Couldn't cancel: " + text.trimmingCharacters(in: .whitespacesAndNewlines)
                } else if case .finished(let fid, _) = fw.step, fid == id, fw.phase == "refused", Self.cancelledBeforeClaim(id) {
                    // The sheet ended on a busy answer before the Cancel
                    // landed: the durable decision is the answer.
                    fw.phase = "cancelled"
                    fw.progress = Self.cancelledText
                }
            }
        }
        do { try p.run() } catch {
            cancelling = false
            progress = "Couldn't cancel: \(error.localizedDescription)"
        }
    }

    var canCancel: Bool {
        guard case .waiting = step else { return false }
        // "answering": refused, its answer not yet saved; a Cancel still
        // stands until it is (F2's fourteenth verify, 1).
        return ["", "claimed", "answering", "verified", "backed-up", "awaiting-bootloader"].contains(phase)
    }

    /// An update runs in a live agent (its status fresh, so a dead one's
    /// stale word doesn't hold the app forever).
    static func active(_ status: AgentStatus) -> Bool {
        status.fresh && status["firmware_active"] == "true"
    }

    /// A transaction's directory name, as the agent's `txn::valid_id` has it:
    /// letters, digits and `-`, never a reserved name (`.DS_Store` and the
    /// like aren't transactions).
    static func isTransaction(_ name: String) -> Bool {
        !name.isEmpty && name.count <= 64 && !["requests", "staged", "writer-tests"].contains(name.lowercased())
            && name.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-") }
    }

    /// The phases an update runs through, from its claim to its restore.
    static let running: Set<String> = [
        "claimed", "verified", "backed-up", "awaiting-bootloader", "authorized", "flashing", "flashed", "restoring",
    ]

    /// An update in flight by what's on disk: a journal in a running phase,
    /// or a flasher of any update still running (one that outlived a hold).
    /// Ended ones (done, cancelled, failed, held) don't count: they'd keep
    /// the app's hands off forever.
    static func inFlightOnDisk() -> Bool {
        let fm = FileManager.default
        guard let ids = try? fm.contentsOfDirectory(atPath: stateDir.path) else { return false }
        for id in ids where isTransaction(id) {
            let dir = stateDir.appendingPathComponent(id)
            if let data = try? Data(contentsOf: dir.appendingPathComponent("journal.json")),
               let j = try? JSONDecoder().decode(FirmwareJournal.self, from: data),
               case .word(let w) = j.phase, running.contains(w) {
                return true
            }
            let attempts = ((try? fm.contentsOfDirectory(atPath: dir.path)) ?? []).filter { $0.hasPrefix("attempt-") }
            for a in attempts where flasherRuns(in: dir.appendingPathComponent(a)) { return true }
        }
        return false
    }

    /// An attempt's flasher still running: its writer.json's PID is a live
    /// `sonixflasher` and its result isn't written.
    static func flasherRuns(in attempt: URL) -> Bool {
        let fm = FileManager.default
        guard !fm.fileExists(atPath: attempt.appendingPathComponent("writer-result.json").path),
              let data = try? Data(contentsOf: attempt.appendingPathComponent("writer.json")),
              let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let pid = (obj["pid"] as? NSNumber)?.int32Value, pid > 0 else { return false }
        guard kill(pid, 0) == 0 || errno == EPERM else { return false }
        var buf = [CChar](repeating: 0, count: 4096)
        guard proc_pidpath(pid, &buf, UInt32(buf.count)) > 0 else { return false }
        return String(cString: buf).hasSuffix("/sonixflasher")
    }

    /// The one test for every operation that could interrupt an update: the
    /// switch, a restart, a repair, a move, an installation and quitting. It
    /// needs the agent's process alive (by its PID, not its heartbeat): one
    /// that's gone isn't interrupted (the flasher outlives it, and its
    /// restart resumes from the evidence), and the app must stay able to
    /// quit and to repair it.
    static func busy() -> Bool {
        let status = AgentStatus.read()
        return status.agentRunning && (status["firmware_active"] == "true" || inFlightOnDisk())
    }

    /// Another account's update, by the machine-wide marker its agent keeps
    /// beside the board lock from its claim to its end (radio_lock.rs). A
    /// directory that can't be listed (other than absent) counts as one: it
    /// can't be told (F2's fourth verify, 5).
    static func otherAccountUpdating() -> Bool {
        let shared = URL(fileURLWithPath: "/Users/Shared/ak820pro")
        let mine = "firmware-\(getuid()).active"
        do {
            let names = try FileManager.default.contentsOfDirectory(atPath: shared.path)
            return names.contains { $0.hasPrefix("firmware-") && $0.hasSuffix(".active") && $0 != mine }
        } catch let e as NSError where e.domain == NSCocoaErrorDomain && e.code == NSFileReadNoSuchFileError {
            return false
        } catch {
            return true
        }
    }

    /// This account's own marker: its agent or its CLI between a claim and
    /// the update's end (the CLI runs with the agent off).
    static func ownMarker() -> Bool {
        FileManager.default.fileExists(atPath: "/Users/Shared/ak820pro/firmware-\(getuid()).active")
    }

    /// The board lock (`/Users/Shared/ak820pro/board.lock`, the agent's own
    /// exclusive `flock`, held by an update from before its recovery to its
    /// end), taken for `body`: nothing can claim an update while the app
    /// restarts or unregisters the agent (F2's ninth verify, 4). Tried for up
    /// to 2 s (ordinary board traffic holds its share for milliseconds);
    /// false, and `body` not run, if it stays taken, or an update is found in
    /// flight under it.
    @discardableResult
    static func underBoardLock(unless check: (() -> Bool)? = nil, _ body: () -> Void) -> Bool {
        let fd = takeBoardLock()
        guard fd >= 0 else { return false }
        defer { releaseBoardLock(fd) }
        if let check { if check() { return false } } else if busy() { return false }
        body()
        return true
    }

    /// The board lock taken as the agent's writer takes it (radio_lock.rs
    /// take_board_waiting): the reservation first, so new shares stop coming,
    /// then the lock, the reservation let go once it's had. Its descriptor,
    /// or -1 if it wasn't had in 2 s.
    nonisolated static func takeBoardLock() -> Int32 {
        let wait = openShared("board.wait")
        guard wait >= 0 else { return -1 }
        defer { close(wait) }
        let until = Date().addingTimeInterval(2)
        while flock(wait, LOCK_EX | LOCK_NB) != 0 {
            if Date() >= until { return -1 }
            usleep(50_000)
        }
        let fd = openShared("board.lock")
        guard fd >= 0 else { return -1 }
        while flock(fd, LOCK_EX | LOCK_NB) != 0 {
            if Date() >= until { close(fd); return -1 }
            usleep(50_000)
        }
        return fd
    }

    nonisolated static func releaseBoardLock(_ fd: Int32) {
        flock(fd, LOCK_UN)
        close(fd)
    }

    /// A lock file opened as the agent opens it (radio_lock.rs's
    /// `open_or_create`): never through a link; made `0666` in a `1777`
    /// directory only if it isn't there; a regular file. -1 on any failure.
    nonisolated static func openShared(_ name: String) -> Int32 {
        let dir = "/Users/Shared/ak820pro", path = dir + "/" + name
        if mkdir(dir, 0o1777) == 0 { chmod(dir, 0o1777) }
        // The directory itself, not a link to one (as the agent checks).
        var ds = stat()
        guard lstat(dir, &ds) == 0, (ds.st_mode & S_IFMT) == S_IFDIR else { return -1 }
        var fd = open(path, O_RDONLY | O_NOFOLLOW | O_NONBLOCK)
        if fd < 0 && errno == ENOENT {
            fd = open(path, O_RDWR | O_CREAT | O_EXCL | O_NOFOLLOW | O_NONBLOCK, 0o666)
            if fd >= 0 { fchmod(fd, 0o666) } else if errno == EEXIST { fd = open(path, O_RDONLY | O_NOFOLLOW | O_NONBLOCK) }
        }
        guard fd >= 0 else { return -1 }
        var st = stat()
        guard fstat(fd, &st) == 0, (st.st_mode & S_IFMT) == S_IFREG else { close(fd); return -1 }
        return fd
    }

    /// The bundle is in use by an update: this account's (its agent's or its
    /// CLI's), or another's. What replaces the bundle (Sparkle, the move)
    /// waits (F2's fifth verify, 8).
    static func bundleBusy() -> Bool {
        busy() || ownMarker() || otherAccountUpdating()
    }

    /// A keyboard some update still claims: in flight, held (it may be
    /// erased), failed in its restore, an unreadable journal beside an
    /// attempt, or another account's; any update of this account's, the
    /// app's or the CLI's. The unclaimed board's cold exit is never said for
    /// one of these (F2's verifies, 4 and 5).
    static func claimed() -> Bool {
        if inFlightOnDisk() || otherAccountUpdating() || ownMarker() { return true }
        let fm = FileManager.default
        // A listing that fails (other than absent) can't be told: claimed.
        let ids: [String]
        do { ids = try fm.contentsOfDirectory(atPath: stateDir.path) } catch let e as NSError where e.domain == NSCocoaErrorDomain && e.code == NSFileReadNoSuchFileError {
            return false
        } catch { return true }
        for id in ids where isTransaction(id) {
            let dir = stateDir.appendingPathComponent(id)
            if let data = try? Data(contentsOf: dir.appendingPathComponent("journal.json")),
               let j = try? JSONDecoder().decode(FirmwareJournal.self, from: data) {
                switch j.phase {
                case .held: return true
                case .failed(let at, _) where at == "restoring": return true
                default: continue
                }
            }
            // Unreadable, or beside an attempt, or not listable: it can't be told.
            guard let entries = try? fm.contentsOfDirectory(atPath: dir.path) else { return true }
            if entries.contains(where: { $0.hasPrefix("attempt-") }) { return true }
        }
        return false
    }

    /// The newest update of the app's that ended held, or failed in its
    /// restore: the owner can finish it (Try Again, Restore Again).
    /// The request of the newest app update, if it stopped because the
    /// macros won't fit.
    static func newestMacroStop() -> FirmwareJournal.Request? {
        // Every update, the CLI's too; one that can't be read could be the
        // newest, so nothing is offered then.
        guard let journals = allJournals() else { return nil }
        var newest: (UInt64, FirmwareJournal)?
        for (_, j) in journals {
            let at = j.claimed_ns ?? 0
            if newest == nil || at > newest!.0 { newest = (at, j) }
        }
        guard let j = newest?.1, case .failed(_, let why) = j.phase, why.contains("the macros use") else { return nil }
        return j.request
    }

    /// One of its attempts may have run: anything but a spawn proved to have
    /// failed (`not-started`, no `writer.json`).
    static func mayHaveFlashed(_ id: String, _ j: FirmwareJournal) -> Bool {
        let fm = FileManager.default
        for k in stride(from: 1, through: j.attempts ?? 0, by: 1) {
            let a = stateDir.appendingPathComponent("\(id)/attempt-\(k)")
            // As the agent proves it: the marker, and neither the writer's
            // record nor a result.
            let never = fm.fileExists(atPath: a.appendingPathComponent("not-started").path)
                && definitelyAbsent(a.appendingPathComponent("writer.json").path)
                && definitelyAbsent(a.appendingPathComponent("writer-result.json").path)
            if !never { return true }
        }
        return false
    }

    /// Another account's flash since `since` (wall-clock ns), by its
    /// `flashed-<uid>` record beside the markers; one that can't be read
    /// counts.
    static func flashedElsewhere(since: UInt64) -> Bool {
        let dir = "/Users/Shared/ak820pro"
        let names: [String]
        do { names = try FileManager.default.contentsOfDirectory(atPath: dir) } catch let e as NSError where e.domain == NSCocoaErrorDomain && e.code == NSFileReadNoSuchFileError {
            return false
        } catch { return true }
        for n in names where n.hasPrefix("flashed-") && n != "flashed-\(getuid())" {
            guard let text = try? String(contentsOfFile: dir + "/" + n, encoding: .utf8),
                  let at = UInt64(text.trimmingCharacters(in: .whitespacesAndNewlines)) else { return true }
            if at > since { return true }
        }
        return false
    }

    /// Every update's journal; nil if one can't be read (other than a
    /// Cancel the owner made before any claim, which has none), since it
    /// could be the one that matters.
    static func allJournals() -> [(String, FirmwareJournal)]? {
        let fm = FileManager.default
        guard let ids = try? fm.contentsOfDirectory(atPath: stateDir.path) else { return nil }
        var out: [(String, FirmwareJournal)] = []
        for id in ids where isTransaction(id) {
            let dir = stateDir.appendingPathComponent(id)
            let url = dir.appendingPathComponent("journal.json")
            if let data = try? Data(contentsOf: url), let j = try? JSONDecoder().decode(FirmwareJournal.self, from: data) {
                out.append((id, j))
            } else if !fm.fileExists(atPath: url.path)
                && (fm.fileExists(atPath: dir.appendingPathComponent("owner-cancel").path)
                    || fm.fileExists(atPath: dir.appendingPathComponent("recovered").path)) {
                // No journal, and proved to need none: the owner's Cancel
                // before any claim, or a bare claim recovery marked settled.
                continue
            } else {
                return nil
            }
        }
        return out
    }

    /// A later update (this account's, or another's by its machine-wide
    /// record) has flashed the keyboard since `id` began: its backup isn't
    /// offered over the newer settings, as the agent refuses it.
    static func superseded(_ id: String, _ j: FirmwareJournal, among journals: [(String, FirmwareJournal)]) -> Bool {
        let since = j.firstRun
        if journals.contains(where: { $0.0 != id && $0.1.firstRun > since && mayHaveFlashed($0.0, $0.1) }) { return true }
        return flashedElsewhere(since: since)
    }

    /// The app request the agent takes next: the oldest still in the inbox
    /// and not answered (the agent's own order: modification time, then ID).
    static func queuedRequest() -> String? {
        let fm = FileManager.default
        let inbox = stateDir.appendingPathComponent("requests")
        guard let names = try? fm.contentsOfDirectory(atPath: inbox.path) else { return nil }
        return names.filter { $0.hasPrefix("app-") && $0.hasSuffix(".json") }
            .map { String($0.dropLast(5)) }
            .filter { !fm.fileExists(atPath: inbox.appendingPathComponent("\($0).refused").path) }
            .map { id -> (Date, String) in
                let m = (try? fm.attributesOfItem(atPath: inbox.appendingPathComponent("\(id).json").path))?[.modificationDate] as? Date ?? .distantPast
                return (m, id)
            }
            .min { $0 < $1 }?.1
    }

    static func recoverable() -> String? {
        let fm = FileManager.default
        var best: (Date, String)?
        guard let journals = allJournals() else { return nil }
        for (id, j) in journals where id.hasPrefix("app-") {
            let url = stateDir.appendingPathComponent(id).appendingPathComponent("journal.json")
            if superseded(id, j, among: journals) { continue }
            let open: Bool
            switch j.phase {
            case .held: open = true
            case .failed(let at, _): open = at == "restoring"
            default: open = false
            }
            guard open else { continue }
            let m = (try? fm.attributesOfItem(atPath: url.path))?[.modificationDate] as? Date ?? .distantPast
            if best == nil || m > best!.0 { best = (m, id) }
        }
        return best?.1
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

    /// Reattach (the window reopened, or the app relaunched): to an update
    /// the agent runs, else to one that ended held or in a failed restore,
    /// so Try Again and Restore Again stay reachable.
    func reattach(_ status: AgentStatus) {
        guard case .idle = step else { return }
        // The newest update stopped on the macros (a relaunch since): its
        // offer is kept, so "Update without the macros" is offered again.
        if macrosWontFitFor == nil, let r = Self.newestMacroStop() {
            macrosWontFitFor = Self.offerKey(token: r.source_token, tag: r.tag, flavor: r.flavor)
        }
        if Self.active(status), let id = status["firmware_id"], id.hasPrefix("app-") {
            step = .waiting(id: id)
            follow(id)
        } else if let id = Self.queuedRequest() {
            // Published and not yet taken (the app closed meanwhile): followed,
            // so its Cancel is there (F2's sixteenth verify).
            step = .waiting(id: id)
            follow(id)
        } else if let id = Self.recoverable() {
            step = .waiting(id: id)
            let queuedURL = Self.stateDir.appendingPathComponent("requests/\(id).retry")
            if let data = try? Data(contentsOf: queuedURL),
               let seen = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
               let p = seen["phase"] as? String, let n = (seen["notes"] as? NSNumber)?.intValue {
                // A Try Again the agent hasn't taken yet: followed, bound to
                // the journal it was pressed for.
                let at = (try? FileManager.default.attributesOfItem(atPath: queuedURL.path))?[.modificationDate] as? Date ?? Date()
                retrySent = (p, n, at)
                follow(id)
            } else {
                poll(id)
                if case .waiting = step { step = .finished(id: id, ok: false) }
            }
        }
    }

    /// Try Again (a hold) or Restore Again (a failed restore): the agent
    /// checks it as recovery would, then finishes from the evidence.
    func retry() {
        guard case .finished(let id, _) = step else { return }
        let inbox = Self.stateDir.appendingPathComponent("requests")
        try? FileManager.default.createDirectory(at: inbox, withIntermediateDirectories: true)
        let tmp = inbox.appendingPathComponent(".\(id).retry.tmp")
        // The journal the owner saw: its phase and its notes' count. The
        // agent acts only if it's still that (F2's third verify, 9).
        let seen: [String: Any] = ["phase": phase, "notes": notes.count]
        guard let record = try? JSONSerialization.data(withJSONObject: seen),
              (try? record.write(to: tmp)) != nil,
              (try? FileManager.default.moveItem(at: tmp, to: inbox.appendingPathComponent("\(id).retry"))) != nil else { return }
        retrySent = (phase, notes.count, Date())
        progress = "Trying again…"
        step = .waiting(id: id)
        follow(id)
    }

    /// Whether the agent can try the ended update again.
    var canRetry: Bool {
        guard case .finished(let id, let ok) = step, !ok else { return false }
        guard phase == "held" || (phase == "failed" && failedAt == "restoring") else { return false }
        // As the Finish picker judges it: never over a later flash.
        guard let journals = Self.allJournals(), let j = journals.first(where: { $0.0 == id })?.1 else { return false }
        return !Self.superseded(id, j, among: journals)
    }

    static let cancelledText = "Cancelled. Nothing on the keyboard was changed."

    func reset() {
        timer?.invalidate()
        tag = ""
        failedAt = nil
        failedWhy = ""
        startedFor = nil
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
        ("Entering update mode", ["awaiting-bootloader", "authorized"]),
        ("Installing the firmware", ["flashing", "flashed"]),
        ("Restoring your settings", ["restoring"]),
        ("Done", ["done"]),
    ]

    var stepIndex: Int { reached }
}
