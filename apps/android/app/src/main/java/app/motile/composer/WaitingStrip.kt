package app.motile.composer

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.Approval
import app.motile.core.AskCard
import app.motile.platform.Symbol
import app.motile.theme.TextSize
import app.motile.theme.iconSize
import app.motile.theme.LocalForeground
import app.motile.theme.Palette
import app.motile.theme.Radius
import app.motile.theme.Theme
import app.motile.ui.ActionButton
import app.motile.ui.beside
import app.motile.ui.ButtonVariant
import app.motile.ui.FadingScroll
import app.motile.ui.Icon
import app.motile.ui.OptionCard
import app.motile.ui.Text

/**
 * The tool call the agent waits with, above the composer: it is allowed or refused, and one that
 * asks questions is answered. The calls behind it wait their turn.
 */
object WaitingStrip {
    val padding = 12.dp
    internal val targetInset = 10.dp
    internal val targetInsetVertical = 8.dp
}

@Composable
fun WaitingStrip(approval: Approval, count: Int, modifier: Modifier = Modifier) {
    Box(modifier.fillMaxWidth().composerStrip(ComposerStrip.Edge.Top, height = null)) {
        val card = approval.card
        when {
            card != null -> key(approval.id) { AskCardView(approval, card, count) }
            approval.questions.isEmpty() -> Call(approval, count)
            else -> key(approval.id) { QuestionsView(approval, Modifier.padding(WaitingStrip.padding)) }
        }
    }
}

@Composable
private fun Call(approval: Approval, count: Int) {
    val store = LocalStore.current
    val palette = Theme.colors
    val padding = WaitingStrip.padding
    // Eight lines of a command, after which it scrolls inside its box.
    val targetHeight = with(LocalDensity.current) { Theme.codeLineHeight.toDp() } * 8 + WaitingStrip.targetInsetVertical * 2
    Column(Modifier.fillMaxWidth().padding(padding), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        CompositionLocalProvider(LocalForeground provides palette.warning) {
            WaitingTitle(approval.title, approval.symbol, if (count > 1) "1 of $count" else null)
        }
        if (approval.target.isNotEmpty()) {
            val typeset = remember(approval, palette) { typesetTarget(approval, palette) }
            FadingScroll(
                targetHeight,
                Modifier.weight(1f, fill = false).fillMaxWidth().background(palette.borderComposer, RoundedCornerShape(Radius.md)),
            ) {
                Text(
                    typeset, Modifier.padding(horizontal = WaitingStrip.targetInset, vertical = WaitingStrip.targetInsetVertical),
                    style = Theme.inlineCodeFont.copy(lineHeight = Theme.codeLineHeight), color = palette.foreground,
                )
            }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End, verticalAlignment = Alignment.CenterVertically) {
            ActionButton(approval.refuseLabel, margin = beside(end = ComposerStrip.gap)) { store.answer(approval, allow = false) }
            ActionButton(approval.allowLabel, variant = ButtonVariant.Warning) { store.answer(approval, allow = true) }
        }
    }
}

/**
 * An ask the server made for its agent: to link its server to another, with the ways it can go, or
 * to move the thread there, saying when that links them first. Answering waits for the links.
 */
@Composable
private fun AskCardView(approval: Approval, card: AskCard, count: Int) {
    val store = LocalStore.current
    val palette = Theme.colors
    val answering = approval.id in store.answeringCards
    var direction by remember { mutableStateOf((card as? AskCard.Link)?.choices?.firstOrNull()?.direction) }
    Column(Modifier.fillMaxWidth().padding(WaitingStrip.padding), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        CompositionLocalProvider(LocalForeground provides palette.warning) {
            WaitingTitle(approval.title, if (card is AskCard.Move) Symbol.ArrowRightLeft else Symbol.Link, if (count > 1) "1 of $count" else null)
        }
        card.reason?.let { Text("“$it”", size = TextSize.Sm, color = palette.foreground) }
        when (card) {
            is AskCard.Link -> Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                for (choice in card.choices) {
                    OptionCard(
                        choice.label, direction == choice.direction, { direction = choice.direction }, detail = choice.detail, disabled = answering,
                        symbol = if (choice.direction == "one_way") Symbol.ArrowRight else Symbol.ArrowRightLeft,
                    )
                }
            }
            is AskCard.Move -> card.linksFirst?.let { note ->
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                    Icon(Symbol.Link, iconSize(text = TextSize.Xs), color = palette.mutedForeground)
                    Text(note, size = TextSize.Xs, color = palette.mutedForeground)
                }
            }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End, verticalAlignment = Alignment.CenterVertically) {
            ActionButton(approval.refuseLabel, margin = beside(end = ComposerStrip.gap), disabled = answering) {
                if (card is AskCard.Link) store.answerLink(approval, null) else store.answerMove(approval, allow = false)
            }
            ActionButton(approval.allowLabel, variant = ButtonVariant.Warning, pending = answering) {
                if (card is AskCard.Link) store.answerLink(approval, direction) else store.answerMove(approval, allow = true)
            }
        }
    }
}

/** What the tool acts on, in the code colours of its spans. */
private fun typesetTarget(approval: Approval, palette: Palette): AnnotatedString {
    val syntax = Theme.syntax(palette)
    val target = approval.target
    val spans = approval.targetSpans
    return buildAnnotatedString {
        append(target)
        var index = 0
        while (index + 2 < spans.size) {
            val start = spans[index]
            val end = start + spans[index + 1]
            val colour = spans[index + 2]
            index += 3
            if (start < 0 || end > target.length || colour <= 0 || colour >= syntax.size) continue
            addStyle(SpanStyle(color = syntax[colour]), start, end)
        }
    }
}

/** What a waiting strip is about, and which of several it is. */
@Composable
fun WaitingTitle(title: String, symbol: Symbol, place: String?, modifier: Modifier = Modifier) {
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
        Icon(symbol, iconSize(text = TextSize.Xs))
        Text(title, Modifier.weight(1f, fill = false), size = TextSize.Xs, weight = FontWeight.SemiBold, maxLines = 1)
        if (place != null) Text(place, style = Theme.uiDigits(TextSize.Xs), color = Theme.colors.mutedForeground, maxLines = 1)
    }
}
