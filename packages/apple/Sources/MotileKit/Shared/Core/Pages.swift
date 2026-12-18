import Foundation

/// A page a bot keeps: a program of its own, shown apart from its chat.
struct PageInfo: Equatable, Identifiable {
    let id: String
    let slug: String
    let title: String
    let description: String
    let version: Int
    /// "Updated 14:04 by Nightly CI sweep".
    let updatedText: String

    init(json: JSON) {
        id = json.string("id")
        slug = json.string("slug")
        title = json.string("title")
        description = json.string("description")
        version = json.int("version")
        updatedText = json.string("updated_text")
    }
}

/// A page a reply saved, as its card in the chat.
struct PageCard {
    let slug: String
    let title: String
    /// What the page is for, or when it was updated.
    let text: String
    /// The member of a group chat that saved it, whose page it is.
    var botID: String?
}

/// The bot's page that is open. Its program is a transcript of one row, the core's `page` row of
/// the bot's chat, so that it runs, changes and is drawn as a program in the chat is.
@Observable
final class OpenPage {
    let botID: String
    let serverID: String
    let slug: String
    /// Until the core sends it.
    private(set) var page: PageInfo?
    @ObservationIgnored let transcript = TranscriptModel()
    @ObservationIgnored private(set) var rowID = ""

    init(botID: String, serverID: String, slug: String) {
        self.botID = botID
        self.serverID = serverID
        self.slug = slug
    }

    fileprivate func show(page: PageInfo, row: RowModel, chatID: String) {
        if self.page != page { self.page = page }
        if transcript.threadID != chatID { transcript.begin(threadID: chatID, live: true) }
        rowID = row.id
        transcript.apply(reset: true, start: 0, remove: 0, rows: [row], earlier: false)
    }
}

extension AppStore {
    /// Opens the bot's page, which takes the place of whichever of its pages was open.
    func openPage(_ slug: String, of bot: BotInfo) {
        if let open = openPage, open.botID == bot.id, open.slug == slug { return }
        leftPages[bot.id] = nil
        if selectedBot?.id != bot.id { select(.thread(bot.chatID)) }
        if let open = openPage, open.botID != bot.id { core.send("close_page", ["bot_id": open.botID]) }
        openPage = OpenPage(botID: bot.id, serverID: bot.serverID, slug: slug)
        core.send("open_page", ["server_id": bot.serverID, "bot_id": bot.id, "slug": slug])
    }

    /// Opens a page of the chat's bot, or of the group chat's member that saved it, from the
    /// chat, which goes on beside it in the panel.
    func openPage(_ slug: String, ofChat chatID: String?, botID: String? = nil) {
        guard let bot = bot(botID) ?? bot(ofChat: chatID) else { return }
        openPage(slug, of: bot)
        #if os(macOS)
        rightPanel.showChat()
        #endif
    }

    /// Closes the page. The chat the panel showed beside it takes the window back, without the panel.
    func closePage() {
        let chatBeside = shownPage != nil && rightPanel.isOpen && rightPanel.tabs.active == .chat
        endPage()
        if chatBeside { rightPanel.isOpen = false }
    }

    private func endPage() {
        guard let open = openPage else { return }
        openPage = nil
        core.send("close_page", ["bot_id": open.botID])
    }

    /// Closes the page as its bot's chat is left, to open it again when the chat is back.
    func leavePage(_ open: OpenPage) {
        leftPages[open.botID] = open.slug
        endPage()
    }

    /// The open page, while its bot's chat is the open thread.
    var shownPage: OpenPage? {
        guard let open = openPage, selectedBot?.id == open.botID else { return nil }
        return open
    }

    /// Takes the open page's program, off the main thread, and shows it.
    func takePage(_ event: JSON) -> (() -> Void)? {
        let (botID, chatID, rowID) = (event.string("bot_id"), event.string("chat_id"), event.string("row_id"))
        guard let ui = event.object("ui") else { return nil }
        let page = PageInfo(json: event.object("page") ?? [:])
        var json = ui
        json["id"] = rowID
        json["item"] = rowID
        json["kind"] = "ui"
        guard let row = RowModel(json: json, chat: false) else { return nil }
        return { [weak self] in
            guard let open = self?.openPage, open.botID == botID, open.slug == page.slug else { return }
            open.show(page: page, row: row, chatID: chatID)
        }
    }

    func pageGone(botID: String, slug: String, message: String) {
        if leftPages[botID] == slug { leftPages[botID] = nil }
        guard let open = openPage, open.botID == botID, open.slug == slug else { return }
        openPage = nil
        guard !message.isEmpty else { return }
        showNotice(message)
    }
}
