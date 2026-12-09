//! Dictation in the composer: the microphone beside the send button, what dictation needs before
//! it works, the row while it records, and what it heard after the draft. The Mac app's
//! `DictationViews.swift`.

use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::*;

use super::{context_ring, margin};
use crate::models::THIS_DEVICE;
use crate::store::dictation::{Hold, Phase, VOICE};
use crate::store::settings::SettingsSection;
use crate::store::voice::{Readiness, Target, provider_name};
use crate::store::{ComposerScope, Store};
use crate::theme::{self, ControlSize, IconSize, Surface, TextSize, colors};
use crate::transcript::kit::Shimmer;
use crate::ui::menu::Opened;
use crate::ui::parts::{TriggerBounds, progress_bar};
use crate::ui::{ActionButton, Variant, anchored_popover, icons, popover_panel, tabular_numbers};

const MIC_SYMBOL: IconSize = IconSize::Md;
const OFFER_WIDTH: f32 = 290.;
/// Between the bars of the wave, how wide a bar is, and a quiet stretch's dot.
const WAVE_PITCH: f32 = 6.;
const WAVE_BAR: f32 = 3.;
const WAVE_DOT: f32 = 2.;
/// The room the tallest bar leaves above and below it.
const WAVE_ROOM: f32 = 16.;
/// Over how many bars at the left edge they shrink to dots.
const WAVE_SHRINK: f32 = 3.;
/// The room between the cross's light and the wave, beside the cross's own margin.
const AFTER_CROSS: f32 = 1.;
/// The least room between "Cleaning up" and Skip, and Skip's room from the wave's end.
const SKIP_GAP: f32 = 12.;
const SKIP_INSET: f32 = 4.;
/// How long the wave takes to fade out once stopped, before "Transcribing" fades in over as long,
/// and how far the time dims.
const DOTS_OUT: Duration = Duration::from_millis(250);
const DIMMED: f32 = 0.35;
/// How long the sweep that settles a batch of new words takes, and over how many characters its
/// edge is soft.
const SWEEP: Duration = Duration::from_millis(900);
const SWEEP_EDGE: f32 = 6.;

/// The microphone, with what dictation needs over it when it is offered. While it records, the
/// same button stops it: its microphone turns into a square, `stops` of the way. Held, it records
/// until it is let go, and the pointer's height says whether that sends, stops or drops what it
/// heard. While letting go sends, it is blue and the send button takes its quiet colour.
#[allow(clippy::too_many_arguments)]
pub fn mic_button(
    store: &Entity<Store>,
    scope: &ComposerScope,
    stops: f32,
    bounds: &TriggerBounds,
    focus: &FocusHandle,
    window: &Window,
    cx: &App,
) -> Div {
    let c = colors(cx);
    let state = store.read(cx);
    let offered = state.dictation.offered.as_ref() == Some(scope);
    let phase = state.dictation_phase(scope);
    let button = match (phase, state.voice_readiness()) {
        (None, Readiness::Downloading(_, model)) => ActionButton::new("dictate", "")
            .picture(context_ring(model.fraction() * 100., c.foreground, MIC_SYMBOL, c))
            .help("Downloading dictation")
            .variant(Variant::Ghost),
        _ => ActionButton::new("dictate", "")
            .picture(mic_glyph(stops, c))
            .help(if phase.is_some() { "Stop and write it out" } else { "Dictate" })
            .variant(match (phase, state.dictation.hold) {
                (None, _) => Variant::Ghost,
                (Some(Phase::Recording), Some(Hold::Send)) => Variant::Primary,
                (Some(_), _) => Variant::Stop,
            })
            .tint(Some(c.foreground))
            .disabled(phase.is_some_and(|phase| phase != Phase::Recording)),
    };
    let (pressed, pressed_scope) = (store.clone(), scope.clone());
    let downloading = matches!(state.voice_readiness(), Readiness::Downloading(_, _)) && phase.is_none();
    let button = button.round(true).surface(Surface::Composer).margin(margin(4., 0.));
    let button = match downloading {
        true => button.on_click(move |_, _, cx| {
            pressed.update(cx, |store, cx| {
                store.press_dictation(&pressed_scope, cx);
                cx.notify();
            })
        }),
        false => button.on_press(move |opened, _, cx| {
            pressed.update(cx, |store, cx| {
                store.press_mic(&pressed_scope, cx);
                if opened == Opened::Keys {
                    store.release_mic(cx);
                }
                cx.notify();
            })
        }),
    };
    let popover = offered.then(|| {
        let closes = store.clone();
        let close = std::rc::Rc::new(move |_: &mut Window, cx: &mut App| {
            closes.update(cx, |store, cx| {
                store.dictation.offered = None;
                cx.notify();
            })
        });
        let panel = popover_panel("dictation-offer".into(), OFFER_WIDTH, focus, close, cx)
            .w(px(OFFER_WIDTH))
            .children(offer(store, scope, cx));
        anchored_popover(*bounds.read(cx), panel, window)
    });
    let released = store.clone();
    div()
        .relative()
        .flex()
        .on_mouse_up(MouseButton::Left, move |_, _, cx| {
            released.update(cx, |store, cx| {
                store.move_mic(Hold::Send);
                store.release_mic(cx);
                cx.notify();
            })
        })
        .child(crate::ui::tracks_bounds(bounds.clone()))
        .child(button)
        .children(popover)
}

