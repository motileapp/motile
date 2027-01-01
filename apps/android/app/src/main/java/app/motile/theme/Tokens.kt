// The design tokens of the Android app. Generated from tokens.json by build.mjs: edit tokens.json and run `pnpm tokens`.
package app.motile.theme

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp

/** Every colour of the design, in one appearance, in the order of tokens.json: a list, as there are more than a constructor can take. */
class Palette private constructor(colors: List<Color>) {
    val background: Color = colors[0]
    val backgroundAccent: Color = colors[1]
    val backgroundAccentStronger: Color = colors[2]
    val backgroundAccentStrongest: Color = colors[3]
    val backgroundAccentLarger: Color = colors[4]
    val backgroundAccentLargerStronger: Color = colors[5]
    val inlineCode: Color = colors[6]
    val backgroundSecondary: Color = colors[7]
    val backgroundSecondaryAccent: Color = colors[8]
    val backgroundSecondaryAccentStronger: Color = colors[9]
    val bubble: Color = colors[10]
    val bubbleAccent: Color = colors[11]
    val bubbleAccentStronger: Color = colors[12]
    val bubbleAccentStrongest: Color = colors[13]
    val checkerLight: Color = colors[14]
    val checkerLightAlternate: Color = colors[15]
    val checkerDark: Color = colors[16]
    val checkerDarkAlternate: Color = colors[17]
    val checkerLightFrame: Color = colors[18]
    val checkerDarkFrame: Color = colors[19]
    val card: Color = colors[20]
    val cardAccent: Color = colors[21]
    val popover: Color = colors[22]
    val popoverAccent: Color = colors[23]
    val popoverAccentStronger: Color = colors[24]
    val overlayButton: Color = colors[25]
    val overlayButtonAccent: Color = colors[26]
    val foreground: Color = colors[27]
    val emphasizedForeground: Color = colors[28]
    val mutedForeground: Color = colors[29]
    val mutedStrongerForeground: Color = colors[30]
    val mutedStrongestForeground: Color = colors[31]
    val mutedStrongestPlusForeground: Color = colors[32]
    val primary: Color = colors[33]
    val primaryForeground: Color = colors[34]
    val destructive: Color = colors[35]
    val destructiveForeground: Color = colors[36]
    val success: Color = colors[37]
    val successForeground: Color = colors[38]
    val warning: Color = colors[39]
    val warningForeground: Color = colors[40]
    val botBrown: Color = colors[41]
    val botRed: Color = colors[42]
    val botOrange: Color = colors[43]
    val botAmber: Color = colors[44]
    val botGreen: Color = colors[45]
    val botTeal: Color = colors[46]
    val botBlue: Color = colors[47]
    val botPurple: Color = colors[48]
    val botPink: Color = colors[49]
    val botGray: Color = colors[50]
    val pending: Color = colors[51]
    val pendingForeground: Color = colors[52]
    val process: Color = colors[53]
    val processForeground: Color = colors[54]
    val merged: Color = colors[55]
    val mergedForeground: Color = colors[56]
    val pink: Color = colors[57]
    val skill: Color = colors[58]
    val highlighter: Color = colors[59]
    val findMatch: Color = colors[60]
    val findCurrent: Color = colors[61]
    val findCurrentForeground: Color = colors[62]
    val border: Color = colors[63]
    val borderCard: Color = colors[64]
    val borderBubble: Color = colors[65]
    val borderInput: Color = colors[66]
    val borderPopover: Color = colors[67]
    val borderOverlayButton: Color = colors[68]
    val input: Color = colors[69]
    val segment: Color = colors[70]
    val segmentAccent: Color = colors[71]
    val segmentSelected: Color = colors[72]
    val composer: Color = colors[73]
    val composerAccentWeaker: Color = colors[74]
    val composerAccent: Color = colors[75]
    val composerAccentStronger: Color = colors[76]
    val glassAccentWeaker: Color = colors[77]
    val glassAccent: Color = colors[78]
    val glassAccentStronger: Color = colors[79]
    val glass: Color = colors[80]
    val accentWithOpacity: Color = colors[81]
    val accentTinted: Color = colors[82]
    val borderComposer: Color = colors[83]
    val borderComposerStronger: Color = colors[84]
    val borderComposerStrongest: Color = colors[85]
    val borderAccent: Color = colors[86]
    val canvasDot: Color = colors[87]
    val ring: Color = colors[88]
    val overlay: Color = colors[89]
    val shadow: Color = colors[90]
    val chart1: Color = colors[91]
    val chart2: Color = colors[92]
    val chart3: Color = colors[93]
    val chart4: Color = colors[94]
    val chart5: Color = colors[95]
    val chart6: Color = colors[96]
    val mapLand: Color = colors[97]
    val mapGreen: Color = colors[98]
    val mapPark: Color = colors[99]
    val mapCampus: Color = colors[100]
    val mapWater: Color = colors[101]
    val mapWaterway: Color = colors[102]
    val mapBuilding: Color = colors[103]
    val mapStreet: Color = colors[104]
    val mapRoad: Color = colors[105]
    val mapFerry: Color = colors[106]
    val markupRed: Color = colors[107]
    val markupYellow: Color = colors[108]
    val markupGreen: Color = colors[109]
    val markupBlue: Color = colors[110]
    val markupWhite: Color = colors[111]
    val markupInk: Color = colors[112]
    val claude: Color = colors[113]
    val openai: Color = colors[114]
    val opencode: Color = colors[115]
    val antigravity: Color = colors[116]
    val antigravityYellow: Color = colors[117]
    val antigravityLemon: Color = colors[118]
    val antigravityAmber: Color = colors[119]
    val antigravityRed: Color = colors[120]
    val antigravityGreen: Color = colors[121]
    val antigravityPeriwinkle: Color = colors[122]
    val googleBlue: Color = colors[123]
    val googleRed: Color = colors[124]
    val googleYellow: Color = colors[125]
    val googleGreen: Color = colors[126]
    val linear: Color = colors[127]
    val windowClose: Color = colors[128]
    val windowMinimize: Color = colors[129]
    val windowZoom: Color = colors[130]
    val syntaxComment: Color = colors[131]
    val syntaxKeyword: Color = colors[132]
    val syntaxString: Color = colors[133]
    val syntaxConstant: Color = colors[134]
    val syntaxFunction: Color = colors[135]
    val syntaxType: Color = colors[136]
    val syntaxTag: Color = colors[137]
    val terminalBlack: Color = colors[138]
    val terminalRed: Color = colors[139]
    val terminalGreen: Color = colors[140]
    val terminalYellow: Color = colors[141]
    val terminalBlue: Color = colors[142]
    val terminalMagenta: Color = colors[143]
    val terminalCyan: Color = colors[144]
    val terminalWhite: Color = colors[145]
    val terminalBrightBlack: Color = colors[146]
    val terminalBrightRed: Color = colors[147]
    val terminalBrightGreen: Color = colors[148]
    val terminalBrightYellow: Color = colors[149]
    val terminalBrightBlue: Color = colors[150]
    val terminalBrightMagenta: Color = colors[151]
    val terminalBrightCyan: Color = colors[152]
    val terminalBrightWhite: Color = colors[153]
    val terminalSelection: Color = colors[154]

