package app.motile.composer

import android.Manifest
import android.os.SystemClock
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.ComposerScope
import app.motile.core.DeviceEngine
import app.motile.core.DictationModel
import app.motile.core.DictationNeed
import app.motile.core.LocalComposerScope
import app.motile.core.SettingsSection
import app.motile.core.SpeechLocales
import app.motile.core.VoiceProvider
import app.motile.core.VoiceTarget
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.platform.scaled
import app.motile.sidebar.UpdateLine
import app.motile.sidebar.UpdateProgress
import app.motile.sidebar.sidebarEdge
import app.motile.theme.ControlSize
import app.motile.theme.IconSize
import app.motile.theme.LocalDark
import app.motile.theme.Opacity
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.theme.value
import app.motile.ui.ActionButton
import app.motile.ui.ButtonVariant
import app.motile.ui.Icon
import app.motile.ui.LocalCloseModal
import app.motile.ui.Modal
import app.motile.ui.SheetBar
import app.motile.ui.Spinner
import app.motile.ui.Text
import app.motile.ui.ThemeDivider
import kotlin.math.max
import kotlin.math.min
import kotlinx.coroutines.delay

private val micSymbolSize = IconSize.Md

/** The microphone beside the send button. */
object ComposerMicButton {
    /** The width it takes in the row, its room before it included. */
    val room = ComposerView.sendGap + ControlSize.Regular.height
}

/**
 * The microphone beside the send button. Until dictation can record it says what it needs, while what
 * it needs downloads it shows how far it is, and the first time it records it asks for the microphone.
 * Held, it records until it is let go, and the finger's height says whether that sends, stops or drops
 * what it heard.
 */
@Composable
fun ComposerMicButton() {
    val store = LocalStore.current
    val scope = LocalComposerScope.current
    val dictation = store.dictation
    val microphone = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { dictation.answered(it) }
    LaunchedEffect(dictation.asking) {
        if (dictation.asking == scope) microphone.launch(Manifest.permission.RECORD_AUDIO)
    }
    val margin = ComposerView.margin(leading = ComposerView.sendGap, trailing = 0.dp)
    val press = { dictation.pressed(scope) }
    val need = dictation.need()
    val phase = dictation.phase(scope)
    if (phase == null && need is DictationNeed.Downloading) {
        ActionButton(
            "", picture = { ContextRing(need.fraction * 100, Theme.colors.foreground, micSymbolSize) },
            help = "Downloading dictation", variant = ButtonVariant.Ghost, round = true, margin = margin, onClick = press,
        )
    } else {
        val haptics = LocalHapticFeedback.current
        var heldBefore by remember { mutableStateOf<DictationModel.Hold?>(null) }
        // A keyboard tap as the hold starts, as Telegram does, and a tick each time letting go would do another thing.
        LaunchedEffect(dictation.hold) {
            val hold = dictation.hold
            if (phase != null && hold != null) {
                haptics.performHapticFeedback(if (heldBefore == null) HapticFeedbackType.KeyboardTap else HapticFeedbackType.SegmentFrequentTick)
            }
            heldBefore = hold
        }
        ActionButton(
            "", picture = { MicGlyph(stops = phase == DictationModel.Phase.Recording && dictation.hold == null && !dictation.pressing) },
            modifier = Modifier.holding(dictation, scope, LocalComposerPlace.current),
            help = if (phase == null) store.shortcuts.help("Dictate", "dictation.toggle") else "Stop and write it out",
            variant = when {
                phase == null -> ButtonVariant.Ghost
                dictation.hold == DictationModel.Hold.Send -> ButtonVariant.Primary
                else -> ButtonVariant.Stop
            },
            pending = phase == null && need == DictationNeed.Preparing, round = true, tint = Theme.colors.foreground, margin = margin,
            disabled = phase != null && phase != DictationModel.Phase.Recording,
        ) { if (phase == null) press() else dictation.stop() }
    }
    Modal(dictation.offered == scope, onDismiss = { dictation.offered = null }) { DictationOffer() }
}

