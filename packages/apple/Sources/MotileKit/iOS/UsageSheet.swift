#if os(iOS)
import SwiftUI

/// What was done, what the agents spent and what is left of their plans, in a sheet: the tabs in
/// the system's tab bar, and the period and the servers counted, once there are several, in the
/// bar's menus, beside the button that reads the page again.
struct UsageSheet: View {
    private static let margin: CGFloat = 16

    @Environment(AppStore.self) private var store
    private var model: UsageModel { store.usage }

    var body: some View {
        TabView(selection: Bindable(model).tab) {
            ForEach(UsageModel.Tab.allCases) { tab in
                Tab(value: tab) {
                    page(tab)
                } label: {
                    Label {
                        Text(tab.label)
                    } icon: {
                        Image(platform: .symbol(tab.symbol, size: .lg))
                    }
                }
            }
        }
        .tint(Color.themeForeground)
        .minimizesOnScroll()
        .onAppear { model.start(store) }
        .presentationSizing(.page)
        .presentationDragIndicator(.visible)
    }

    private func page(_ tab: UsageModel.Tab) -> some View {
        NavigationStack {
            Group {
                if tab == .limits {
                    LimitsListIOS(model: model)
                } else {
                    UsageContent(model: model, shown: tab, margin: Self.margin, top: 12)
                }
            }
            .dropdowns()
            .background(Color.themeBackground.ignoresSafeArea())
            .navigationTitle("Usage")
            .navigationBarTitleDisplayMode(.inline)
            .modifier(UsageSheetBar(model: model, tab: tab))
        }
    }
}

/// The sheet's bar: the period, the servers counted once there are several, and the way to read
/// it again. A modifier of its own, as the servers change every few seconds with their round
/// trips, which then leaves the page under it alone.
private struct UsageSheetBar: ViewModifier {
    @Environment(AppStore.self) private var store
    let model: UsageModel
    let tab: UsageModel.Tab

    private var picksServers: Bool { store.usageServers.count > 1 }

    func body(content: Content) -> some View {
        content
            .serversSubtitle(picksServers ? model.serversLabel(among: store.usageServers) : nil)
            .toolbar {
                GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() }
                GlassToolbarItem(placement: .topBarTrailing) {
                    if tab != .limits { period }
                    if picksServers { servers }
                    RefreshGlassButton(pending: model.refreshing) { model.refresh() }
                }
            }
    }

    private var period: some View {
        Menu {
            Picker("Period", selection: Bindable(model).period) {
                ForEach(UsageModel.Period.allCases) { Text($0.label).tag($0) }
            }
        } label: {
            Image(.calendar, size: .lg)
        }
        .glassSymbolFrame()
        .accessibilityLabel("Period")
        .accessibilityValue(model.period.label)
    }

    /// The servers counted, each checked or not.
    private var servers: some View {
        Menu {
            ForEach(model.serverChecks(among: store.usageServers)) { check in
                Toggle(check.title, isOn: Binding { check.checked } set: { _ in check.toggle() })
            }
        } label: {
            Image(.server, size: .lg)
        }
        .glassSymbolFrame()
        .accessibilityLabel("Servers counted")
    }
}

private extension View {
    @ViewBuilder func minimizesOnScroll() -> some View {
        if #available(iOS 26, *) {
            tabBarMinimizeBehavior(.onScrollDown)
        } else {
            self
        }
    }

    @ViewBuilder func serversSubtitle(_ subtitle: String?) -> some View {
        if #available(iOS 26, *), let subtitle {
            navigationSubtitle(subtitle)
        } else {
            self
        }
    }
}
#endif
