import SwiftUI

extension Learned: Identifiable {
    public var id: String { "\(langCode):\(word)" }
}

struct LearnedView: View {
    @Environment(AppModel.self) private var model
    @State private var items: [Learned] = []
    @State private var selection = Set<String>()
    @State private var error: String?
    @State private var confirmClear = false

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Toggle(isOn: model.binding(\.learning)) {
                Text("Учиться на моих исправлениях")
                Text("Выученные слова хранятся только на этом Mac.")
            }
            if let e = model.settingsError { ErrorText(e) }
            Table(items, selection: $selection) {
                TableColumn("Слово", value: \.word)
                TableColumn("Язык") { Text($0.langCode.uppercased()) }.width(60)
                TableColumn("Раз") { Text("\($0.count)").monospacedDigit() }.width(60)
            }
            .onDeleteCommand(perform: forget)
            .overlay {
                if items.isEmpty { Text("Пока ничего не выучено").foregroundStyle(.secondary) }
            }
            HStack {
                Button("Забыть", action: forget).disabled(selection.isEmpty)
                Spacer()
                // Enabled with no words too: it also resets the adaptive thresholds.
                Button("Очистить всё…") { confirmClear = true }
            }
            if let error { ErrorText(error) }
        }
        .padding(20)
        .onAppear(perform: reload)
        .confirmationDialog("Очистить всё выученное?", isPresented: $confirmClear) {
            Button("Очистить", role: .destructive) {
                error = failure { try model.core.clearLearned() }
                reload()
            }
        } message: {
            Text("Будут удалены все выученные слова (\(items.count)) и статистика отмен, по которой подстраивается чувствительность. Отменить это нельзя.")
        }
    }

    /// Keeps the error of the edit that triggered the reload unless the read fails too.
    private func reload() {
        if let e = failure({ items = try model.core.learned() }) { error = e }
    }

    private func forget() {
        error = failure {
            for item in items where selection.contains(item.id) {
                try model.core.forgetLearned(word: item.word, langCode: item.langCode)
            }
        }
        selection = []
        reload()
    }
}
