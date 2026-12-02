package app.motile.panel

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.ScreenFloatGeometry
import app.motile.core.ScreenFloatGeometry.Edges
import app.motile.core.ScreenPlace
import app.motile.platform.Symbol
import app.motile.theme.ControlSize
import app.motile.theme.LocalPalette
import app.motile.theme.Opacity
import app.motile.theme.Radius
import app.motile.theme.ShadowSize
import app.motile.theme.shadow
import app.motile.ui.GlassSize
import app.motile.ui.Icon
import app.motile.ui.glassButton

/** The open thread's server's screen in a box over the thread, when the thread has one open. It stays inside `room`, in dp of the view it lies over. */
@Composable
fun ScreenFloatLayer(room: Rect) {
    val store = LocalStore.current
    val target = store.panelTarget ?: return
    if (!store.showsScreenFloat || room.width <= 0 || room.height <= 0) return
    key(target.key) { ScreenFloat(target.key, target.serverID, room) }
}

/** How far into and out of the box a finger takes hold of an edge to resize it, and of a corner. */
private val EDGE_REACH = 10.dp
private val CORNER_REACH = 28.dp

@Composable
private fun ScreenFloat(key: String, serverID: String, room: Rect) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    val control = remember { ScreenControl() }
    var moving by remember { mutableStateOf<Rect?>(null) }
    val aspect = store.screen.shown[serverID]?.size?.let { it.width / it.height } ?: (16f / 10f)
    val saved = store.screen.floats[key]?.frame
    val placed = if (saved == null) {
        ScreenFloatGeometry.start(room, aspect)
    } else {
        val frame = ScreenFloatGeometry.absolute(saved, room)
        ScreenFloatGeometry.kept(Rect(frame.topLeft, Size(frame.width, frame.width / aspect)), room)
    }
    val frame = moving ?: placed
    val current by rememberUpdatedState(frame)
    val shape = RoundedCornerShape(Radius.lg)
    val settle = {
        moving?.let { store.screen.place(key, it, room) }
        moving = null
    }
    Box(
        Modifier
            .offset(frame.left.dp, frame.top.dp)
            .size(frame.width.dp, frame.height.dp),
    ) {
        Box(
            Modifier
                .fillMaxSize()
                .shadow(ShadowSize.Lg, shape, Opacity.ShadowStronger)
                .clip(shape)
                .background(palette.background)
                .border(1.dp, palette.borderPopover, shape),
        ) {
            ScreenBody(serverID, ScreenPlace.Float, control)
        }
        FloatEdges(aspect, room, { current }, { moving = it }, settle)
        Row(
            Modifier
                .padding(6.dp)
                .height(GlassSize.Compact.side)
                .glassButton(CircleShape, GlassSize.Compact),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            val density = LocalDensity.current
            Box(
                Modifier
                    .size(GlassSize.Compact.side)
                    .semantics { contentDescription = "Move" }
                    .pointerInput(room) {
                        var start: Rect? = null
                        var travelled = Offset.Zero
                        detectDragGestures(
                            onDragStart = {
                                start = current
                                travelled = Offset.Zero
                            },
                            onDragEnd = settle,
                            onDragCancel = settle,
                        ) { change, by ->
                            change.consume()
                            travelled += by
                            val from = start ?: return@detectDragGestures
                            val dp = with(density) { Offset(travelled.x.toDp().value, travelled.y.toDp().value) }
                            moving = ScreenFloatGeometry.kept(from.translate(dp), room)
                        }
                    },
                contentAlignment = Alignment.Center,
            ) {
                Icon(Symbol.GripVertical, ControlSize.Regular.symbol)
            }
            ScreenButtons(ScreenPlace.Float, serverID, control)
        }
    }
}

/** The edges and corners a finger resizes the box from, with the screen's shape kept: each reaches as far out of the box as into it. */
@Composable
private fun FloatEdges(aspect: Float, room: Rect, frame: () -> Rect, move: (Rect) -> Unit, settle: () -> Unit) {
    val density = LocalDensity.current
    val sides = listOf(
        Edges(top = true) to Alignment.TopCenter, Edges(bottom = true) to Alignment.BottomCenter,
        Edges(left = true) to Alignment.CenterStart, Edges(right = true) to Alignment.CenterEnd,
        Edges(top = true, left = true) to Alignment.TopStart, Edges(top = true, right = true) to Alignment.TopEnd,
        Edges(bottom = true, left = true) to Alignment.BottomStart, Edges(bottom = true, right = true) to Alignment.BottomEnd,
    )
    Box(Modifier.fillMaxSize()) {
        for ((edges, alignment) in sides) {
            val corner = (edges.left || edges.right) && (edges.top || edges.bottom)
            val reach = if (corner) CORNER_REACH / 2 else EDGE_REACH
            val area = when {
                corner -> Modifier.size(CORNER_REACH)
                edges.left || edges.right -> Modifier.fillMaxHeight().padding(vertical = CORNER_REACH / 2).width(EDGE_REACH * 2)
                else -> Modifier.fillMaxWidth().padding(horizontal = CORNER_REACH / 2).height(EDGE_REACH * 2)
            }
            Box(
                Modifier
                    .align(alignment)
                    .offset(
                        x = if (edges.left) -reach else if (edges.right) reach else 0.dp,
                        y = if (edges.top) -reach else if (edges.bottom) reach else 0.dp,
                    )
                    .then(area)
                    .pointerInput(edges, room, aspect) {
                        var start: Rect? = null
                        var travelled = Offset.Zero
                        detectDragGestures(
                            onDragStart = {
                                start = frame()
                                travelled = Offset.Zero
                            },
                            onDragEnd = settle,
                            onDragCancel = settle,
                        ) { change, by ->
                            change.consume()
                            travelled += by
                            val from = start ?: return@detectDragGestures
                            val dp = with(density) { Offset(travelled.x.toDp().value, travelled.y.toDp().value) }
                            move(ScreenFloatGeometry.resized(from, edges, dp, aspect, room))
                        }
                    },
            )
        }
    }
}