    companion object {
        val light = Palette(
            listOf(
                Color(0xFFF6F7F9),
                Color(0xFFE4E6EB),
                Color(0xFFD9DCE3),
                Color(0xFFCED2DA),
                Color(0xFFE8EAEE),
                Color(0xFFDFE2E8),
                Color(0xFFDEE1E7),
                Color(0xFFEAECF0),
                Color(0xFFDFE2E8),
                Color(0xFFD4D8E0),
                Color(0xFFEAECF0),
                Color(0xFFDFE2E8),
                Color(0xFFD4D8E0),
                Color(0xFFC9CED8),
                Color(0xFFF6F7F9),
                Color(0xFFE2E3E5),
                Color(0xFF191A1E),
                Color(0xFF0A0B0F),
                Color(0xFFADB1BC),
                Color(0xFF4A4E5A),
                Color(0xFFFFFFFF),
                Color(0xFFE6E8EC),
                Color(0xFFFFFFFF),
                Color(0xFFEAECF0),
                Color(0xFFDFE2E8),
                Color(0xFFF6F7F9),
                Color(0xFFE4E6EB),
                Color(0xFF22242B),
                Color(0xFF000000),
                Color(0xFF606470),
                Color(0xFF8E919D),
                Color(0xFFADB1BC),
                Color(0xFFD0D3DA),
                Color(0xFF2A5BD7),
                Color(0xFFFFFFFF),
                Color(0xFFC62828),
                Color(0xFFFFFFFF),
                Color(0xFF047857),
                Color(0xFFFFFFFF),
                Color(0xFFC74F0A),
                Color(0xFFFFFFFF),
                Color(0xFF8B6038),
                Color(0xFFBC3C3C),
                Color(0xFFAB4F12),
                Color(0xFF896306),
                Color(0xFF167946),
                Color(0xFF007688),
                Color(0xFF2A65CE),
                Color(0xFF7A4ED3),
                Color(0xFFB7367E),
                Color(0xFF676976),
                Color(0xFF947100),
                Color(0xFFFFFFFF),
                Color(0xFF0284C7),
                Color(0xFFFFFFFF),
                Color(0xFF8250DF),
                Color(0xFFFFFFFF),
                Color(0xFFB7377C),
                Color(0xFF47730D),
                Color(0xFF3BB071),
                Color(0xFFFBE5A0),
                Color(0xFFF0AD3A),
                Color(0xFF22242B),
                Color(0xFFE2E3E5),
                Color(0xFFE9EBF0),
                Color(0xFFCED2DA),
                Color(0xFFEAECF0),
                Color(0xFFE6E8EB),
                Color(0xFFD9DCE5),
                Color(0xFFE8EAEE),
                Color(0xFFEAECF0),
                Color(0xFFDFE2E8),
                Color(0xFFFFFFFF),
                Color(0xFFFFFFFF),
                Color(0xFFEDEDEE),
                Color(0xFFDDDDDE),
                Color(0xFFD5D5D7),
                Color(0xFFEDEDEE),
                Color(0xFFDDDDDE),
                Color(0xFFD5D5D7),
                Color(0xFFFFFFFF),
                Color(0xFF22242B),
                Color(0xFF22242B),
                Color(0xFFEAECF0),
                Color(0xFFDFE2E8),
                Color(0xFFD3D7DF),
                Color(0xFFD9DCE5),
                Color(0xFFD3D6DD),
                Color(0xFF22242B),
                Color(0xFF000000),
                Color(0xFF000000),
                Color(0xFF2A5BD7),
                Color(0xFF0D9488),
                Color(0xFFD97706),
                Color(0xFFDB2777),
                Color(0xFF7C3AED),
                Color(0xFF4D7C0F),
                Color(0xFFEEF0F3),
                Color(0xFFBCE9B0),
                Color(0xFFB7E7AA),
                Color(0xFFEDE8D7),
                Color(0xFFA2DFF5),
                Color(0xFF91D6EF),
                Color(0xFFE3E6EB),
                Color(0xFFCDD1D9),
                Color(0xFFB1B9C8),
                Color(0xFF89CFE9),
                Color(0xFFFF3B30),
                Color(0xFFFFCC00),
                Color(0xFF30D158),
                Color(0xFF0A84FF),
                Color(0xFFFFFFFF),
                Color(0xFF1C1D22),
                Color(0xFFD97757),
                Color(0xFF22242B),
                Color(0xFF22242B),
                Color(0xFF3186FF),
                Color(0xFFFFE432),
                Color(0xFFFFEE48),
                Color(0xFFFBBC04),
                Color(0xFFFC413D),
                Color(0xFF00B95C),
                Color(0xFF749BFF),
                Color(0xFF4285F4),
                Color(0xFFEA4335),
                Color(0xFFFBBC05),
                Color(0xFF34A853),
                Color(0xFF22242B),
                Color(0xFFFF5F57),
                Color(0xFFFEBC2E),
                Color(0xFF28C840),
                Color(0xFF6E7781),
                Color(0xFFCF222E),
                Color(0xFF0A3069),
                Color(0xFF0550AE),
                Color(0xFF8250DF),
                Color(0xFF953800),
                Color(0xFF116329),
                Color(0xFF24292F),
                Color(0xFFCF222E),
                Color(0xFF116329),
                Color(0xFF4D2D00),
                Color(0xFF0969DA),
                Color(0xFF8250DF),
                Color(0xFF1B7C83),
                Color(0xFF6E7781),
                Color(0xFF57606A),
                Color(0xFFA40E26),
                Color(0xFF1A7F37),
                Color(0xFF633C01),
                Color(0xFF218BFF),
                Color(0xFFA475F9),
                Color(0xFF3192AA),
                Color(0xFF8C959F),
                Color(0xFFC8D7F5),
            ),
        )

        val dark = Palette(
            listOf(
                Color(0xFF0A0B0F),
                Color(0xFF191A1F),
                Color(0xFF212329),
                Color(0xFF2B2C32),
                Color(0xFF14151A),
                Color(0xFF191A1F),
                Color(0xFF212329),
                Color(0xFF111217),
                Color(0xFF191A1F),
                Color(0xFF212227),
                Color(0xFF16171C),
                Color(0xFF1E1F24),
                Color(0xFF26272C),
                Color(0xFF2E2F34),
                Color(0xFFF6F7F9),
                Color(0xFFE2E3E5),
                Color(0xFF191A1E),
                Color(0xFF0A0B0F),
                Color(0xFFADB1BC),
                Color(0xFF4A4E5A),
                Color(0xFF15161B),
                Color(0xFF1E1F26),
                Color(0xFF191A1F),
                Color(0xFF212329),
                Color(0xFF2B2C32),
                Color(0xFF191A1F),
                Color(0xFF2B2C32),
                Color(0xFFD0D2D9),
                Color(0xFFFFFFFF),
                Color(0xFF9A9EAB),
                Color(0xFF646875),
                Color(0xFF4A4E5A),
                Color(0xFF3B3E49),
                Color(0xFF4F7CFF),
                Color(0xFFFFFFFF),
                Color(0xFFDF6C6A),
                Color(0xFFFFFFFF),
                Color(0xFF41B76F),
                Color(0xFFFFFFFF),
                Color(0xFFE98538),
                Color(0xFFFFFFFF),
                Color(0xFFC8A27A),
                Color(0xFFFF7A7A),
                Color(0xFFFF9F5A),
                Color(0xFFFFC857),
                Color(0xFF75FFB3),
                Color(0xFF0BDEE4),
                Color(0xFF6FA8FF),
                Color(0xFFB48CFF),
                Color(0xFFFF85C8),
                Color(0xFFA0A0A8),
                Color(0xFFD3B142),
                Color(0xFFFFFFFF),
                Color(0xFF2AA9E5),
                Color(0xFFFFFFFF),
                Color(0xFFB480FF),
                Color(0xFFFFFFFF),
                Color(0xFFF28CC0),
                Color(0xFFA3E635),
                Color(0xFF7DF0A0),
                Color(0xFF584816),
                Color(0xFFE8A23C),
                Color(0xFF17140C),
                Color(0xFF191A1E),
                Color(0xFF1E1F25),
                Color(0xFF2B2C32),
                Color(0xFF1A1B21),
                Color(0xFF222228),
                Color(0xFF2B2C32),
                Color(0xFF14151A),
                Color(0xFF0A0B0F),
                Color(0xFF14151A),
                Color(0xFF212329),
                Color(0xFF111217),
                Color(0xFF191A1F),
                Color(0xFF202126),
                Color(0xFF27282E),
                Color(0xFF212328),
                Color(0xFF282A2F),
                Color(0xFF2F3137),
                Color(0xFF0A0B0F),
                Color(0xFFD0D2D9),
                Color(0xFFD0D2D9),
                Color(0xFF1A1B21),
                Color(0xFF26272D),
                Color(0xFF32333A),
                Color(0xFF25262C),
                Color(0xFF25272E),
                Color(0xFFD0D2D9),
                Color(0xFF000000),
                Color(0xFF000000),
                Color(0xFF4F7CFF),
                Color(0xFF13A597),
                Color(0xFFD08C0E),
                Color(0xFFEC4899),
                Color(0xFF9A7CF2),
                Color(0xFF6FAE17),
                Color(0xFF18191E),
                Color(0xFF1F2B22),
                Color(0xFF20301F),
                Color(0xFF26241F),
                Color(0xFF1D3540),
                Color(0xFF23414D),
                Color(0xFF24252B),
                Color(0xFF34363D),
                Color(0xFF4A4E57),
                Color(0xFF2B5566),
                Color(0xFFFF3B30),
                Color(0xFFFFCC00),
                Color(0xFF30D158),
                Color(0xFF0A84FF),
                Color(0xFFFFFFFF),
                Color(0xFF1C1D22),
                Color(0xFFD97757),
                Color(0xFFD0D2D9),
                Color(0xFFD0D2D9),
                Color(0xFF3186FF),
                Color(0xFFFFE432),
                Color(0xFFFFEE48),
                Color(0xFFFBBC04),
                Color(0xFFFC413D),
                Color(0xFF00B95C),
                Color(0xFF749BFF),
                Color(0xFF4285F4),
                Color(0xFFEA4335),
                Color(0xFFFBBC05),
                Color(0xFF34A853),
                Color(0xFFD0D2D9),
                Color(0xFFFF5F57),
                Color(0xFFFEBC2E),
                Color(0xFF28C840),
                Color(0xFF8B949E),
                Color(0xFFFF7B72),
                Color(0xFFA5D6FF),
                Color(0xFF79C0FF),
                Color(0xFFD2A8FF),
                Color(0xFFFFA657),
                Color(0xFF7EE787),
                Color(0xFF484F58),
                Color(0xFFFF7B72),
                Color(0xFF3FB950),
                Color(0xFFD29922),
                Color(0xFF58A6FF),
                Color(0xFFBC8CFF),
                Color(0xFF39C5CF),
                Color(0xFFB1BAC4),
                Color(0xFF6E7681),
                Color(0xFFFFA198),
                Color(0xFF56D364),
                Color(0xFFE3B341),
                Color(0xFF79C0FF),
                Color(0xFFD2A8FF),
                Color(0xFF56D4DD),
                Color(0xFFFFFFFF),
                Color(0xFF264F78),
            ),
        )
    }

