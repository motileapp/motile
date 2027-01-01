// The design tokens of the clients. Generated from tokens.json by build.mjs: edit tokens.json and run `pnpm tokens`.
import SwiftUI

extension Theme {
    static let background = tone(0xf6f7f9, 0x0a0b0f)
    static let backgroundAccent = tone(0xe4e6eb, 0x191a1f)
    static let backgroundAccentStronger = tone(0xd9dce3, 0x212329)
    static let backgroundAccentStrongest = tone(0xced2da, 0x2b2c32)
    static let backgroundAccentLarger = tone(0xe8eaee, 0x14151a)
    static let backgroundAccentLargerStronger = tone(0xdfe2e8, 0x191a1f)
    static let inlineCode = tone(0xdee1e7, 0x212329)
    static let backgroundSecondary = tone(0xeaecf0, 0x111217)
    static let backgroundSecondaryAccent = tone(0xdfe2e8, 0x191a1f)
    static let backgroundSecondaryAccentStronger = tone(0xd4d8e0, 0x212227)
    static let bubble = tone(0xeaecf0, 0x16171c)
    static let bubbleAccent = tone(0xdfe2e8, 0x1e1f24)
    static let bubbleAccentStronger = tone(0xd4d8e0, 0x26272c)
    static let bubbleAccentStrongest = tone(0xc9ced8, 0x2e2f34)
    static let checkerLight = tone(0xf6f7f9, 0xf6f7f9)
    static let checkerLightAlternate = tone(0xe2e3e5, 0xe2e3e5)
    static let checkerDark = tone(0x191a1e, 0x191a1e)
    static let checkerDarkAlternate = tone(0x0a0b0f, 0x0a0b0f)
    static let checkerLightFrame = tone(0xadb1bc, 0xadb1bc)
    static let checkerDarkFrame = tone(0x4a4e5a, 0x4a4e5a)
    static let card = tone(0xffffff, 0x15161b)
    static let cardAccent = tone(0xe6e8ec, 0x1e1f26)
    static let popover = tone(0xffffff, 0x191a1f)
    static let popoverAccent = tone(0xeaecf0, 0x212329)
    static let popoverAccentStronger = tone(0xdfe2e8, 0x2b2c32)
    static let overlayButton = tone(0xf6f7f9, 0x191a1f)
    static let overlayButtonAccent = tone(0xe4e6eb, 0x2b2c32)
    static let foreground = tone(0x22242b, 0xd0d2d9)
    static let emphasizedForeground = tone(0x000000, 0xffffff)
    static let mutedForeground = tone(0x606470, 0x9a9eab)
    static let mutedStrongerForeground = tone(0x8e919d, 0x646875)
    static let mutedStrongestForeground = tone(0xadb1bc, 0x4a4e5a)
    static let mutedStrongestPlusForeground = tone(0xd0d3da, 0x3b3e49)
    static let primary = tone(0x2a5bd7, 0x4f7cff)
    static let primaryForeground = tone(0xffffff, 0xffffff)
    static let destructive = tone(0xc62828, 0xdf6c6a)
    static let destructiveForeground = tone(0xffffff, 0xffffff)
    static let success = tone(0x047857, 0x41b76f)
    static let successForeground = tone(0xffffff, 0xffffff)
    static let warning = tone(0xc74f0a, 0xe98538)
    static let warningForeground = tone(0xffffff, 0xffffff)
    static let botBrown = tone(0x8b6038, 0xc8a27a)
    static let botRed = tone(0xbc3c3c, 0xff7a7a)
    static let botOrange = tone(0xab4f12, 0xff9f5a)
    static let botAmber = tone(0x896306, 0xffc857)
    static let botGreen = tone(0x167946, 0x75ffb3)
    static let botTeal = tone(0x007688, 0x0bdee4)
    static let botBlue = tone(0x2a65ce, 0x6fa8ff)
    static let botPurple = tone(0x7a4ed3, 0xb48cff)
    static let botPink = tone(0xb7367e, 0xff85c8)
    static let botGray = tone(0x676976, 0xa0a0a8)
    static let pending = tone(0x947100, 0xd3b142)
    static let pendingForeground = tone(0xffffff, 0xffffff)
    static let process = tone(0x0284c7, 0x2aa9e5)
    static let processForeground = tone(0xffffff, 0xffffff)
    static let merged = tone(0x8250df, 0xb480ff)
    static let mergedForeground = tone(0xffffff, 0xffffff)
    static let pink = tone(0xb7377c, 0xf28cc0)
    static let skill = tone(0x47730d, 0xa3e635)
    static let highlighter = tone(0x3bb071, 0x7df0a0)
    static let findMatch = tone(0xfbe5a0, 0x584816)
    static let findCurrent = tone(0xf0ad3a, 0xe8a23c)
    static let findCurrentForeground = tone(0x22242b, 0x17140c)
    static let border = tone(0xe2e3e5, 0x191a1e)
    static let borderCard = tone(0xe9ebf0, 0x1e1f25)
    static let borderBubble = tone(0xced2da, 0x2b2c32)
    static let borderInput = tone(0xeaecf0, 0x1a1b21)
    static let borderPopover = tone(0xe6e8eb, 0x222228)
    static let borderOverlayButton = tone(0xd9dce5, 0x2b2c32)
    static let input = tone(0xe8eaee, 0x14151a)
    static let segment = tone(0xeaecf0, 0x0a0b0f)
    static let segmentAccent = tone(0xdfe2e8, 0x14151a)
    static let segmentSelected = tone(0xffffff, 0x212329)
    static let composer = tone(0xffffff, 0x111217)
    static let composerAccentWeaker = tone(0xededee, 0x191a1f)
    static let composerAccent = tone(0xddddde, 0x202126)
    static let composerAccentStronger = tone(0xd5d5d7, 0x27282e)
    static let glassAccentWeaker = tone(0xededee, 0x212328)
    static let glassAccent = tone(0xddddde, 0x282a2f)
    static let glassAccentStronger = tone(0xd5d5d7, 0x2f3137)
    static let glass = tone(0xffffff, 0x0a0b0f)
    static let accentWithOpacity = tone(0x22242b, 0xd0d2d9)
    static let accentTinted = tone(0x22242b, 0xd0d2d9)
    static let borderComposer = tone(0xeaecf0, 0x1a1b21)
    static let borderComposerStronger = tone(0xdfe2e8, 0x26272d)
    static let borderComposerStrongest = tone(0xd3d7df, 0x32333a)
    static let borderAccent = tone(0xd9dce5, 0x25262c)
    static let canvasDot = tone(0xd3d6dd, 0x25272e)
    static let ring = tone(0x22242b, 0xd0d2d9)
    static let overlay = tone(0x000000, 0x000000)
    static let shadow = tone(0x000000, 0x000000)
    static let chart1 = tone(0x2a5bd7, 0x4f7cff)
    static let chart2 = tone(0x0d9488, 0x13a597)
    static let chart3 = tone(0xd97706, 0xd08c0e)
    static let chart4 = tone(0xdb2777, 0xec4899)
    static let chart5 = tone(0x7c3aed, 0x9a7cf2)
    static let chart6 = tone(0x4d7c0f, 0x6fae17)
    static let mapLand = tone(0xeef0f3, 0x18191e)
    static let mapGreen = tone(0xbce9b0, 0x1f2b22)
    static let mapPark = tone(0xb7e7aa, 0x20301f)
    static let mapCampus = tone(0xede8d7, 0x26241f)
    static let mapWater = tone(0xa2dff5, 0x1d3540)
    static let mapWaterway = tone(0x91d6ef, 0x23414d)
    static let mapBuilding = tone(0xe3e6eb, 0x24252b)
    static let mapStreet = tone(0xcdd1d9, 0x34363d)
    static let mapRoad = tone(0xb1b9c8, 0x4a4e57)
    static let mapFerry = tone(0x89cfe9, 0x2b5566)
    static let markupRed = tone(0xff3b30, 0xff3b30)
    static let markupYellow = tone(0xffcc00, 0xffcc00)
    static let markupGreen = tone(0x30d158, 0x30d158)
    static let markupBlue = tone(0x0a84ff, 0x0a84ff)
    static let markupWhite = tone(0xffffff, 0xffffff)
    static let markupInk = tone(0x1c1d22, 0x1c1d22)
    static let claude = tone(0xd97757, 0xd97757)
    static let openai = tone(0x22242b, 0xd0d2d9)
    static let opencode = tone(0x22242b, 0xd0d2d9)
    static let antigravity = tone(0x3186ff, 0x3186ff)
    static let antigravityYellow = tone(0xffe432, 0xffe432)
    static let antigravityLemon = tone(0xffee48, 0xffee48)
    static let antigravityAmber = tone(0xfbbc04, 0xfbbc04)
    static let antigravityRed = tone(0xfc413d, 0xfc413d)
    static let antigravityGreen = tone(0x00b95c, 0x00b95c)
    static let antigravityPeriwinkle = tone(0x749bff, 0x749bff)
    static let googleBlue = tone(0x4285f4, 0x4285f4)
    static let googleRed = tone(0xea4335, 0xea4335)
    static let googleYellow = tone(0xfbbc05, 0xfbbc05)
    static let googleGreen = tone(0x34a853, 0x34a853)
    static let linear = tone(0x22242b, 0xd0d2d9)
    static let windowClose = tone(0xff5f57, 0xff5f57)
    static let windowMinimize = tone(0xfebc2e, 0xfebc2e)
    static let windowZoom = tone(0x28c840, 0x28c840)
    static let syntaxComment = tone(0x6e7781, 0x8b949e)
    static let syntaxKeyword = tone(0xcf222e, 0xff7b72)
    static let syntaxString = tone(0x0a3069, 0xa5d6ff)
    static let syntaxConstant = tone(0x0550ae, 0x79c0ff)
    static let syntaxFunction = tone(0x8250df, 0xd2a8ff)
    static let syntaxType = tone(0x953800, 0xffa657)
    static let syntaxTag = tone(0x116329, 0x7ee787)
    static let terminalBlack = tone(0x24292f, 0x484f58)
    static let terminalRed = tone(0xcf222e, 0xff7b72)
    static let terminalGreen = tone(0x116329, 0x3fb950)
    static let terminalYellow = tone(0x4d2d00, 0xd29922)
    static let terminalBlue = tone(0x0969da, 0x58a6ff)
    static let terminalMagenta = tone(0x8250df, 0xbc8cff)
    static let terminalCyan = tone(0x1b7c83, 0x39c5cf)
    static let terminalWhite = tone(0x6e7781, 0xb1bac4)
    static let terminalBrightBlack = tone(0x57606a, 0x6e7681)
    static let terminalBrightRed = tone(0xa40e26, 0xffa198)
    static let terminalBrightGreen = tone(0x1a7f37, 0x56d364)
    static let terminalBrightYellow = tone(0x633c01, 0xe3b341)
    static let terminalBrightBlue = tone(0x218bff, 0x79c0ff)
    static let terminalBrightMagenta = tone(0xa475f9, 0xd2a8ff)
    static let terminalBrightCyan = tone(0x3192aa, 0x56d4dd)
    static let terminalBrightWhite = tone(0x8c959f, 0xffffff)
    static let terminalSelection = tone(0xc8d7f5, 0x264f78)
}