/// The microphone, or the square that stops what it records, `stops` of the way from one to the
/// other, each shrinking into the other.
fn mic_glyph(stops: f32, c: &theme::Colors) -> Div {
    stacked(
        MIC_SYMBOL,
        [
            (1. - stops, icons::symbol_side("mic", MIC_SYMBOL.side() * grown(1. - stops)).into_any_element()),
            (stops, stop_square(grown(stops), c.foreground)),
        ],
    )
}

/// Symbols in one place, each faded `t` of the way in, so one shrinks out as another grows in.
fn stacked(size: IconSize, layers: impl IntoIterator<Item = (f32, AnyElement)>) -> Div {
    let centred = || div().absolute().inset_0().flex().items_center().justify_center();
    div()
        .relative()
        .size(px(size.side()))
        .children(layers.into_iter().map(|(t, layer)| centred().opacity(t).child(layer)))
}

/// The scale of a symbol `t` of the way in.
fn grown(t: f32) -> f32 {
    0.4 + 0.6 * t
}

fn stop_square(scale: f32, ink: Hsla) -> AnyElement {
    div().size(px(11. * scale)).rounded(px(2.5 * scale)).bg(ink).into_any_element()
}

/// The composer's first button while the microphone is held says what letting go does by its
/// colour: grey sends, blue stops and red drops what it heard.
pub fn hold_variant(hold: Hold) -> Variant {
    match hold {
        Hold::Send => Variant::Stop,
        Hold::Stop => Variant::Primary,
        Hold::Cancel => Variant::Danger,
    }
}

fn release_words(hold: Hold) -> &'static str {
    match hold {
        Hold::Send => "Release to send",
        Hold::Stop => "Release to stop",
        Hold::Cancel => "Release to cancel",
    }
}

/// The composer's first button's symbol: the plus, turned `turned` of the way into the cross that
/// drops a dictation, or while the microphone is held, the square that stops it and the cross, each
/// shrinking into the next. `shown` is how far each of the three is in, in `ink`.
pub fn first_glyph(turned: f32, shown: [f32; 3], ink: Hsla) -> Div {
    let [plus, square, cross] = shown;
    let plus_side = IconSize::Lg.side() * grown(plus);
    stacked(
        IconSize::Lg,
        [
            (plus, icons::symbol_side("plus", plus_side).rotate(45. * turned).into_any_element()),
            (square, stop_square(grown(square), ink)),
            (cross, icons::symbol_side("x", MIC_SYMBOL.side() * grown(cross)).into_any_element()),
        ],
    )
    .text_color(ink)
}

