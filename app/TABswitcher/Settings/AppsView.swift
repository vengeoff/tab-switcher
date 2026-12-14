import AppKit
import SwiftUI

/// The "Режим" column: `excludedApps` membership and `manualOnly`.
private enum Mode: Hashable { case auto, hotkey, off }

private struct Row: Identifiable { let id: String }

/// Per-event delays offered for synthetic keys, µs; nil is the global setting.
private let delays: [(UInt32?, String)] = [(nil, "Общая"), (0, "Нет"), (2_000, "2 мс"), (5_000, "5 мс"), (10_000, "10 мс")]

struct AppsView: View {
    @Environment(AppModel.self) private var model
    @State private var selection = Set<String>()

    /// Apps with a profile or excluded, by name.
    private var rows: [Row] {
        let s = model.settings
        return Set(s.excludedApps).union(s.apps.map(\.app))
            .sorted { name($0).localizedStandardCompare(name($1)) == .orderedAscending }
            .map(Row.init)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("«Только хоткей»: слова не исправляются сами, хоткеи работают. «Строгий»: исправляются только явные ошибки. Терминалы и редакторы кода без своей строки работают в строгом режиме.")
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            Table(rows, selection: $selection) {
                TableColumn("Приложение") { row in
                    HStack(spacing: 8) {
                        Image(nsImage: icon(row.id)).resizable().frame(width: 20, height: 20).accessibilityHidden(true)
                        Text(name(row.id)).help(row.id)
                    }
                }
                TableColumn("Режим") { row in
                    Picker("Режим", selection: mode(row.id)) {
                        Text("Авто").tag(Mode.auto)
                        Text("Только хоткей").tag(Mode.hotkey)
                        Text("Выключено").tag(Mode.off)
                    }
                    .labelsHidden()
                }
                .width(140)
                TableColumn("Раннее") { row in
                    Picker("Раннее исправление", selection: field(row.id, \.earlySwitch)) {
                        Text("Как везде").tag(Bool?.none)
                        Text("Да").tag(Bool?.some(true))
                        Text("Нет").tag(Bool?.some(false))
                    }
                    .labelsHidden()
                    .disabled(off(row.id))
                }
                .width(110)
                TableColumn("Строгий") { row in
                    Toggle("Строгий режим", isOn: field(row.id, \.strict)).labelsHidden().disabled(off(row.id))
                }
                .width(60)
                TableColumn("Задержка") { row in
                    Picker("Задержка между нажатиями", selection: field(row.id, \.keyDelayUs)) {
                        ForEach(delays, id: \.1) { Text($0.1).tag($0.0) }
                    }
                    .labelsHidden()
                    .disabled(off(row.id))
                }
                .width(90)
            }
            .onDeleteCommand(perform: remove)
            .overlay {
                if rows.isEmpty { Text("Все приложения работают по общим настройкам").foregroundStyle(.secondary) }
            }
            HStack {
                Menu("Добавить") {
                    ForEach(runningApps(), id: \.0) { id, name in
                        Button(name) { add(id) }
                    }
                    Divider()
                    Button("Выбрать приложение…", action: choose)
                }
                .fixedSize()
                Button("Удалить", action: remove).disabled(selection.isEmpty)
            }
            if let error = model.settingsError { ErrorText(error) }
        }
        .padding(20)
    }

    private func profile(_ id: String) -> FfiAppProfile {
        model.settings.apps.first { $0.app == id } ?? defaultAppProfile(app: id)
    }

    private func off(_ id: String) -> Bool { model.settings.excludedApps.contains(id) }

    /// Saves `change` as the app's own profile.
    private func edit(_ id: String, _ change: (inout FfiAppProfile) -> Void) {
        var p = profile(id)
        change(&p)
        model.update { s in
            s.apps.removeAll { $0.app == id }
            s.apps.append(p)
        }
    }

    /// Generic, like `AppModel.binding`: Binding(get:set:) written over Bool crashes the Swift 6.3 compiler.
    private func field<T>(_ id: String, _ key: WritableKeyPath<FfiAppProfile, T>) -> Binding<T> {
        Binding(get: { profile(id)[keyPath: key] }, set: { v in edit(id) { $0[keyPath: key] = v } })
    }

    private func mode(_ id: String) -> Binding<Mode> {
        Binding(
            get: { off(id) ? .off : profile(id).manualOnly ? .hotkey : .auto },
            set: { m in
                var p = profile(id)
                p.manualOnly = m == .hotkey
                model.update { s in
                    s.excludedApps.removeAll { $0 == id }
                    if m == .off { s.excludedApps.append(id) }
                    s.apps.removeAll { $0.app == id }
                    s.apps.append(p)
                }
            }
        )
    }

    /// Running apps with a Dock icon, not listed yet, by name.
    private func runningApps() -> [(String, String)] {
        let listed = Set(rows.map(\.id))
        return NSWorkspace.shared.runningApplications
            .filter { $0.activationPolicy == .regular }
            .compactMap { app in app.bundleIdentifier.map { ($0, app.localizedName ?? $0) } }
            .filter { $0.0 != Bundle.main.bundleIdentifier && !listed.contains($0.0) }
            .sorted { $0.1.localizedStandardCompare($1.1) == .orderedAscending }
    }

    private func choose() {
        let panel = NSOpenPanel()
        panel.directoryURL = URL(filePath: "/Applications")
        panel.allowedContentTypes = [.application]
        panel.allowsMultipleSelection = true
        guard panel.runModal() == .OK else { return }
        for url in panel.urls {
            if let id = Bundle(url: url)?.bundleIdentifier { add(id) }
        }
    }

    private func add(_ id: String) {
        guard !rows.contains(where: { $0.id == id }) else { return }
        model.update { $0.apps.append(defaultAppProfile(app: id)) }
    }

    private func remove() {
        model.update { s in
            s.excludedApps.removeAll(where: selection.contains)
            s.apps.removeAll { selection.contains($0.app) }
        }
        selection = []
    }

    private func url(_ id: String) -> URL? { NSWorkspace.shared.urlForApplication(withBundleIdentifier: id) }

    private func name(_ id: String) -> String {
        url(id).map { FileManager.default.displayName(atPath: $0.path).replacingOccurrences(of: ".app", with: "") } ?? id
    }

    private func icon(_ id: String) -> NSImage {
        url(id).map { NSWorkspace.shared.icon(forFile: $0.path) } ?? NSImage(systemSymbolName: "app", accessibilityDescription: nil)!
    }
}