/**
 * The press that records, held or not, and the finger's height in the composer while it is held. It
 * takes the touch ahead of the button's own click, which stays for what presses it otherwise.
 */
@Composable
private fun Modifier.holding(dictation: DictationModel, scope: ComposerScope, composer: ComposerPlace): Modifier {
    val mine = remember { ComposerPlace() }
    return onGloballyPositioned { mine.coordinates = it }.pointerInput(dictation, scope, composer) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            down.consume()
            dictation.micPressed(scope)
            var lifted = false
            try {
                while (true) {
                    val change = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id } ?: break
                    val cancelled = change.isConsumed
                    change.consume()
                    if (cancelled) break
                    val box = composer.coordinates?.takeIf { it.isAttached }
                    val button = mine.coordinates?.takeIf { it.isAttached }
                    if (box != null && button != null) {
                        val y = box.localPositionOf(button, change.position).y / density
                        val rowTop = box.localPositionOf(button, Offset.Zero).y / density
                        dictation.micMoved(DictationModel.holdZone(y, rowTop))
                    }
                    if (!change.pressed) {
                        lifted = true
                        break
                    }
                }
            } finally {
                dictation.micReleased(cancelled = !lifted)
            }
        }
    }
}

/** The microphone, or the square that stops what it records, each shrinking into the other. */
@Composable
private fun MicGlyph(stops: Boolean) {
    Box(contentAlignment = Alignment.Center) {
        Icon(Symbol.Mic, micSymbolSize, Modifier.swapped(!stops))
        Box(Modifier.swapped(stops)) { StopMark() }
    }
}

/**
 * What dictation needs before its first use, in a short sheet: what writes out what is said and
 * where the audio goes, what it downloads, and one full-width button on. A download goes on in the
 * background while the composer is used.
 */
@Composable
private fun DictationOffer() {
    val store = LocalStore.current
    val scope = LocalComposerScope.current
    val dictation = store.dictation
    val close = LocalCloseModal.current
    val target = dictation.target
    val need = dictation.need(target)
    val settings = "Open Settings" to {
        close()
        store.openSettings(SettingsSection.Voice)
    }
    val runs = target?.let { DictationOffer.runs(it, dictation) }.orEmpty()
    Column(Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.navigationBars)) {
        when {
            target == null -> Offer(
                "Choose where dictation goes",
                listOf(Symbol.Server to "One of your servers can write out what you say.", Symbol.Cloud to "Or a cloud provider, with your key."),
                settings,
            )
            need == DictationNeed.Ready -> Offer("Dictate", runs, "Start Dictating" to {
                close()
                dictation.choose(target, scope)
            })
            need is DictationNeed.Download -> Offer("Download dictation", runs + DictationOffer.download(target, need.size, dictation), "Download" to {
                close()
                dictation.download(target)
            })
            need is DictationNeed.Downloading -> Offer("Downloading dictation", runs, "Cancel Download" to {
                close()
                dictation.cancelDownload(target)
            }, primary = false) {
                Row(Modifier.padding(top = 16.dp), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.weight(1f)) { UpdateProgress(need.fraction) }
                    Text("${(need.fraction * 100).toInt()}%", style = Theme.uiDigits(TextSize.Xs), color = Theme.colors.mutedStrongerForeground)
                }
            }
            need == DictationNeed.Preparing -> Offer("Getting dictation ready", listOf(Symbol.Cpu to "Once, after its download."), preparing = true)
            need is DictationNeed.Failed -> Offer("Dictation didn’t download", listOf(Symbol.TriangleAlert to (need.error ?: "The download stopped.")), "Try Again" to {
                close()
                dictation.download(target)
            })
            need == DictationNeed.Offline -> Offer(
                "${dictation.serverName(target.server.orEmpty())} isn’t connected",
                listOf(Symbol.Lock to "Dictation sends your audio there and nowhere else."),
                settings,
            )
            need == DictationNeed.Unavailable -> Offer(DictationOffer.unavailable(target, dictation), runs, settings)
            else -> Offer(
                "No ${SpeechLocales.name(dictation.settings.language)} dictation here",
                listOf(Symbol.Globe to "Choose another language, or where your audio goes."),
                settings,
            )
        }
    }
}

