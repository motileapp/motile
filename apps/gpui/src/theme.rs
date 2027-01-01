//! Colours, type and sizes for the whole app, the same as the Mac app's `Theme.swift`. The
//! design tokens are generated into `tokens.rs` from `packages/theme/tokens.json`; `colors(cx)`
//! gives them in the appearance the window has now, with the colours made from them.

use std::sync::OnceLock;

use gpui_kit::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Appearance; 3] = [Appearance::System, Appearance::Light, Appearance::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Appearance::System => "System",
            Appearance::Light => "Light",
            Appearance::Dark => "Dark",
        }
    }
}

pub use crate::tokens::{IconSize, Opacity, Radius, ShadowSize, TextSize, Tokens};

impl TextSize {
    const ALL: [TextSize; 7] =
        [TextSize::Xxs, TextSize::Xs, TextSize::Sm, TextSize::Md, TextSize::Lg, TextSize::Xl, TextSize::Xxl];

    /// The size nearest to `points`, for text sized from something else, like the disc it is on.
    pub fn nearest(points: f32) -> TextSize {
        Self::ALL
            .into_iter()
            .min_by(|a, b| (a.points() - points).abs().total_cmp(&(b.points() - points).abs()))
            .unwrap_or(TextSize::Md)
    }
}

impl From<TextSize> for Pixels {
    fn from(size: TextSize) -> Self {
        px(size.points())
    }
}

impl From<TextSize> for AbsoluteLength {
    fn from(size: TextSize) -> Self {
        px(size.points()).into()
    }
}

/// The design tokens of one appearance, with the colours made from them. Every colour the app
/// shows is one of these; a view never makes a colour of its own.
#[derive(Clone, Copy)]
pub struct Colors {
    tokens: Tokens,
    pub dark: bool,
    /// A reply's text.
    pub prose_foreground: Hsla,
    /// The text colours as they are in the dark, for what lies over a picture.
    pub foreground_over_picture: Hsla,
    pub muted_foreground_over_picture: Hsla,
    /// The video player's controls as they are in the dark: the background's accent, its edge's
    /// colour when lit, inside a line of the strongest accent. Its sliders fill with the stronger one.
    #[cfg_attr(not(target_os = "macos"), expect(dead_code, reason = "only the Mac's video player reads it"))]
    pub control_over_picture: Hsla,
    #[cfg_attr(not(target_os = "macos"), expect(dead_code, reason = "only the Mac's video player reads it"))]
    pub control_lit_over_picture: Hsla,
    /// A colour's wash: the colour at color-tint. Chips, notices, diff lines.
    #[expect(dead_code, reason = "for the views still to be ported")]
    pub primary_tint: Hsla,
    pub primary_tint_stronger: Hsla,
    pub destructive_tint: Hsla,
    pub success_tint: Hsla,
    pub warning_tint: Hsla,
    /// What marks something quietly, like a default or the keys that pick a row.
    pub accent_tint: Hsla,
    /// The line under highlighted words.
    pub highlight: Hsla,
    /// What lies over the window behind a modal or the media viewer.
    pub scrim: Hsla,
    /// The scrim behind small text over a picture.
    pub scrim_stronger: Hsla,
    /// The colours code is highlighted with, by the core's palette index.
    pub syntax: [Hsla; 16],
}

impl std::ops::Deref for Colors {
    type Target = Tokens;

    fn deref(&self) -> &Tokens {
        &self.tokens
    }
}