extension Theme {
    /// The colour of a token by its name in tokens.json, as OpenUI's scenes and trees name them.
    static func named(_ name: String) -> PlatformColor? {
        switch name {
        case "background": background
        case "background-accent": backgroundAccent
        case "background-accent-stronger": backgroundAccentStronger
        case "background-accent-strongest": backgroundAccentStrongest
        case "background-accent-larger": backgroundAccentLarger
        case "background-accent-larger-stronger": backgroundAccentLargerStronger
        case "inline-code": inlineCode
        case "background-secondary": backgroundSecondary
        case "background-secondary-accent": backgroundSecondaryAccent
        case "background-secondary-accent-stronger": backgroundSecondaryAccentStronger
        case "bubble": bubble
        case "bubble-accent": bubbleAccent
        case "bubble-accent-stronger": bubbleAccentStronger
        case "bubble-accent-strongest": bubbleAccentStrongest
        case "checker-light": checkerLight
        case "checker-light-alternate": checkerLightAlternate
        case "checker-dark": checkerDark
        case "checker-dark-alternate": checkerDarkAlternate
        case "checker-light-frame": checkerLightFrame
        case "checker-dark-frame": checkerDarkFrame
        case "card": card
        case "card-accent": cardAccent
        case "popover": popover
        case "popover-accent": popoverAccent
        case "popover-accent-stronger": popoverAccentStronger
        case "overlay-button": overlayButton
        case "overlay-button-accent": overlayButtonAccent
        case "foreground": foreground
        case "emphasized-foreground": emphasizedForeground
        case "muted-foreground": mutedForeground
        case "muted-stronger-foreground": mutedStrongerForeground
        case "muted-strongest-foreground": mutedStrongestForeground
        case "muted-strongest-plus-foreground": mutedStrongestPlusForeground
        case "primary": primary
        case "primary-foreground": primaryForeground
        case "destructive": destructive
        case "destructive-foreground": destructiveForeground
        case "success": success
        case "success-foreground": successForeground
        case "warning": warning
        case "warning-foreground": warningForeground
        case "bot-brown": botBrown
        case "bot-red": botRed
        case "bot-orange": botOrange
        case "bot-amber": botAmber
        case "bot-green": botGreen
        case "bot-teal": botTeal
        case "bot-blue": botBlue
        case "bot-purple": botPurple
        case "bot-pink": botPink
        case "bot-gray": botGray
        case "pending": pending
        case "pending-foreground": pendingForeground
        case "process": process
        case "process-foreground": processForeground
        case "merged": merged
        case "merged-foreground": mergedForeground
        case "pink": pink
        case "skill": skill
        case "highlighter": highlighter
        case "find-match": findMatch
        case "find-current": findCurrent
        case "find-current-foreground": findCurrentForeground
        case "border": border
        case "border-card": borderCard
        case "border-bubble": borderBubble
        case "border-input": borderInput
        case "border-popover": borderPopover
        case "border-overlay-button": borderOverlayButton
        case "input": input
        case "segment": segment
        case "segment-accent": segmentAccent
        case "segment-selected": segmentSelected
        case "composer": composer
        case "composer-accent-weaker": composerAccentWeaker
        case "composer-accent": composerAccent
        case "composer-accent-stronger": composerAccentStronger
        case "glass-accent-weaker": glassAccentWeaker
        case "glass-accent": glassAccent
        case "glass-accent-stronger": glassAccentStronger
        case "glass": glass
        case "accent-with-opacity": accentWithOpacity
        case "accent-tinted": accentTinted
        case "border-composer": borderComposer
        case "border-composer-stronger": borderComposerStronger
        case "border-composer-strongest": borderComposerStrongest
        case "border-accent": borderAccent
        case "canvas-dot": canvasDot
        case "ring": ring
        case "overlay": overlay
        case "shadow": shadow
        case "chart-1": chart1
        case "chart-2": chart2
        case "chart-3": chart3
        case "chart-4": chart4
        case "chart-5": chart5
        case "chart-6": chart6
        case "map-land": mapLand
        case "map-green": mapGreen
        case "map-park": mapPark
        case "map-campus": mapCampus
        case "map-water": mapWater
        case "map-waterway": mapWaterway
        case "map-building": mapBuilding
        case "map-street": mapStreet
        case "map-road": mapRoad
        case "map-ferry": mapFerry
        case "markup-red": markupRed
        case "markup-yellow": markupYellow
        case "markup-green": markupGreen
        case "markup-blue": markupBlue
        case "markup-white": markupWhite
        case "markup-ink": markupInk
        case "claude": claude
        case "openai": openai
        case "opencode": opencode
        case "antigravity": antigravity
        case "antigravity-yellow": antigravityYellow
        case "antigravity-lemon": antigravityLemon
        case "antigravity-amber": antigravityAmber
        case "antigravity-red": antigravityRed
        case "antigravity-green": antigravityGreen
        case "antigravity-periwinkle": antigravityPeriwinkle
        case "google-blue": googleBlue
        case "google-red": googleRed
        case "google-yellow": googleYellow
        case "google-green": googleGreen
        case "linear": linear
        case "window-close": windowClose
        case "window-minimize": windowMinimize
        case "window-zoom": windowZoom
        case "syntax-comment": syntaxComment
        case "syntax-keyword": syntaxKeyword
        case "syntax-string": syntaxString
        case "syntax-constant": syntaxConstant
        case "syntax-function": syntaxFunction
        case "syntax-type": syntaxType
        case "syntax-tag": syntaxTag
        case "terminal-black": terminalBlack
        case "terminal-red": terminalRed
        case "terminal-green": terminalGreen
        case "terminal-yellow": terminalYellow
        case "terminal-blue": terminalBlue
        case "terminal-magenta": terminalMagenta
        case "terminal-cyan": terminalCyan
        case "terminal-white": terminalWhite
        case "terminal-bright-black": terminalBrightBlack
        case "terminal-bright-red": terminalBrightRed
        case "terminal-bright-green": terminalBrightGreen
        case "terminal-bright-yellow": terminalBrightYellow
        case "terminal-bright-blue": terminalBrightBlue
        case "terminal-bright-magenta": terminalBrightMagenta
        case "terminal-bright-cyan": terminalBrightCyan
        case "terminal-bright-white": terminalBrightWhite
        case "terminal-selection": terminalSelection
        default: nil
        }
    }
}

