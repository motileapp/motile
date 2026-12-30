package app.motile.ui

import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import app.motile.core.Engagement
import app.motile.layout.KeyboardFocus
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import app.motile.platform.Symbol
import app.motile.theme.ControlSize
import app.motile.theme.LocalPalette
import app.motile.theme.LocalSurface
import app.motile.theme.Surface
import app.motile.theme.Theme
import androidx.compose.ui.unit.dp

/** How a field is set off from what it lies on. */
enum class InputVariant {
    /** A fill alone. */
    Filled,
    /** No background or height of its own, for a field that lies on glass, with its symbol in the foreground. */
    Bare,
    /**
     * A bare field that reaches the end of the capsule it lies on, whose clear button is a circle in
     * that end, as far from its side as from its top and bottom.
     */
    Capsule,
}

/**
 * A line to type in, as tall as a button of its size, with a symbol before it when it has one and a
 * button that empties it when it is `clearable`, as Esc does while it has text. A `secure` one shows
 * dots for what is typed. As in Android's own forms, the keyboard's action key on a field that isn't
 * the form's `last` shows Next and goes to the next field; on the last it runs `onSubmit` while it is
 * `ready`, as the form's button is enabled, and puts the keyboard away until then.
 */
@Composable
fun InputField(
    placeholder: String,
    text: String,
    onTextChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    icon: Symbol? = null,
    iconColor: Color? = null,
    variant: InputVariant = InputVariant.Filled,
    size: ControlSize = ControlSize.Regular,
    clearable: Boolean = false,
    monospaced: Boolean = false,
    secure: Boolean = false,
    focusRequester: FocusRequester? = null,
    onFocusChange: ((Boolean) -> Unit)? = null,
    keyboardOptions: KeyboardOptions = KeyboardOptions.Default,
    onSubmit: (() -> Unit)? = null,
    ready: Boolean = true,
    last: Boolean = true,
    /** Selects all it has each time it changes, so that what is typed next replaces it. */
    selectAllRequests: Int = 0,
) {
    val palette = LocalPalette.current
    var field by remember { mutableStateOf(TextFieldValue(text, TextRange(text.length))) }
    val value = if (field.text == text) field else TextFieldValue(text, TextRange(text.length))
    val latest by rememberUpdatedState(text)
    LaunchedEffect(selectAllRequests) {
        if (selectAllRequests == 0) return@LaunchedEffect
        field = TextFieldValue(latest, TextRange(0, latest.length))
    }
    val bare = variant != InputVariant.Filled
    val capsule = variant == InputVariant.Capsule
    val focus = focusRequester ?: remember { FocusRequester() }
    val clears = clearable && text.isNotEmpty()
    val clearSize = if (size == ControlSize.Regular) ControlSize.Inset else ControlSize.Small
    val clearInset = (size.height - clearSize.height) / 2
    val enabled = LocalEnabled.current
    val height = if (bare) Modifier.fillMaxHeight() else Modifier.height(size.height)
    val submit = onSubmit.takeIf { ready && last }
    val action = when {
        submit != null -> keyboardOptions.imeAction.takeUnless { it == ImeAction.Default } ?: ImeAction.Done
        last -> ImeAction.Done
        else -> ImeAction.Next
    }
    val options = keyboardOptions.copy(imeAction = action)
    Row(
        modifier
            .then(height)
            .fieldFrame(size, filled = !bare)
            .keepsKeyboard()
            .clickable(interactionSource = null, indication = null, enabled = enabled) { focus.requestFocus() }
            .padding(
                start = size.padding - fieldInset,
                end = when {
                    clears && capsule -> 0.dp
                    clears -> clearInset
                    else -> size.padding - fieldInset
                },
            ),
        horizontalArrangement = Arrangement.spacedBy(size.gap),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (icon != null) Icon(icon, size.smallSymbol, color = iconColor ?: if (bare) palette.foreground else palette.mutedStrongerForeground)
        val style = fieldStyle(size, monospaced, palette.foreground)
        BasicTextField(
            value = value,
            onValueChange = {
                field = it
                if (it.text == text) return@BasicTextField
                Engagement.shared?.interacted()
                onTextChange(it.text)
            },
            modifier = Modifier
                .weight(1f)
                .focusRequester(focus)
                .onFocusChanged {
                    // Keybindings read whether a field has the keys.
                    KeyboardFocus.editable = it.isFocused
                    onFocusChange?.invoke(it.isFocused)
                }
                .onEscape(if (clears) ({ onTextChange("") }) else null),
            enabled = enabled,
            singleLine = true,
            textStyle = style,
            cursorBrush = SolidColor(palette.foreground),
            visualTransformation = if (secure) PasswordVisualTransformation() else VisualTransformation.None,
            keyboardOptions = if (secure) options.copy(keyboardType = KeyboardType.Password) else options,
            keyboardActions = KeyboardActions {
                if (submit != null) return@KeyboardActions submit()
                defaultKeyboardAction(if (last) ImeAction.Done else ImeAction.Next)
            },
            decorationBox = { field ->
                Box(contentAlignment = Alignment.CenterStart) {
                    if (text.isEmpty()) Text(placeholder, style = style, color = palette.mutedStrongerForeground, maxLines = 1)
                    field()
                }
            },
        )
        if (clears && capsule) {
            Box(Modifier.fillMaxHeight().aspectRatio(1f), contentAlignment = Alignment.Center) {
                ActionButton(icon = Symbol.X, help = "Clear", symbolSize = ControlSize.Regular.symbol, round = true) { onTextChange("") }
            }
        } else if (clears) {
            ActionButton(icon = Symbol.X, help = "Clear", size = clearSize) { onTextChange("") }
        }
    }
}

/** The text of a field of the size. */
internal fun fieldStyle(size: ControlSize, monospaced: Boolean, color: Color): TextStyle {
    val style = if (monospaced) Theme.uiMono(size.textSize) else Theme.ui(size.textSize)
    return style.copy(color = color)
}

/** The fill of a field of the size, with no border, focused or not. On a card, which is as dark as input, it takes the card's accent. */
@Composable
fun Modifier.fieldFrame(size: ControlSize, filled: Boolean = true): Modifier {
    if (!filled) return this
    val surface = LocalSurface.current
    val fill = if (surface == Surface.Card) surface.color(Surface.Layer.Box) else LocalPalette.current.input
    return background(fill, RoundedCornerShape(size.radius))
}

/** How much nearer its sides a field's text stands than a button's words do. */
internal val fieldInset = 2.dp
