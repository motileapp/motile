import SwiftUI

/// The face pickers: a row of colours and a row of shapes, alike buttons that light under the pointer
/// and when chosen. The room between two is only seen: a press in it lands on one of them. A
/// phone's narrow screen takes each in two rows.
struct BotFacePicker: View {
    @Environment(AppStore.self) private var store
    @Binding var shape: BotShape
    @Binding var color: BotColor

    #if os(macOS)
    private static let gap: CGFloat = 4
    #else
    private static let gap: CGFloat = 8
    #endif
    /// A colour's circle, as wide as a shape's face looks.
    private static let swatchSide = (ControlSize.regular.height * 0.6).rounded()

    var body: some View {
        VStack(spacing: 12) {
            row(BotColor.allCases, columns: 5) { option, margin in
                ActionButton(
                    "", picture: AnyView(swatch(option.color)), help: option.title, variant: Self.variant(option == color), size: .large,
                    selected: option == color, margin: margin
                ) { color = option }
            }
            row(BotShape.allCases, columns: 5) { option, margin in
                ActionButton(
                    "", picture: AnyView(BotFace(drawing: store.botFaces[option] ?? FaceDrawing(), color: color, size: .xl)),
                    help: option.title, variant: Self.variant(option == shape), size: .large, selected: option == shape, margin: margin
                ) { shape = option }
            }
        }
        .task { store.loadBotFaces() }
    }

    /// The chosen one fills a step above the light the others have under the pointer.
    private static func variant(_ chosen: Bool) -> ButtonVariant { chosen ? .secondary : .ghost }

    private func swatch(_ fill: Color) -> some View {
        Circle()
            .fill(fill)
            .overlay(Circle().strokeBorder(Color.themeBorderAccent, lineWidth: 1))
            .frame(width: Self.swatchSide, height: Self.swatchSide)
    }

    /// The options in a row, each with its half of the room to its neighbours as its own margin.
    private func row<Option: Identifiable, Button: View>(
        _ options: [Option], columns: Int, @ViewBuilder button: @escaping (Option, EdgeInsets) -> Button
    ) -> some View {
        #if os(macOS)
        HStack(spacing: 0) {
            ForEach(Array(options.enumerated()), id: \.element.id) { index, option in
                button(option, .sharing(Self.gap, at: index, of: options.count))
            }
        }
        #else
        let side = ControlSize.large.height + Self.gap
        return LazyVGrid(columns: Array(repeating: GridItem(.fixed(side), spacing: 0), count: columns), spacing: 0) {
            ForEach(options) { option in button(option, .around(Self.gap)) }
        }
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
                            store.setNewBotServer(servers[index].id)
                        }
                    }
                    if let target = store.newBotPickerTarget(new) {
                        ModelPickerField(target: target, size: .large)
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
                Section {
                    if servers.count > 1 {
                        Picker("Server", selection: Binding { new.serverID ?? servers.first?.id ?? "" } set: { store.setNewBotServer($0) }) {
                            ForEach(servers) { Text($0.name).tag($0.id) }
                        }
                    }
                    if let target = store.newBotPickerTarget(new) {
                        ModelSettingsRows(target: target)
                    }
                } header: {
                    Text("Agent")
                }
            }
            .scrollDismissesKeyboard(.interactively)
            .disabled(new.creating)
            .navigationTitle("New Bot")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() }
                ToolbarItem(placement: .confirmationAction) {
                    SheetConfirmButton(help: "Create bot", pending: new.creating) { store.createBot() }
                        .disabled(new.trimmedName.isEmpty || servers.isEmpty)
                }
            }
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
