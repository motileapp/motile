import SwiftUI

/// The face pickers: a row of colours and a row of shapes, the chosen one of each marked. A
/// phone's narrow screen takes each in two rows.
struct BotFacePicker: View {
    @Environment(AppStore.self) private var store
    @Binding var shape: BotShape
    @Binding var color: BotColor

    var body: some View {
        VStack(spacing: 12) {
            row(columns: 5) {
                ForEach(BotColor.allCases) { option in
                    Swatch(color: option.color, help: option.title, selected: option == color) { color = option }
                }
            }
            row(columns: 4) {
                ForEach(BotShape.allCases) { option in
                    ActionButton(
                        "", picture: AnyView(BotFace(drawing: store.botFaces[option] ?? FaceDrawing(), color: color, size: .xl)),
                        help: option.title, variant: .ghost, size: .large, selected: option == shape
                    ) { shape = option }
                }
            }
        }
        .task { store.loadBotFaces() }
    }

    private func row<Content: View>(columns: Int, @ViewBuilder _ content: () -> Content) -> some View {
        #if os(macOS)
        HStack(spacing: 4) { content() }
        #else
        LazyVGrid(columns: Array(repeating: GridItem(.fixed(ControlSize.large.height), spacing: 8), count: columns), spacing: 8) { content() }
        #endif
    }
}

#if os(macOS)
/// What the New Bot page holds: the face large, its pickers, its name and its server.
struct NewBotForm: View {
    @Environment(AppStore.self) private var store
    @FocusState private var nameFocused: Bool

    var body: some View {
        if let new = store.newBot {
            VStack(spacing: 24) {
                BotFace(drawing: store.botFaces[new.shape] ?? FaceDrawing(), color: new.color, side: scaled(96))
                    .animation(.snappy, value: new.shape)
                BotFacePicker(shape: binding(\.shape, new), color: binding(\.color, new))
                VStack(spacing: 12) {
                    InputField("Name", text: binding(\.name, new), size: .large, focus: $nameFocused)
                        .onReturn { store.createBot() }
                    let servers = store.botServers
                    if servers.count > 1 {
                        Select(servers.map(\.name), selected: servers.firstIndex { $0.id == new.serverID }, size: .large) { index in
                            store.newBot?.serverID = servers[index].id
                        }
                    }
                }
                ActionButton("Create Bot", variant: .primary, size: .large, pending: new.creating, fills: true) { store.createBot() }
                    .disabled(new.trimmedName.isEmpty || store.botServers.isEmpty)
            }
            .disabled(new.creating)
            .onAppear { nameFocused = true }
        }
    }

    private func binding<Value>(_ path: WritableKeyPath<NewBot, Value>, _ new: NewBot) -> Binding<Value> {
        Binding { store.newBot?[keyPath: path] ?? new[keyPath: path] } set: { store.newBot?[keyPath: path] = $0 }
    }
}

/// The New Bot page, in place of the thread: its form in the middle and the way back in the top bar.
struct NewBotRoute: View {
    @Environment(AppStore.self) private var store
    let titleInset: CGFloat

    var body: some View {
        GeometryReader { window in
            ScrollView {
                NewBotForm()
                    .frame(width: 400)
                    .padding(.vertical, 48)
                    .frame(maxWidth: .infinity, minHeight: window.size.height)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color.themeBackground.ignoresSafeArea().allowsHitTesting(false))
            .overlay(alignment: .topLeading) {
                HStack(spacing: ControlSize.regular.padding) {
                    ActionButton("Back", icon: .arrowLeft, help: "Back to the threads (Esc)", variant: .ghost) { store.newBot = nil }
                        .padding(.horizontal, -ControlSize.regular.padding)
                        .padding(.leading, ControlSize.regular.symbolOutset)
                    Rectangle()
                        .fill(Color.themeBorder)
                        .frame(width: 1, height: 14)
                    Text("New Bot")
                        .font(ControlSize.regular.font)
                }
                .padding(.leading, titleInset)
                .frame(height: window.safeAreaInsets.top)
                .offset(y: -window.safeAreaInsets.top)
            }
        }
    }
}
#endif

#if os(iOS)
/// The New Bot sheet: its face, its name and its server as a grouped list, made with the button under it.
struct NewBotSheet: View {
    @Environment(AppStore.self) private var store
    @FocusState private var nameFocused: Bool

    var body: some View {
        let new = store.newBot ?? NewBot()
        let servers = store.botServers
        NavigationStack {
            SettingsList {
                Section {
                    VStack(spacing: 20) {
                        BotFace(drawing: store.botFaces[new.shape] ?? FaceDrawing(), color: new.color, side: scaled(72))
                            .animation(.snappy, value: new.shape)
                        BotFacePicker(shape: binding(\.shape, new), color: binding(\.color, new))
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 12)
                }
                Section {
                    TextField("Name", text: binding(\.name, new))
                        .focused($nameFocused)
                        .submitLabel(.done)
                        .onSubmit { store.createBot() }
                } header: {
                    Text("Name")
                }
                if servers.count > 1 {
                    Section {
                        Picker("Server", selection: Binding { new.serverID ?? servers.first?.id ?? "" } set: { store.newBot?.serverID = $0 }) {
                            ForEach(servers) { Text($0.name).tag($0.id) }
                        }
                    }
                }
            }
            .scrollDismissesKeyboard(.interactively)
            .disabled(new.creating)
            .navigationTitle("New Bot")
            .navigationBarTitleDisplayMode(.inline)
            .solidBar()
            .toolbar { GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() } }
            .bottomButton("Create Bot", pending: new.creating, disabled: new.trimmedName.isEmpty || servers.isEmpty) { store.createBot() }
            .onAppear { nameFocused = true }
        }
        .presentationDetents([.large])
        .presentationDragIndicator(.visible)
    }

    private func binding<Value>(_ path: WritableKeyPath<NewBot, Value>, _ new: NewBot) -> Binding<Value> {
        Binding { store.newBot?[keyPath: path] ?? new[keyPath: path] } set: { store.newBot?[keyPath: path] = $0 }
    }
}
#endif
