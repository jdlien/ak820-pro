import AppKit
import SwiftUI

/// One menu-like row: an SF Symbol on a small coloured tile, a label, a value.
struct Row<Trailing: View>: View {
    let symbol: String
    let tint: Color
    let label: String
    @ViewBuilder let trailing: () -> Trailing

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: symbol)
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(.white)
                .frame(width: 22, height: 22)
                .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(tint.gradient))
            Text(label)
            Spacer(minLength: 12)
            trailing()
                .foregroundStyle(.secondary)
                .lineLimit(1)
                .truncationMode(.tail)
        }
        .padding(.vertical, 7)
        .padding(.horizontal, 12)
    }
}

extension Row where Trailing == Text {
    init(_ symbol: String, _ tint: Color, _ label: String, _ value: String) {
        self.init(symbol: symbol, tint: tint, label: label) { Text(value) }
    }
}

/// A rounded group of rows with hairlines between them, as System Settings draws.
struct Group<Content: View>: View {
    @ViewBuilder let content: () -> Content
    var body: some View {
        VStack(spacing: 0) { content() }
            .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(.background.secondary))
            .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(.separator.opacity(0.6)))
    }
}

struct Hairline: View {
    var body: some View { Divider().padding(.leading, 44) }
}

/// Now playing gets the row's whole width: the title, the artist under it.
struct NowPlayingRow: View {
    let track: (playing: Bool, title: String, artist: String)?

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "music.note")
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(.white)
                .frame(width: 22, height: 22)
                .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Color.pink.gradient))
            if let t = track {
                VStack(alignment: .leading, spacing: 1) {
                    Text(t.title).lineLimit(1).truncationMode(.tail)
                    if !t.artist.isEmpty {
                        Text(t.artist).font(.callout).foregroundStyle(.secondary).lineLimit(1).truncationMode(.tail)
                    }
                }
                Spacer(minLength: 8)
                Image(systemName: t.playing ? "play.fill" : "pause.fill")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            } else {
                Text("Nothing playing").foregroundStyle(.secondary)
                Spacer()
            }
        }
        .padding(.vertical, 7)
        .padding(.horizontal, 12)
    }
}

/// The app's icon drawn flat for the header: the dark tile and the bunny, with
/// none of the glass edge highlight macOS 26 puts on the real icon, which at
/// 44 pt reads as stray white pixels. bunny-white.pdf is the Icon Composer
/// layer (a full 1024 artboard, the bunny in place), so it lands as it does
/// in the icon.
struct HeaderIcon: View {
    private static let bunny: NSImage? = Bundle.main.url(forResource: "bunny-white", withExtension: "pdf").flatMap(NSImage.init(contentsOf:))

    var body: some View {
        GeometryReader { g in
            ZStack {
                RoundedRectangle(cornerRadius: g.size.width * 0.225, style: .continuous)
                    .fill(LinearGradient(colors: [Color(red: 0.19, green: 0.20, blue: 0.23), Color(red: 0.09, green: 0.10, blue: 0.11)],
                                         startPoint: .top, endPoint: .bottom))
                if let bunny = Self.bunny {
                    Image(nsImage: bunny).resizable().interpolation(.high).scaledToFit()
                } else {
                    Image(nsImage: NSApp.applicationIconImage).resizable()
                }
            }
        }
    }
}

