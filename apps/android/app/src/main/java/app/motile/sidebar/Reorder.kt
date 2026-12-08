package app.motile.sidebar

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.EaseOut
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.VisibilityThreshold
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.LazyListItemInfo
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.drawOutline
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.zIndex
import app.motile.theme.Opacity
import app.motile.theme.ShadowSize
import app.motile.theme.shadow
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.joinAll
import kotlinx.coroutines.launch
import kotlin.math.abs

/**
 * A row of the list lifted by a hold and moved by the finger, down a column or along a row. The rows
 * it passes make way for it, and the list scrolls while it is held past an end. Only rows that move
 * can make way.
 */
@Stable
class Reorder(private val list: LazyListState, private val scope: CoroutineScope) {
    /** The id of the row the finger carries. */
    var key by mutableStateOf<String?>(null)
        private set
    /** The id of the row drawn lifted: the one carried, and the one landing after it. */
    var lifted by mutableStateOf<String?>(null)
        private set
    private val look = Lift()
    private var landing: Job? = null
    /** The ids of the rows as they lie while one is moved. */
    private var order by mutableStateOf<List<String>?>(null)
    private var movable: Set<String> = emptySet()
    private var startOffset = 0
    private var dragged by mutableFloatStateOf(0f)
    /** Where the lifted row was laid out when it last made way, until the list lays it out again. */
    private var movedFrom: Int? = null

    private val item: LazyListItemInfo? get() = list.layoutInfo.visibleItemsInfo.firstOrNull { it.key == lifted }

    val horizontal: Boolean get() = list.layoutInfo.orientation == Orientation.Horizontal

    /** Whether the list scrolls, when its rows move only with it. */
    val scrolling: Boolean get() = list.isScrollInProgress

    /** How far the lifted row is drawn from its place in the list: under the finger, then on its way back. */
    val offset: Float
        get() {
            val item = item ?: return 0f
            return (startOffset + dragged - item.offset) * look.carried.value
        }

    /** How large the lifted row is drawn. */
    val scale: Float get() = look.scale.value

    /** How the row looks while it is lifted, or null when it isn't. */
    fun lift(key: String): Lift? = look.takeIf { lifted == key }

    /** The rows in the order they lie in while one is moved. */
    fun <T> arranged(items: List<T>, id: (T) -> String): List<T> {
        val order = order ?: return items
        val byID = items.associateBy(id)
        if (byID.keys != order.toSet()) return items
        return order.map { byID.getValue(it) }
    }

    fun start(key: String, keys: List<String>, movable: Set<String>) {
        landing?.cancel()
        this.key = key
        lifted = key
        this.movable = movable
        order = keys
        startOffset = item?.offset ?: 0
        dragged = 0f
        movedFrom = null
        scope.launch(start = CoroutineStart.UNDISPATCHED) { look.up() }
    }

    fun drag(by: Float) {
        dragged += by
        makeWay()
    }

    /**
     * Moves the lifted row past a neighbour once it is halfway across it: into the place whose middle
     * is nearest its own, whatever their sizes, and back only once another place is nearer by more
     * than a little.
     */
    fun makeWay() {
        val item = item ?: return
        val order = order ?: return
        if (movedFrom == item.offset) return
        movedFrom = null
        val from = order.indexOf(key)
        if (from < 0) return
        val visible = list.layoutInfo.visibleItemsInfo
        fun neighbour(index: Int) = order.getOrNull(index)?.takeIf { it in movable }?.let { other -> visible.firstOrNull { it.key == other } }
        val spacing = list.layoutInfo.mainAxisItemSpacing
        val held = startOffset + dragged + item.size / 2f
        val here = item.offset + item.size / 2f
        val next = neighbour(from + 1)
        val previous = neighbour(from - 1)
        val to = when {
            next != null && held - here > (next.size + spacing + HYSTERESIS) / 2f -> from + 1
            previous != null && here - held > (previous.size + spacing + HYSTERESIS) / 2f -> from - 1
            else -> return
        }
        movedFrom = item.offset
        // The list keeps its first row where it is, rather than following it.
        if (minOf(from, to) <= list.firstVisibleItemIndex) list.requestScrollToItem(list.firstVisibleItemIndex, list.firstVisibleItemScrollOffset)
        this.order = order.toMutableList().apply { add(to, removeAt(from)) }
    }

    /** How far past an end of the list the lifted row is held. */
    fun overscroll(): Float {
        val item = item ?: return 0f
        val info = list.layoutInfo
        val top = startOffset + dragged
        val bottom = top + item.size
        if (top < info.viewportStartOffset) return top - info.viewportStartOffset
        if (bottom > info.viewportEndOffset) return bottom - info.viewportEndOffset
        return 0f
    }

    /** Puts the row down: where it is among the rows, or null if it can't say. */
    fun finish(): Int? {
        val index = order?.indexOf(key)
        cancel()
        return index?.takeIf { it >= 0 }
    }

    /** Lets the row go, to land where it is laid out. */
    fun cancel() {
        key = null
        order = null
        movedFrom = null
        landing = scope.launch {
            look.down()
            lifted = null
        }
    }

    private companion object {
        /** How much nearer, in pixels, another place must be before the row leaves the one it would land in. */
        const val HYSTERESIS = 8f
    }
}

