import AppKit
import SwiftUI

/// Active languages (at most four) and the layout of each. A change restarts the core.
struct LanguagesView: View {
    @Environment(AppModel.self) private var model
    @State private var rows: [Row] = []
    /// What the core uses now: a row change equal to it is a reload, not a user edit.
    @State private var active: [String: String] = [:]
    @State private var error: String?

    struct Row: Identifiable {
        let lang: String
        let layouts: [LayoutInfo]
        var on: Bool
        var layout: String
        var id: String { lang }
    }

    private static let order = ["en", "ru", "uk", "be", "kk", "de", "pl"]
    private static let maxLanguages = 4

    var body: some View {
        Form {
            Section {
                ForEach($rows) { $row in
                    HStack {
                        // `$row.on`, not Binding(get:set:): that crashes the Swift 6.3 compiler on Bool.
                        Toggle(name(row.lang), isOn: $row.on)
                            .disabled(!row.on && rows.filter(\.on).count >= Self.maxLanguages)
                        Spacer()
                        if row.layouts.count > 1 {
                            Picker("Раскладка", selection: $row.layout) {
                                ForEach(row.layouts, id: \.id) { Text($0.name).tag($0.id) }
                            }
                            .labelsHidden()
                            .fixedSize()
                        } else {
                            Text(row.layouts.first?.name ?? "").foregroundStyle(.secondary)
                        }
                    }
                }
            } header: {
                Text("Языки")
            } footer: {
                Text("До четырёх языков. Здесь только раскладки, включённые в системе.")
            }

            if pairs.count > 0 {
                Section("Пары") {
                    ForEach(pairs, id: \.self) { p in
                        LabeledContent(
                            "\(name(p[0])) ↔ \(name(p[1]))",
                            value: pairAuto(a: p[0], b: p[1]) ? "автоматически" : "только по хоткею"
                        )
                    }
                }
            }

            Section {
                Button("Открыть Источники ввода…") {
                    NSWorkspace.shared.open(URL(string: "x-apple.systempreferences:com.apple.Keyboard-Settings.extension")!)
                }
            } footer: {
                Text("Системные настройки › Клавиатура › Источники ввода: добавьте раскладку, и её язык появится здесь.")
            }

            if let error { Section { ErrorText(error) } }
        }
        .formStyle(.grouped)
        .onAppear(perform: load)
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            load()
        }
        .onChange(of: rows.map(\.on)) { _, _ in applyLanguages() }
        .onChange(of: rows.map(\.layout)) { _, _ in applyLayouts() }
    }

    private var pairs: [[String]] {
        let on = rows.filter(\.on).map(\.lang)
        return on.indices.flatMap { i in on[(i + 1)...].map { [on[i], $0] } }
    }

    private func name(_ code: String) -> String {
        Locale(identifier: "ru").localizedString(forLanguageCode: code)?.capitalized ?? code
    }

    private func load() {
        let layouts = model.core.installedLayouts()
        active = Dictionary(layouts.filter(\.active).map { ($0.langCode, $0.id) }, uniquingKeysWith: { a, _ in a })
        let langs = Self.order.filter { l in layouts.contains { $0.langCode == l } }
        rows = langs.map { l in
            let own = layouts.filter { $0.langCode == l }
            return Row(lang: l, layouts: own, on: active[l] != nil, layout: active[l] ?? own[0].id)
        }
    }

    private func applyLanguages() {
        let on = rows.filter(\.on).map(\.lang)
        guard Set(on) != Set(active.keys) else { return }
        guard on.count >= 2 else {
            error = "Нужно хотя бы два языка."
            return
        }
        error = model.relayout { try model.core.setLanguages(codes: on) }
        load()
    }

    private func applyLayouts() {
        for row in rows where row.on && active[row.lang].map({ $0 != row.layout }) == true {
            error = model.relayout { try model.core.setLayout(langCode: row.lang, id: row.layout) }
        }
        load()
    }
}
