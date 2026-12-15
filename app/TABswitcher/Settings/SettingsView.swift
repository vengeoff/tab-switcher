import SwiftUI

struct SettingsView: View {
    let updaterEnabled: Bool
    @Environment(AppModel.self) private var model

    var body: some View {
        @Bindable var model = model
        TabView(selection: $model.settingsTab) {
            GeneralView().tabItem { Label("Основные", systemImage: "gearshape") }.tag("general")
            LanguagesView().tabItem { Label("Языки", systemImage: "globe") }.tag("languages")
            HotkeysView().tabItem { Label("Хоткеи", systemImage: "command") }.tag("hotkeys")
            needsCore(ExceptionsView()).tabItem { Label("Исключения", systemImage: "text.badge.xmark") }.tag("exceptions")
            needsCore(AutoreplaceView()).tabItem { Label("Автозамена", systemImage: "arrow.left.arrow.right") }.tag("autoreplace")
            needsCore(LearnedView()).tabItem { Label("Обучение", systemImage: "character.book.closed") }.tag("learned")
            AppsView().tabItem { Label("Приложения", systemImage: "app.badge") }.tag("apps")
            needsCore(ImportExportView()).tabItem { Label("Импорт", systemImage: "square.and.arrow.down") }.tag("import")
            AboutView(updaterEnabled: updaterEnabled).tabItem { Label("О программе", systemImage: "info.circle") }.tag("about")
        }
        .frame(width: 720, height: 480)
    }

    /// The word lists live in the running core.
    @ViewBuilder private func needsCore(_ content: some View) -> some View {
        if model.running {
            content
        } else {
            ContentUnavailableView(
                "Tab Switcher не запущен", systemImage: "pause.rectangle",
                description: Text("Списки можно редактировать, когда Tab Switcher запущен.")
            )
        }
    }
}
