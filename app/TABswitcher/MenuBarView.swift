import Sparkle
import SwiftUI

struct MenuBarView: View {
    let updater: SPUStandardUpdaterController?
    @Environment(AppModel.self) private var model
    @Environment(\.openSettings) private var openSettings
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Tab Switcher").font(.headline)
                Spacer()
                if model.running {
                    if let lang = model.layout {
                        LangBadge(lang: lang)
                    }
                    Toggle("Исправлять раскладку", isOn: model.binding(\.enabled))
                        .toggleStyle(.switch)
                        .labelsHidden()
                }
            }

            status

            if !model.warnings.isEmpty {
                HStack {
                    ErrorText("Есть предупреждения о загрузке данных")
                    Spacer()
                    Button("Показать") { showSettings(tab: "general") }
                }
            }
            if let error = model.settingsError { ErrorText(error) }

            Divider()

            VStack(alignment: .leading, spacing: 6) {
                Text("Последние исправления").font(.subheadline).foregroundStyle(.secondary)
                if model.recent.isEmpty {
                    Text("Пока ничего не исправлено").foregroundStyle(.secondary)
                }
                ForEach(model.recent) { s in
                    HStack(spacing: 6) {
                        Text(s.from).foregroundStyle(.secondary)
                        Image(systemName: "arrow.right").foregroundStyle(.secondary).imageScale(.small)
                        Text(s.to)
                        Spacer()
                        Text(s.lang.uppercased()).font(.caption).foregroundStyle(.secondary)
                    }
                    .lineLimit(1)
                    .accessibilityElement(children: .combine)
                }
            }

            Divider()

            if let updater { CheckForUpdatesButton(updater: updater) }

            HStack {
                Button("Настройки…") { showSettings(tab: nil) }
                    .keyboardShortcut(",")
                Spacer()
                Button("Завершить") { NSApp.terminate(nil) }
                    .keyboardShortcut("q")
            }
        }
        .padding(14)
        .frame(width: 300)
        .onAppear(perform: model.refreshPermissions)
    }

    private func showSettings(tab: String?) {
        if let tab { model.settingsTab = tab }
        NSApp.activate()
        openSettings()
    }

    @ViewBuilder private var status: some View {
        if !model.running {
            VStack(alignment: .leading, spacing: 8) {
                if !model.permitted {
                    ErrorText("Нужны разрешения «Мониторинг ввода» и «Универсальный доступ».")
                    Button("Выдать разрешения…") {
                        openWindow(id: "onboarding")
                        NSApp.activate()
                    }
                } else {
                    ErrorText(model.startError ?? "Tab Switcher не запущен.")
                    Button("Повторить запуск", action: model.start)
                }
            }
        } else if !model.settings.enabled {
            Text("На паузе. Включить снова: \(Hotkey.display(model.settings.hotkeyPause)).")
                .foregroundStyle(.secondary)
        } else {
            Text("Исправляет слова, набранные не в той раскладке.").foregroundStyle(.secondary)
        }
    }
}

/// Sparkle's documented SwiftUI pattern: the item is disabled while a check is already running.
struct CheckForUpdatesButton: View {
    let updater: SPUStandardUpdaterController
    @State private var canCheck = false

    var body: some View {
        Button("Проверить обновления…") {
            NSApp.activate()
            updater.checkForUpdates(nil)
        }
        .disabled(!canCheck)
        .onReceive(updater.updater.publisher(for: \.canCheckForUpdates)) { canCheck = $0 }
    }
}

struct LangBadge: View {
    /// ISO 639-1, e.g. "en".
    let lang: String

    var body: some View {
        Text(lang.uppercased())
            .font(.caption.weight(.semibold))
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(.quaternary, in: RoundedRectangle(cornerRadius: 4))
            .accessibilityLabel(label)
    }

    private var label: String {
        switch lang {
        case "en": "Раскладка: английская"
        case "ru": "Раскладка: русская"
        default: "Раскладка: \(lang.uppercased())"
        }
    }
}

/// An inline error: the icon carries the color, the text stays at full contrast.
struct ErrorText: View {
    let text: String

    init(_ text: String) { self.text = text }

    var body: some View {
        Label {
            Text(text).fixedSize(horizontal: false, vertical: true)
        } icon: {
            Image(systemName: "exclamationmark.triangle.fill").symbolRenderingMode(.multicolor)
        }
    }
}
