import SwiftUI

/// The firmware update's sheet: what it keeps, then its steps.
struct FirmwareSheet: View {
    @ObservedObject var model: Model
    @ObservedObject var fw = FirmwareUpdater.shared
    @Binding var shown: Bool
    @State private var flavor = "daily"
    @State private var confirmed = false
    @State private var dropMacros = false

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
        .frame(width: 420)
        .onAppear {
            if let r = running { flavor = r.flavor }
            fw.reattach(model.status)
        }
    }

    // MARK: - Before the start

    @ViewBuilder private var intro: some View {
        Text("Update the keyboard's firmware").font(.headline)
        if let offer {
            if let r = running {
                Text("Your keyboard runs \(r.tag). This installs \(offer.tag).")
            } else {
                Text("Your keyboard runs a build no release names (a development build). This replaces it with \(offer.tag).")
                Picker("Its screen", selection: $flavor) {
                    Text("The usual panel").tag("daily")
                    Text("The other panel (upside down or inverted with the usual build)").tag("fpb")
                }
                .pickerStyle(.radioGroup)
                Toggle("Replace the development build with \(offer.tag)", isOn: $confirmed)
            }
            VStack(alignment: .leading, spacing: 4) {
                Text("Kept: the keymap and the knob, the lighting, the settings profiles and the live settings, and the macros if they fit the new firmware (if they don't, the update stops before anything changes and says so).")
                Text("Not kept: the Bluetooth slot in use, the saved battery level (it shows \"Charge\" on USB until a full charge or 30 minutes unplugged), the clock's learned rate (back within minutes on USB), and the keyboard's battery log.")
                Text("A copy of everything kept is saved when the update starts, in ~/Library/Application Support/ak820pro/firmware: changes made on the keyboard after that (while it waits for Fn+Esc) aren't kept.")
            }
            .font(.callout)
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
            Text("Keep the keyboard plugged in by USB until it's done. It will look off while it updates.")
                .font(.callout)
                .fixedSize(horizontal: false, vertical: true)
        } else {
            Text(token == nil ? "Connect the keyboard by USB to check its firmware." : "The keyboard's firmware is up to date.")
        }
        if macrosWontFit, let offer {
            Toggle("Update without the macros: they don't fit \(offer.tag), and stay in the update's saved copy", isOn: $dropMacros)
                .font(.callout)
        }
        if case .failed(let why) = fw.step {
            Label(why, systemImage: "exclamationmark.triangle.fill").foregroundStyle(.orange).font(.callout)
                .fixedSize(horizontal: false, vertical: true)
        }
        HStack {
            Spacer()
            Button("Close") { fw.reset(); shown = false }
                .keyboardShortcut(.cancelAction)
            if let offer, let token {
                Button("Update") { fw.start(token: token, flavor: flavor, unknownConfirmed: offer.unknown, macrosDroppedOK: macrosWontFit && dropMacros) }
                    .keyboardShortcut(.defaultAction)
                    // The checkbox is a choice, never a gate: unticked, the
                    // update tests the macros again (they may have been
                    // trimmed since) and stops again if they still don't fit.
                    .disabled(offer.unknown && !confirmed)
            }
        }
    }

    // MARK: - Under way

    @ViewBuilder private var steps: some View {
        Text("Updating the keyboard's firmware").font(.headline)
        VStack(alignment: .leading, spacing: 6) {
            ForEach(Array(FirmwareUpdater.steps.enumerated()), id: \.offset) { i, s in
                HStack(spacing: 8) {
                    Image(systemName: icon(i)).foregroundStyle(color(i)).frame(width: 16)
                    Text(s.title).foregroundStyle(i <= fw.stepIndex ? .primary : .secondary)
                }
            }
        }
        if !fw.progress.isEmpty {
            Text(fw.progress)
                .font(.callout)
                .foregroundStyle(ended && !ok ? .orange : .secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        if ["flashing", "flashed", "authorized"].contains(fw.phase) {
            Label("Don't unplug the keyboard.", systemImage: "bolt.fill").foregroundStyle(.orange)
        }
        // The notes as they come: a warning written before the erase (the
        // macros that won't fit) is read while Cancel still erases nothing.
        if !fw.notes.isEmpty {
            ScrollView {
                VStack(alignment: .leading, spacing: 3) {
                    ForEach(Array(fw.notes.enumerated()), id: \.offset) { _, n in Text(n).font(.caption) }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(maxHeight: 120)
        }
        HStack {
            Spacer()
            if ended {
                if fw.canRetry {
                    Button(fw.phase == "held" ? "Try Again" : "Restore Again") { fw.retry() }
                }
                Button("Close") { fw.reset(); shown = false }.keyboardShortcut(.defaultAction)
            } else {
                Button(fw.cancelling ? "Cancelling…" : "Cancel") { fw.cancel() }
                    .disabled(!fw.canCancel || fw.cancelling)
            }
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
