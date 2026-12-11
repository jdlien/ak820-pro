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
                            ProfileRow(field: f, writes: d.profile_writes == true)
                        } else if f.kind == "action" {
                            ActionRow(field: f)
                        } else {
                            SettingRow(field: f, editable: d.editable == true)
                        }
                    }
                    if s.title.hasPrefix("Profiles") && d.profile_writes == true {
                        SaveNewRow(full: s.full == true)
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

/// A profile's name as the keyboard's screen can show it: up to 12 plain
/// ASCII characters (the firmware refuses anything else).
func keyboardName(_ s: String) -> String {
    String(String(s.unicodeScalars.filter { $0.value >= 0x20 && $0.value <= 0x7E }).prefix(12))
}

/// A saved profile: a check on the one the Win/Mac switch's side uses,
/// "(modified)" when its settings have changed since, the other side's tag,
/// what it holds. Load, or for the one in use with changes, Reload and Save;
/// its menu holds Rename, Save here and Delete, each asking first where the
/// keyboard's menu does (overwriting, deleting).
struct ProfileRow: View {
    let field: SettingsField
    let writes: Bool
    @ObservedObject var settings = KeyboardSettings.shared
    @State private var renaming = false
    @State private var newName = ""
    @State private var confirmSave = false
    @State private var confirmDelete = false
    /// The profile, its crc and the switch's side as they were at the click
    /// that opened a dialog: the 1 s poll re-renders the row and moves the
    /// side under an open dialog, and the write must be the one confirmed (a
    /// flip during "Replace…?" would save the other side's settings; codex on
    /// Warren's Windows window, carried here).
    @State private var target = Target(slot: 0, crc: nil, side: 0, name: "")
    struct Target {
        var slot: Int
        var crc: Int?
        var side: Int
        var name: String
    }
    private func capture() { target = Target(slot: field.raw, crc: field.crc, side: settings.currentSide, name: field.name) }

    var body: some View {
        let active = field.active == true, modified = field.modified == true
        LabeledContent {
            HStack(spacing: 8) {
                if active && !modified {
                    Text("In use").foregroundStyle(.secondary)
                } else {
                    Button(active ? "Reload" : "Load") { settings.load(field.raw) }
                }
                if writes && active && modified {
                    Button("Save") {
                        capture()
                        confirmSave = true
                    }
                }
                if writes {
                    Menu {
                        Button("Rename…") {
                            capture()
                            newName = field.name.hasPrefix("Profile ") && field.name.count <= 9 ? "" : field.name
                            renaming = true
                        }
                        Button("Save Current Settings Here…") {
                            capture()
                            confirmSave = true
                        }
                        Divider()
                        Button("Delete…", role: .destructive) {
                            capture()
                            confirmDelete = true
                        }
                    } label: {
                        Image(systemName: "ellipsis.circle")
                    }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .fixedSize()
                }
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
        .alert("Rename “\(target.name)”", isPresented: $renaming) {
            TextField("Name", text: $newName)
                .onChange(of: newName) { _, v in
                    let k = keyboardName(v)
                    if k != v { newName = k }
                }
            Button("Rename") { settings.profile("rename", slot: target.slot, name: newName, crc: target.crc, side: target.side) }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Up to 12 characters, as the keyboard's screen shows them. Leave it empty for “Profile \(target.slot + 1)”.")
        }
        .confirmationDialog("Replace “\(target.name)” with the current settings?", isPresented: $confirmSave) {
            Button("Replace") { settings.profile("save", slot: target.slot, crc: target.crc, side: target.side) }
        }
        .confirmationDialog("Delete “\(target.name)”?", isPresented: $confirmDelete) {
            Button("Delete", role: .destructive) { settings.profile("delete", slot: target.slot, crc: target.crc, side: target.side) }
        } message: {
            Text("Its settings stay as they are; only the saved profile goes.")
        }
    }
}

/// The Profiles section's last row: the current settings as a new profile,
/// named here or left as "Profile n". Greyed out with all seven saved.
struct SaveNewRow: View {
    let full: Bool
    @ObservedObject var settings = KeyboardSettings.shared
    @State private var naming = false
    @State private var name = ""
    @State private var seen = 0   /* the switch's side at the click */

    var body: some View {
        HStack {
            if full {
                Text("All seven profiles are saved. Delete one to save another.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            Spacer()
            Button("Save as New Profile…") {
                name = ""
                seen = settings.currentSide
                naming = true
            }
            .disabled(full)
        }
        .alert("Save as New Profile", isPresented: $naming) {
            TextField("Name", text: $name)
                .onChange(of: name) { _, v in
                    let k = keyboardName(v)
                    if k != v { name = k }
                }
            Button("Save") {
                settings.profile("save", name: name.isEmpty ? nil : name, side: seen)
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("The current settings, as a profile this side of the Win/Mac switch then uses. Up to 12 characters; empty for “Profile n”.")
        }
    }
}

/// A one-off action (Reset settings), asked first.
struct ActionRow: View {
    let field: SettingsField
    @ObservedObject var settings = KeyboardSettings.shared
    @State private var confirming = false
    @State private var seen = 0   /* the switch's side at the click */

    var body: some View {
        LabeledContent {
            Button("Reset…") {
                seen = settings.currentSide
                confirming = true
            }
        } label: {
            VStack(alignment: .leading, spacing: 2) {
                Text(field.name)
                Text(field.explain).font(.caption).foregroundStyle(.secondary)
            }
        }
        .confirmationDialog("Reset every setting to its default?", isPresented: $confirming) {
            Button("Reset Settings", role: .destructive) { settings.profile(field.key, side: seen) }
        } message: {
            Text(field.explain)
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
