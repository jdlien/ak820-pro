import SwiftUI

/// The keyboard's settings window: each setting named in full and explained,
/// drawn from the agent's field table. The controls change the keyboard once
/// its firmware takes changes from the app; until then they show the current
/// values, and the keyboard's own menu changes them.
struct SettingsWindow: View {
    @ObservedObject var settings = KeyboardSettings.shared

    var body: some View {
        Group {
            switch settings.state {
            case .loading:
                ProgressView("Reading the keyboard's settings…")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            case .unavailable(let why):
                VStack(spacing: 12) {
                    Image(systemName: "keyboard").font(.system(size: 32)).foregroundStyle(.secondary)
                    Text(why).multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
                    Button("Try Again") { settings.refresh() }
                }
                .padding(30)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            case .loaded(let d):
                form(d)
            }
        }
        // Resizable both ways, taller to see more without scrolling (JD).
        .frame(minWidth: 460, idealWidth: 480, maxWidth: .infinity, minHeight: 420, idealHeight: 820, maxHeight: .infinity)
        .onAppear { settings.start() }
        .onDisappear { settings.stop() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            settings.refreshIfQuiet()
        }
        // The poll only while the window can be seen: minimized or covered,
        // the keyboard is left alone.
        .onReceive(NotificationCenter.default.publisher(for: NSWindow.didChangeOcclusionStateNotification)) { note in
            guard let w = note.object as? NSWindow, w.title == "Keyboard Settings" else { return }
            let seen = w.occlusionState.contains(.visible)
            if seen && !settings.visible { settings.refreshIfQuiet() }
            settings.visible = seen
        }
    }

    private func form(_ d: SettingsDescription) -> some View {
        Form {
            if let e = settings.lastError {
                Section {
                    Label(e, systemImage: "exclamationmark.triangle")
                        .font(.callout)
                        .foregroundStyle(.red)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            if d.editable != true {
                Section {
                    Label {
                        Text("These are the keyboard's current settings. Changing them here needs newer keyboard firmware; for now, change them in the keyboard's menu (press Fn and click the knob).")
                            .fixedSize(horizontal: false, vertical: true)
                    } icon: {
                        Image(systemName: "info.circle")
                    }
                    .font(.callout)
                    .foregroundStyle(.secondary)
                }
            }
            ForEach(d.sections ?? []) { s in
                Section {
                    ForEach(s.fields) { f in
                        if f.kind == "profile" {
                            ProfileRow(field: f)
                        } else {
                            SettingRow(field: f, editable: d.editable == true)
                        }
                    }
                } header: {
                    Text(s.title)
                } footer: {
                    if let note = s.note {
                        Text(note).font(.caption).foregroundStyle(.secondary)
                    }
                }
            }
        }
        .formStyle(.grouped)
    }
}

/// A saved profile: a check on the one the Win/Mac switch's side uses, a `*`
/// when its settings have changed since (the menu's), what it holds, and Load
/// (Reload for the one in use with a `*`: it puts the profile back).
struct ProfileRow: View {
    let field: SettingsField
    @ObservedObject var settings = KeyboardSettings.shared

    var body: some View {
        let active = field.active == true, modified = field.modified == true
        LabeledContent {
            if active && !modified {
                Text("In use").foregroundStyle(.secondary)
            } else {
                Button(active ? "Reload" : "Load") { settings.load(field.raw) }
            }
        } label: {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Image(systemName: "checkmark")
                    .font(.callout.weight(.semibold))
                    .foregroundStyle(.tint)
                    .opacity(active ? 1 : 0)
                VStack(alignment: .leading, spacing: 2) {
                    // "(modified)" rather than the menu's `*`: it needs no
                    // explaining (JD). The other side's profile, tagged.
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text(field.name)
                        if modified { Text("(modified)").font(.caption).foregroundStyle(.secondary) }
                        if let other = field.other_side {
                            Text(other)
                                .font(.caption2.weight(.medium))
                                .foregroundStyle(.secondary)
                                .padding(.horizontal, 5)
                                .padding(.vertical, 1)
                                .background(Capsule().strokeBorder(.secondary.opacity(0.5)))
                        }
                    }
                    if !field.explain.isEmpty {
                        Text(field.explain).font(.caption).foregroundStyle(.secondary)
                    }
                }
            }
        }
    }
}