impl Colors {
    fn new(tokens: Tokens, dark: bool) -> Self {
        let night = Tokens::dark();
        let thinned =
            |color: Hsla, opacity: Opacity| color.opacity(if dark { opacity.dark() } else { opacity.light() });
        let t = &tokens;
        Self {
            dark,
            prose_foreground: thinned(t.foreground, Opacity::Prose),
            foreground_over_picture: night.foreground,
            muted_foreground_over_picture: night.muted_foreground,
            control_over_picture: night.background_accent,
            control_lit_over_picture: night.background_accent_stronger,
            primary_tint: thinned(t.primary, Opacity::ColorTint),
            primary_tint_stronger: thinned(t.primary, Opacity::ColorTintStronger),
            destructive_tint: thinned(t.destructive, Opacity::ColorTint),
            success_tint: thinned(t.success, Opacity::ColorTint),
            warning_tint: thinned(t.warning, Opacity::ColorTint),
            accent_tint: thinned(t.accent_tinted, Opacity::AccentTint),
            highlight: thinned(t.highlighter, Opacity::Highlighter),
            scrim: thinned(t.overlay, Opacity::Overlay),
            scrim_stronger: thinned(t.overlay, Opacity::OverlayStronger),
            syntax: [
                t.foreground,
                t.syntax_comment,
                t.syntax_keyword,
                t.syntax_string,
                t.syntax_constant,
                t.syntax_function,
                t.syntax_type,
                t.syntax_type,
                t.syntax_tag,
                t.syntax_constant,
                t.success,
                t.destructive,
                t.syntax_constant,
                t.syntax_constant,
                t.syntax_constant,
                t.syntax_comment,
            ],
            tokens,
        }
    }

    /// The opacity's value in this appearance.
    pub fn opacity(&self, opacity: Opacity) -> f32 {
        if self.dark { opacity.dark() } else { opacity.light() }
    }

    /// The colour at one of the opacities.
    pub fn at(&self, color: Hsla, opacity: Opacity) -> Hsla {
        color.opacity(self.opacity(opacity))
    }

    /// The colour's wash: at color-tint, or color-tint-stronger when lit.
    pub fn wash(&self, color: Hsla, lit: bool) -> Hsla {
        self.at(color, if lit { Opacity::ColorTintStronger } else { Opacity::ColorTint })
    }

    /// A shadow of the size, in the colour shadow at one of its three opacities. GPUI's blur is
    /// the Gaussian's spread, half of what CSS calls the blur.
    pub fn shadow(&self, size: ShadowSize, strength: Opacity) -> Vec<BoxShadow> {
        vec![BoxShadow {
            color: self.at(self.tokens.shadow, strength),
            offset: point(px(0.), px(size.down())),
            blur_radius: px(size.blur() / 2.),
            spread_radius: px(0.),
            inset: false,
        }]
    }
}

pub static LIGHT: std::sync::LazyLock<Colors> = std::sync::LazyLock::new(|| Colors::new(Tokens::light(), false));
pub static DARK: std::sync::LazyLock<Colors> = std::sync::LazyLock::new(|| Colors::new(Tokens::dark(), true));

/// What a view lies on: the page, a box on it, a card, a popover or the composer. What is drawn
/// on a surface takes the surface's accent.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Surface {
    #[default]
    Background,
    Secondary,
    Card,
    Popover,
    Composer,
    /// A box on the composer, like an attachment's tile.
    ComposerBox,
    /// A message's bubble.
    Bubble,
    /// A box in a message's bubble, like an attached file's card.
    BubbleBox,
}

/// What is drawn on a surface, each in the surface's own accent.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layer {
    /// A filled control at rest: a secondary button, a chip's fill, a track.
    Control,
    /// The same lit, or selected.
    ControlLit,
    /// A control lit on a selected row, which is already as light as a lit control.
    ControlLitOnSelected,
    /// A row or a tab lit.
    Row,
    /// A row or a tab selected.
    RowSelected,
    /// A box on it: code, a message, a notice, a quoted line.
    Box,
    /// A chip's fill, edged in the accent border, which a control on it lights by.
    Chip,
}

impl Surface {
    pub fn color(self, c: &Colors) -> Hsla {
        match self {
            Surface::Background => c.background,
            Surface::Secondary => c.background_secondary,
            Surface::Card => c.card,
            Surface::Popover => c.popover,
            Surface::Composer => c.composer,
            Surface::ComposerBox => c.composer_accent_weaker,
            Surface::Bubble => c.bubble,
            Surface::BubbleBox => c.bubble_accent,
        }
    }

    /// The surface's edge, which the lines across it share.
    pub fn border(self, c: &Colors) -> Hsla {
        match self {
            Surface::Background | Surface::Secondary => c.border,
            Surface::Card => c.border_card,
            Surface::Popover => c.border_popover,
            Surface::Composer => c.border_composer,
            Surface::ComposerBox => c.composer_accent,
            Surface::Bubble | Surface::BubbleBox => c.border_bubble,
        }
    }