extension Color {
    static let themeBackground = Color(platform: Theme.background)
    static let themeBackgroundAccent = Color(platform: Theme.backgroundAccent)
    static let themeBackgroundAccentStronger = Color(platform: Theme.backgroundAccentStronger)
    static let themeBackgroundAccentStrongest = Color(platform: Theme.backgroundAccentStrongest)
    static let themeBackgroundAccentLarger = Color(platform: Theme.backgroundAccentLarger)
    static let themeBackgroundAccentLargerStronger = Color(platform: Theme.backgroundAccentLargerStronger)
    static let themeInlineCode = Color(platform: Theme.inlineCode)
    static let themeBackgroundSecondary = Color(platform: Theme.backgroundSecondary)
    static let themeBackgroundSecondaryAccent = Color(platform: Theme.backgroundSecondaryAccent)
    static let themeBackgroundSecondaryAccentStronger = Color(platform: Theme.backgroundSecondaryAccentStronger)
    static let themeBubble = Color(platform: Theme.bubble)
    static let themeBubbleAccent = Color(platform: Theme.bubbleAccent)
    static let themeBubbleAccentStronger = Color(platform: Theme.bubbleAccentStronger)
    static let themeBubbleAccentStrongest = Color(platform: Theme.bubbleAccentStrongest)
    static let themeCheckerLight = Color(platform: Theme.checkerLight)
    static let themeCheckerLightAlternate = Color(platform: Theme.checkerLightAlternate)
    static let themeCheckerDark = Color(platform: Theme.checkerDark)
    static let themeCheckerDarkAlternate = Color(platform: Theme.checkerDarkAlternate)
    static let themeCheckerLightFrame = Color(platform: Theme.checkerLightFrame)
    static let themeCheckerDarkFrame = Color(platform: Theme.checkerDarkFrame)
    static let themeCard = Color(platform: Theme.card)
    static let themeCardAccent = Color(platform: Theme.cardAccent)
    static let themePopover = Color(platform: Theme.popover)
    static let themePopoverAccent = Color(platform: Theme.popoverAccent)
    static let themePopoverAccentStronger = Color(platform: Theme.popoverAccentStronger)
    static let themeOverlayButton = Color(platform: Theme.overlayButton)
    static let themeOverlayButtonAccent = Color(platform: Theme.overlayButtonAccent)
    static let themeForeground = Color(platform: Theme.foreground)
    static let themeEmphasizedForeground = Color(platform: Theme.emphasizedForeground)
    static let themeMutedForeground = Color(platform: Theme.mutedForeground)
    static let themeMutedStrongerForeground = Color(platform: Theme.mutedStrongerForeground)
    static let themeMutedStrongestForeground = Color(platform: Theme.mutedStrongestForeground)
    static let themeMutedStrongestPlusForeground = Color(platform: Theme.mutedStrongestPlusForeground)
    static let themePrimary = Color(platform: Theme.primary)
    static let themePrimaryForeground = Color(platform: Theme.primaryForeground)
    static let themeDestructive = Color(platform: Theme.destructive)
    static let themeDestructiveForeground = Color(platform: Theme.destructiveForeground)
    static let themeSuccess = Color(platform: Theme.success)
    static let themeSuccessForeground = Color(platform: Theme.successForeground)
    static let themeWarning = Color(platform: Theme.warning)
    static let themeWarningForeground = Color(platform: Theme.warningForeground)
    static let themeBotBrown = Color(platform: Theme.botBrown)
    static let themeBotRed = Color(platform: Theme.botRed)
    static let themeBotOrange = Color(platform: Theme.botOrange)
    static let themeBotAmber = Color(platform: Theme.botAmber)
    static let themeBotGreen = Color(platform: Theme.botGreen)
    static let themeBotTeal = Color(platform: Theme.botTeal)
    static let themeBotBlue = Color(platform: Theme.botBlue)
    static let themeBotPurple = Color(platform: Theme.botPurple)
    static let themeBotPink = Color(platform: Theme.botPink)
    static let themeBotGray = Color(platform: Theme.botGray)
    static let themePending = Color(platform: Theme.pending)
    static let themePendingForeground = Color(platform: Theme.pendingForeground)
    static let themeProcess = Color(platform: Theme.process)
    static let themeProcessForeground = Color(platform: Theme.processForeground)
    static let themeMerged = Color(platform: Theme.merged)
    static let themeMergedForeground = Color(platform: Theme.mergedForeground)
    static let themePink = Color(platform: Theme.pink)
    static let themeSkill = Color(platform: Theme.skill)
    static let themeHighlighter = Color(platform: Theme.highlighter)
    static let themeFindMatch = Color(platform: Theme.findMatch)
    static let themeFindCurrent = Color(platform: Theme.findCurrent)
    static let themeFindCurrentForeground = Color(platform: Theme.findCurrentForeground)
    static let themeBorder = Color(platform: Theme.border)
    static let themeBorderCard = Color(platform: Theme.borderCard)
    static let themeBorderBubble = Color(platform: Theme.borderBubble)
    static let themeBorderInput = Color(platform: Theme.borderInput)
    static let themeBorderPopover = Color(platform: Theme.borderPopover)
    static let themeBorderOverlayButton = Color(platform: Theme.borderOverlayButton)
    static let themeInput = Color(platform: Theme.input)
    static let themeSegment = Color(platform: Theme.segment)
    static let themeSegmentAccent = Color(platform: Theme.segmentAccent)
    static let themeSegmentSelected = Color(platform: Theme.segmentSelected)
    static let themeComposer = Color(platform: Theme.composer)
    static let themeComposerAccentWeaker = Color(platform: Theme.composerAccentWeaker)
    static let themeComposerAccent = Color(platform: Theme.composerAccent)
    static let themeComposerAccentStronger = Color(platform: Theme.composerAccentStronger)
    static let themeGlassAccentWeaker = Color(platform: Theme.glassAccentWeaker)
    static let themeGlassAccent = Color(platform: Theme.glassAccent)
    static let themeGlassAccentStronger = Color(platform: Theme.glassAccentStronger)
    static let themeGlass = Color(platform: Theme.glass)
    static let themeAccentWithOpacity = Color(platform: Theme.accentWithOpacity)
    static let themeAccentTinted = Color(platform: Theme.accentTinted)
    static let themeBorderComposer = Color(platform: Theme.borderComposer)
    static let themeBorderComposerStronger = Color(platform: Theme.borderComposerStronger)
    static let themeBorderComposerStrongest = Color(platform: Theme.borderComposerStrongest)
    static let themeBorderAccent = Color(platform: Theme.borderAccent)
    static let themeCanvasDot = Color(platform: Theme.canvasDot)
    static let themeRing = Color(platform: Theme.ring)
    static let themeOverlay = Color(platform: Theme.overlay)
    static let themeShadow = Color(platform: Theme.shadow)
    static let themeChart1 = Color(platform: Theme.chart1)
    static let themeChart2 = Color(platform: Theme.chart2)
    static let themeChart3 = Color(platform: Theme.chart3)
    static let themeChart4 = Color(platform: Theme.chart4)
    static let themeChart5 = Color(platform: Theme.chart5)
    static let themeChart6 = Color(platform: Theme.chart6)
    static let themeMapLand = Color(platform: Theme.mapLand)
    static let themeMapGreen = Color(platform: Theme.mapGreen)
    static let themeMapPark = Color(platform: Theme.mapPark)
    static let themeMapCampus = Color(platform: Theme.mapCampus)
    static let themeMapWater = Color(platform: Theme.mapWater)
    static let themeMapWaterway = Color(platform: Theme.mapWaterway)
    static let themeMapBuilding = Color(platform: Theme.mapBuilding)
    static let themeMapStreet = Color(platform: Theme.mapStreet)
    static let themeMapRoad = Color(platform: Theme.mapRoad)
    static let themeMapFerry = Color(platform: Theme.mapFerry)
    static let themeMarkupRed = Color(platform: Theme.markupRed)
    static let themeMarkupYellow = Color(platform: Theme.markupYellow)
    static let themeMarkupGreen = Color(platform: Theme.markupGreen)
    static let themeMarkupBlue = Color(platform: Theme.markupBlue)
    static let themeMarkupWhite = Color(platform: Theme.markupWhite)
    static let themeMarkupInk = Color(platform: Theme.markupInk)
    static let themeClaude = Color(platform: Theme.claude)
    static let themeOpenai = Color(platform: Theme.openai)
    static let themeOpencode = Color(platform: Theme.opencode)
    static let themeAntigravity = Color(platform: Theme.antigravity)
    static let themeAntigravityYellow = Color(platform: Theme.antigravityYellow)
    static let themeAntigravityLemon = Color(platform: Theme.antigravityLemon)
    static let themeAntigravityAmber = Color(platform: Theme.antigravityAmber)
    static let themeAntigravityRed = Color(platform: Theme.antigravityRed)
    static let themeAntigravityGreen = Color(platform: Theme.antigravityGreen)
    static let themeAntigravityPeriwinkle = Color(platform: Theme.antigravityPeriwinkle)
    static let themeGoogleBlue = Color(platform: Theme.googleBlue)
    static let themeGoogleRed = Color(platform: Theme.googleRed)
    static let themeGoogleYellow = Color(platform: Theme.googleYellow)
    static let themeGoogleGreen = Color(platform: Theme.googleGreen)
    static let themeLinear = Color(platform: Theme.linear)
    static let themeWindowClose = Color(platform: Theme.windowClose)
    static let themeWindowMinimize = Color(platform: Theme.windowMinimize)
    static let themeWindowZoom = Color(platform: Theme.windowZoom)
    static let themeSyntaxComment = Color(platform: Theme.syntaxComment)
    static let themeSyntaxKeyword = Color(platform: Theme.syntaxKeyword)
    static let themeSyntaxString = Color(platform: Theme.syntaxString)
    static let themeSyntaxConstant = Color(platform: Theme.syntaxConstant)
    static let themeSyntaxFunction = Color(platform: Theme.syntaxFunction)
    static let themeSyntaxType = Color(platform: Theme.syntaxType)
    static let themeSyntaxTag = Color(platform: Theme.syntaxTag)
    static let themeTerminalBlack = Color(platform: Theme.terminalBlack)
    static let themeTerminalRed = Color(platform: Theme.terminalRed)
    static let themeTerminalGreen = Color(platform: Theme.terminalGreen)
    static let themeTerminalYellow = Color(platform: Theme.terminalYellow)
    static let themeTerminalBlue = Color(platform: Theme.terminalBlue)
    static let themeTerminalMagenta = Color(platform: Theme.terminalMagenta)
    static let themeTerminalCyan = Color(platform: Theme.terminalCyan)
    static let themeTerminalWhite = Color(platform: Theme.terminalWhite)
    static let themeTerminalBrightBlack = Color(platform: Theme.terminalBrightBlack)
    static let themeTerminalBrightRed = Color(platform: Theme.terminalBrightRed)
    static let themeTerminalBrightGreen = Color(platform: Theme.terminalBrightGreen)
    static let themeTerminalBrightYellow = Color(platform: Theme.terminalBrightYellow)
    static let themeTerminalBrightBlue = Color(platform: Theme.terminalBrightBlue)
    static let themeTerminalBrightMagenta = Color(platform: Theme.terminalBrightMagenta)
    static let themeTerminalBrightCyan = Color(platform: Theme.terminalBrightCyan)
    static let themeTerminalBrightWhite = Color(platform: Theme.terminalBrightWhite)
    static let themeTerminalSelection = Color(platform: Theme.terminalSelection)
}

