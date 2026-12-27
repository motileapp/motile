import MotileShared
import Foundation

/// The skills that fit the word being typed before the composer's cursor, as the core ranks them,
/// and the word they would replace.
struct SkillMenu: Equatable {
    let typed: String
    let rows: [SkillRow]

    init(json: JSON) {
        typed = json.string("typed")
        rows = json.objects("rows").map(SkillRow.init(json:))
    }
}

struct SkillRow: Equatable, Identifiable {
    let name: String
    let label: String
    let description: String
    /// Where it comes from, and the symbol that says so on its chip: Lucide's name, or `motile`
    /// for Motile's mark.
    let source: String
    let sourceSymbol: String
    let symbol: Symbol
    /// The link of the thread it is, which picking it writes in place of what was typed.
    let link: String?
    /// The model, the server or the bot it is, whose mention picking it writes in place of what
    /// was typed.
    let mention: ChipMention?
    /// The bot it is, whose face it shows.
    let member: GroupFace?

    var id: String { name }

    init(json: JSON) {
        name = json.string("name")
        label = json.string("label")
        description = json.string("description")
        source = json.string("source")
        sourceSymbol = json.string("source_symbol")
        symbol = Symbol(lucide: json.string("symbol")) ?? .box
        link = json.optionalString("link")
        mention = ChipMention(json: json)
        member = json.object("member").map(GroupFace.init(json:))
    }
}

/// Who answers what is typed in a group chat, when a skill it names changes that, or why not every
/// skill it names runs, as the core says it.
struct GroupAnswering: Equatable {
    let text: String
    /// The members it is about, whose faces it shows.
    let bots: [String]
    let warning: Bool

    init(json: JSON) {
        text = json.string("text")
        bots = json.strings("bots")
        warning = json.bool("warning")
    }
}

/// A chip of a text: a skill it starts, where its `$name` is, the side chat command it starts
/// with, a thread it links to, a reply it quotes or answers, a model or a server it names, or a file
/// attached to it that it marks.
struct SkillSpan {
    var range: NSRange
    let label: String
    let kind: SkillChip.Kind
    /// What it stands for in the text.
    let written: String
    /// The address that opens a thread's chip.
    let thread: String?
    /// The file a file's chip opens.
    let file: FileLink?
    /// The reply a quote's or an answer's chip brings into sight.
    let quote: QuoteLink?
    /// The model, the server or the bot the chip names.
    let mention: ChipMention?
    /// The attached file a mark's chip opens.
    let attachment: AttachmentLink?

    /// A link's or a mark's chip, which is one as soon as it is whole.
    var isLink: Bool { kind.isLink || mention?.isLink == true }

    /// The chip of the composer that stands at `range` of its written text.
    init(range: NSRange, chip: SkillChipAttachment) {
        self.range = range
        label = chip.label
        kind = chip.kind
        written = chip.written
        thread = chip.thread
        file = nil
        quote = QuoteLink(written: chip.written)
        mention = chip.mention
        attachment = nil
    }

    init(json: JSON) {
        range = NSRange(location: json.int("start"), length: json.int("len"))
        label = json.string("label")
        let thread = json.object("thread")
        let file = json.object("file")
        self.thread = thread?.string("url")
        self.file = file.map(FileLink.init(json:))
        quote = json.object("quote").flatMap(QuoteLink.init(json:))
        mention = ChipMention(json: json)
        let marked = json.object("attachment")
        attachment = marked.map { AttachmentLink(index: $0.int("index")) }
        if let marked {
            written = marked.string("written")
            kind = SkillChip.Kind(marking: written)
            return
        }
        kind = quote.map { $0.isReply ? .reply : .quote }
            ?? (thread != nil ? .thread : file != nil ? .file : mention?.kind ?? (json.bool("command") ? .command(json.string("name")) : .skill))
        switch kind {
        case .thread: written = thread?.string("written") ?? ""
        case .quote, .reply: written = quote?.written ?? ""
        case .file: written = file?.string("written") ?? ""
        case .model, .server, .member: written = mention?.written ?? ""
        case .command, .fork: written = "/" + json.string("name")
        case .skill, .attachedImage, .attachedVideo, .attachedFile: written = "$" + json.string("name")
        }
    }

    /// Whether what it names is whole in `text`: a link always is, anything else once its word is
    /// finished, by a space or a line after whatever punctuation follows it, or with `atEnd` by the
    /// end of the text.
    func ended(in text: String, atEnd: Bool) -> Bool {
        let text = text as NSString
        let end = NSMaxRange(range)
        guard !isLink, !atEnd, end < text.length else { return isLink || atEnd }
        return text.rangeOfCharacter(from: .whitespacesAndNewlines, range: NSRange(location: end, length: text.length - end)).location != NSNotFound
    }