    pub fn layer(self, layer: Layer, c: &Colors) -> Hsla {
        match self {
            Surface::Background => match layer {
                Layer::Control | Layer::Chip => c.background_accent,
                Layer::ControlLit => c.background_accent_stronger,
                Layer::ControlLitOnSelected => c.background_accent_strongest,
                Layer::Row => c.background_accent_larger,
                Layer::RowSelected => c.background_accent_larger_stronger,
                Layer::Box => c.background_secondary,
            },
            Surface::Secondary => match layer {
                Layer::Control | Layer::Row | Layer::Box | Layer::Chip => c.background_secondary_accent,
                Layer::ControlLit | Layer::ControlLitOnSelected | Layer::RowSelected => {
                    c.background_secondary_accent_stronger
                }
            },
            Surface::Card => c.card_accent,
            Surface::Popover => match layer {
                Layer::Control | Layer::Row | Layer::Box | Layer::Chip => c.popover_accent,
                Layer::ControlLit | Layer::ControlLitOnSelected | Layer::RowSelected => c.popover_accent_stronger,
            },
            Surface::Composer => match layer {
                Layer::Control | Layer::Row | Layer::Box | Layer::Chip => c.border_composer,
                Layer::ControlLit | Layer::ControlLitOnSelected | Layer::RowSelected => c.border_composer_stronger,
            },
            Surface::ComposerBox => match layer {
                Layer::Control | Layer::Row | Layer::Box | Layer::Chip => c.composer_accent,
                Layer::ControlLit | Layer::ControlLitOnSelected | Layer::RowSelected => c.composer_accent_stronger,
            },
            Surface::Bubble => match layer {
                Layer::Control | Layer::Row | Layer::Box | Layer::Chip => c.bubble_accent,
                Layer::ControlLit | Layer::ControlLitOnSelected | Layer::RowSelected => c.bubble_accent_stronger,
            },
            Surface::BubbleBox => match layer {
                Layer::Control | Layer::Row | Layer::Box | Layer::Chip => c.bubble_accent_stronger,
                Layer::ControlLit | Layer::ControlLitOnSelected | Layer::RowSelected => c.bubble_accent_strongest,
            },
        }
    }

    /// Whether a secondary button on it is edged, in its lit control's colour.
    pub fn edges_controls(self) -> bool {
        self == Surface::ComposerBox
    }

    /// What lies in a box on it.
    pub fn in_box(self) -> Surface {
        match self {
            Surface::Background => Surface::Secondary,
            Surface::Bubble => Surface::BubbleBox,
            _ => self,
        }
    }
}

impl IconSize {
    /// The icon that goes with text of `size`: about a fifth larger, as on the web.
    pub fn text(size: TextSize) -> IconSize {
        match size.points() {
            size if size < 11. => IconSize::Xs,
            size if size < 13. => IconSize::Sm,
            size if size < 15. => IconSize::Md,
            size if size < 17. => IconSize::Lg,
            size if size < 20. => IconSize::Xl,
            _ => IconSize::Xxl,
        }
    }
}

/// How large a control is. Its height, symbol, text, padding and corners go together, so that
/// no view picks them one by one.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ControlSize {
    /// Inside a row, a tab, a chip or a card.
    Small,
    /// At the end of a regular row, tab or field, `INSET_MARGIN` from its edges.
    Inset,
    /// Everywhere else.
    #[default]
    Regular,
    /// What a screen is about.
    Large,
}

impl ControlSize {
    /// How far an `Inset` control stands from the edges of what it is inside.
    pub const INSET_MARGIN: f32 = 2.;

    pub const fn height(self) -> f32 {
        match self {
            ControlSize::Small => 24.,
            ControlSize::Inset => ControlSize::Regular.height() - 2. * Self::INSET_MARGIN,
            ControlSize::Regular => 32.,
            ControlSize::Large => 36.,
        }
    }

    /// Its symbol, as large as an icon beside its text is.
    pub fn symbol(self) -> IconSize {
        IconSize::text(self.text_size())
    }

