import SwiftUI

/// The firmware update's window: what it does, then its steps. Its own
/// window (`Window` id "firmware"), so it moves like any other. The details
/// (what resets, where the backup is) are in the README's "Updating the
/// firmware from the app" and in the Details popover, not in the dialog.
struct FirmwareSheet: View {
    @ObservedObject var model: Model
    @ObservedObject var fw = FirmwareUpdater.shared
    @Environment(\.dismiss) private var dismiss
    @State private var flavor = "daily"
    @State private var dropMacros = false
    @State private var showDetails = false

    private var token: String? { model.status.currentBuildToken }
    private var offer: (tag: String, unknown: Bool)? { fw.offer(for: token) }
    private var running: (tag: String, flavor: String)? { token.flatMap { fw.release(of: $0) } }
    /// The last update of this very offer stopped on the macros.
    private var macrosWontFit: Bool {
        guard let token, let offer else { return false }
        return fw.macrosWontFitFor == FirmwareUpdater.offerKey(token: token, tag: offer.tag, flavor: flavor)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            switch fw.step {
            case .idle, .failed:
                intro
            default:
                steps
            }
        }
        .padding(20)
        .frame(width: 400)
        .fixedSize(horizontal: false, vertical: true)
        .onAppear {
            if let r = running { flavor = r.flavor }
            fw.reattach(model.status)
        }
        .onDisappear {
            // Closed by its close button: an ended update or an unstarted
            // one is cleared, as Close does; one under way is followed again
            // when the window reopens.
            switch fw.step {
            case .idle, .failed, .finished: fw.reset()
            default: break
            }
        }
    }

    private func close() {
        fw.reset()
        dismiss()
    }

    // MARK: - Before the start

    @ViewBuilder private var intro: some View {
        if let offer {
            if let r = running {
                Wrapped("Your firmware: \(r.tag). This installs \(offer.tag).")
            } else {
                Wrapped("You're running a dev build. This replaces it with \(offer.tag), the latest release.")
                Picker("Screen type:", selection: $flavor) {
                    Text("Standard").tag("daily")
                    Text("Alternate (upside down/inverted)").tag("fpb")
                }
                .pickerStyle(.radioGroup)
            }
            Wrapped("Your settings and keymap are backed up and restored after the update.")
            Wrapped("Keep the keyboard plugged in by USB until the update finishes. Its lights and screen go dark while it updates.")
                .foregroundStyle(.secondary)
        } else {
            Wrapped(token == nil ? "Connect the keyboard by USB to check its firmware." : "The keyboard's firmware is up to date.")
        }
        if macrosWontFit, let offer {
            // A choice, never a gate: unticked, the update tests the macros
            // again (they may have been trimmed since) and stops again if
            // they still don't fit.
            Toggle(isOn: $dropMacros) {
                Wrapped("Update without my macros (they don't fit in \(offer.tag); they stay in the backup)")
            }
        }
        if case .failed(let why) = fw.step {
            Label { Wrapped(why) } icon: { Image(systemName: "exclamationmark.triangle.fill") }
                .foregroundStyle(.orange)
        }
        HStack {
            Spacer()
            Button("Close") { close() }
                .keyboardShortcut(.cancelAction)
            if let offer, let token {
                // For a dev build the button is the confirmation: it names
                // the replacement.
                Button(offer.unknown ? "Replace with \(offer.tag)" : "Update") {
                    fw.start(token: token, flavor: flavor, unknownConfirmed: offer.unknown, macrosDroppedOK: macrosWontFit && dropMacros)
                }
                .keyboardShortcut(.defaultAction)
            }
        }
    }

    // MARK: - Under way

    @ViewBuilder private var steps: some View {
        VStack(alignment: .leading, spacing: 6) {
            ForEach(Array(FirmwareUpdater.steps.enumerated()), id: \.offset) { i, s in
                HStack(spacing: 8) {
                    Image(systemName: icon(i)).foregroundStyle(color(i)).frame(width: 16)
                    Text(s.title).foregroundStyle(i <= fw.stepIndex ? .primary : .secondary)
                }
            }
        }
        if installing {
            Label { Wrapped(statusLine) } icon: { Image(systemName: "bolt.fill") }
                .foregroundStyle(.orange)
        } else if !statusLine.isEmpty {
            Wrapped(statusLine)
                .foregroundStyle(ended && !ok ? .orange : .secondary)
        }
        HStack {
            if ended, let id = updateID {
                // A popover, not a disclosure: the window keeps its size
                // (an expanded disclosure overflowed it, its first step and
                // its buttons cut off), and the word itself is the button.
                Button("Details") { showDetails.toggle() }
                    .buttonStyle(.link)
                    .popover(isPresented: $showDetails, arrowEdge: .bottom) { details(id) }
            }
            Spacer()
            if ended {
                if fw.canRetry {
                    Button(fw.phase == "held" ? "Try Again" : "Restore Again") { fw.retry() }
                }
                Button("Close") { close() }.keyboardShortcut(.defaultAction)
            } else {
                Button(fw.cancelling ? "Cancelling…" : "Cancel") { fw.cancel() }
                    .disabled(!fw.canCancel || fw.cancelling)
            }
        }
    }

    /// The update's ID, the agent's notes and the backup's folder.
    private func details(_ id: String) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text("Update \(id)")
            ForEach(Array(fw.notes.enumerated()), id: \.offset) { _, n in Text(n) }
            Text("Backup: ~/Library/Application Support/ak820pro/firmware/\(id)/backup")
        }
        .font(.caption)
        .textSelection(.enabled)
        .fixedSize(horizontal: false, vertical: true)
        .frame(width: 360, alignment: .leading)
        .padding(12)
    }

    /// The one line under the steps: the window's own words for each phase,
    /// the agent's only where it explains a stop.
    private var statusLine: String {
        let tag = fw.tag.isEmpty ? "the firmware" : fw.tag
        switch fw.step {
        case .downloading: return "Downloading \(tag)…"
        case .finished(_, let ok):
            if ok { return "Your keyboard is updated to \(tag), and your settings are restored." }
            return fw.progress
        default: break
        }
        switch fw.phase {
        case "", "claimed", "verified": return "Checking the firmware…"
        case "backed-up": return "Backing up your settings…"
        case "awaiting-bootloader":
            // A build without the jump: the agent's own words, worded for the
            // firmware the keyboard runs (where its menu keeps Bootloader)
            // and for its keymap (Fn+Esc may be remapped). Every one names
            // Fn+Esc.
            if fw.progress.contains("Fn+Esc") { return fw.progress }
            return "Putting the keyboard in update mode…"
        case "authorized", "flashing": return "Installing \(tag). Don't unplug the keyboard."
        case "flashed": return "Waiting for the keyboard to restart…"
        case "restoring": return "Restoring your settings…"
        default: return fw.progress
        }
    }

    private var installing: Bool { !ended && ["authorized", "flashing"].contains(fw.phase) }
    private var updateID: String? {
        switch fw.step {
        case .waiting(let id), .finished(let id, _): return id
        default: return nil
        }
    }
    private var ended: Bool { if case .finished = fw.step { return true } else { return false } }
    private var ok: Bool { if case .finished(_, let ok) = fw.step { return ok } else { return false } }

    private func icon(_ i: Int) -> String {
        if ended && !ok && i == fw.stepIndex { return "exclamationmark.circle.fill" }
        if i < fw.stepIndex || (ended && ok) { return "checkmark.circle.fill" }
        if i == fw.stepIndex { return "circle.dotted" }
        return "circle"
    }

    private func color(_ i: Int) -> Color {
        if ended && !ok && i == fw.stepIndex { return .orange }
        if i < fw.stepIndex || (ended && ok) { return .green }
        return .secondary
    }
}

/// Text that wraps to the window's width instead of trailing off in "…".
private struct Wrapped: View {
    let text: String
    init(_ text: String) { self.text = text }
    var body: some View {
        Text(text).fixedSize(horizontal: false, vertical: true)
    }
}
