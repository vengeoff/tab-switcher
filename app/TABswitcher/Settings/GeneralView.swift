import ServiceManagement
import SwiftUI

struct GeneralView: View {
    @Environment(AppModel.self) private var model
    @State private var login = SMAppService.mainApp.status
    @State private var loginOn = false
    @State private var loginError: String?

    var body: some View {
        @Bindable var model = model
        Form {
            Section {
                Toggle("Исправлять раскладку", isOn: model.binding(\.enabled))
                Toggle(isOn: model.binding(\.autoSwitch)) {
                    Text("Переключать автоматически")
                    Text("Слово исправляется после пробела, знака препинания или Enter.")
                }
                Toggle(isOn: model.binding(\.earlySwitch)) {
                    Text("Исправлять посреди слова")
                    Text("Не дожидаясь конца слова, если раскладка явно неверная.")
                }
                Toggle(isOn: model.binding(\.hint)) {
                    Text("Подсказывать, если не уверен")
                    Text("Когда слово похоже на набранное не в той раскладке, но уверенности для исправления мало, значок в строке меню на полторы секунды покажет язык. Исправить слово можно хоткеем «Исправить последнее слово».")
                }
                Toggle("Исправлять ДВе заглавные буквы", isOn: model.binding(\.fixTwoCapitals))
                Toggle("Звук при исправлении", isOn: model.binding(\.sound))
                Toggle("Показывать исправленное слово под строкой меню", isOn: $model.hud)
            }

            Section("Запуск") {
                // A plain @State flag: Binding(get:set:) over Bool crashes the Swift 6.3 compiler.
                Toggle("Открывать при входе в систему", isOn: $loginOn)
                    .onChange(of: loginOn) { _, on in
                        if on != isOn(login) { setLogin(on) }
                    }
                if login == .requiresApproval {
                    HStack {
                        Text("Подтвердите в Системных настройках > Основные > Объекты входа.")
                            .foregroundStyle(.secondary)
                        Spacer()
                        Button("Открыть") { SMAppService.openSystemSettingsLoginItems() }
                    }
                }
                if let loginError { ErrorText(loginError) }
            }

            if !model.warnings.isEmpty {
                Section("Замечания при загрузке") {
                    ForEach(model.warnings, id: \.self) { ErrorText($0) }
                    Button("Скрыть") { model.warnings = [] }
                }
            }

            if let error = model.settingsError {
                Section { ErrorText(error) }
            }
        }
        .formStyle(.grouped)
        // The user may approve or remove the login item in System Settings meanwhile.
        .onAppear(perform: refreshLogin)
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            refreshLogin()
        }
    }

    private func isOn(_ status: SMAppService.Status) -> Bool {
        status == .enabled || status == .requiresApproval
    }

    private func refreshLogin() {
        login = SMAppService.mainApp.status
        loginOn = isOn(login)
    }

    private func setLogin(_ on: Bool) {
        do {
            if on { try SMAppService.mainApp.register() } else { try SMAppService.mainApp.unregister() }
            loginError = nil
        } catch {
            loginError = "Не удалось изменить автозапуск: \(error.localizedDescription)"
        }
        refreshLogin()
    }
}