/// One setting: its name and explanation, and its control. A change goes to
/// the keyboard as the control moves (KeyboardSettings.set()); a slider keeps
/// its own value while it's dragged, and takes the keyboard's when it's let
/// go and nothing is waiting.
struct SettingRow: View {
    let field: SettingsField
    let editable: Bool
    @ObservedObject var settings = KeyboardSettings.shared
    @State private var local: Double = 0
    @State private var dragging = false

    var body: some View {
        LabeledContent {
            control
                .disabled(!editable)
        } label: {
            VStack(alignment: .leading, spacing: 2) {
                Text(field.name)
                Text(Self.rich(field.explain))
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .onAppear { local = Double(field.raw) }
        .onChange(of: field.raw) { _, raw in
            if !dragging && !settings.busy { local = Double(raw) }
        }
    }

    /// An explanation's inline Markdown (a mode's name in bold), its line
    /// breaks kept: the power mode's list.
    static func rich(_ s: String) -> AttributedString {
        (try? AttributedString(markdown: s, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)))
            ?? AttributedString(s)
    }

    private var value: Int { Int(local.rounded()) }

    /// The value as the keyboard's menu shows it (agent's settings.rs), drawn
    /// here from the slider's own value so it moves with the drag.
    private var shown: String {
        switch field.kind {
        case "percent": return "\((value * 100 + 127) / 255)%"
        case "hue": return "\(value * 360 / 256)°"
        case "hue-offset": return "+\(value * 360 / 256)°"
        case "level": return value == 0 ? "Off" : "\(value)%"
        default: return field.display
        }
    }

    private func slider(_ range: ClosedRange<Double>) -> some View {
        // No step: macOS would draw a tick for each of 256. The value is rounded.
        Slider(value: $local, in: range) { editing in
            dragging = editing
            settings.dragging += editing ? 1 : -1
            if !editing { settings.set(field.key, value) }
        }
        .onChange(of: local) { _, _ in
            if dragging { settings.set(field.key, value) }
        }
    }

    @ViewBuilder private var control: some View {
        switch field.kind {
        case "toggle":
            Toggle("", isOn: Binding(get: { field.raw != 0 }, set: { settings.set(field.key, $0 ? 1 : 0) }))
                .labelsHidden()
                .toggleStyle(.switch)
        case "choice":
            Picker("", selection: Binding(get: { field.raw }, set: { settings.set(field.key, $0) })) {
                ForEach(field.choices ?? []) { c in Text(c.label).tag(c.value) }
                if !(field.choices ?? []).contains(where: { $0.value == field.raw }) {
                    Text(field.display).tag(field.raw)
                }
            }
            .labelsHidden()
            .fixedSize()
        case "hue", "hue-offset":
            HStack(spacing: 8) {
                Circle()
                    .fill(Color(hue: swatch / 256, saturation: 0.85, brightness: 0.95))
                    .frame(width: 14, height: 14)
                slider(0...255).frame(width: 140)
                Text(shown).monospacedDigit().frame(width: 44, alignment: .trailing)
            }
        case "percent":
            HStack(spacing: 8) {
                slider(0...255).frame(width: 162)
                Text(shown).monospacedDigit().frame(width: 44, alignment: .trailing)
            }
        case "level":
            HStack(spacing: 8) {
                slider(Double(field.min ?? 0)...Double(field.max ?? 100)).frame(width: 162)
                Text(shown).monospacedDigit().frame(width: 44, alignment: .trailing)
            }
        default:
            Text(field.display).foregroundStyle(.secondary)
        }
    }

    /// The swatch's hue: the slider's own; the second colour's is the first
    /// moved by the offset, as Alphas/Mods draws it.
    private var swatch: Double {
        guard field.kind == "hue-offset", let base = field.swatch else { return local }
        return Double((base - field.raw + value + 512) % 256)
    }
}
