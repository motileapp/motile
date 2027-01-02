package app.motile.core

import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.unit.Dp
import app.motile.panel.TurnChange
import app.motile.transcript.RowModel
import java.util.concurrent.ConcurrentHashMap

/** Where a transcript was left: the row at the top of its viewport, and how far the viewport's top is below the row's, in dp. */
data class TranscriptPlace(val rowID: String, val delta: Float) {
    val json: Map<String, Any?> get() = mapOf("row_id" to rowID, "delta" to delta.toDouble())

    companion object {
        fun of(json: JSON?): TranscriptPlace? {
            val rowID = json?.optionalString("row_id") ?: return null
            return TranscriptPlace(rowID, json.double("delta").toFloat())
        }
    }
}

/** The threads whose rows a transcript shows, which the events of the others aren't decoded for. */
object ShownThreads {
    private val shown = ConcurrentHashMap<TranscriptModel, String>()

    fun set(threadID: String?, by: TranscriptModel) {
        if (threadID == null) shown.remove(by) else shown[by] = threadID
    }

    fun contains(threadID: String): Boolean = shown.containsValue(threadID)
}

/**
 * The rows of the open thread, kept in step with the core, as the transcript draws them. Rows
 * arrive as splices; the list only changes where they say.
 */
class TranscriptModel {
    var threadID: String? = null
        private set(value) {
            field = value
            ShownThreads.set(value, this)
        }

    /** What the transcript draws. While `keepsRows` it still shows the rows of the thread open before. */
    val rows = mutableStateListOf<RowModel>()
    /** The rows of the message on its way to the server, drawn after the rows: it, with the time above it when it starts a chat's run of messages anew. */
    var pending by mutableStateOf<List<RowModel>>(emptyList())
        private set
    /** The long messages and the tool calls the user opened, by the rows' ids. */
    val expanded = mutableStateMapOf<String, Unit>()
    var activity by mutableStateOf(Activity())
        private set
    /** The thread has turns before the first row. */
    var earlier by mutableStateOf(false)
        private set
    /** The thread has caught up with its server. */
    var live by mutableStateOf(false)
        private set
    /** Counts up when the rows are replaced as a whole, which puts the transcript at its end. */
    var resets by mutableIntStateOf(0)
        private set
    /** Where the rows are shown when a view next shows them. */
    var place: TranscriptPlace? = null
    /** Where the view that shows the rows has them, null at the end. */
    var placeOfView: (() -> TranscriptPlace?)? = null
    /** Whether the view is far enough above the end for the thread to open there again. */
    var viewIsFarFromEnd: (() -> Boolean)? = null
    /** Whether the view that last showed the rows was far from the end when it went. */
    var wasFarFromEnd = false
    /** Where the core last kept the thread's place, so that a view settling there isn't kept again. */
    private var keptPlace: TranscriptPlace? = null
    private var placeKept = false
    /** Where finding starts in what the view that shows the rows shows below its bars, a find bar that covers `cover` too. */
    var findFromOfView: ((cover: Dp) -> FindFrom?)? = null
    /** What finding in the thread found, by row. */
    val found = mutableStateMapOf<String, FoundMarks>()
    /** The row the view scrolls to, and the part of its text, with a number each time it is asked for again. */
    var revealing by mutableStateOf<Revealing?>(null)
        private set
    private var reveals = 0

    /** The row to scroll to, and what of it to light once it is in sight. */
    class Revealing(val rowID: String, val range: IntRange?, val serial: Int, val lit: RevealLight? = null, val media: String? = null)
    /** The words a quote's chip lit in a row, until they fade. */
    private var litWords by mutableStateOf<Pair<String, FoundMarks>?>(null)
    /** The reply a reply's chip outlined, until its outline fades. */
    var litReply by mutableStateOf<LitReply?>(null)
        private set
    /** The image or the video Show in Chat rang, until its ring shrinks away. */
    var litMedia by mutableStateOf<LitMedia?>(null)
        private set
    /** Counts up whenever the rows change. */
    var version by mutableIntStateOf(0)
        private set
    /** The rows that show at once rather than fade in as they stream. */
    val showsAtOnce = HashSet<String>()
    /** The row that ended the turn the server still reports as running. */
    private var endOfRunningTurn by mutableStateOf<String?>(null)

    /** The view still shows the rows of the thread that was open before, and what is around them, until this one's replace them all at once. */
    var keepsRows by mutableStateOf(false)
        private set
    /** The rows the thread opens with haven't come. */
    var awaitsRows = false
        private set
    /** The thread has rows, which its server has yet to send. */
    private var loads = false
    /** What the thread opened has, shown once its rows replace the ones kept. */
    private var keptActivity = Activity()
    private var keptLive = false
    /** The text of the message on its way. */
    private var pendingText: String? = null
    private var pendingCollapsible = false
    /** In a chat, when a message sent from then on gets the time above it, as the core says. */
    private var timeAfter: Double? = null

