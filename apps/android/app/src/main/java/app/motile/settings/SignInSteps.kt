package app.motile.settings

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.AccountSignIn
import app.motile.core.Agent
import app.motile.core.SignInEnd
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.theme.ControlSize
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.ui.CopyButton
import app.motile.ui.InputField
import app.motile.ui.InputVariant
import app.motile.ui.Spinner
import app.motile.ui.Text
import kotlinx.coroutines.delay

/** The code Codex's sign-in shows, to enter on its page, with the way to copy it. */
@Composable
fun DeviceCode(code: String, modifier: Modifier = Modifier) {
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(10.dp, Alignment.CenterHorizontally), verticalAlignment = Alignment.CenterVertically) {
        SelectionContainer {
            Text(code, style = Theme.uiMono(TextSize.Xxl, FontWeight.SemiBold), color = LocalPalette.current.foreground, maxLines = 1)
        }
        CopyButton("Copy the code") { Platform.copy(code) }
    }
}

/** What a sign-in that finishes by itself shows while it waits. */
@Composable
fun WaitingNote(text: String) {
    val muted = LocalPalette.current.mutedForeground
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        Spinner(IconSize.Md, color = muted)
        Text(text, size = TextSize.Sm, color = muted)
    }
}

/** Who an account is signed in as, with the row that opens the page it signs in on. */
fun SettingsRows.signInRows(signedInAs: String?, canFinish: Boolean = true, open: () -> Unit) {
    signedInAs?.let { who -> row { SettingsRow { RowText("Signed in as $who", color = LocalPalette.current.foreground, maxLines = 1) } } }
    row {
        SettingsLink(open, enabled = canFinish) {
            RowText(if (signedInAs == null) "Sign In" else "Sign In Again", color = LocalPalette.current.foreground)
        }
    }
}

/** `page` slid in over `base` while `pushed`, which stays as it was beneath it. */
@Composable
fun PushedPage(pushed: Boolean, base: @Composable () -> Unit, page: @Composable () -> Unit) {
    Box(Modifier.fillMaxSize()) {
        base()
        AnimatedVisibility(pushed, enter = slideInHorizontally(tween(260)) { it }, exit = slideOutHorizontally(tween(260)) { it }) {
            Box(Modifier.fillMaxSize().background(LocalPalette.current.background)) { page() }
        }
    }
}

/** The pages slid in over `base`, each over the ones before it, which stay as they were. */
@Composable
fun <T : Any> PushedPages(pages: List<T>, base: @Composable () -> Unit, page: @Composable (T) -> Unit) {
    val first = pages.firstOrNull()
    val left = remember { mutableStateOf(first) }
    LaunchedEffect(first) { if (first != null) left.value = first }
    PushedPage(first != null, base) {
        val shown = first ?: left.value ?: return@PushedPage
        PushedPages(pages.drop(1), { page(shown) }, page)
    }
}

/** The page an account signs in on: it starts the sign-in, goes back once it is done, and stops it when left before. */
@Composable
fun SignInPage(signIn: AccountSignIn, agent: Agent, canFinish: Boolean = true, start: () -> Unit, finish: () -> Unit, back: () -> Unit) {
    val store = LocalStore.current
    var waited by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { if (!signIn.pending) start() }
    LaunchedEffect(signIn.step) {
        if (signIn.step is AccountSignIn.Step.Waiting) waited = true
        if (waited && signIn.step is AccountSignIn.Step.SignedIn) back()
    }
    DisposableEffect(Unit) { onDispose { signIn.leave(store) } }
    BackHandler(onBack = back)
    CompositionLocalProvider(LocalBarBack provides back) {
        SignInStepsPage("Sign In to ${agent.title}", signIn, agent, canFinish, start, finish)
    }
}

/** A sign-in's steps, with the button that finishes one whose code is pasted here. */
@Composable
fun SignInStepsPage(title: String, signIn: AccountSignIn, agent: Agent, canFinish: Boolean, start: () -> Unit, finish: () -> Unit) {
    Column(Modifier.fillMaxSize()) {
        SettingsBar(title)
        SettingsList(Modifier.weight(1f), fadesEdges = true) { signInGroups(signIn, agent, start, finish) }
        if (signIn.pastesCode) SettingsBottomButton("Sign In", pending = signIn.finishing, disabled = !signIn.canFinish || !canFinish, onClick = finish)
    }
}

/** Signing in, step by step: the page to sign in on, then what it ends with to paste here, or the code to enter there. */
fun SettingsGroups.signInGroups(signIn: AccountSignIn, agent: Agent, start: () -> Unit, finish: () -> Unit) {
    val step = signIn.step
    if (step !is AccountSignIn.Step.Waiting) {
        val error = signIn.error
        if (error != null) {
            group(failure = error) { row { SettingsPressRow(start) { SettingsActionLabel("Try Again", Symbol.RotateCw) } } }
            return
        }
        group {
            row {
                SettingsRow {
                    val muted = LocalPalette.current.mutedForeground
                    Spinner(IconSize.Md, color = muted)
                    RowText("Starting the sign-in", color = muted)
                }
            }
        }
        return
    }
    val opens = "Opens ${AccountSignIn.page(agent)}. Copy the link to sign in on another device."
    group(header = "1. Sign in on the page", footer = listOfNotNull(opens, step.notice).joinToString("\n\n")) {
        row { SettingsPressRow({ Platform.open(step.url) }) { SettingsActionLabel("Open the Page", Symbol.SquareArrowOutUpRight) } }
        row { CopyLinkRow(step.url) }
    }
    val deviceCode = step.deviceCode
    if (deviceCode != null) {
        group(header = "2. Enter this code on the page", failure = signIn.error, footerContent = { WaitingNote("Waiting for you to enter the code") }) {
            row { SettingsRow(Modifier.padding(vertical = 4.dp)) { DeviceCode(deviceCode, Modifier.weight(1f)) } }
        }
        return
    }
    when (step.end) {
        SignInEnd.Nothing -> group(footer = "Sign in on the page. This finishes by itself.", failure = signIn.error) {
            row { SettingsRow { WaitingNote("Waiting for you to sign in") } }
        }
        SignInEnd.Address -> group(
            header = "2. Paste the address",
            footer = "Sign in on the page, then paste the address it ends on, even if that page doesn't open.",
            failure = signIn.error,
        ) { row { CodeRow("Paste the address", signIn, finish) } }
        SignInEnd.Code -> group(
            header = "2. Paste the code",
            footer = "The page shows a code once you sign in.",
            failure = signIn.error,
        ) { row { CodeRow("Code", signIn, finish) } }
    }
}

@Composable
private fun CopyLinkRow(url: String) {
    var copied by remember { mutableStateOf(false) }
    var copies by remember { mutableIntStateOf(0) }
    LaunchedEffect(copies) {
        if (!copied) return@LaunchedEffect
        delay(1200)
        copied = false
    }
    SettingsPressRow({
        Platform.copy(url)
        copied = true
        copies += 1
    }) {
        SettingsActionLabel(if (copied) "Copied" else "Copy the Link", if (copied) Symbol.Check else Symbol.Copy)
    }
}

@Composable
private fun CodeRow(placeholder: String, signIn: AccountSignIn, finish: () -> Unit) {
    FieldRow {
        Box(Modifier.weight(1f).height(ControlSize.Large.height)) {
            InputField(
                placeholder, signIn.code, { signIn.code = it }, variant = InputVariant.Bare, size = ControlSize.Large,
                monospaced = true, keyboardOptions = plainKeyboard.copy(imeAction = ImeAction.Done), onSubmit = finish,
            )
        }
    }
}
