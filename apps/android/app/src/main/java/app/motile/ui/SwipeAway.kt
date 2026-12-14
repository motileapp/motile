package app.motile.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.VectorConverter
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlin.math.abs
import kotlin.math.sign
import kotlin.math.sqrt

/** How a toast comes in: quick at first, settling slowly. */
val ToastEasing = CubicBezierEasing(0.22f, 1f, 0.36f, 1f)

/** How a toast leaves: slow at first, then quickly. */
val ToastExitEasing = CubicBezierEasing(0.4f, 0f, 1f, 1f)

fun <T> toastTween(millis: Int = 500): FiniteAnimationSpec<T> = tween(millis, easing = ToastEasing)

fun <T> toastExitTween(millis: Int = 220): FiniteAnimationSpec<T> = tween(millis, easing = ToastExitEasing)

/** How far a toast travels as it comes and goes. */
val ToastTravel = 28.dp

/** The edges a toast can be swiped out past. */
enum class SwipeEdge { Left, Right, Top, Bottom }

/** Where a swiped toast is and how much of it shows, which its shadow follows. A new key is a new toast, which starts in place. */
@Stable
class SwipeAwayState internal constructor(internal val scope: CoroutineScope) {
    internal val offset = Animatable(Offset.Zero, Offset.VectorConverter)
    internal val shown = Animatable(1f)
    internal var size = IntSize.Zero
    /** How far down the screen it is, when not dragged. */
    internal var top = 0f
    internal var horizontal: Boolean? = null
    internal var hovering = false
    internal var throwing: Job? = null

    val alpha: Float get() = shown.value
}

@Composable
fun rememberSwipeAway(key: Any?): SwipeAwayState {
    val scope = rememberCoroutineScope()
    return remember(key) { SwipeAwayState(scope) }
}

/**
 * Lets a finger throw a toast out past one of `toward`'s edges; `holding` is told while it is dragged or hovered.
 * Past the edges it goes `under`, a bar that hides it as it goes, it goes off the screen without fading.
 */
@Composable
fun Modifier.swipeAway(
    state: SwipeAwayState,
    toward: Set<SwipeEdge>,
    holding: (Boolean) -> Unit,
    under: Set<SwipeEdge> = emptySet(),
    dismiss: () -> Unit,
): Modifier {
    val density = LocalDensity.current.density
    val hold by rememberUpdatedState(holding)
    val leave by rememberUpdatedState(dismiss)
    fun told() = hold(state.hovering || state.horizontal != null)
    // A toast replaced mid-throw keeps the new one up.
    DisposableEffect(state) {
        onDispose {
            state.throwing?.cancel()
            hold(false)
        }
    }
    return onSizeChanged { state.size = it }
        .onGloballyPositioned { state.top = it.positionInRoot().y }
        .graphicsLayer {
            translationX = state.offset.value.x
            translationY = state.offset.value.y
            alpha = state.shown.value
        }
        .pointerInput(state) {
            awaitPointerEventScope {
                while (true) {
                    val type = awaitPointerEvent().type
                    if (type != PointerEventType.Enter && type != PointerEventType.Exit) continue
                    state.hovering = type == PointerEventType.Enter
                    told()
                }
            }
        }
        .pointerInput(state, toward) {
            val tracker = VelocityTracker()
            var moved = Offset.Zero
            fun cancelled() {
                state.horizontal ?: return
                state.horizontal = null
                told()
                state.scope.launch { state.offset.animateTo(Offset.Zero, settling) }
            }
            fun released() {
                val horizontal = state.horizontal ?: return
                state.horizontal = null
                told()
                val distance = if (horizontal) moved.x else moved.y
                val velocity = tracker.calculateVelocity()
                val speed = if (horizontal) velocity.x else velocity.y
                val edge = when {
                    horizontal -> if (distance > 0) SwipeEdge.Right else SwipeEdge.Left
                    else -> if (distance > 0) SwipeEdge.Bottom else SwipeEdge.Top
                }
                val dp = abs(distance) / density
                val far = dp >= DISTANCE || (dp >= 8 && speed * distance > 0 && abs(speed) / density >= FLICK)
                // The toast thrown, not whichever is up when the throw ends.
                val thrown = leave
                // It goes on as fast as the finger let it go.
                val going = if (horizontal) Offset(velocity.x, 0f) else Offset(0f, velocity.y)
                state.throwing = state.scope.launch {
                    if (edge !in toward || !far) {
                        state.offset.animateTo(Offset.Zero, settling, going)
                        return@launch
                    }
                    val beyond = 60 * density
                    val size = state.size
                    val out = if (edge == SwipeEdge.Top && edge in under) Offset(0f, -state.top - size.height - 20 * density) else when (edge) {
                        SwipeEdge.Right -> Offset(size.width + beyond, 0f)
                        SwipeEdge.Left -> Offset(-size.width - beyond, 0f)
                        SwipeEdge.Top -> Offset(0f, -size.height - beyond)
                        SwipeEdge.Bottom -> Offset(0f, size.height + beyond)
                    }
                    if (edge !in under) launch { state.shown.animateTo(0f, tween(FADE, easing = LinearEasing)) }
                    state.offset.animateTo(out, spring(Spring.DampingRatioNoBouncy, Spring.StiffnessMediumLow), going)
                    thrown()
                }
            }
            detectDragGestures(
                onDragStart = {
                    tracker.resetTracking()
                    moved = Offset.Zero
                    state.horizontal = null
                },
                onDragEnd = { released() },
                onDragCancel = { cancelled() },
            ) { change, amount ->
                if (state.shown.targetValue == 0f) return@detectDragGestures
                change.consume()
                tracker.addPosition(change.uptimeMillis, change.position + state.offset.value)
                moved += amount
                val horizontal = state.horizontal ?: (abs(amount.x) >= abs(amount.y)).also {
                    state.horizontal = it
                    told()
                }
                val follows = if (horizontal) {
                    Offset(follow(moved.x, SwipeEdge.Right in toward, SwipeEdge.Left in toward), 0f)
                } else {
                    Offset(0f, follow(moved.y, SwipeEdge.Bottom in toward, SwipeEdge.Top in toward))
                }
                state.scope.launch { state.offset.snapTo(follows) }
            }
        }
}

/** How far a toast goes, in dp, before letting go throws it out. */
private const val DISTANCE = 40f
/** How fast a shorter flick has to go to throw it, in dp a second. */
private const val FLICK = 500f
/** How long a thrown toast takes to fade out past an edge nothing hides it under. */
private const val FADE = 300
/** How a toast let go goes back, from as fast as the finger let it go. */
private val settling = spring<Offset>(0.8f, Spring.StiffnessMediumLow)

/** How far the toast follows: all the way toward an edge it leaves by, a little the other way. */
private fun androidx.compose.ui.input.pointer.PointerInputScope.follow(moved: Float, ahead: Boolean, back: Boolean): Float {
    if (if (moved > 0) ahead else back) return moved
    return sign(moved) * 2.5f * sqrt(abs(moved) / density) * density
}