/// A press that does `run` to the store.
fn clicked(
    store: &Entity<Store>,
    run: impl Fn(&mut Store, &mut Context<Store>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let store = store.clone();
    move |_, _, cx| {
        store.update(cx, |store, cx| {
            run(store, cx);
            cx.notify();
        })
    }
}

/// What dictation needs before it works, in a short card: what writes out what is said and where
/// the audio goes, the model's download, which goes on in the background while the composer is
/// used, a place to be chosen, or the server to be back.
fn offer(store: &Entity<Store>, scope: &ComposerScope, cx: &App) -> Vec<AnyElement> {
    let c = colors(cx);
    let state = store.read(cx);
    let button = |id: &'static str, title: &'static str, variant: Variant| {
        ActionButton::new(id, title).variant(variant).small().surface(Surface::Popover)
    };
    let not_now = || {
        button("dictation-not-now", "Not Now", Variant::Ghost)
            .on_click(clicked(store, |store, _| store.dictation.offered = None))
    };
    let settings = || {
        button("dictation-settings", "Settings", Variant::Primary).on_click(clicked(store, |store, _| {
            store.dictation.offered = None;
            store.open_settings(SettingsSection::Voice, None);
        }))
    };
    let runs: Vec<(&str, String)> = match state.voice.target() {
        Some(Target::Server { server }) => {
            let name = state.server_name(&server);
            vec![
                ("server", format!("Whisper on {name} writes out what you say.")),
                ("lock", format!("Your audio goes to {name} and nowhere else.")),
            ]
        }
        Some(Target::Cloud { server, provider }) => vec![
            ("cloud", format!("{} writes out what you say.", provider_name(&provider))),
            ("key-round", format!("With the key on {}.", state.server_name(&server))),
        ],
        _ => vec![
            ("mic", "Whisper writes out what you say.".to_string()),
            ("lock", format!("It runs on {THIS_DEVICE}, so your audio never leaves it.")),
        ],
    };
    let (title, notes, buttons): (String, Vec<(&str, String)>, Vec<ActionButton>) = match state.voice_readiness() {
        Readiness::Unchosen => (
            "Choose where dictation goes".into(),
            vec![
                ("server", "One of your servers can write out what you say.".into()),
                ("cloud", "Or a cloud provider, with your key.".into()),
            ],
            vec![not_now(), settings()],
        ),
        Readiness::Unavailable => {
            let title = state.voice.target().map_or_else(
                || "Set up dictation".into(),
                |target| format!("{} isn’t set up", state.target_name(&target)),
            );
            (title, runs, vec![not_now(), settings()])
        }
        Readiness::Offline(server) => (
            format!("{} isn’t connected", state.server_name(&server)),
            vec![("lock", "Dictation sends your audio there and nowhere else.".into())],
            vec![not_now()],
        ),
        Readiness::Missing(machine, model) => {
            let download =
                button("dictation-download", "Download", Variant::Primary).on_click(clicked(store, |store, _| {
                    store.dictation.offered = None;
                    store.download_voice_model();
                }));
            let size = crate::format::bytes(model.size);
            let downloaded = match machine {
                Some(_) => format!("{size}, downloaded once on {}.", state.machine_name(&machine)),
                None => format!("{size}, downloaded once. Then it works offline."),
            };
            let mut notes = runs;
            notes.push(("download", downloaded));
            ("Download dictation".into(), notes, vec![not_now(), download])
        }
        Readiness::Downloading(_, _) => {
            let cancel = button("dictation-cancel-download", "Cancel Download", Variant::Ghost).on_click(clicked(
                store,
                |store, _| {
                    store.dictation.offered = None;
                    store.cancel_voice_download();
                },
            ));
            ("Downloading dictation".into(), runs, vec![cancel])
        }
        Readiness::Failed(_, model) => {
            let retry = button("dictation-retry", "Try Again", Variant::Primary)
                .on_click(clicked(store, |store, _| store.retry_voice_download()));
            let error = model.error.unwrap_or_else(|| "The download stopped.".into());
            ("Dictation didn’t download".into(), vec![("triangle-alert", error)], vec![not_now(), retry])
        }
        Readiness::Ready => {
            let scope = scope.clone();
            let start = button("dictation-start", "Start Dictating", Variant::Primary)
                .on_click(clicked(store, move |store, cx| store.start_offered_dictation(&scope, cx)));
            ("Dictate".into(), runs, vec![not_now(), start])
        }
    };
    let progress = match state.voice_readiness() {
        Readiness::Downloading(_, model) => Some(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().flex_1().child(progress_bar(model.fraction(), Surface::Popover, cx)))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(TextSize::Xs)
                        .font_features(tabular_numbers())
                        .text_color(c.muted_stronger_foreground)
                        .child(format!("{}%", (model.fraction() * 100.) as u32)),
                ),
        ),
        _ => None,
    };
    let heading = div().text_size(TextSize::Sm).font_weight(FontWeight::SEMIBOLD).text_color(c.foreground).child(title);
    let notes = div().flex().flex_col().gap(px(8.)).children(notes.into_iter().map(|(symbol, text)| {
        div()
            .flex()
            .items_start()
            .gap(px(8.))
            .text_size(TextSize::Xs)
            .text_color(c.muted_foreground)
            .child(div().flex_shrink_0().pt(px(1.)).child(icons::symbol(symbol, IconSize::Sm)))
            .child(div().flex_1().min_w_0().child(text))
    }));
    let mut parts = vec![heading.into_any_element(), notes.into_any_element()];
    parts.extend(progress.map(IntoElement::into_any_element));
    parts.push(div().flex().justify_end().gap(px(4.)).children(buttons).into_any_element());
    parts
}

