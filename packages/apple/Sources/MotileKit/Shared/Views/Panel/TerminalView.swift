import SwiftUI

/// A terminal of the thread: a shell in its folder on its server, as the server keeps it.
struct TerminalSurface: View {
    @Environment(AppStore.self) private var store
    @Environment(\.panelInView) private var inView
    let target: PanelTarget
    let terminalID: String

    var body: some View {
        let terminals = store.terminals
        let shown = terminals.shown[terminalID]
        VStack(spacing: 0) {
            if shown?.status == .failed, shown?.hasLines == true, let message = shown?.message {
                PanelNote(text: message)
            }
            ZStack {
                if inView {
                    TerminalViewRepresentable(terminals: terminals, terminalID: terminalID, target: target)
                }
                if shown?.hasLines != true || shown?.status == .ended {
                    Color.themeBackground
                    if let message = shown?.message {
                        PanelMessage(text: message, failed: shown?.status == .failed)
                    } else {
                        PanelLoading()
                    }
                }
            }
        }
        .background(Color.themeBackground)
    }
}
