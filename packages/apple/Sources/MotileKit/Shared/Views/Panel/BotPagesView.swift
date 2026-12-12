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
                    .padding(.horizontal, 6)
                    .padding(.vertical, 6)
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
            HStack(alignment: .top, spacing: 10) {
                Image(.layoutDashboard, size: .md)
                    .foregroundStyle(Color.themeForeground)
                    .frame(height: scaled(20))
                VStack(alignment: .leading, spacing: 2) {
                    Text(page.title)
                        .font(.ui(.sm, weight: .medium))
                        .foregroundStyle(Color.themeForeground)
                        .frame(minHeight: scaled(20))
                    if !page.description.isEmpty {
                        Text(page.description)
                            .font(.ui(.xs))
                            .foregroundStyle(Color.themeMutedForeground)
                    }
                    Text(page.updatedText)
                        .font(.ui(.xs))
                        .foregroundStyle(Color.themeMutedStrongerForeground)
                }
                .lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 8)
            .padding(panelRowMargin)
        }
        .buttonStyle(.highlight(selected: open, inset: panelRowMargin))
        .accessibilityLabel("\(page.title), \(page.updatedText)")
    }
}