    /// Whether `text` may have chips: a `$name`, a command it starts with, a thread's link, a
    /// quote's or an answer's, a model's, a server's or a bot's mention, or an attached file's mark.
    static func mayBeIn(_ text: String) -> Bool {
        text.contains("$") || text.contains("@") || text.drop { $0.isWhitespace }.hasPrefix("/") || ThreadLink.mayBeIn(text)
            || QuoteLink.mayBeIn(text) || AttachmentMarks.mayBeIn(text) || text.contains("model:") || text.contains("](motile://server/") || text.contains("](motile://server-group/") || text.contains("](motile://bot/")
    }
}

/// What the composer's text puts in place of the word typed before its cursor: a skill's chip,
/// Motile's own command's, a thread's, a model's or a server's.
struct SkillPick: Equatable {
    let id: Int
    let label: String
    var kind = SkillChip.Kind.skill
    let written: String
    var mention: ChipMention?
}

/// What the composer's text does with skills: says what is typed before its cursor, gives the
/// menu its keys while it is open or asked for, puts in the skill picked, and asks which `$name`s
/// are skills.
struct SkillTyping {
    var takesKeys: () -> Bool
    var pick: SkillPick?
    var typing: (String) -> Void
    var key: (SkillMenuKey) -> Void
    /// The chips of the text, and whether skills still on their way may add to them. With `wait`, once
    /// those came.
    var spans: (_ text: String, _ wait: Bool, @escaping ([SkillSpan], Bool) -> Void) -> Void
    /// The chips of the text known without asking: all when the store read them before it wrote it, else
    /// those of its attached files.
    var known: (String) -> [SkillSpan]?
    /// The composer's text as it is written and the chips it shows of it, for a message sent to
    /// show them at once.
    var shown: (String, [SkillSpan]) -> Void
    /// Files were attached whose marks the text is to put in at its cursor, told once.
    var hasMarks = false
    var takeMarks: () -> [FileMark] = { [] }
    /// The marks of all the files attached, by the names they have now.
    var marks: () -> [FileMark] = { [] }
}

enum SkillMenuKey {
    case up, down, dismiss
    /// Picks the lit skill, once the menu has come; with none to pick, does `orElse`.
    case pick(orElse: (() -> Void)? = nil)
}

extension Symbol {
    /// The symbols the core names, by Lucide's names.
    init?(lucide name: String) {
        switch name {
        case "folder": self = .folder
        case "user-round": self = .userRound
        case "blocks": self = .blocks
        case "box": self = .box
        case "bot": self = .bot
        case "cpu": self = .cpu
        case "server": self = .server
        case "message-square": self = .messageSquare
        case "message-square-text": self = .messageSquareText
        case "messages-square": self = .messagesSquare
        case "git-fork": self = .gitFork
        case "link": self = .link
        case "link-2": self = .link2
        case "unlink": self = .unlink
        case "layout-grid": self = .layoutGrid
        case "zoom-in": self = .zoomIn
        case "zoom-out": self = .zoomOut
        case "maximize": self = .maximize
        case "scissors": self = .scissors
        case "square-dashed-mouse-pointer": self = .squareDashedMousePointer
        case "undo-2": self = .undo2
        case "redo-2": self = .redo2
        case "trash-2": self = .trash2
        case "arrow-right": self = .arrowRight
        case "arrow-left": self = .arrowLeft
        case "arrow-right-left": self = .arrowRightLeft
        case "settings": self = .settings
        case "group": self = .group
        case "ungroup": self = .ungroup
        case "pencil": self = .pencil
        default: return nil
        }
    }
}

extension AppStore {
    /// What the composer's text does with skills. The menu is that of the composer last typed in.
    func skillTyping(_ scope: ComposerScope) -> SkillTyping {
        SkillTyping(
            takesKeys: { [weak self] in self?.skillMenuScope == scope && self?.skillMenuTakesKeys == true },
            pick: skillMenuScope == scope ? skillPick : nil,
            typing: { [weak self] in self?.readSkillMenu(beforeCursor: $0, in: scope) },
            key: { [weak self] key in
                switch key {
                case .up: self?.moveSkillHighlight(by: -1)
                case .down: self?.moveSkillHighlight(by: 1)
                case .pick(let orElse): self?.pickLitSkill(orElse: orElse)
                case .dismiss: self?.dismissSkillMenu()
                }
            },
            spans: { [weak self] text, wait, then in
                guard let self else { return }
                let files = attachmentNames(composerKey(scope))
                readSkillSpans(in: text, files: files, thread: scope == .main ? composerThreadID : nil, wait: wait, then: then)
            },
            known: { [weak self] text in
                guard let self else { return nil }
                if let chippedDraft, chippedDraft.text == text { return chippedDraft.spans }
                return AttachmentMarks.spans(in: text, files: attachmentNames(composerKey(scope)))
            },
            shown: { [weak self] text, spans in
                guard scope == .main else { return }
                self?.shownChips = (text, spans)
            },
            hasMarks: hasAddedMarks(scope),
            takeMarks: { [weak self] in self?.takeAddedMarks(scope) ?? [] },
            marks: { [weak self] in self.map { AttachmentMarks.of($0.attachmentNames($0.composerKey(scope))) } ?? [] }
        )
    }