    /** The colour of a token by its name in tokens.json, as OpenUI's scenes and trees name them. */
    fun named(name: String): Color? = when (name) {
        "background" -> background
        "background-accent" -> backgroundAccent
        "background-accent-stronger" -> backgroundAccentStronger
        "background-accent-strongest" -> backgroundAccentStrongest
        "background-accent-larger" -> backgroundAccentLarger
        "background-accent-larger-stronger" -> backgroundAccentLargerStronger
        "inline-code" -> inlineCode
        "background-secondary" -> backgroundSecondary
        "background-secondary-accent" -> backgroundSecondaryAccent
        "background-secondary-accent-stronger" -> backgroundSecondaryAccentStronger
        "bubble" -> bubble
        "bubble-accent" -> bubbleAccent
        "bubble-accent-stronger" -> bubbleAccentStronger
        "bubble-accent-strongest" -> bubbleAccentStrongest
        "checker-light" -> checkerLight
        "checker-light-alternate" -> checkerLightAlternate
        "checker-dark" -> checkerDark
        "checker-dark-alternate" -> checkerDarkAlternate
        "checker-light-frame" -> checkerLightFrame
        "checker-dark-frame" -> checkerDarkFrame
        "card" -> card
        "card-accent" -> cardAccent
        "popover" -> popover
        "popover-accent" -> popoverAccent
        "popover-accent-stronger" -> popoverAccentStronger
        "overlay-button" -> overlayButton
        "overlay-button-accent" -> overlayButtonAccent
        "foreground" -> foreground
        "emphasized-foreground" -> emphasizedForeground
        "muted-foreground" -> mutedForeground
        "muted-stronger-foreground" -> mutedStrongerForeground
        "muted-strongest-foreground" -> mutedStrongestForeground
        "muted-strongest-plus-foreground" -> mutedStrongestPlusForeground
        "primary" -> primary
        "primary-foreground" -> primaryForeground
        "destructive" -> destructive
        "destructive-foreground" -> destructiveForeground
        "success" -> success
        "success-foreground" -> successForeground
        "warning" -> warning
        "warning-foreground" -> warningForeground
        "bot-brown" -> botBrown
        "bot-red" -> botRed
        "bot-orange" -> botOrange
        "bot-amber" -> botAmber
        "bot-green" -> botGreen
        "bot-teal" -> botTeal
        "bot-blue" -> botBlue
        "bot-purple" -> botPurple
        "bot-pink" -> botPink
        "bot-gray" -> botGray
        "pending" -> pending
        "pending-foreground" -> pendingForeground
        "process" -> process
        "process-foreground" -> processForeground
        "merged" -> merged
        "merged-foreground" -> mergedForeground
        "pink" -> pink
        "skill" -> skill
        "highlighter" -> highlighter
        "find-match" -> findMatch
        "find-current" -> findCurrent
        "find-current-foreground" -> findCurrentForeground
        "border" -> border
        "border-card" -> borderCard
        "border-bubble" -> borderBubble
        "border-input" -> borderInput
        "border-popover" -> borderPopover
        "border-overlay-button" -> borderOverlayButton
        "input" -> input
        "segment" -> segment
        "segment-accent" -> segmentAccent
        "segment-selected" -> segmentSelected
        "composer" -> composer
        "composer-accent-weaker" -> composerAccentWeaker
        "composer-accent" -> composerAccent
        "composer-accent-stronger" -> composerAccentStronger
        "glass-accent-weaker" -> glassAccentWeaker
        "glass-accent" -> glassAccent
        "glass-accent-stronger" -> glassAccentStronger
        "glass" -> glass
        "accent-with-opacity" -> accentWithOpacity
        "accent-tinted" -> accentTinted
        "border-composer" -> borderComposer
        "border-composer-stronger" -> borderComposerStronger
        "border-composer-strongest" -> borderComposerStrongest
        "border-accent" -> borderAccent
        "canvas-dot" -> canvasDot
        "ring" -> ring
        "overlay" -> overlay
        "shadow" -> shadow
        "chart-1" -> chart1
        "chart-2" -> chart2
        "chart-3" -> chart3
        "chart-4" -> chart4
        "chart-5" -> chart5
        "chart-6" -> chart6
        "map-land" -> mapLand
        "map-green" -> mapGreen
        "map-park" -> mapPark
        "map-campus" -> mapCampus
        "map-water" -> mapWater
        "map-waterway" -> mapWaterway
        "map-building" -> mapBuilding
        "map-street" -> mapStreet
        "map-road" -> mapRoad
        "map-ferry" -> mapFerry
        "markup-red" -> markupRed
        "markup-yellow" -> markupYellow
        "markup-green" -> markupGreen
        "markup-blue" -> markupBlue
        "markup-white" -> markupWhite
        "markup-ink" -> markupInk
        "claude" -> claude
        "openai" -> openai
        "opencode" -> opencode
        "antigravity" -> antigravity
        "antigravity-yellow" -> antigravityYellow
        "antigravity-lemon" -> antigravityLemon
        "antigravity-amber" -> antigravityAmber
        "antigravity-red" -> antigravityRed
        "antigravity-green" -> antigravityGreen
        "antigravity-periwinkle" -> antigravityPeriwinkle
        "google-blue" -> googleBlue
        "google-red" -> googleRed
        "google-yellow" -> googleYellow
        "google-green" -> googleGreen
        "linear" -> linear
        "window-close" -> windowClose
        "window-minimize" -> windowMinimize
        "window-zoom" -> windowZoom
        "syntax-comment" -> syntaxComment
        "syntax-keyword" -> syntaxKeyword
        "syntax-string" -> syntaxString
        "syntax-constant" -> syntaxConstant
        "syntax-function" -> syntaxFunction
        "syntax-type" -> syntaxType
        "syntax-tag" -> syntaxTag
        "terminal-black" -> terminalBlack
        "terminal-red" -> terminalRed
        "terminal-green" -> terminalGreen
        "terminal-yellow" -> terminalYellow
        "terminal-blue" -> terminalBlue
        "terminal-magenta" -> terminalMagenta
        "terminal-cyan" -> terminalCyan
        "terminal-white" -> terminalWhite
        "terminal-bright-black" -> terminalBrightBlack
        "terminal-bright-red" -> terminalBrightRed
        "terminal-bright-green" -> terminalBrightGreen
        "terminal-bright-yellow" -> terminalBrightYellow
        "terminal-bright-blue" -> terminalBrightBlue
        "terminal-bright-magenta" -> terminalBrightMagenta
        "terminal-bright-cyan" -> terminalBrightCyan
        "terminal-bright-white" -> terminalBrightWhite
        "terminal-selection" -> terminalSelection
        else -> null
    }
}