    /**
     * Whether the line that says the agent is at work shows under the rows. The row that ends a
     * turn replaces it right away, a moment before the server says that the agent stopped, unless
     * agents it started work on.
     */
    val showsWorking: Boolean
        get() {
            if (!activity.running || activity.outOfReach || showsLiveFold) return false
            val last = pending.lastOrNull() ?: rows.lastOrNull()
            return activity.agents > 0 || endOfRunningTurn == null || last?.id != endOfRunningTurn
        }

    /** Whether the fold of a chat's running turn is its working line. Only the calls an open one shows and the messages that wait come after it. */
    private val showsLiveFold: Boolean
        get() = rows.lastOrNull { !it.isQueued && !it.inFold }?.isLiveFold == true

    /** The open thread's rows are in and there are none. Not before, so that a chat's welcome doesn't flash. */
    val isEmpty: Boolean get() = !isLoading && rows.isEmpty() && pending.isEmpty()
    /** The thread's rows are still to come. */
    val isLoading: Boolean get() = awaitsRows || loads

    /** The turns that changed files, the first one first. */
    val turns: List<TurnChange>
        get() = if (keepsRows) emptyList() else rows.mapNotNull { row ->
            val changes = row.kind as? RowModel.Kind.Changes ?: return@mapNotNull null
            TurnChange(row.itemID, changes.content.at, changes.content.files)
        }

    /** Starts showing another thread, or none. Its rows follow from the core. With `keepingRows` the view shows the rows it has until they do, so that it isn't empty in between. */
    fun begin(threadID: String?, live: Boolean = false, keepingRows: Boolean = false) {
        this.threadID = threadID
        place = null
        placeKept = false
        pending = emptyList()
        pendingText = null
        expanded.remove(RowModel.pendingID)
        timeAfter = null
        found.clear()
        revealing = null
        litWords = null
        litReply = null
        litMedia = null
        keptActivity = Activity()
        keptLive = live
        awaitsRows = keepingRows
        loads = false
        keepsRows = keepingRows
        if (!keepingRows) showOpened()
    }

    private fun showOpened() {
        keepsRows = false
        activity = keptActivity
        earlier = false
        live = keptLive
        clear()
    }

    /** Forgets the rows that are gone, with their parts. */
    private fun keepExpanded() {
        val ids = (rows + pending).mapTo(HashSet()) { it.id }
        expanded.keys.retainAll { it.substringBefore(RowModel.PART) in ids }
    }

    private fun clear() {
        rows.clear()
        expanded.clear()
        endOfRunningTurn = null
        resets += 1
        version += 1
    }

    /** Whether the thread's rows show the message `itemID`, sent or queued. */
    fun has(itemID: String): Boolean = rows.any { it.itemID == itemID }

    /** The thread's rows take long, or with `failed` aren't coming: the view lets go of the ones it kept. */
    fun dropKeptRows(failed: Boolean = false) {
        if (failed) awaitsRows = false
        if (keepsRows) showOpened()
    }

    /** Tells `keep` where the thread opens again as the view leaves its rows, null at the end. It isn't told before they came. */
    fun leave(keep: (TranscriptPlace?) -> Unit) {
        if (threadID == null || awaitsRows) return
        keep(placeToKeep())
    }

    /**
     * Where the thread opens again: null, its end, when the view isn't far from it. Where it opened
     * stays, as how far the end is can only be told once the rows below have been laid out.
     */
    private fun placeToKeep(): TranscriptPlace? {
        val view = placeOfView
        val place = (if (view != null) view() else place) ?: return null
        val opened = placeKept && keptPlace == place
        val isFar = viewIsFarFromEnd?.invoke() ?: wasFarFromEnd
        return place.takeIf { opened || isFar }
    }

    /** Tells `keep` where the thread opens again once the view settled, null at the end, when that changed. */
    fun settled(keep: (threadID: String, TranscriptPlace?) -> Unit) {
        val threadID = threadID ?: return
        if (placeOfView == null || awaitsRows || rows.isEmpty()) return
        val place = placeToKeep()
        if (placeKept && keptPlace == place) return
        keptPlace = place
        placeKept = true
        keep(threadID, place)
    }

    /** The message on screen now belongs to a thread; its rows are about to arrive. */
    fun adopt(threadID: String) {
        this.threadID = threadID
    }