/// What the composer's row shows between the plus and the microphone while it records: what letting
/// go of the held microphone does, the voice as it comes and how long it has gone, then
/// "Transcribing" in its place once stopped.
pub fn strip(store: &Entity<Store>, scope: &ComposerScope, cx: &App) -> Div {
    let c = colors(cx);
    let transcribing = store.read(cx).dictation_phase(scope) == Some(Phase::Transcribing);
    let dictation = &store.read(cx).dictation;
    let on = |run: fn(&mut Store, &mut Context<Store>)| clicked(store, run);
    let stopped = dictation.stopped_wave.clone();
    let started = dictation.started_at.unwrap_or_else(Instant::now);
    let (shown, gone) = match &stopped {
        None => (Wave::Recording(dictation.levels()), started.elapsed()),
        Some((levels, at)) => (Wave::Stopped(levels.clone(), *at), at.saturating_duration_since(started)),
    };
    let keys_held = dictation.keys_held();
    let release = dictation.hold.filter(|_| stopped.is_none()).map(|hold| {
        div()
            .flex_shrink_0()
            .pl(px(6.))
            .whitespace_nowrap()
            .text_size(TextSize::Xs)
            .text_color(c.muted_foreground)
            .child(match keys_held {
                true => format!("{} · Backspace to cancel", release_words(hold)),
                false => release_words(hold).to_string(),
            })
    });
    let words_in = stopped.as_ref().map_or(0., |(_, at)| {
        let after = at.elapsed().saturating_sub(DOTS_OUT).as_secs_f32() / DOTS_OUT.as_secs_f32();
        crate::ui::ease_out(after.min(1.))
    });
    let mut wave_room = div().relative().flex_1().min_w_0().h_full().flex().child(wave(shown, c));
    if transcribing {
        let said = if dictation.cleaning { "Cleaning up" } else { "Transcribing" };
        let runs = vec![TextRun {
            len: said.len(),
            font: crate::transcript::rows::font(theme::UI_FONT, FontWeight::NORMAL, false),
            color: c.muted_foreground,
            background_color: None,
            underline: None,
            strikethrough: None,
        }];
        let skip = dictation.cleaning.then(|| {
            ActionButton::new("dictation-skip-cleanup", "Skip")
                .small()
                .variant(Variant::Ghost)
                .surface(Surface::Composer)
                .on_click(on(|store, _| store.skip_dictation_cleanup()))
        });
        let words = div().min_w_0().overflow_hidden().text_size(TextSize::Sm).child(Shimmer::new(
            ("dictation-transcribing", said.len()),
            said,
            runs,
            c.foreground,
        ));
        // The words stay in the middle, between two halves alike, until the half with Skip in it
        // can't be narrower, then move over, then are cut short.
        let over = div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .when(skip.is_some(), |over| over.child(div().flex_1().min_w_0()))
            .child(words)
            .children(
                skip.map(|skip| div().flex_1().flex().justify_end().pl(px(SKIP_GAP)).pr(px(SKIP_INSET)).child(skip)),
            )
            .opacity(words_in);
        wave_room = wave_room.child(over);
    }
    let timer = div()
        .flex_shrink_0()
        .text_size(TextSize::Xs)
        .font_features(tabular_numbers())
        .text_color(c.muted_stronger_foreground)
        .when(stopped.is_some(), |timer| timer.opacity(DIMMED))
        .child(elapsed(gone));
    let middle = div().size_full().flex().items_center().gap(px(8.)).children(release).child(wave_room).child(timer);
    div().h(px(ControlSize::Regular.height())).pl(px(AFTER_CROSS)).pr(px(6.)).flex().items_center().child(middle)
}