object DictationOffer {
    /** Where the audio of `target` goes, said before its first use. */
    fun destination(target: VoiceTarget, dictation: DictationModel): String = when (target) {
        VoiceTarget.Device -> "Written out on this ${Platform.device}, so what you say never leaves it."
        is VoiceTarget.Server -> "Written out on ${dictation.serverName(target.server)}. Your audio goes there and nowhere else."
        is VoiceTarget.Cloud -> "Sent to ${VoiceProvider.name(target.provider)} with the key on ${dictation.serverName(target.server)}, which writes it out."
    }

    /** What writes out what is said, and where the audio goes. */
    fun runs(target: VoiceTarget, dictation: DictationModel): List<Pair<Symbol, String>> = when (target) {
        VoiceTarget.Device -> {
            val model = if (dictation.deviceEngine == DeviceEngine.Google) "Google’s speech model" else "Whisper"
            listOf(Symbol.Mic to "$model writes out what you say.", Symbol.Lock to "It runs on this ${Platform.device}, so your audio never leaves it.")
        }
        is VoiceTarget.Server -> {
            val name = dictation.serverName(target.server)
            listOf(Symbol.Server to "Whisper on $name writes out what you say.", Symbol.Lock to "Your audio goes to $name and nowhere else.")
        }
        is VoiceTarget.Cloud -> listOf(
            Symbol.Cloud to "${VoiceProvider.name(target.provider)} writes out what you say.",
            Symbol.KeyRound to "With the key on ${dictation.serverName(target.server)}.",
        )
    }

    /** What is downloaded, and where. */
    fun download(target: VoiceTarget, size: String?, dictation: DictationModel): Pair<Symbol, String> {
        val what = size?.let { "$it, downloaded" } ?: "Downloaded"
        val server = target.server ?: return Symbol.Download to "$what once. Then it works offline."
        return Symbol.Download to "$what once on ${dictation.serverName(server)}."
    }

    fun unavailable(target: VoiceTarget, dictation: DictationModel): String = when (target) {
        is VoiceTarget.Cloud -> "Add a key for ${VoiceProvider.name(target.provider)}"
        is VoiceTarget.Server -> "${dictation.serverName(target.server)} can’t write out speech"
        VoiceTarget.Device -> "This ${Platform.device} can’t write out speech"
    }
}

/** The offer in its sheet: the title in the sheet's bar, the notes, each beside its symbol, what `below` adds and the full-width button on. */
@Composable
private fun Offer(
    title: String, notes: List<Pair<Symbol, String>>, answer: Pair<String, () -> Unit>? = null, primary: Boolean = true, preparing: Boolean = false,
    below: @Composable () -> Unit = {},
) {
    SheetBar(title)
    Column(Modifier.padding(start = 16.dp, end = 16.dp, top = 4.dp, bottom = 16.dp)) {
        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            notes.forEachIndexed { index, (symbol, text) ->
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    val level = Modifier.padding(top = 3.dp)
                    if (preparing && index == 0) {
                        Spinner(IconSize.Sm, level, color = Theme.colors.mutedForeground)
                    } else {
                        Icon(symbol, IconSize.Sm, level, color = Theme.colors.mutedForeground)
                    }
                    Text(text, size = TextSize.Sm, color = Theme.colors.mutedForeground)
                }
            }
        }
        below()
        answer?.let {
            ActionButton(
                it.first, modifier = Modifier.fillMaxWidth().padding(top = 22.dp), variant = if (primary) ButtonVariant.Primary else ButtonVariant.Secondary,
                size = ControlSize.Large, round = true, fills = true, onClick = it.second,
            )
        }
    }
}