/// How much of a colour shows: every opacity in the clients is one of these.
enum Opacity {
    case overlay, overlayStronger, prose, disabled, lit, litPicture, shadow, shadowStronger, shadowStrongest, colorTint, colorTintStronger, colorTintChart, colorTintChartStronger, colorTintChartStrongest, shimmerBandEdge, shimmerBandMiddle, glow, glowFaint, glowBright, glassTint, accentOpacity, accentTint, chipTint, chipTintLit, chipEdge, highlighter, opencodeFill

    var light: CGFloat {
        switch self {
        case .overlay: 0.5
        case .overlayStronger: 0.75
        case .prose: 0.96
        case .disabled: 0.45
        case .lit: 0.88
        case .litPicture: 0.8
        case .shadow: 0.06
        case .shadowStronger: 0.1
        case .shadowStrongest: 0.24
        case .colorTint: 0.12
        case .colorTintStronger: 0.2
        case .colorTintChart: 0.25
        case .colorTintChartStronger: 0.5
        case .colorTintChartStrongest: 0.7
        case .shimmerBandEdge: 0.12
        case .shimmerBandMiddle: 0.55
        case .glow: 0.4
        case .glowFaint: 0.3
        case .glowBright: 0.5
        case .glassTint: 0.2
        case .accentOpacity: 0.1
        case .accentTint: 0.12
        case .chipTint: 0.05
        case .chipTintLit: 0.12
        case .chipEdge: 0.1
        case .highlighter: 1
        case .opencodeFill: 0.2
        }
    }

