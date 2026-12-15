import AppKit
import SwiftUI

struct Switch: Identifiable {
    let id = UUID()
    let from: String
    let to: String
    /// ISO 639-1, e.g. "en".
    let lang: String
}

/// Owns the Rust core. All core calls happen on the main actor.
@MainActor @Observable
final class AppModel {
    let core = Core()
    private(set) var settings: FfiSettings
    private(set) var running = false
    /// ISO 639-1 of the current layout.
    private(set) var layout: String?
    /// ISO 639-1 of a low-confidence hint, shown in the menu bar for a moment.
    private(set) var hint: String?
    /// Last switches, memory only.
    private(set) var recent: [Switch] = []
    private(set) var accessibility = false
    private(set) var inputMonitoring = false
    /// Notes from the last load; cleared by the user in Settings.
    var warnings: [String] = []
    /// Why the core is not running; cleared only by a successful start.
    private(set) var startError: String?
    /// The last failed settings write, shown next to the settings controls.
    var settingsError: String?
    /// The selected Settings tab, so the menu can open a specific one.
    var settingsTab = "general"
    var hud = UserDefaults.standard.object(forKey: "hud") as? Bool ?? true {
        didSet { UserDefaults.standard.set(hud, forKey: "hud") }
    }
    @ObservationIgnored private let hudPanel = HUD()
    @ObservationIgnored private var asked = false
    @ObservationIgnored private var hintTask: Task<Void, Never>?

    var permitted: Bool { accessibility && inputMonitoring }

    var symbol: String {
        !running ? "exclamationmark.triangle" : settings.enabled ? "keyboard" : "pause.rectangle"
    }

    var statusText: String {
        !running ? "Tab Switcher не работает" : settings.enabled ? "Tab Switcher включён" : "Tab Switcher на паузе"
    }

    init() {
        #if DEBUG
        Hotkey.selfCheck()
        #endif
        settings = core.settings()
        core.setListener(listener: Listener(self))
        NotificationCenter.default.addObserver(
            forName: NSApplication.willTerminateNotification, object: nil, queue: .main
        ) { [core] _ in
            // Saves the learned words.
            try? core.stop()
        }
        refreshPermissions()
        if permitted { start() }
    }

    func refreshPermissions() {
        accessibility = core.hasAccessibility()
        inputMonitoring = core.hasInputMonitoring()
    }

    /// Shows the system prompts once per launch; they also add the app to the Privacy lists.
    func requestPermissions() {
        guard !asked else { return }
        asked = true
        core.requestPermissions()
    }

    func start() {
        startError = failure { try core.start() }
        running = core.isRunning()
        layout = core.layout()
        settings = core.settings()
        warnings = core.warnings()
    }

    /// A language or layout change restarts the core: refresh what it reports. Returns the error.
    func relayout(_ call: () throws -> Void) -> String? {
        let error = failure(call)
        running = core.isRunning()
        if !running { startError = error }
        layout = core.layout()
        settings = core.settings()
        warnings = core.warnings()
        return error
    }

    func update(_ change: (inout FfiSettings) -> Void) {
        var s = settings
        change(&s)
        settingsError = failure {
            try core.setSettings(settings: s)
            settings = s
        }
    }

    func binding<T>(_ key: WritableKeyPath<FfiSettings, T>) -> Binding<T> {
        Binding(get: { self.settings[keyPath: key] }, set: { v in self.update { $0[keyPath: key] = v } })
    }

    fileprivate func didSwitch(from: String, to: String, lang: String) {
        recent.insert(Switch(from: from, to: to, lang: lang), at: 0)
        if recent.count > 5 { recent.removeLast() }
        layout = lang
        if hud { hudPanel.show(word: to, lang: lang) }
        if settings.sound { NSSound(named: "Tink")?.play() }
    }

    fileprivate func didChangeLayout(_ lang: String) { layout = lang }

    fileprivate func didHint(_ lang: String) {
        hint = lang
        hintTask?.cancel()
        hintTask = Task {
            try? await Task.sleep(for: .milliseconds(1500))
            if !Task.isCancelled { hint = nil }
        }
    }

    /// The pause hotkey changed `enabled` inside the core.
    fileprivate func didPause() { settings = core.settings() }
}

/// Runs a core call; returns its error message, or nil on success.
func failure(_ call: () throws -> Void) -> String? {
    do {
        try call()
        return nil
    } catch {
        return describe(error)
    }
}

func describe(_ error: Error) -> String {
    switch error as? CoreError {
    case .NotRunning: "Tab Switcher не запущен: сначала выдайте разрешения."
    case .NotMainThread: "Внутренняя ошибка: вызов не из главного потока."
    case .MissingLayout(let name):
        "Нужны раскладки хотя бы двух поддерживаемых языков (Системные настройки > Клавиатура > Источники ввода). \(name)"
    case .TapFailed: "Не удалось подключиться к клавиатуре. Проверьте разрешения «Мониторинг ввода» и «Универсальный доступ»."
    case .Io(let message): "Ошибка чтения или записи файла: \(message)"
    case .Invalid(let message): "Неверные данные: \(message)"
    case nil: error.localizedDescription
    }
}

/// Called on the event-tap thread: returns at once and hops to the main actor.
/// Never calls back into `Core` from here.
private final class Listener: CoreListener, @unchecked Sendable {
    private weak var model: AppModel?

    init(_ model: AppModel) { self.model = model }

    func onSwitch(from: String, to: String, langCode: String) {
        let m = model
        Task { @MainActor in m?.didSwitch(from: from, to: to, lang: langCode) }
    }

    func onLayout(langCode: String) {
        let m = model
        Task { @MainActor in m?.didChangeLayout(langCode) }
    }

    func onPaused(paused: Bool) {
        let m = model
        Task { @MainActor in m?.didPause() }
    }

    func onHint(langCode: String) {
        let m = model
        Task { @MainActor in m?.didHint(langCode) }
    }
}