/**
 * The button at the start of the composer's row: the way to drop a recording while it records, the
 * way to attach otherwise. Its plus turns into the cross and back. While the microphone is held, it
 * says what letting go does by its colour: grey sends, blue stops and red drops what it heard.
 */
@Composable
fun ComposerLeadingButton(dictating: Boolean) {
    val dictation = LocalStore.current.dictation
    val hold = dictation.hold.takeIf { dictating }
    val turn by animateFloatAsState(if (dictating) 45f else 0f, tween(250), label = "turn")
    if (!dictating) {
        return AttachMenu(Modifier.graphicsLayer {
            rotationZ = turn
            transformOrigin = TransformOrigin(1f - (ControlSize.Regular.height / 2 + 1.dp).toPx() / size.width, 0.5f)
        })
    }
    ActionButton(
        "", picture = { LeadingGlyph(turn, hold) }, help = "Cancel dictation", variant = hold?.variant ?: ButtonVariant.Ghost, round = true,
        tint = if (hold == null) Theme.colors.foreground else hold.tint, margin = ComposerView.margin(leading = ComposerView.edge),
    ) { dictation.cancel() }
}

/**
 * The first button's symbol while it dictates: the plus turned into the cross that drops it, or while
 * the microphone is held, the square that stops it and the cross, each shrinking into the next.
 */
@Composable
private fun LeadingGlyph(turn: Float, hold: DictationModel.Hold?) {
    Box(contentAlignment = Alignment.Center) {
        Icon(Symbol.Plus, IconSize.Xl, Modifier.swapped(hold == null).graphicsLayer { rotationZ = turn })
        Box(Modifier.swapped(hold == DictationModel.Hold.Send || hold == DictationModel.Hold.Stop)) { StopMark() }
        Icon(Symbol.X, micSymbolSize, Modifier.swapped(hold == DictationModel.Hold.Cancel))
    }
}

/** Grows in while `shown`, and shrinks out as another symbol in its place grows in. */
@Composable
private fun Modifier.swapped(shown: Boolean): Modifier {
    val grown by animateFloatAsState(if (shown) 1f else 0f, tween(200), label = "swapped")
    return graphicsLayer {
        alpha = grown
        scaleX = 0.4f + 0.6f * grown
        scaleY = scaleX
    }
}

private val DictationModel.Hold.variant: ButtonVariant
    get() = when (this) {
        DictationModel.Hold.Send -> ButtonVariant.Stop
        DictationModel.Hold.Stop -> ButtonVariant.Primary
        DictationModel.Hold.Cancel -> ButtonVariant.Danger
    }

private val DictationModel.Hold.tint: Color?
    @Composable get() = if (this == DictationModel.Hold.Send) Theme.colors.mutedForeground else null

private val DictationModel.Hold.release: String
    get() = when (this) {
        DictationModel.Hold.Send -> "Release to send"
        DictationModel.Hold.Stop -> "Release to stop"
        DictationModel.Hold.Cancel -> "Release to cancel"
    }

/**
 * What the composer's row shows between the plus and the microphone while it records: the voice as it
 * comes and how long it has gone, and while the microphone is held what letting go does. Once stopped,
 * the wave fades out under "Transcribing".
 */
