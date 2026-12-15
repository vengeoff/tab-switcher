import Sparkle
import SwiftUI

@main
struct TABswitcherApp: App {
    @State private var model = AppModel()
    /// Sparkle runs only in release builds: local builds have no feed URL or public key, so no update UI and no network.
    private let updater: SPUStandardUpdaterController? = {
        let info = Bundle.main.infoDictionary ?? [:]
        let configured = [info["SUFeedURL"], info["SUPublicEDKey"]].allSatisfy { ($0 as? String)?.isEmpty == false }
        return configured ? SPUStandardUpdaterController(startingUpdater: true, updaterDelegate: nil, userDriverDelegate: nil) : nil
    }()

    var body: some Scene {
        MenuBarExtra {
            MenuBarView(updater: updater).environment(model)
        } label: {
            MenuBarLabel().environment(model)
        }
        .menuBarExtraStyle(.window)

        Settings {
            SettingsView(updaterEnabled: updater != nil).environment(model)
        }

        Window("Разрешения Tab Switcher", id: "onboarding") {
            OnboardingView().environment(model)
        }
        .windowResizability(.contentSize)
    }
}

/// The menu bar icon. It is the only view rendered at launch, so it opens onboarding.
struct MenuBarLabel: View {
    @Environment(AppModel.self) private var model
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Group {
            // Low-confidence hint: the layout the last word may belong in.
            if let hint = model.hint {
                Text(hint.uppercased())
            } else {
                Image(systemName: model.symbol)
            }
        }
        .accessibilityLabel(model.hint.map { "Возможно, слово в раскладке \($0.uppercased())" } ?? model.statusText)
            .task {
                if !model.running {
                    openWindow(id: "onboarding")
                    NSApp.activate()
                }
            }
    }
}