struct MainView: View {
    @ObservedObject var model: Model
    @ObservedObject var firmware = FirmwareUpdater.shared
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            header
            if model.misplaced {
                VStack(alignment: .leading, spacing: 8) {
                    Label("AK820 Agent is running from its disk image. It needs to be in Applications to run at login.",
                          systemImage: "exclamationmark.triangle.fill")
                        .font(.callout)
                        .foregroundStyle(.orange)
                        .fixedSize(horizontal: false, vertical: true)
                    Button("Move to Applications") { model.moveToApplications() }
                        .buttonStyle(.borderedProminent)
                }
            }
            if let warning = model.warning {
                Label(warning, systemImage: "exclamationmark.triangle.fill")
                    .font(.callout)
                    .foregroundStyle(.orange)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Group {
                Row(symbol: "keyboard.fill", tint: .blue, label: "Keyboard") {
                    HStack(spacing: 8) {
                        Text(model.keyboardText)
                        Button("Settings…") { openWindow(id: "settings") }.controlSize(.small)
                    }
                }
                Hairline()
                NowPlayingRow(track: model.nowPlaying)
                Hairline()
                Row(symbol: "clock.fill", tint: .orange, label: "Clock") {
                    HStack(spacing: 8) {
                        Text(model.clockText)
                        Button("Sync now") { model.syncClock() }.controlSize(.small)
                            .disabled(!model.on || model.firmwareBusy)
                    }
                }
                Hairline()
                Row(symbol: "sparkles", tint: .purple, label: "Lighting") {
                    HStack(spacing: 8) {
                        Text("Effects and colors")
                        Button("Customize") { model.openEditor("lighting") }
                            .controlSize(.small).disabled(model.firmwareBusy)
                    }
                }
                Hairline()
                Row(symbol: "photo.on.rectangle", tint: .pink, label: "GIF") {
                    HStack(spacing: 8) {
                        Text("Keyboard screen")
                        Button("Edit…") { model.openEditor("gif") }
                            .controlSize(.small).disabled(model.firmwareBusy)
                    }
                }
                Hairline()
                Row(symbol: "checkmark.seal.fill", tint: model.healthy ? .green : .red, label: "Firmware") {
                    HStack(spacing: 8) {
                        Text(model.firmwareText)
                        if model.firmwareBusy {
                            Button("Updating…") { openWindow(id: "firmware") }.controlSize(.small)
                        } else if FirmwareUpdater.queuedRequest() != nil {
                            // Asked for and not yet taken: its sheet, and its
                            // Cancel, are reachable.
                            Button("Waiting…") { openWindow(id: "firmware") }.controlSize(.small)
                        } else if FirmwareUpdater.recoverable() != nil {
                            Button("Finish…") { openWindow(id: "firmware") }.controlSize(.small)
                        } else if let offer = FirmwareUpdater.shared.offer(for: model.status.currentBuildToken) {
                            Button(offer.unknown ? "Update…" : "Update to \(offer.tag)…") { openWindow(id: "firmware") }.controlSize(.small)
                        }
                    }
                }
            }
            Group {
                Row(symbol: "antenna.radiowaves.left.and.right", tint: .indigo, label: "Bluetooth") {
                    if model.bluetoothAllowed {
                        Text("Allowed")
                    } else {
                        Button("Allow…") { model.allowBluetooth() }.controlSize(.small)
                    }
                }
                Hairline()
                Row(symbol: "arrow.down.circle.fill", tint: .gray, label: "Updates") {
                    HStack(spacing: 8) {
                        Text(model.updateText)
                        Button("Check") { model.checkForUpdates() }.controlSize(.small)
                    }
                }
            }
            HStack {
                Button("Open Log") { model.openLog() }
                Spacer()
                Link("Help", destination: URL(string: "https://github.com/jdlien/ak820-pro#readme")!)
            }
            .buttonStyle(.link)
            .font(.callout)
        }
        .padding(16)
        .frame(width: 360)
        // --settings: the settings window too, at launch (for a snapshot).
        .onAppear { if CommandLine.arguments.contains("--settings") { openWindow(id: "settings") } }
    }

    private var header: some View {
        HStack(spacing: 12) {
            HeaderIcon().frame(width: 44, height: 44)
            VStack(alignment: .leading, spacing: 2) {
                (Text("AK820 Agent").font(.headline)
                    + Text(Model.appVersion.map { "  v\($0)" } ?? "").font(.callout).foregroundStyle(.secondary))
                if model.service == .requiresApproval {
                    Button("Allow in Login Items…") { model.openLoginItems() }
                        .buttonStyle(.link).font(.callout)
                } else {
                    Text(model.serviceText).font(.callout).foregroundStyle(.secondary)
                }
            }
            Spacer()
            Toggle("", isOn: Binding(get: { model.on }, set: { model.setOn($0) }))
                .toggleStyle(.switch)
                .labelsHidden()
                .disabled(((model.warning != nil || model.misplaced) && !model.on) || model.firmwareBusy)
        }
    }
}