@Composable
fun DictationBar() {
    val store = LocalStore.current
    val dictation = store.dictation
    val phase = dictation.phase(LocalComposerScope.current)
    val recording = phase == DictationModel.Phase.Recording
    val working = phase != null && !recording
    val dimmed by animateFloatAsState(if (working) Opacity.Disabled.value(LocalDark.current) else 1f, tween(WAVE_FADE), label = "dim")
    val waved by animateFloatAsState(if (working) 0f else 1f, tween(WAVE_FADE), label = "wave")
    Row(
        Modifier.fillMaxWidth().height(ControlSize.Regular.height).padding(start = AFTER_CROSS, end = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically,
    ) {
        dictation.hold?.takeIf { recording }?.let {
            val text = if (dictation.keysHeld) "${it.release} · Backspace to cancel" else it.release
            Text(text, Modifier.padding(start = 6.dp), size = TextSize.Xs, color = Theme.colors.mutedForeground, maxLines = 1)
        }
        Box(Modifier.weight(1f).fillMaxHeight(), contentAlignment = Alignment.Center) {
            DictationWave(dictation.levels, Modifier.fillMaxSize().alpha(waved).padding(vertical = 4.dp))
            WorkUnderWay(working, cleaning = phase == DictationModel.Phase.Cleaning) { dictation.skipCleanup() }
        }
        Box(Modifier.alpha(dimmed)) { Elapsed(dictation.startedAt, running = recording) }
    }
}

/** The room between the cross's light and the wave, beside the cross's own margin. */
private val AFTER_CROSS = 1.dp

/** How long the wave takes to fade out once it stops, before what is under way shows in its place. */
private const val WAVE_FADE = 250

/** "Transcribing" where the wave was, or "Cleaning up" with the way to skip it. */
@Composable
private fun WorkUnderWay(shown: Boolean, cleaning: Boolean, skip: () -> Unit) {
    AnimatedVisibility(shown, Modifier.fillMaxSize(), enter = fadeIn(tween(WAVE_FADE, delayMillis = WAVE_FADE)), exit = fadeOut(tween(150))) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            if (!cleaning) return@Box ShimmerText("Transcribing")
            CenteredBesideEnd(
                words = { ShimmerText("Cleaning up") },
                button = { ActionButton("Skip", help = "Insert what was written out, without the cleanup", variant = ButtonVariant.Ghost, size = ControlSize.Small, onClick = skip) },
            )
        }
    }
}

/** Between the words and the button of `CenteredBesideEnd` at the least, and the button's room from the end. */
private val BESIDE_END_GAP = 12.dp
private val BESIDE_END_INSET = 4.dp

/**
 * Words in the middle and a button at the end, 4dp in. The words move over when they would come closer to the button than
 * 12dp, and are cut short when there is no room left for them.
 */
@Composable
private fun CenteredBesideEnd(words: @Composable () -> Unit, button: @Composable () -> Unit) {
    Layout(contents = listOf(words, button), Modifier.fillMaxSize()) { (texts, buttons), constraints ->
        val width = constraints.maxWidth
        val height = constraints.maxHeight
        val gap = BESIDE_END_GAP.roundToPx()
        val end = buttons.first().measure(Constraints())
        val endX = width - BESIDE_END_INSET.roundToPx() - end.width
        val text = texts.first().measure(Constraints(maxWidth = max(0, endX - gap)))
        val x = ((width - text.width) / 2).coerceAtMost(endX - gap - text.width).coerceAtLeast(0)
        layout(width, height) {
            end.place(endX, (height - end.height) / 2)
            text.place(x, (height - text.height) / 2)
        }
    }
}

/** How long it has recorded, ticking each second while `running`. */
@Composable
private fun Elapsed(since: Long, running: Boolean) {
    var now by remember { mutableLongStateOf(SystemClock.elapsedRealtime()) }
    LaunchedEffect(since, running) {
        while (running) {
            now = SystemClock.elapsedRealtime()
            delay(1000 - (now - since) % 1000)
        }
    }
    Text(DictationModel.elapsed(now - since), style = Theme.uiDigits(TextSize.Xs), color = Theme.colors.mutedStrongerForeground, maxLines = 1)
}