    fun apply(
        reset: Boolean, start: Int, remove: Int, new: List<RowModel>, earlier: Boolean, at: TranscriptPlace? = null, timeAfter: Double? = null,
        loading: Boolean = false,
    ) {
        if (awaitsRows && !reset) return
        awaitsRows = false
        loads = if (reset) loading else loads && new.isEmpty()
        this.earlier = earlier
        this.timeAfter = timeAfter
        // The server has the message now, so the copy shown while it travelled goes. Rows put in
        // front are earlier turns.
        val inFront = !reset && start == 0 && remove == 0 && rows.isNotEmpty()
        val sent = pending.isNotEmpty() && !inFront && new.any { it.isSentMessage }
        // The time that takes the place of the one shown above it shows at once, as that one did.
        val time = if (sent && pending.size > 1) timeAboveSent(new) else null
        if (reset && !keepsRows && rows.isEmpty() && RowModel.pendingID in expanded) {
            // The rows of a new thread come around its first message, which stays where the user reads it.
            place = at
            keptPlace = at
            placeKept = true
        } else if (reset) {
            if (keepsRows) expanded.clear() else keepExpanded()
            if (sent) sentPending(new)
            if (keepsRows) {
                keepsRows = false
                activity = keptActivity
                live = keptLive
            }
            rows.clear()
            rows.addAll(new)
            showsAtOnce.clear()
            time?.let(showsAtOnce::add)
            place = at
            keptPlace = at
            placeKept = true
            endOfRunningTurn = null
            resets += 1
            version += 1
            return
        }
        if (start < 0 || remove < 0 || start + remove > rows.size) return
        if (sent) sentPending(new)
        time?.let(showsAtOnce::add)
        // A member's bubbles that take the place of its line show at once, as the line did.
        val kept = new.mapTo(HashSet()) { it.id }
        val lines = rows.subList(start, start + remove).filter { it.id !in kept }.mapNotNull { (it.kind as? RowModel.Kind.Member)?.member?.botID }
        if (lines.isNotEmpty()) new.filter { it.bubble?.member?.botID in lines }.mapTo(showsAtOnce) { it.id }
        if (remove > 0) rows.removeRange(start, start + remove)
        rows.addAll(start, new)
        val last = rows.lastOrNull()
        if (activity.running && last?.kind is RowModel.Kind.TurnEnd && new.any { it.id == last.id }) endOfRunningTurn = last.id
        version += 1
    }

    /** The message on its way goes; one the user opened is open as the row of `new` the server has it as. */
    private fun sentPending(new: List<RowModel>) {
        val text = pending.last().messageText
        pending = emptyList()
        if (expanded.remove(RowModel.pendingID) == null) return
        new.lastOrNull { it.isSentMessage && it.messageText == text }?.let { expanded[it.id] = Unit }
    }

    /** Shows the message on its way, cut from the start when `collapsible` (see `collapsesOnItsWay`). */
    fun setPending(
        text: String?,
        attachments: List<AttachedFile> = emptyList(),
        queued: Boolean = false,
        skills: List<SkillSpan> = emptyList(),
        collapsible: Boolean = false,
        switchesTo: HandoffEnd? = null,
    ) {
        if (text != pendingText) expanded.remove(RowModel.pendingID)
        pendingText = text
        pendingCollapsible = collapsible
        pending = text?.let { text ->
            val now = Time.now()
            // In a chat it comes under the time as it will once the server has it, so that the time
            // doesn't push it up then. A queued message waits under the work, without one.
            val timed = !queued && timeAfter?.let { now >= it } == true
            // In a chat, under the end of a turn's work or a line it keeps no gap of its own either, as the core's row won't.
            val underLine = timed || (timeAfter != null && rows.lastOrNull()?.keepsRoomBelow == true)
            val afterOwn = !timed && rows.lastOrNull()?.isUsersOwn == true
            val message = RowModel.pending(text, attachments, queued, skills, collapsible, at = now, underLine = underLine, afterOwn = afterOwn, switchesTo = switchesTo)
            if (timed) listOf(RowModel.pendingTime(now), message) else listOf(message)
        } ?: emptyList()
    }

    /** The time right above the last message of `new`. */
    private fun timeAboveSent(new: List<RowModel>): String? =
        new.zipWithNext().lastOrNull { (above, row) -> row.isSentMessage && above.kind is RowModel.Kind.TimeLine }?.first?.id

    /** Shows the skills of the message on its way as chips, while it is still the one shown. */
    fun setPendingSkills(skills: List<SkillSpan>, text: String, attachments: List<AttachedFile>, queued: Boolean, switchesTo: HandoffEnd? = null) {
        if (skills.isEmpty() || pending.isEmpty() || pendingText != text) return
        setPending(text, attachments, queued, skills, pendingCollapsible, switchesTo)
    }