    /// Its symbol when it has no words to match, which draws larger.
    pub fn wordless_symbol(self) -> IconSize {
        match self {
            ControlSize::Small | ControlSize::Inset => self.symbol(),
            ControlSize::Regular | ControlSize::Large => IconSize::Md,
        }
    }

    /// A symbol that should weigh less than the others, like the x that closes a tab.
    pub fn small_symbol(self) -> IconSize {
        match self {
            ControlSize::Small | ControlSize::Inset | ControlSize::Regular => IconSize::Xs,
            ControlSize::Large => IconSize::Sm,
        }
    }

    /// The chevron that opens a menu, trimmed to what it draws.
    pub fn chevron(self) -> IconSize {
        match self {
            ControlSize::Small | ControlSize::Inset | ControlSize::Regular => IconSize::Sm,
            ControlSize::Large => IconSize::Md,
        }
    }

    pub fn text_size(self) -> TextSize {
        match self {
            ControlSize::Small | ControlSize::Inset | ControlSize::Regular => TextSize::Xs,
            ControlSize::Large => TextSize::Sm,
        }
    }

    /// The room between what it says and its sides.
    pub fn padding(self) -> f32 {
        match self {
            ControlSize::Small | ControlSize::Inset => 8.,
            ControlSize::Regular => 11.,
            ControlSize::Large => 14.,
        }
    }

    /// How much nearer its side a chevron stands than words do, so that the control's sides look alike.
    pub fn chevron_outset(self) -> f32 {
        if self == ControlSize::Regular { 2. } else { 0. }
    }

    /// The room between its symbol and its words.
    pub fn gap(self) -> f32 {
        match self {
            ControlSize::Small | ControlSize::Inset => 5.,
            ControlSize::Regular => 6.,
            ControlSize::Large => 8.,
        }
    }

    pub const fn radius(self) -> f32 {
        match self {
            ControlSize::Small | ControlSize::Inset => Radius::SM,
            ControlSize::Regular | ControlSize::Large => Radius::MD,
        }
    }

    /// How much nearer its side a symbol stands than words do, so that both look as far from it.
    pub fn symbol_outset(self) -> f32 {
        if self == ControlSize::Regular { 2. } else { (self.symbol().side() / 5. * 2.).round() / 2. }
    }

    /// The same for a symbol drawn in `drawn`: a smaller one than its own has less empty room around it to make up for.
    pub fn symbol_outset_drawn(self, drawn: Option<IconSize>) -> f32 {
        match drawn {
            Some(drawn) if drawn.side() < self.symbol().side() => 1.,
            _ => self.symbol_outset(),
        }
    }
}

/// Whether the app is drawn dark now: the setting, or the system's appearance under "System".
#[derive(Default)]
pub struct Mode {
    pub dark: bool,
}

impl Global for Mode {}

pub fn is_dark(cx: &App) -> bool {
    cx.try_global::<Mode>().is_some_and(|mode| mode.dark)
}

pub fn colors(cx: &App) -> &'static Colors {
    if is_dark(cx) { &DARK } else { &LIGHT }
}

pub fn appearance_is_dark(appearance: WindowAppearance) -> bool {
    matches!(appearance, WindowAppearance::Dark | WindowAppearance::VibrantDark)
}

/// Sets the app's mode and has the components of GPUI Kit follow it in the same colours.
pub fn apply(dark: bool, window: &mut Window, cx: &mut App) {
    cx.set_global(Mode { dark });
    let mode = if dark { component::ThemeMode::Dark } else { component::ThemeMode::Light };
    component::Theme::change(mode, Some(window), cx);
    let c = colors(cx);
    component::Theme::update(cx, |theme| {
        theme.font_family = UI_FONT.into();
        theme.mono_font_family = mono_font().into();
        theme.font_size = TextSize::Sm.into();
        theme.mono_font_size = CODE_SIZE.into();
        theme.background = c.background;
        theme.foreground = c.foreground;
        theme.border = c.border;
        theme.input = c.border_input;
        theme.popover = c.popover;
        theme.popover_foreground = c.foreground;
        theme.muted = c.background_secondary;
        theme.muted_foreground = c.muted_stronger_foreground;
        theme.accent = c.popover_accent;
        theme.accent_foreground = c.foreground;
        theme.list_hover = c.background_accent_larger;
        theme.list_active = c.background_accent_larger_stronger;
        theme.primary = c.primary;
        theme.primary_foreground = c.primary_foreground;
        theme.ring = c.ring;
        theme.caret = c.foreground;
        theme.selection = c.primary_tint_stronger;
        theme.link = c.primary;
        theme.danger = c.destructive;
        theme.danger_foreground = c.destructive_foreground;
        theme.radius = px(Radius::MD);
        theme.radius_lg = px(Radius::LG);
        theme.shadow = true;
    });
}