@Composable
fun rememberReorder(list: LazyListState): Reorder {
    val scope = rememberCoroutineScope()
    return remember(list) { Reorder(list, scope) }
}

/**
 * How a lifted row looks, alike in every list: on its light with a shadow, and shrunk about its
 * middle while it is carried. As it lands it slides into its place and grows back, and its light
 * goes out.
 */
@Stable
class Lift internal constructor() {
    internal val scale = Animatable(1f)
    /** How much its light and its shadow show. */
    internal val light = Animatable(0f)
    /** How much of the way from its place to the finger it is drawn. */
    internal val carried = Animatable(1f)

    internal suspend fun up() {
        light.snapTo(1f)
        carried.snapTo(1f)
        scale.snapTo(1f)
        scale.animateTo(SCALE, tween(UP, easing = EaseOut))
    }

    internal suspend fun down() = coroutineScope {
        val spec = tween<Float>(DOWN, easing = EaseOut)
        listOf(carried to 0f, scale to 1f, light to 0f).map { (value, to) -> launch { value.animateTo(to, spec) } }.joinAll()
    }

    private companion object {
        const val SCALE = 0.95f
        /** How long, in milliseconds, it takes to lift, and to land. */
        const val UP = 150
        const val DOWN = 250
    }
}

/** What a lifted row lies on, in `shape`: the surface's colour lit in `light`, over a shadow. The light and the shadow go out as it lands. */
@Composable
fun Modifier.lifted(lift: Lift, shape: Shape, surface: Color, light: Color): Modifier =
    shadow(ShadowSize.Lg, shape, Opacity.ShadowStronger) { lift.light.value }
        .background(surface, shape)
        .drawBehind { drawOutline(shape.createOutline(size, layoutDirection, this), light, alpha = lift.light.value) }

/** Where the list draws its row `key`, `item`: lifted, over the others, or sliding to make way for the one that is. `fades` fades a row in and out as it comes and goes. */
fun Modifier.placed(item: LazyItemScope, reorder: Reorder, key: String, fades: Boolean = true): Modifier {
    if (reorder.lifted == key) {
        return zIndex(1f).graphicsLayer {
            val offset = reorder.offset
            if (reorder.horizontal) translationX = offset else translationY = offset
            scaleX = reorder.scale
            scaleY = reorder.scale
        }
    }
    val slide = when {
        reorder.key != null -> tween(MAKE_WAY, easing = EaseOut)
        reorder.scrolling -> null
        else -> spring(Spring.DampingRatioNoBouncy, Spring.StiffnessMediumLow, IntOffset.VisibilityThreshold)
    }
    return with(item) { if (fades) animateItem(placementSpec = slide) else animateItem(fadeInSpec = null, placementSpec = slide, fadeOutSpec = null) }
}

/** How long, in milliseconds, the rows take to make way for the lifted one. */
private const val MAKE_WAY = 200

/** Scrolls the list while the lifted row is held past one of its ends. */
@Composable
fun ReorderScrolling(reorder: Reorder, list: LazyListState) {
    LaunchedEffect(reorder.key) {
        if (reorder.key == null) return@LaunchedEffect
        while (true) {
            withFrameNanos {}
            val over = reorder.overscroll()
            if (over == 0f) continue
            list.scrollBy(over * 0.2f)
            reorder.makeWay()
        }
    }
}

/**
 * A hold lifts the row and a move drags it; a hold that doesn't move brings up its menu, and a move
 * out of the menu still drags it. `lift` is told when the row is lifted, `put` where it was put down.
 */
@Composable
fun Modifier.reorders(
    enabled: Boolean,
    key: String,
    reorder: Reorder,
    keys: () -> List<String>,
    movable: () -> Set<String>,
    openMenu: () -> Unit,
    closeMenu: () -> Unit,
    put: (Int) -> Unit,
    lift: () -> Unit = {},
): Modifier {
    val scope = rememberCoroutineScope()
    val currentKeys by rememberUpdatedState(keys)
    val currentMovable by rememberUpdatedState(movable)
    val currentOpen by rememberUpdatedState(openMenu)
    val currentClose by rememberUpdatedState(closeMenu)
    val currentPut by rememberUpdatedState(put)
    val currentLift by rememberUpdatedState(lift)
    if (!enabled) return this
    return pointerInput(key) {
        var travelled = 0f
        var moving = false
        var waiting: Job? = null
        detectDragGesturesAfterLongPress(
            onDragStart = {
                travelled = 0f
                moving = false
                reorder.start(key, currentKeys(), currentMovable())
                currentLift()
                waiting = scope.launch {
                    delay(MENU_AFTER)
                    currentOpen()
                }
            },
            onDrag = { change, amount ->
                change.consume()
                travelled += abs(amount.x) + abs(amount.y)
                if (!moving && travelled > viewConfiguration.touchSlop) {
                    moving = true
                    waiting?.cancel()
                    currentClose()
                }
                reorder.drag(if (reorder.horizontal) amount.x else amount.y)
            },
            onDragEnd = {
                waiting?.cancel()
                if (!moving) {
                    reorder.cancel()
                    currentOpen()
                    return@detectDragGesturesAfterLongPress
                }
                reorder.finish()?.let(currentPut)
            },
            onDragCancel = {
                waiting?.cancel()
                reorder.cancel()
            },
        )
    }
}

/** How long a lifted row is held still before its menu comes up. */
private const val MENU_AFTER = 500L
