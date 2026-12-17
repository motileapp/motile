import SwiftUI

/// A bot's page: its program, drawn as a program in the chat is, across the room it is given.
struct BotPageContent: View {
    @Environment(AppStore.self) private var store
    let page: OpenPage
    var topInset: CGFloat = 0
    var bottomInset: CGFloat = 0

    var body: some View {
        if page.page == nil {
            Spinner(size: ControlSize.large.symbol)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            TranscriptRepresentable(store: store, page: page, topInset: topInset, bottomInset: bottomInset + TranscriptView.composerGap)
                .id(page.slug)
        }
    }
}

/// The page's title and when it was last updated.
struct BotPageTitle: View {
    let page: OpenPage
    var alignment = HorizontalAlignment.leading

    var body: some View {
        VStack(alignment: alignment, spacing: 1) {
            Text(page.page?.title ?? "")
                .font(.ui(.sm, weight: .medium))
                .foregroundStyle(Color.themeForeground)
            if let updated = page.page?.updatedText, !updated.isEmpty {
                Text(updated)
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
            }
        }
        .lineLimit(1)
    }
}

#if os(macOS)
/// The page over the main area, with the window's top bar over it: the way back to the chat
/// alone, then the page's title.
struct BotPageRoute: View {
    @Environment(AppStore.self) private var store
    let page: OpenPage
    var titleInset: CGFloat

    var body: some View {
        BotPageContent(page: page)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color.themeBackground)
            .overlay(alignment: .topLeading) { topBar }
    }

    private var topBar: some View {
        GeometryReader { proxy in
            HStack(spacing: 10) {
                ActionButton(icon: .x, help: "Close the page", size: ThreadPane.barButtonSize) { store.closePage() }
                    .padding(.leading, ThreadPane.barButtonLead(bar: proxy.safeAreaInsets.top))
                Image(.layoutDashboard, size: .md)
                    .foregroundStyle(Color.themeMutedForeground)
                BotPageTitle(page: page)
                Spacer(minLength: 0)
            }
            .padding(.leading, titleInset)
            .padding(.trailing, 12)
            .frame(maxWidth: .infinity)
            .frame(height: proxy.safeAreaInsets.top)
            .offset(y: -proxy.safeAreaInsets.top)
        }
    }
}
#else
/// The page over the whole screen, which closes back to where it was opened from: the panel's Pages
/// or the chat stay as they were under it. It runs under the top bar and the home indicator, as a
/// thread does.
struct BotPageScreen: View {
    @Environment(AppStore.self) private var store
    let page: OpenPage

    var body: some View {
        NavigationStack {
            GeometryReader { safe in
                BotPageContent(page: page, topInset: safe.safeAreaInsets.top, bottomInset: safe.safeAreaInsets.bottom)
                    .ignoresSafeArea(.all, edges: .vertical)
            }
            .background(Color.themeBackground.ignoresSafeArea())
            .navigationBarTitleDisplayMode(.inline)
            .toolbarBackground(.hidden, for: .navigationBar)
            .toolbar {
                ToolbarItem(placement: .principal) {
                    BotPageTitle(page: page, alignment: .center)
                }
                GlassToolbarItem(placement: .topBarLeading) {
                    Button {
                        store.closePage()
                    } label: {
                        Image(.x, size: .lg)
                    }
                    .accessibilityLabel("Close")
                }
            }
        }
        .expandedPageCover(over: true)
    }
}
#endif