/// "1:05", minutes and seconds.
fn elapsed(gone: Duration) -> String {
    let seconds = gone.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// What the wave shows: the levels as they come, or the levels when it stopped, standing still.
pub enum Wave {
    Recording(Vec<f32>),
    Stopped(Vec<f32>, Instant),
}

/// The voice as it comes, like Claude's: a capsule for each loud stretch and a dot for each quiet
/// one, entering on the right and scrolling left, where they are swallowed: shrinking to dots, then
/// to nothing. Stopped, it stands still and fades out before "Transcribing" comes in.
pub fn wave(shown: Wave, c: &theme::Colors) -> impl IntoElement {
    let (loud, quiet) = (c.foreground, c.muted_strongest_plus_foreground);
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let (levels, shade) = match &shown {
                Wave::Recording(levels) => (levels.as_slice(), 1.),
                Wave::Stopped(levels, at) => {
                    let fading = at.elapsed().as_secs_f32() / DOTS_OUT.as_secs_f32();
                    if fading < 2. {
                        window.request_animation_frame();
                    }
                    (levels.as_slice(), 1. - fading.min(1.))
                }
            };
            let tallest = height - WAVE_ROOM;
            let middle = f32::from(bounds.center().y);
            for (from_right, level) in levels.iter().rev().enumerate() {
                let x = width - (from_right as f32 + 0.5) * WAVE_PITCH;
                if x < 0. {
                    break;
                }
                if x > width {
                    continue;
                }
                let (wide, tall, color) = match *level > VOICE {
                    true => (WAVE_BAR, (level * tallest).max(WAVE_BAR), loud),
                    false => (WAVE_DOT, WAVE_DOT, quiet),
                };
                let (wide, tall) = swallowed(x / WAVE_PITCH, wide, tall);
                if wide <= 0. {
                    continue;
                }
                let origin = point(bounds.left() + px(x - wide / 2.), px(middle - tall / 2.));
                window.paint_quad(
                    fill(Bounds::new(origin, size(px(wide), px(tall))), color.opacity(shade))
                        .corner_radii(px(wide.min(tall) / 2.)),
                );
            }
        },
    )
    .flex_1()
    .h_full()
}

/// How wide and tall a bar `edge` bars from the left is drawn: shrinking to a dot over the last
/// few, then to nothing over the last one.
fn swallowed(edge: f32, wide: f32, tall: f32) -> (f32, f32) {
    if edge < 1. {
        let dot = WAVE_DOT * edge.max(0.);
        return (dot, dot);
    }
    let grown = ((edge - 1.) / (WAVE_SHRINK - 1.)).min(1.);
    (WAVE_DOT + (wide - WAVE_DOT) * grown, WAVE_DOT + (tall - WAVE_DOT) * grown)
}

/// What dictation heard, after the draft, as ChatGPT shows it: new words come in the working
/// colour, then a soft-edged sweep runs over them from the oldest to the newest, settling each
/// character into the muted colour. Words that come during a sweep join it. What the engine
/// rewrote changes without colour.
#[derive(Default)]
pub struct PendingSweep {
    shown: String,
    /// How many characters are shown.
    count: usize,
    /// The characters before this one are settled.
    settled: usize,
    /// Where the sweep is, in characters, how fast it goes, and when it was last moved.
    front: f32,
    speed: f32,
    moved: Option<Instant>,
}

