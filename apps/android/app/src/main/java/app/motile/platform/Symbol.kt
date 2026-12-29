package app.motile.platform

/**
 * The icons the app draws, from Lucide's font: each is the character it has there, as
 * packages/apple's Symbol.swift lists them. A new one is a case with the character it has in
 * lucide-static's `font/codepoints.json`. The few Lucide doesn't have are drawn by hand in `Icon.kt`.
 */
enum class Symbol(val character: String?) {
    Activity("\uE038"),
    AlarmClock("\uE03A"),
    AlarmClockOff("\uE23B"),
    AppWindow("\uE426"),
    Archive("\uE041"),
    ArchiveRestore("\uE2CD"),
    ArrowDown("\uE042"),
    ArrowLeft("\uE048"),
    ArrowRightLeft("\uE417"),
    ArrowRight("\uE049"),
    ArrowUp("\uE04A"),
    ArrowUpRight("\uE04D"),
    Ban("\uE051"),
    Bell("\uE059"),
    BellOff("\uE05A"),
    Blocks("\uE4FA"),
    BookMarked("\uE3F1"),
    Bot("\uE1BB"),
    /** A bot, as its round face, and bots together, as two of them, which Lucide doesn't have: drawn in `Icon.kt`. Agents keep `Bot`. */
    BotFace(null),
    BotGroup(null),
    BotMessageSquare("\uE5CE"),
    Box("\uE061"),
    Braces("\uE36A"),
    Brain("\uE3C6"),
    Calendar("\uE063"),
    Camera("\uE064"),
    CaseSensitive("\uE3D9"),
    ChartColumn("\uE2A3"),
    Check("\uE06C"),
    ChevronDown("\uE06D"),
    ChevronLeft("\uE06E"),
    ChevronRight("\uE06F"),
    ChevronUp("\uE070"),
    /** Claude's, OpenAI's, Antigravity's, OpenCode's and GitHub's logos, which Lucide doesn't have. */
    Claude(null),
    OpenAI(null),
    Antigravity(null),
    AntigravityMark(null),
    OpenCode(null),
    GitHub(null),
    /** The cloud providers dictation sends to: Simple Icons' (CC0) ElevenLabs, and Lobe Icons' (MIT, LICENSE-lobe-icons) Grok and OpenRouter. */
    Grok(null),
    OpenRouter(null),
    ElevenLabs(null),
    Circle("\uE076"),
    CircleAlert("\uE077"),
    CircleArrowDown("\uE078"),
    CircleCheck("\uE226"),
    CircleDashed("\uE4B0"),
    CircleDollarSign("\uE47D"),
    CircleDot("\uE345"),
    CircleDotDashed("\uE4B1"),
    CirclePlay("\uE080"),
    CircleQuestionMark("\uE082"),
    CircleStop("\uE083"),
    CircleUser("\uE461"),
    CircleX("\uE084"),
    ClipboardList("\uE086"),
    ClipboardPaste("\uE3E8"),
    Clock("\uE087"),
    Cloud("\uE088"),
    CloudDownload("\uE089"),
    CloudUpload("\uE091"),
    Code("\uE093"),
    Coins("\uE097"),
    Command("\uE09A"),
    Container("\uE4D5"),
    Copy("\uE09E"),
    Cpu("\uE0A9"),
    CornerLeftUp("\uE0A4"),
    Diff("\uE30C"),
    Download("\uE0B2"),
    /** The reasoning efforts up to high: a rounded frame filled from the bottom in one, two or three parts, which Lucide doesn't have. */
    EffortLow(null),
    EffortMedium(null),
    EffortHigh(null),
    Ellipsis("\uE0B6"),
    Eye("\uE0BA"),
    EyeOff("\uE0BB"),
    File("\uE0C0"),
    FileText("\uE0CC"),
    FileSearch("\uE0CB"),
    FoldVertical("\uE43C"),
    Flag("\uE0D1"),
    Folder("\uE0D7"),
    FolderGit2("\uE40A"),
    FolderPlus("\uE0D9"),
    Expand("\uE21A"),
    Shrink("\uE220"),
    Gauge("\uE1BF"),
    GitBranch("\uE0E2"),
    GitCommitHorizontal("\uE0E3"),
    GitFork("\uE28D"),
    GitMerge("\uE0E4"),
    GitPullRequest("\uE0E5"),
    GitPullRequestClosed("\uE35A"),
    GitPullRequestCreate("\uE556"),
    GitPullRequestDraft("\uE35B"),
    Globe("\uE0E8"),
    GripVertical("\uE0EB"),
    HardDrive("\uE0ED"),
    Hand("\uE1D7"),
    Highlighter("\uE0F4"),
    Hourglass("\uE296"),
    FileBraces("\uE36B"),
    Image("\uE0F6"),
    Images("\uE5C4"),
    Infinity("\uE1E7"),
    Info("\uE0F9"),
    KeyRound("\uE4A3"),
    Keyboard("\uE284"),
    KeyboardOff("\uE5DE"),
    Laptop("\uE1CD"),
    Layers("\uE529"),
    Group("\uE464"),
    Ungroup("\uE467"),
    LayoutDashboard("\uE1C1"),
    /** The systems' marks, Simple Icons' (CC0), which Lucide doesn't have. */
    Linux(null),
    MacOS(null),
    Ubuntu(null),
    Debian(null),
    Fedora(null),
    CentOS(null),
    RedHat(null),
    RockyLinux(null),
    AlmaLinux(null),
    ArchLinux(null),
    OpenSUSE(null),
    AlpineLinux(null),
    NixOS(null),
    Windows(null),
    /** Linear's logo, which Lucide doesn't have. */
    Linear(null),
    Link("\uE102"),
    Link2("\uE103"),
    List("\uE106"),
    ListChecks("\uE1D0"),
    ListEnd("\uE2DF"),
    ListFilter("\uE460"),
    Loader("\uE109"),
    LocateFixed("\uE1DB"),
    Lock("\uE10B"),
    LockOpen("\uE10C"),
    LogOut("\uE10E"),
    MapPin("\uE111"),
    MemoryStick("\uE445"),
    Maximize2("\uE113"),
    Maximize("\uE112"),
    Menu("\uE115"),
    MessageCircleQuestionMark("\uE568"),
    MessageSquare("\uE117"),
    MessageSquareDashed("\uE40B"),
    MessageSquareText("\uE575"),
    MessagesSquare("\uE40D"),
    Mic("\uE118"),
    Minimize2("\uE11B"),
    /** The machines Lucide doesn't have, stroked as its icons are. */
    MacMini(null),
    MacStudio(null),
    DgxSpark(null),
    Monitor("\uE11D"),
    Moon("\uE11E"),
    MonitorSmartphone("\uE3A2"),
    MousePointer2("\uE1C3"),
    LayoutGrid("\uE0FF"),
    MoveUpRight("\uE493"),
    PanelLeft("\uE12A"),
    PanelRight("\uE431"),
    Palette("\uE1DD"),
    Paperclip("\uE12D"),
    PcCase("\uE446"),
    Pencil("\uE1F9"),
    PictureInPicture2("\uE3AF"),
    PencilLine("\uE4F0"),
    Pin("\uE259"),
    Play("\uE13C"),
    Plug("\uE37F"),
    Plus("\uE13D"),
    Power("\uE140"),
    Quote("\uE239"),
    RadioTower("\uE404"),
    Redo2("\uE2A0"),
    RefreshCw("\uE145"),
    Regex("\uE1FC"),
    Repeat("\uE146"),
    Reply("\uE22A"),
    /** Ricrac's logo, which Lucide doesn't have. */
    Ricrac(null),
    Rocket("\uE286"),
    RotateCcwClock("\uE1F5"),
    RotateCw("\uE149"),
    ScrollText("\uE45F"),
    Scissors("\uE14E"),
    Search("\uE151"),
    SearchCheck("\uE4AA"),
    Server("\uE153"),
    Settings("\uE154"),
    Share("\uE155"),
    Shield("\uE158"),
    ShieldOff("\uE15A"),
    SignalHigh("\uE260"),
    SignalLow("\uE261"),
    SignalMedium("\uE262"),
    SlidersHorizontal("\uE29A"),
    Smartphone("\uE163"),
    SmilePlus("\uE301"),
    Sparkle("\uE47E"),
    Sparkles("\uE412"),
    Square("\uE167"),
    SquareArrowOutUpRight("\uE5A4"),
    SquareCheck("\uE559"),
    SquareDashedMousePointer("\uE509"),
    SquarePen("\uE172"),
    SquarePlus("\uE173"),
    SquareTerminal("\uE20A"),
    Sun("\uE178"),
    SunMoon("\uE2B2"),
    Tablet("\uE17E"),
    Target("\uE180"),
    Terminal("\uE181"),
    TextSearch("\uE5AD"),
    Ticket("\uE20F"),
    Timer("\uE1E0"),
    Trash2("\uE18E"),
    TrendingDown("\uE190"),
    TrendingUp("\uE191"),
    TriangleAlert("\uE193"),
    Undo2("\uE2A1"),
    Unlink("\uE19C"),
    UnfoldVertical("\uE43E"),
    UserRound("\uE468"),
    Users("\uE1A4"),
    Video("\uE1A5"),
    Waypoints("\uE542"),
    WholeWord("\uE3DF"),
    Wrench("\uE1B1"),
    X("\uE1B2"),
    Zap("\uE1B4"),
    ZoomIn("\uE1B6"),
    ZoomOut("\uE1B7"),
    /** An arrow that goes round, which turns in place of the spinner while it waits. */;