    var dark: CGFloat {
        switch self {
        case .overlay: 0.6
        case .overlayStronger: 0.8
        case .prose: 0.9
        case .disabled: 0.45
        case .lit: 0.88
        case .litPicture: 0.7
        case .shadow: 0.3
        case .shadowStronger: 0.6
        case .shadowStrongest: 0.7
        case .colorTint: 0.1
        case .colorTintStronger: 0.16
        case .colorTintChart: 0.2
        case .colorTintChartStronger: 0.45
        case .colorTintChartStrongest: 0.65
        case .shimmerBandEdge: 0.12
        case .shimmerBandMiddle: 0.55
        case .glow: 0.4
        case .glowFaint: 0.3
        case .glowBright: 0.5
        case .glassTint: 0.5
        case .accentOpacity: 0.1
        case .accentTint: 0.08
        case .chipTint: 0.07
        case .chipTintLit: 0.14
        case .chipEdge: 0.1
        case .highlighter: 0.4
        case .opencodeFill: 0.28
        }
    }
}

/// How round corners are: every radius is one of these.
enum Radius {
    static let xs: CGFloat = 4
    static let sm: CGFloat = 6
    static let md: CGFloat = 8
    static let lg: CGFloat = 12
    static let xl: CGFloat = 16
    static let xxl: CGFloat = 24
}

/// How large text is, as on the Mac. Every text in the clients is one of these.
enum TextSize: CGFloat, CaseIterable {
    case xxs = 10
    case xs = 12
    case sm = 13
    case md = 14
    case lg = 16
    case xl = 20
    case xxl = 28
}

/// How large an icon is, of any kind: the side of its square, as on the Mac. Every icon is one
/// of these.
enum IconSize: CGFloat, CaseIterable {
    case xxs = 10
    case xs = 12
    case sm = 14
    case md = 16
    case lg = 18
    case xl = 20
    case xxl = 24
    case display = 32
    case hero = 48
}

/// A shadow's size: how far down it falls and its blur, as CSS gives them.
enum ShadowSize {
    case sm, md, lg, xl

    var down: CGFloat {
        switch self {
        case .sm: 2.5
        case .md: 4
        case .lg: 8
        case .xl: 16
        }
    }

    var blur: CGFloat {
        switch self {
        case .sm: 8
        case .md: 12
        case .lg: 24
        case .xl: 40
        }
    }
}
