package app.motile.commandpanel

import app.motile.platform.Symbol
import app.motile.core.Project as ProjectInfo
import app.motile.core.BotInfo
import app.motile.core.FoundContents
import app.motile.core.GroupInfo
import app.motile.core.MessageMatch
import app.motile.core.PanelAnswer
import app.motile.core.PanelRanking
import app.motile.core.ProjectImage

internal class PanelSection(val title: String, val items: List<PanelItem>)

/** What a page shows: what is typed, what the core ranked, the question asked and the rows. */
internal class ShownPage(
    val query: String, val ranking: PanelRanking?, val asked: String?, val answer: PanelAnswer?, val sections: List<PanelSection>,
) {
    val asking: Boolean get() = asked != null && answer?.running != false
    val waitsForRows: Boolean get() = asking && answer?.sections.isNullOrEmpty()
}

/** What a row shows before its text. */
internal sealed interface PanelIcon {
    data class Glyph(val symbol: Symbol) : PanelIcon
    data class Project(val project: ProjectInfo?) : PanelIcon
    /** The image itself, as the project's icon would show it. */
    data class Image(val image: ProjectImage, val project: ProjectInfo) : PanelIcon
    data class Bot(val bot: BotInfo) : PanelIcon
    data class Group(val group: GroupInfo) : PanelIcon
}

/** What a search found besides the title: words before it, then the parts with what fits set off. */
internal class FoundDetail(val lead: String, val parts: List<MessageMatch.Part>, val cutInMiddle: Boolean = false)

/** Where a message, a quote or a highlight is: the icon and the names of its project and its chat. */
internal class PassageSource(val icon: PanelIcon?, val words: List<String>)

/** A row of what a search through the files' contents found: a file's heading, or one of its lines. */
internal sealed interface ContentRow {
    data class Heading(val file: FoundContents.File) : ContentRow
    data class Line(val line: FoundContents.Line) : ContentRow
}

internal class PanelItem(
    val id: String,
    val title: String,
    val detail: String,
    val icon: PanelIcon?,
    /** It leads to another page of the panel. */
    val keepsOpen: Boolean = false,
    val action: () -> Unit,
) {
    /** Shown instead of `detail`, between dots. */
    var detailParts: List<String> = emptyList()
    /** The detail follows the title on its line. */
    var oneLine = false
    /** The keys of the command it runs, as the shortcuts have them. */
    var keys: String? = null
    /** Its place among what can be selected, for moving through with the arrow keys. */
    var index = -1
    /** Said at the row's end, as a warning with `warns`. */
    var note: String? = null
    var warns = false
    /** It is shown and can't be selected. */
    var off = false
    /** What it started is still going on. */
    var busy = false
    /** Stands in for a row that is on its way, with as many lines of text. */
    var placeholderLines = 0
    /** The title with what fits the search set off, in place of `title`. */
    var titleParts: List<MessageMatch.Part>? = null
    /** Shown in place of the detail. */
    var found: FoundDetail? = null
    /** What was found takes a few lines rather than one. */
    var wraps = false
    /** Said under the words of a message, a quote or a highlight, which take the title's place. */
    var passageOf: PassageSource? = null
    /** Words it is found by that it doesn't show. */
    var keywords: List<String> = emptyList()
    var content: ContentRow? = null
    /** Tells it from the other rows of its section, as those of a chat found by several messages. */
    var key = id

    val selectable: Boolean get() = !off && placeholderLines == 0 && content !is ContentRow.Heading

    companion object {
        fun placeholder(position: Int, lines: Int) = PanelItem("placeholder-$position", "", "", PanelIcon.Glyph(Symbol.Folder)) {}.apply {
            placeholderLines = lines
            index = position
        }
    }
}