    /** An arrow that goes round, which turns in place of the spinner while it waits. */
    val turns: Boolean get() = this == RefreshCw || this == RotateCw

    companion object {
        /** The symbols the core names, by Lucide's names. */
        fun lucide(name: String): Symbol? = when (name) {
            "folder" -> Folder
            "user-round" -> UserRound
            "blocks" -> Blocks
            "box" -> Box
            "bot" -> Bot
            "cpu" -> Cpu
            "server" -> Server
            "message-square" -> MessageSquare
            "message-square-text" -> MessageSquareText
            "messages-square" -> MessagesSquare
            "git-fork" -> GitFork
            "link" -> Link
            "arrow-right" -> ArrowRight
            "arrow-left" -> ArrowLeft
            "arrow-right-left" -> ArrowRightLeft
            "settings" -> Settings
            "link-2" -> Link2
            "unlink" -> Unlink
            "layout-grid" -> LayoutGrid
            "zoom-in" -> ZoomIn
            "zoom-out" -> ZoomOut
            "maximize" -> Maximize
            "scissors" -> Scissors
            "square-dashed-mouse-pointer" -> SquareDashedMousePointer
            "undo-2" -> Undo2
            "redo-2" -> Redo2
            "trash-2" -> Trash2
            "group" -> Group
            "pencil" -> Pencil
            "ungroup" -> Ungroup
            else -> null
        }
    }
}