/// Has the whole app, its title bars and menus too, take the appearance picked in Settings.
#[cfg(target_os = "macos")]
pub fn set_app_appearance(appearance: Appearance) {
    use objc2_app_kit::{NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication};
    let Some(main) = objc2::MainThreadMarker::new() else { return };
    let named = match appearance {
        Appearance::System => None,
        Appearance::Light => NSAppearance::appearanceNamed(unsafe { NSAppearanceNameAqua }),
        Appearance::Dark => NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }),
    };
    NSApplication::sharedApplication(main).setAppearance(named.as_deref());
}

#[cfg(not(target_os = "macos"))]
pub fn set_app_appearance(_: Appearance) {}

/// The app's typeface, bundled in `assets/fonts`.
pub const UI_FONT: &str = "DM Sans";
/// How tall a line of text is, for its size.
pub const LINE_HEIGHT: f32 = 1.21;
#[cfg(target_os = "macos")]
const MONO_FONT: &str = ".AppleSystemUIFontMonospaced";
#[cfg(windows)]
const MONO_FONT: &str = "Consolas";
#[cfg(not(any(target_os = "macos", windows)))]
const MONO_FONT: &str = "DejaVu Sans Mono";

static INSTALLED_MONO_FONT: OnceLock<SharedString> = OnceLock::new();

/// The typeface of code and of the terminal.
pub fn mono_font() -> &'static str {
    INSTALLED_MONO_FONT.get().map_or(MONO_FONT, |family| family.as_str())
}

/// Not every Linux has `MONO_FONT`. GPUI Kit's theme starts with one this machine has.
pub fn find_mono_font(cx: &App) {
    if cfg!(any(target_os = "macos", windows)) {
        return;
    }
    INSTALLED_MONO_FONT.get_or_init(|| component::Theme::global(cx).mono_font_family.clone());
}

/// The system's own typeface, which the Mac draws numbers in where it says so.
#[cfg(target_os = "macos")]
pub const SYSTEM_FONT: &str = ".AppleSystemUIFont";
#[cfg(not(target_os = "macos"))]
pub const SYSTEM_FONT: &str = UI_FONT;

pub const PROSE_SIZE: TextSize = TextSize::Md;
pub const CODE_SIZE: TextSize = TextSize::Xs;
pub const PROSE_LINE_HEIGHT: f32 = 24.;
pub const CODE_LINE_HEIGHT: f32 = 18.;

pub const fn heading_size(level: u8) -> TextSize {
    match level {
        1 | 2 => TextSize::Xl,
        3 => TextSize::Lg,
        _ => TextSize::Md,
    }
}

/// The widest a page's content gets: the transcript's, the settings' and the usage's.
pub const CONTENT_WIDTH: f32 = 768.;
pub const CONTENT_PADDING: f32 = 38.;
/// How far the composer reaches past the transcript on each side.
pub const COMPOSER_REACH: f32 = 14.;
pub const COMPOSER_WIDTH: f32 = CONTENT_WIDTH + COMPOSER_REACH * 2.;
pub const COMPOSER_PADDING: f32 = CONTENT_PADDING - COMPOSER_REACH;
/// How far a side chat's composer keeps from the panel's sides and bottom, and its transcript
/// from the top.
pub const PANEL_COMPOSER_PADDING: f32 = 12.;
/// The invisible area that takes the drag around a line that resizes.
pub const RESIZE_GRAB: f32 = 17.;
/// The height of the window's top bar, where the window's buttons are.
pub const TOP_BAR: f32 = 52.;