    /// Where the composer's menu and chips come from: its project, or the open bot's or group's
    /// chat, which has none and offers its bots' skills and what its server reaches.
    private var composerMenuPlace: (server: String, project: String, account: String)? {
        if let project = composerProject, let account = composerAccount { return (project.serverID, project.id, account.id) }
        if let bot = selectedBot { return (bot.serverID, "", "") }
        return selectedGroup.map { ($0.serverID, "", "") }
    }

    /// The thread the main composer writes in: the open thread, or the open bot's or group's chat,
    /// whose bots its menu leaves out and whose members it offers first.
    private var composerThreadID: String? { selectedBot?.chatID ?? selectedGroup?.chatID ?? selectedThread?.id }

    /// The menu is open, or asked for and on its way.
    var skillMenuTakesKeys: Bool { skillMenu != nil || skillMenuAsking }

    /// The composer and its project on its server while it is connected, whose skills its menu
    /// offers. Each composer that opens lists them again.
    func composerSkillsKey(_ scope: ComposerScope) -> String? {
        guard let project = composerProject, server(project.serverID)?.state == .connected else { return nil }
        return "\(project.serverID)#\(project.id)#\(composerKey(scope))"
    }

    /// Has the composer's skills listed before its menu opens, so that it opens with them.
    func prefetchSkills() {
        guard let project = composerProject, server(project.serverID)?.state == .connected else { return }
        core.send("prefetch_skills", ["server_id": project.serverID, "project_id": project.id])
    }

    /// Asks the core which skills fit the word that ends `beforeCursor`, the composer's text up
    /// to its cursor. Only the last answer counts.
    func readSkillMenu(beforeCursor: String, in scope: ComposerScope = .main) {
        guard skillMenuScope == scope || !beforeCursor.isEmpty else { return }
        skillMenuScope = scope
        guard CoreBridge.opensMenu(beforeCursor) else {
            skillMenuDismissed = nil
            return closeSkillMenu()
        }
        guard let place = composerMenuPlace else { return closeSkillMenu() }
        skillMenusAsked += 1
        skillMenuAsking = true
        skillMenuTyped = beforeCursor
        let asked = skillMenusAsked
        var fields: JSON = [
            "server_id": place.server, "project_id": place.project, "account": place.account,
            "before_cursor": String(beforeCursor.suffix(200)),
        ]
        if scope == .main, let thread = composerThreadID { fields["thread_id"] = thread }
        core.send("skill_menu", fields) { [weak self] result in
            guard let self, asked == skillMenusAsked else { return }
            skillMenusAnswered = asked
            skillMenuLoading = false
            skillMenuAsking = false
            let waiting = skillPickWaiting
            skillPickWaiting = nil
            guard case .success(let answer) = result else { return waiting?() ?? () }
            let menu = SkillMenu(json: answer)
            if menu.typed != skillMenuDismissed { skillMenuDismissed = nil }
            skillMenuFitsNothing = menu.rows.isEmpty
            guard !menu.rows.isEmpty, skillMenuDismissed == nil else {
                skillMenu = nil
                return waiting?() ?? ()
            }
            if menu.rows.map(\.name) != skillMenu?.rows.map(\.name) { skillHighlight.key(litRow(in: menu)) }
            skillMenu = menu
            if waiting != nil { pickSkill() }
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.skillMenuPatience) { [weak self] in
            guard let self, asked == skillMenusAsked, skillMenusAnswered < asked, skillMenu == nil, skillMenuDismissed == nil, !skillMenuFitsNothing else { return }
            skillMenuLoading = true
        }
    }

    /// The row `menu` opens lit: the first, or the one lit now when only the skills changed.
    private func litRow(in menu: SkillMenu) -> Int {
        guard let shown = skillMenu, shown.typed == menu.typed, skillHighlight.index > 0,
            shown.rows.indices.contains(skillHighlight.index)
        else { return 0 }
        let lit = shown.rows[skillHighlight.index].name
        return menu.rows.firstIndex { $0.name == lit } ?? 0
    }