/** How much of a colour shows: every opacity in the app is one of these. */
enum class Opacity(val light: Float, val dark: Float) {
    Overlay(0.5f, 0.6f),
    OverlayStronger(0.75f, 0.8f),
    Prose(0.96f, 0.9f),
    Disabled(0.45f, 0.45f),
    Lit(0.88f, 0.88f),
    LitPicture(0.8f, 0.7f),
    Shadow(0.06f, 0.3f),
    ShadowStronger(0.1f, 0.6f),
    ShadowStrongest(0.24f, 0.7f),
    ColorTint(0.12f, 0.1f),
    ColorTintStronger(0.2f, 0.16f),
    ColorTintChart(0.25f, 0.2f),
    ColorTintChartStronger(0.5f, 0.45f),
    ColorTintChartStrongest(0.7f, 0.65f),
    ShimmerBandEdge(0.12f, 0.12f),
    ShimmerBandMiddle(0.55f, 0.55f),
    Glow(0.4f, 0.4f),
    GlowFaint(0.3f, 0.3f),
    GlowBright(0.5f, 0.5f),
    GlassTint(0.2f, 0.5f),
    AccentOpacity(0.1f, 0.1f),
    AccentTint(0.12f, 0.08f),
    ChipTint(0.05f, 0.07f),
    ChipTintLit(0.12f, 0.14f),
    ChipEdge(0.1f, 0.1f),
    Highlighter(1f, 0.4f),
    OpencodeFill(0.2f, 0.28f),
}

/** How round corners are: every radius is one of these. */
object Radius {
    val xs = 4.dp
    val sm = 6.dp
    val md = 8.dp
    val lg = 12.dp
    val xl = 16.dp
    val xxl = 24.dp
}

/** How large text is, as on the Mac. Every text in the app is one of these. */
enum class TextSize(val points: Float) {
    Xxs(10f),
    Xs(12f),
    Sm(13f),
    Md(14f),
    Lg(16f),
    Xl(20f),
    Xxl(28f),
}

/** How large an icon is, of any kind: the side of its square, as on the Mac. Every icon is one of these. */
enum class IconSize(val side: Float) {
    Xxs(10f),
    Xs(12f),
    Sm(14f),
    Md(16f),
    Lg(18f),
    Xl(20f),
    Xxl(24f),
    Display(32f),
    Hero(48f),
}

/** A shadow's size: how far down it falls and its blur, as CSS gives them. */
enum class ShadowSize(val down: Float, val blur: Float) {
    Sm(2.5f, 8f),
    Md(4f, 12f),
    Lg(8f, 24f),
    Xl(16f, 40f),
}
