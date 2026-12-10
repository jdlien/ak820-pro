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
        .frame(minWidth: 460, idealWidth: 480, minHeight: 420, idealHeight: 640)
        .onAppear { settings.start() }
        .onDisappear { settings.stop() }
    }

    private func form(_ d: SettingsDescription) -> some View {
        Form {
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
                Section(s.title) {
                    ForEach(s.fields) { f in
                        SettingRow(field: f, editable: d.editable == true)
                    }
                }
            }
        }
        .formStyle(.grouped)
    }
}

/// One setting: its name and explanation, and its control.
struct SettingRow: View {
    let field: SettingsField
    let editable: Bool

    var body: some View {
        LabeledContent {
            control
                .disabled(!editable)
        } label: {
            VStack(alignment: .leading, spacing: 2) {
                Text(field.name)
                Text(field.explain)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    @ViewBuilder private var control: some View {
        switch field.kind {
        case "toggle":
            Toggle("", isOn: .constant(field.raw != 0)).labelsHidden().toggleStyle(.switch)
        case "choice":
            Picker("", selection: .constant(field.raw)) {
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
                    .fill(Color(hue: Double(field.swatch ?? field.raw) / 256, saturation: 0.85, brightness: 0.95))
                    .frame(width: 14, height: 14)
                Slider(value: .constant(Double(field.raw)), in: 0...255).frame(width: 140)
                Text("\(field.display)°")
                    .monospacedDigit().frame(width: 44, alignment: .trailing)
            }
        case "percent":
            HStack(spacing: 8) {
                Slider(value: .constant(Double(field.raw)), in: 0...255).frame(width: 162)
                Text(field.display).monospacedDigit().frame(width: 44, alignment: .trailing)
            }
        case "level":
            HStack(spacing: 8) {
                Slider(value: .constant(Double(field.raw)), in: Double(field.min ?? 0)...Double(field.max ?? 100)).frame(width: 162)
                Text(field.display).monospacedDigit().frame(width: 44, alignment: .trailing)
            }
        default:
            Text(field.display).foregroundStyle(.secondary)
        }
    }
}