/** Muted text with a band of light sweeping across it, for work under way. */
@Composable
fun ShimmerText(text: String) {
    val colors = Theme.colors
    val phase by rememberInfiniteTransition(label = "shimmer").animateFloat(
        0f, 1f, infiniteRepeatable(tween(1600, easing = LinearEasing)), label = "shimmer",
    )
    Box {
        Text(text, size = TextSize.Sm, color = colors.mutedForeground, maxLines = 1)
        Text(
            text,
            Modifier
                .graphicsLayer(compositingStrategy = CompositingStrategy.Offscreen)
                .drawWithContent {
                    drawContent()
                    val band = size.width * 0.6f
                    val from = -band + (size.width + band) * phase
                    val light = Brush.horizontalGradient(listOf(Color.Transparent, Color.Black, Color.Transparent), startX = from, endX = from + band)
                    drawRect(light, blendMode = BlendMode.DstIn)
                },
            size = TextSize.Sm, color = colors.foreground, maxLines = 1,
        )
    }
}

/**
 * The wave's levels as they scroll in from the right, one a stretch, and how far the newest has come in.
 * Near the left edge the bars are drawn into a dot, which shrinks to nothing as it goes.
 */
@Stable
class WaveLevels {
    var levels by mutableStateOf(emptyList<Float>())
        private set
    var now by mutableLongStateOf(0L)
    private var arrived = 0L
    /** The wave's width in pitches. */
    var room by mutableFloatStateOf(0f)

    fun take(levels: List<Float>) {
        this.levels = levels.takeLast(room.toInt() + 2)
        arrived = now
    }

    /** Pitches from the left edge to the middle of each level, newest last. */
    fun positions(): List<Float> {
        val moved = ((now - arrived).toFloat() / STRETCH).coerceIn(0f, 1f)
        return levels.indices.map { index -> room - (levels.size - 1 - index + moved) - 0.5f }
    }

    companion object {
        /** Milliseconds of a stretch. */
        const val STRETCH = 60L
        /** Quieter than this is the room rather than the voice, drawn as a dot. */
        const val QUIET = 0.02f
        /** The pitches over which a bar is drawn into a dot. */
        const val VACUUM = 3f

        /** The width and height of a level's mark, `at` pitches from the left edge: a bar, then drawn into a dot over the last pitches, which shrinks to nothing. */
        fun mark(level: Float, at: Float, bar: Float, dot: Float, height: Float): Pair<Float, Float> {
            val loud = level > QUIET
            val width = if (loud) bar else dot
            val tall = if (loud) max(bar, level * height) else dot
            if (at >= VACUUM) return width to tall
            if (at >= 1f) {
                val left = (at - 1f) / (VACUUM - 1f)
                return (dot + (width - dot) * left) to (dot + (tall - dot) * left)
            }
            val shrunk = dot * at.coerceIn(0f, 1f)
            return shrunk to shrunk
        }
    }
}

/** The voice as it comes: a capsule for each stretch of it and a dot where it was quiet, scrolling left. Once the levels stop, it stands still. */
@Composable
fun DictationWave(levels: List<Float>, modifier: Modifier = Modifier) {
    val colors = Theme.colors
    val wave = remember { WaveLevels() }
    val pitch = scaled(6f).dp
    val bar = scaled(3f).dp
    val dot = scaled(2f).dp
    LaunchedEffect(Unit) {
        while (true) withFrameMillis { wave.now = it }
    }
    LaunchedEffect(levels) { wave.take(levels) }
    val step = with(LocalDensity.current) { pitch.toPx() }
    Canvas(modifier.onSizeChanged { wave.room = it.width / step }) {
        val middle = size.height / 2
        for ((index, at) in wave.positions().withIndex()) {
            if (at <= 0f) continue
            val level = wave.levels[index]
            val (width, height) = WaveLevels.mark(level, at, bar.toPx(), dot.toPx(), size.height)
            if (width <= 0f) continue
            val color = if (level > WaveLevels.QUIET) colors.foreground else colors.mutedStrongestPlusForeground
            drawRoundRect(color, Offset(at * step - width / 2, middle - height / 2), Size(width, min(height, size.height)), CornerRadius(width / 2))
        }
    }
}