    fun changeActivity(activity: Activity) {
        if (keepsRows) {
            keptActivity = activity
            return
        }
        if (!activity.running || activity.startedAt != this.activity.startedAt) endOfRunningTurn = null
        if (this.activity != activity) this.activity = activity
    }

    fun changeLive(live: Boolean) {
        if (keepsRows) keptLive = live else this.live = live
        if (live) loads = false
    }

    /** Where finding starts in what the view shows, under a find bar that covers `cover`. */
    fun findFrom(cover: Dp): FindFrom? = findFromOfView?.invoke(cover)

    fun setFound(marks: Map<String, FoundMarks>) {
        found.keys.retainAll(marks.keys)
        for ((id, mark) in marks) if (found[id] != mark) found[id] = mark
    }

    fun reveal(rowID: String, range: IntRange?, lit: RevealLight? = null, media: String? = null) {
        // A ring an earlier reveal still waits to light doesn't, once another reveal comes.
        if (litMedia?.serial != rungFor) litMedia = null
        revealing = Revealing(rowID, range, ++reveals, lit, media)
    }

    /** The number of the ringing of the image or the video `media` in the row, while Show in Chat has it rung. */
    fun edgeLit(shownIn: ShownIn?, media: String?): Int? =
        litMedia?.takeIf { shownIn != null && it.rowID == shownIn.row && it.media == media }?.serial

    /** What finding found in the row, or else what a quote's chip lit there. */
    fun marks(rowID: String): FoundMarks? = found[rowID] ?: litWords?.takeIf { it.first == rowID }?.second

    /**
     * Lights what the reveal says once its row is in sight: the words of a quote until they fade as what the sidebar's search found
     * does, the outline of the reply the row starts, every row of it, which fades at once, or a ring around an image or a video in it.
     * Says whether it waits for the image's or the video's picture, which rings it, and only then has it been found.
     */
    fun light(request: Revealing): Boolean {
        val fades = Handler(Looper.getMainLooper())
        when (request.lit) {
            RevealLight.Range -> {
                val range = request.range ?: return false
                val lit = request.rowID to FoundMarks(listOf(range), 0)
                litWords = lit
                fades.postDelayed({ if (litWords === lit) litWords = null }, LIT_FOR)
            }
            RevealLight.Reply -> {
                val from = rows.dropWhile { it.id != request.rowID }
                val itemID = from.firstOrNull()?.itemID ?: return false
                val lit = LitReply(from.takeWhile { it.itemID == itemID }.map { it.id }, request.serial)
                litReply = lit
                fades.postDelayed({ if (litReply === lit) litReply = null }, RevealLight.SHOWN_FOR)
            }
            RevealLight.Media -> {
                val media = request.media?.takeIf { media -> rows.any { it.id == request.rowID && it.showsPicture(media) } } ?: return false
                val lit = LitMedia(request.rowID, media, request.serial)
                litMedia = lit
                // A picture that doesn't come by the time Show in Chat gives up never rings.
                fades.postDelayed({ if (litMedia === lit && rungFor != lit.serial) litMedia = null }, Finding.GIVE_UP_AFTER)
                return true
            }
            null -> {}
        }
        return false
    }

    /** The ring Show in Chat lit around an image or a video started once its picture was there; it goes once it has shrunk away. */
    fun rung(serial: Int): Boolean {
        val lit = litMedia?.takeIf { it.serial == serial && rungFor != serial } ?: return false
        rungFor = serial
        Handler(Looper.getMainLooper()).postDelayed({ if (litMedia === lit) litMedia = null }, RevealLight.SHOWN_FOR)
        return true
    }
    private var rungFor: Int? = null

    /** The user went elsewhere before the row came. */
    fun dropReveal() {
        revealing = null
    }

    /** The view has scrolled to the row. */
    fun revealed(serial: Int) {
        if (revealing?.serial == serial) revealing = null
    }

    fun apply(spans: IntArray, rowID: String) {
        if (keepsRows) return
        rows.lastOrNull { it.id == rowID }?.applySpans(spans)
    }

    /** Changes the tree of a program row. */
    fun patchUi(rowID: String, ops: List<JSON>) {
        if (keepsRows) return
        val program = rows.lastOrNull { it.id == rowID }?.kind as? RowModel.Kind.Ui ?: return
        program.content.patch(ops)
    }
}

/** Whether a message on its way is shown cut, as it will be once the server has it. */
fun collapsesOnItsWay(text: String, queued: Boolean = false): Boolean = !queued && Native.collapses(text)