    /// How long the menu's skills may take before the menu says they are loading.
    private static let skillMenuPatience: TimeInterval = 0.15

    func closeSkillMenu() {
        skillMenusAsked += 1
        skillMenuTyped = nil
        skillMenu = nil
        skillMenuLoading = false
        skillMenuAsking = false
        skillMenuFitsNothing = false
        skillPickWaiting = nil
    }

    /// Asks for the menu again once the skills of its composer's project changed, while a word is
    /// typed that it offers them for.
    func skillsChanged(serverID: String, projectID: String) {
        guard let typed = skillMenuTyped else { return }
        let ours = if let project = composerProject {
            project.serverID == serverID && project.id == projectID
        } else {
            selectedChat && projectID.hasPrefix("bot:")
        }
        guard ours else { return }
        readSkillMenu(beforeCursor: typed, in: skillMenuScope)
    }

    /// Leaves the menu closed until something else is typed.
    func dismissSkillMenu() {
        skillMenuDismissed = skillMenu?.typed
        closeSkillMenu()
    }

    func moveSkillHighlight(by step: Int) {
        guard let count = skillMenu?.rows.count, count > 0 else { return }
        skillHighlight.key((skillHighlight.index + step + count) % count)
    }

    /// Puts the lit skill in place of the word typed, once the menu has come when it is still on
    /// its way. With no skill to put in, does `orElse`.
    func pickLitSkill(orElse: (() -> Void)?) {
        guard skillMenu == nil else { return pickSkill() }
        guard skillMenuAsking else { return orElse?() ?? () }
        skillPickWaiting = orElse ?? {}
    }

    /// Puts the skill, or the lit one, in place of the word typed.
    func pickSkill(_ row: SkillRow? = nil) {
        guard let menu = skillMenu, let row = row ?? (menu.rows.indices.contains(skillHighlight.index) ? menu.rows[skillHighlight.index] : nil) else { return }
        let id = (skillPick?.id ?? 0) + 1
        skillPick = switch (row.mention, row.link, row.source == "Motile") {
        case (let mention?, _, _): SkillPick(id: id, label: row.label, kind: mention.kind, written: mention.written, mention: mention)
        case (nil, let link?, _): SkillPick(id: id, label: row.label, kind: .thread, written: link)
        case (nil, nil, true): SkillPick(id: id, label: row.label, kind: .command(row.name), written: "/" + row.name)
        case (nil, nil, false): SkillPick(id: id, label: row.label, kind: .skill, written: "$" + row.name)
        }
        closeSkillMenu()
    }

    /// The skills of the composer's agent that `text` names by their `$name`s, its marks of the `files`
    /// attached, and in a `thread` that can have side chats the side chat command it starts with. Answers at once, and says
    /// whether skills never heard yet were left out, which with `wait` it waits for.
    func readSkillSpans(in text: String, files: [String] = [], thread: String? = nil, wait: Bool = false, then: @escaping ([SkillSpan], Bool) -> Void) {
        guard SkillSpan.mayBeIn(text), let place = composerMenuPlace else { return then([], false) }
        var fields: JSON = ["server_id": place.server, "project_id": place.project, "account": place.account, "text": text, "wait": wait, "attachments": files]
        if let thread { fields["thread_id"] = thread }
        core.send("skill_chips", fields) { result in
            guard case .success(let answer) = result else { return then([], false) }
            then(answer.objects("chips").map(SkillSpan.init(json:)), answer.bool("waiting"))
        }
    }

    /// Asks who answers the open group chat's draft, as it is written, with its chips' `$name`s.
    func readAnswering() {
        let text = draft(.main)
        guard let group = selectedGroup, text.contains("$") else { return composerAnswering = nil }
        let fields: JSON = ["server_id": group.serverID, "project_id": "", "account": "", "text": text, "thread_id": group.chatID, "wait": true]
        core.send("skill_chips", fields) { [weak self] result in
            guard let self, case .success(let answer) = result, selectedGroup?.id == group.id, draft(.main) == text else { return }
            composerAnswering = answer.object("answering").map(GroupAnswering.init(json:))
        }
    }

    /// The chips the composer shows of `draft`, where they are in `text`, what is sent of it.
    func shownSpans(of text: String, in draft: String) -> [SkillSpan]? {
        guard let shown = shownChips, shown.text == draft, let found = draft.range(of: text) else { return nil }
        let lead = NSRange(found, in: draft).location
        return shown.spans.map { span in
            var span = span
            span.range.location -= lead
            return span
        }
    }
}
