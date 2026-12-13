package app.motile.transcript

import android.os.SystemClock
import androidx.compose.animation.core.Animatable
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.unit.toSize
import app.motile.platform.Platform
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** Where a group chat member's line had its face and its name, in the root, which its first bubble's move from. */
class MemberMarks(val face: Rect?, val name: Rect?)

/** The bubble a member's line just gave its place to, with what of the line it takes. */
val LocalMemberArrival = staticCompositionLocalOf<MemberMarks?> { null }

/**
 * The lines of a group chat's members on screen, and where they last drew their faces and names. When a member's
 * bubbles take the place of its line, the name moves to the first bubble and the face to the last.
 */
class MemberMoves {
    private class Line(var face: Rect? = null, var name: Rect? = null, var goneAt: Long? = null)

    private val lines = HashMap<String, Line>()

    /** The part of the root the rows are seen in, between the top bar and the composer. */
    var viewport = Rect.Zero

    fun placedFace(botID: String, at: LayoutCoordinates) = line(botID).run { face = at.rootRect(); goneAt = null }

    fun placedName(botID: String, at: LayoutCoordinates) = line(botID).run { name = at.rootRect(); goneAt = null }

    fun gone(botID: String) {
        lines[botID]?.goneAt = SystemClock.uptimeMillis()
    }

    /** What of its member's line a bubble that just came takes, if the line was in view as it left. */
    fun arrival(row: RowModel): MemberMarks? {
        val bubble = (row.kind as? RowModel.Kind.Prose)?.bubble ?: return null
        val botID = bubble.member?.botID ?: return null
        val line = lines[botID] ?: return null
        if (Platform.reducesMotion || line.goneAt?.let { SystemClock.uptimeMillis() - it > LEFT_WITHIN } == true) return null.also { lines.remove(botID) }
        val name = if (bubble.showsName) line.name.also { line.name = null } else null
        val face = if (bubble.showsFace) line.face.also { line.face = null } else null
        if (line.name == null && line.face == null) lines.remove(botID)
        if (name == null && face == null) return null
        return MemberMarks(face?.takeIf(::inView), name?.takeIf(::inView))
    }

    /** Whether some of `rect` is seen. */
    fun inView(rect: Rect): Boolean = rect.overlaps(viewport)

    private fun line(botID: String) = lines.getOrPut(botID) { Line() }

    private companion object {
        /** A line that left longer ago than this left with nothing taking its place. */
        const val LEFT_WITHIN = 1000L
    }
}

private fun LayoutCoordinates.rootRect() = Rect(positionInRoot(), size.toSize())

/**
 * A bubble's arrival from its member's line: the face and the name move from where the line had them to their own
 * places, while the rest of the bubble fades in, all on [TranscriptView.moves]. One whose start or end is out of view
 * is simply in its place.
 */
class BubbleArrival(
    private val from: MemberMarks,
    private val moves: MemberMoves,
    private val scope: CoroutineScope,
    face: Boolean,
    name: Boolean,
) {
    private val progress = Animatable(0f)
    private var faceShift by mutableStateOf<Offset?>(null)
    private var faceScale = 1f
    private var nameShift by mutableStateOf<Offset?>(null)
    private var facePlaced by mutableStateOf(!face)
    private var namePlaced by mutableStateOf(!name)

    private var started = false

    /** Starts the move once the face and the name know where they go, in the frame they're laid out. */
    fun startWhenPlaced() {
        if (started || !facePlaced || !namePlaced) return
        started = true
        scope.launch { progress.animateTo(1f, TranscriptView.moves) }
    }

    /** How much of the bubble and its text shows. */
    fun shown(): Float = progress.value

    /** The face, which moves and grows from the line's. */
    fun Modifier.face(): Modifier = onGloballyPositioned { at ->
        if (facePlaced) return@onGloballyPositioned
        val to = at.rootRect()
        val start = from.face
        if (start != null && moves.inView(to)) {
            faceShift = start.center - to.center
            faceScale = if (to.width > 0f) start.width / to.width else 1f
        }
        facePlaced = true
        startWhenPlaced()
    }.graphicsLayer {
        val shift = faceShift ?: Offset.Zero
        val left = 1f - progress.value
        alpha = if (facePlaced) 1f else 0f
        translationX = shift.x * left
        translationY = shift.y * left
        val scale = if (faceShift != null) 1f + (faceScale - 1f) * left else 1f
        scaleX = scale
        scaleY = scale
    }

    /** The name, which moves from the line's. */
    fun Modifier.name(): Modifier = onGloballyPositioned { at ->
        if (namePlaced) return@onGloballyPositioned
        val to = at.rootRect()
        val start = from.name
        if (start != null && moves.inView(to)) nameShift = start.topLeft - to.topLeft
        namePlaced = true
        startWhenPlaced()
    }.graphicsLayer {
        val shift = nameShift ?: Offset.Zero
        val left = 1f - progress.value
        alpha = if (namePlaced) 1f else 0f
        translationX = shift.x * left
        translationY = shift.y * left
    }
}

/** The arrival of the bubble being composed, when its member's line just gave it its place. */
@Composable
fun rememberBubbleArrival(face: Boolean, name: Boolean): BubbleArrival? {
    val from = LocalMemberArrival.current ?: return null
    val moves = LocalTranscript.current.moves
    val scope = rememberCoroutineScope()
    val arrival = remember { BubbleArrival(from, moves, scope, face, name) }
    // For a bubble that takes neither the face nor the name, which has nothing to wait for.
    LaunchedEffect(arrival) { arrival.startWhenPlaced() }
    return arrival
}