impl PendingSweep {
    /// The draft with `pending` after it, and whether it still changes. `struck`, it is struck
    /// through and dimmer, as letting go of the microphone would drop it.
    pub fn text(&mut self, draft: &str, pending: &str, struck: bool, c: &theme::Colors) -> (StyledText, bool) {
        let now = Instant::now();
        if pending != self.shown {
            self.arrive(pending, now);
        }
        let end = self.count as f32 + SWEEP_EDGE;
        if let Some(moved) = self.moved {
            self.front = (self.front + self.speed * (now - moved).as_secs_f32()).min(end);
            self.moved = Some(now);
        }
        let (working, muted) = (Rgba::from(c.process), Rgba::from(c.muted_foreground));
        let start = draft.len();
        let changing = self.front < end && self.moved.is_some();
        let mut highlights = Vec::new();
        let first = pending.char_indices().nth(self.settled).map_or(pending.len(), |(at, _)| at);
        if first > 0 {
            highlights.push((start..start + first, color_style(c.muted_foreground)));
        }
        for (index, (at, char)) in pending.char_indices().enumerate().skip(self.settled) {
            let settled = ((self.front - index as f32) / SWEEP_EDGE).clamp(0., 1.);
            let from = start + at;
            highlights.push((from..from + char.len_utf8(), color_style(Hsla::from(mix(working, muted, settled)))));
        }
        if !changing {
            self.settled = self.count;
            self.moved = None;
        }
        if struck {
            let dropped = c.muted_stronger_foreground;
            let style = HighlightStyle {
                color: Some(dropped),
                strikethrough: Some(StrikethroughStyle { thickness: px(1.), color: Some(dropped) }),
                ..Default::default()
            };
            highlights = vec![(start..start + pending.len(), style)];
        }
        (StyledText::new(format!("{draft}{pending}")).with_highlights(highlights), changing)
    }

    /// Takes the engine's new text: what it kept or rewrote stays as it was, and what it added is
    /// swept.
    fn arrive(&mut self, pending: &str, now: Instant) {
        let old = self.count;
        let count = pending.chars().count();
        self.shown = pending.to_string();
        self.count = count;
        self.settled = self.settled.min(count);
        if count <= old {
            self.front = self.front.min(count as f32 + SWEEP_EDGE);
            return;
        }
        if self.moved.is_none() {
            self.settled = old;
            self.front = old as f32;
        }
        self.speed = (count as f32 + SWEEP_EDGE - self.front) / SWEEP.as_secs_f32();
        self.moved = Some(now);
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

fn color_style(color: Hsla) -> HighlightStyle {
    HighlightStyle { color: Some(color), ..Default::default() }
}

/// `from` turned `amount` of the way into `to`.
fn mix(from: Rgba, to: Rgba, amount: f32) -> Rgba {
    let at = |a: f32, b: f32| a + (b - a) * amount;
    Rgba { r: at(from.r, to.r), g: at(from.g, to.g), b: at(from.b, to.b), a: at(from.a, to.a) }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use std::time::Instant;

    use super::{PendingSweep, SWEEP, SWEEP_EDGE, WAVE_DOT, WAVE_SHRINK, elapsed, swallowed};

    #[test]
    fn only_what_the_engine_added_is_swept() {
        let mut sweep = PendingSweep::default();
        let now = Instant::now();
        sweep.arrive("Hello", now);
        assert_eq!((sweep.settled, sweep.front), (0, 0.));
        sweep.front = 3.;
        sweep.arrive("Hello, there", now);
        assert_eq!(sweep.front, 3., "the sweep goes on to the new words");
        assert!((sweep.speed - (12. + SWEEP_EDGE - 3.) / SWEEP.as_secs_f32()).abs() < 1e-3);
        sweep.moved = None;
        sweep.settled = 12;
        sweep.arrive("Hello there friend", now);
        assert_eq!((sweep.settled, sweep.front), (12, 12.), "a new batch sweeps from where the last ended");
    }

    #[test]
    fn bars_are_swallowed_at_the_left_edge() {
        assert_eq!(swallowed(20., 3., 30.), (3., 30.));
        assert_eq!(swallowed(WAVE_SHRINK, 3., 30.), (3., 30.));
        assert_eq!(swallowed(1., 3., 30.), (WAVE_DOT, WAVE_DOT));
        assert_eq!(swallowed(0.5, 3., 30.), (WAVE_DOT / 2., WAVE_DOT / 2.));
        assert_eq!(swallowed(0., 3., 30.), (0., 0.));
    }

    #[test]
    fn the_time_shows_minutes_and_seconds() {
        assert_eq!(elapsed(Duration::from_millis(4_900)), "0:04");
        assert_eq!(elapsed(Duration::from_secs(65)), "1:05");
    }
}
