import AppKit
import SwiftUI

/// A small non-activating panel under the menu bar that shows the corrected word for 0.8 s.
@MainActor
final class HUD {
    private let host = NSHostingView(rootView: HUDView(word: "", lang: "en"))
    private lazy var panel: NSPanel = {
        let p = NSPanel(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel],
                        backing: .buffered, defer: true)
        p.isOpaque = false
        p.backgroundColor = .clear
        p.hasShadow = true
        p.ignoresMouseEvents = true
        p.level = .statusBar
        p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        p.contentView = host
        return p
    }()
    private var hideTask: Task<Void, Never>?

    func show(word: String, lang: String) {
        host.rootView = HUDView(word: word, lang: lang)
        let size = host.fittingSize
        let mouse = NSEvent.mouseLocation
        let active = NSScreen.screens.first { NSMouseInRect(mouse, $0.frame, false) } ?? NSScreen.main
        if let screen = active?.visibleFrame {
            panel.setFrame(NSRect(x: screen.midX - size.width / 2, y: screen.maxY - size.height - 12,
                                  width: size.width, height: size.height), display: true)
        }
        let animate = !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        hideTask?.cancel()
        if animate && !panel.isVisible { panel.alphaValue = 0 }
        panel.orderFrontRegardless()
        fade(to: 1, animate)
        hideTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(0.8))
            guard let self, !Task.isCancelled else { return }
            self.fade(to: 0, animate)
            if animate { try? await Task.sleep(for: .seconds(0.15)) }
            if !Task.isCancelled { self.panel.orderOut(nil) }
        }
    }

    private func fade(to alpha: CGFloat, _ animate: Bool) {
        guard animate else { return panel.alphaValue = alpha }
        NSAnimationContext.runAnimationGroup { ctx in
            ctx.duration = 0.15
            ctx.timingFunction = CAMediaTimingFunction(name: .easeOut)
            panel.animator().alphaValue = alpha
        }
    }
}

private struct HUDView: View {
    let word: String
    let lang: String

    var body: some View {
        HStack(spacing: 8) {
            Text(word).font(.title3.weight(.medium)).lineLimit(1)
            LangBadge(lang: lang)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .background(.regularMaterial, in: Capsule())
        .fixedSize()
    }
}
