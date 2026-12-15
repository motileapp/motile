import SwiftUI

/// A bot's pages, the latest changed first; a click opens one.
struct BotPagesSurface: View {
    @Environment(AppStore.self) private var store
    let bot: BotInfo

    var body: some View {
        VStack(spacing: 0) {
            PanelBar {
                Text(bot.pages.count == 1 ? "1 page" : "\(bot.pages.count) pages")
                    .font(.ui(.xs, weight: .medium))
                    .foregroundStyle(Color.themeMutedForeground)
                Spacer(minLength: 4)
            }
            if bot.pages.isEmpty {
                PanelMessage(text: "No pages yet. Ask \(bot.name) to make one, like a dashboard it keeps current.")
            } else {
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(bot.pages) { page in
                            PageRow(page: page, open: store.openPage?.botID == bot.id && store.openPage?.slug == page.slug) {
                                store.openPage(page.slug, of: bot)
                            }
                        }
                    }
                    .padding(6)
                    .padding(.bottom, panelEndRoom - 6)
                }
            }
        }
    }
}

/// A page: its icon, its title, and when it was last updated.
private struct PageRow: View {
    let page: PageInfo
    let open: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            PanelItemRow(
                icon: .layoutDashboard, title: page.title,
                lines: (page.description.isEmpty ? [] : [PanelItemLine(text: page.description)])
                    + [PanelItemLine(text: page.updatedText, color: .themeMutedStrongerForeground)]
            )
        }
        .buttonStyle(.highlight(selected: open, inset: panelRowMargin))
        .accessibilityLabel("\(page.title), \(page.updatedText)")
    }
}