/** What dictation needs downloading in the sidebar: how far it is, the way to stop it, then Google's model made ready, and that it is. */
object DictationRow {
    fun shows(dictation: DictationModel): Boolean {
        if (!dictation.available) return false
        return when (dictation.need()) {
            is DictationNeed.Downloading, DictationNeed.Preparing -> true
            is DictationNeed.Failed -> dictation.settings.target != null
            else -> dictation.justReady
        }
    }
}

@Composable
fun DictationRow() {
    val dictation = LocalStore.current.dictation
    val colors = Theme.colors
    val inset = Modifier.padding(horizontal = sidebarEdge, vertical = 6.dp)
    Column {
        ThemeDivider()
        when (val need = dictation.need()) {
            is DictationNeed.Downloading -> Column(inset, verticalArrangement = Arrangement.spacedBy(5.dp)) {
                UpdateLine("Downloading dictation", Symbol.Mic, tint = colors.foreground) {
                    Text("${(need.fraction * 100).toInt()}%", style = Theme.uiDigits(TextSize.Xs), color = colors.mutedStrongerForeground)
                    ActionButton(icon = Symbol.X, help = "Cancel the download", size = ControlSize.Small) { dictation.cancelDownload() }
                }
                UpdateProgress(need.fraction)
            }
            is DictationNeed.Failed -> Column(inset, verticalArrangement = Arrangement.spacedBy(4.dp)) {
                UpdateLine("Dictation didn’t download", Symbol.TriangleAlert) {
                    ActionButton("Try Again", size = ControlSize.Small) { dictation.download() }
                }
                need.error?.let { Text(it, size = TextSize.Xs, color = colors.mutedForeground) }
            }
            DictationNeed.Preparing -> UpdateLine("Getting dictation ready", Symbol.Mic, inset, tint = colors.foreground) {
                Spinner(ControlSize.Small.symbol, color = colors.mutedForeground)
            }
            else -> UpdateLine("Dictation is ready", Symbol.CircleCheck, inset, tint = colors.success)
        }
    }
}

/**
 * What dictation hears, after the draft in the composer's text. Its new words come in the working
 * colour, then a sweep settles them into the muted one, oldest first, and goes on to the words that
 * come meanwhile. What the recognizer rewrites changes as it is.
 */
@Stable
class DictationPending {
    private var shown by mutableStateOf("")
    /** The characters before it are muted from the start. */
    private var colorFrom = 0
    /** How far the sweep has come, in characters, its edge soft for [EDGE] of them. */
    private var front by mutableFloatStateOf(0f)
    private var target = 0f
    /** Characters a millisecond. */
    private var speed = 0f

    /** Sweeps the colour of what `heard` adds to what was shown, drawing each frame until it is done. */
    suspend fun show(heard: String) {
        if (heard == shown) return
        if (heard.isEmpty()) {
            shown = ""
            colorFrom = 0
            front = 0f
            target = 0f
            return
        }
        val added = max(shown.commonPrefixWith(heard).length, shown.length)
        colorFrom = min(colorFrom, heard.length)
        if (added < heard.length) {
            if (front >= target) {
                colorFrom = added
                front = added.toFloat()
            }
            target = heard.length + EDGE
            speed = (target - front) / SWEEP
        }
        shown = heard
        var movedAt = SystemClock.uptimeMillis()
        while (front < target) {
            withFrameMillis {}
            val now = SystemClock.uptimeMillis()
            front = min(target, front + speed * (now - movedAt))
            movedAt = now
        }
    }

    /** How far each character of `heard` has settled from the working colour into the muted one, from 0 to 1. */
    fun settled(heard: String): FloatArray = FloatArray(heard.length) { settled(it, front, colorFrom) }

    companion object {
        /** Milliseconds the sweep takes over what came at once. */
        const val SWEEP = 900f
        /** Characters the sweep's edge is soft over. */
        const val EDGE = 6f

        /** How far the character at `index` has settled, with the sweep at `front` over what came from `from`. */
        fun settled(index: Int, front: Float, from: Int): Float {
            if (index < from) return 1f
            return ((front - index) / EDGE).coerceIn(0f, 1f)
        }
    }
}
