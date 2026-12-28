//! A terminal of the thread as its server runs it: the history and the screen drawn cell by cell,
//! which takes the keys once shown or clicked and sends what is typed to the shell.

use std::cell::RefCell;
use std::ops::Range;

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::terminal::TerminalStatus;
use motile_protocol::terminal::{
    BOLD, CursorShape, DIM, INVERSE, ITALIC, Line, Modifiers as Held, RGB, STRIKETHROUGH, TerminalInput, UNDERLINE,
};

use crate::panel::pull_request::{panel_loading, panel_message};
use crate::screen::keys::code_of_key;
use crate::store::Store;
use crate::store::terminals::{TerminalBook, TerminalScreen};
use crate::theme::{self, Colors, Opacity, colors};
use crate::transcript::rows::font;

thread_local! {
    /// The terminal that has the keyboard, which the window's keys go to before the app's shortcuts.
    static FOCUSED: RefCell<Option<WeakEntity<TerminalView>>> = const { RefCell::new(None) };
}

/// The room between the lines and the view's edges.
const PADDING: f32 = 8.;
/// How tall a line is, for the size of the text.
const LINE_SPACING: f32 = 1.25;
/// The keys a terminal takes with any modifiers, by GPUI's names for them.
const SPECIAL: [&str; 14] = [
    "enter",
    "escape",
    "backspace",
    "tab",
    "delete",
    "insert",
    "home",
    "end",
    "pageup",
    "pagedown",
    "left",
    "right",
    "up",
    "down",
];

/// A place in the lines: the line, counted from the first the history ever had, and a column.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Place {
    line: u64,
    col: u16,
}

/// What the last drawing measured, which the pointer and the keyboard's candidates are placed by.
#[derive(Clone, Copy, Debug)]
struct Metrics {
    bounds: Bounds<Pixels>,
    cell: f32,
    line: f32,
    /// How far the lines are scrolled down from their first, in points.
    top: f32,
    /// The history's first line, counted as `Place` counts.
    dropped: u64,
    history: usize,
}

impl Metrics {
    fn place_at(&self, position: Point<Pixels>) -> Place {
        let x = f32::from(position.x - self.bounds.origin.x) - PADDING;
        let y = f32::from(position.y - self.bounds.origin.y) - PADDING + self.top;
        let index = (y / self.line).floor().max(0.) as u64;
        Place { line: self.dropped + index, col: (x / self.cell).floor().max(0.) as u16 }
    }

    /// The row and the column of the screen at the position, for a program that takes the pointer.
    fn cell_at(&self, position: Point<Pixels>) -> (u16, u16) {
        let place = self.place_at(position);
        let row = place.line.saturating_sub(self.dropped + self.history as u64);
        (row.min(u16::MAX as u64) as u16, place.col)
    }

    fn cell_bounds(&self, index: usize, col: u16, width: usize) -> Bounds<Pixels> {
        let origin = self.bounds.origin;
        let x = f32::from(origin.x) + PADDING + col as f32 * self.cell;
        let y = f32::from(origin.y) + PADDING + index as f32 * self.line - self.top;
        Bounds::new(point(px(x), px(y)), size(px(self.cell * width as f32), px(self.line)))
    }
}

pub struct TerminalView {
    store: Entity<Store>,
    book: Entity<TerminalBook>,
    terminal_id: String,
    focus: FocusHandle,
    /// How far the view is scrolled up from the end of the lines, in points.
    from_bottom: f32,
    /// What the lines were when last seen: how many went into the history, and their generation.
    appended: u64,
    generation: u64,
    selection: Option<(Place, Place)>,
    selecting: bool,
    /// What the keyboard composes before it types it.
    marked: Option<String>,
    /// The part of a line the wheel has scrolled a program that takes the scroll.
    wheel: f32,
    metrics: Option<Metrics>,
    _subscriptions: Vec<Subscription>,
}

impl TerminalView {
    pub fn new(store: Entity<Store>, terminal_id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let book = store.read(cx).terminals.book.clone();
        let subscriptions = vec![
            cx.observe(&book, |this, _, cx| {
                this.follow_lines(cx);
                cx.notify();
            }),
            cx.on_focus(&focus, window, |_, _, cx| {
                FOCUSED.set(Some(cx.entity().downgrade()));
                cx.notify();
            }),
            cx.on_blur(&focus, window, |_, _, cx| cx.notify()),
        ];
        let viewer = cx.entity_id();
        let id = terminal_id.clone();
        cx.on_release(move |this, cx| this.store.update(cx, |store, cx| store.unwatch_terminal(viewer, &id, cx)))
            .detach();
        Self {
            store,
            book,
            terminal_id,
            focus,
            from_bottom: 0.,
            appended: 0,
            generation: 0,
            selection: None,
            selecting: false,
            marked: None,
            wheel: 0.,
            metrics: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn terminal_id(&self) -> &str {
        &self.terminal_id
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus, cx);
    }

    fn screen<'a>(&self, cx: &'a App) -> Option<&'a TerminalScreen> {
        self.book.read(cx).screens.get(&self.terminal_id)
    }

    /// Keeps the view where it was when lines go into the history while it is scrolled up, and
    /// lets go of a selection once the lines start again.
    fn follow_lines(&mut self, cx: &App) {
        let Some(screen) = self.screen(cx) else { return };
        let (appended, generation) = (screen.appended, screen.generation);
        if generation != self.generation {
            self.generation = generation;
            self.selection = None;
            self.from_bottom = 0.;
        } else if self.from_bottom > 0. {
            let line = self.metrics.map_or(0., |metrics| metrics.line);
            self.from_bottom += appended.saturating_sub(self.appended) as f32 * line;
        }
        self.appended = appended;
    }

    fn send(&mut self, input: TerminalInput, cx: &mut App) {
        let id = self.terminal_id.clone();
        self.store.update(cx, |store, _| store.terminal_input(&id, input));
    }

    /// Sends what the user typed, and shows the end of the lines, where it goes.
    fn type_in(&mut self, input: TerminalInput, cx: &mut Context<Self>) {
        self.from_bottom = 0.;
        self.send(input, cx);
        cx.notify();
    }

    // The keys

    /// Takes the key the terminal answers itself: a key with no letter of its own, one with
    /// control, and copying and pasting. What types a letter goes to the keyboard's input, which
    /// composes it first when it needs to.
    fn take_key(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) -> Option<bool> {
        let key = keystroke.key.as_str();
        let held = keystroke.modifiers;
        if matches!(key, "shift" | "control" | "alt" | "platform" | "function") || self.marked.is_some() {
            return None;
        }
        let copies_and_pastes = if cfg!(target_os = "macos") {
            held.platform && !held.control && !held.alt
        } else {
            held.control && held.shift
        };
        if copies_and_pastes {
            match key {
                "c" => self.copy(cx),
                "v" => self.paste(cx),
                _ => return None,
            }
            return Some(true);
        }
        // The app's own shortcuts: Command on the Mac, Control and Shift elsewhere.
        if held.platform || (!cfg!(target_os = "macos") && held.control && held.shift) {
            return None;
        }
        let special = SPECIAL.contains(&key) || (key.starts_with('f') && key[1..].parse::<u8>().is_ok());
        // Option types letters of its own on the Mac.
        let combined = held.control || (held.alt && !cfg!(target_os = "macos"));
        if !special && !combined {
            return None;
        }
        let code = code_of_key(key)?;
        let modifiers = Held { shift: held.shift, control: held.control, alt: held.alt, meta: false };
        self.type_in(TerminalInput::Key { code: code.to_string(), modifiers }, cx);
        Some(true)
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.selected_text(cx) else { return };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else { return };
        if text.is_empty() {
            return;
        }
        self.type_in(TerminalInput::Paste { text }, cx);
    }

    // Selecting

    fn ordered(&self) -> Option<(Place, Place)> {
        let (anchor, head) = self.selection?;
        Some(if anchor <= head { (anchor, head) } else { (head, anchor) })
    }

    /// What is selected, a wrapped line joined to the next.
    fn selected_text(&self, cx: &App) -> Option<String> {
        let screen = self.screen(cx)?;
        let (from, to) = self.ordered()?;
        let mut text = String::new();
        for place in from.line..=to.line {
            let Some(index) = place.checked_sub(screen.dropped) else { continue };
            let Some(line) = screen.line(index as usize) else { break };
            let Some(columns) = selected_in(place, from, to) else { continue };
            let cells = cells(line);
            let end = (columns.end as usize).min(cells.len());
            let part: String = cells.get(columns.start as usize..end).unwrap_or_default().concat();
            text.push_str(part.trim_end());
            if place != to.line && !line.wrapped {
                text.push('\n');
            }
        }
        (!text.is_empty()).then_some(text)
    }

    // The pointer

    fn press(&mut self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let Some(metrics) = self.metrics else { return };
        let place = metrics.place_at(position);
        self.selection = Some((place, place));
        self.selecting = true;
        cx.notify();
    }

    fn drag(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let (Some(metrics), Some((anchor, _))) = (self.metrics, self.selection) else { return };
        if !self.selecting {
            return;
        }
        self.selection = Some((anchor, metrics.place_at(position)));
        cx.notify();
    }

    fn release(&mut self, cx: &mut Context<Self>) {
        self.selecting = false;
        if self.selection.is_some_and(|(anchor, head)| anchor == head) {
            self.selection = None;
        }
        cx.notify();
    }

    /// Scrolls the history, or the program that has the screen or takes the pointer.
    fn scroll(&mut self, event: &ScrollWheelEvent, cx: &mut Context<Self>) {
        let Some(metrics) = self.metrics else { return };
        let Some(screen) = self.screen(cx) else { return };
        let delta = f32::from(event.delta.pixel_delta(px(metrics.line)).y);
        if screen.scrolls_program() {
            self.wheel -= delta / metrics.line;
            let lines = self.wheel.trunc();
            if lines != 0. {
                self.wheel -= lines;
                let (row, col) = metrics.cell_at(event.position);
                self.send(TerminalInput::Scroll { row, col, lines: lines as i32 }, cx);
            }
            return;
        }
        let height = f32::from(metrics.bounds.size.height) - 2. * PADDING;
        let most = most_scrolled(screen, metrics.line, height);
        self.from_bottom = (self.from_bottom + delta).clamp(0., most);
        cx.notify();
    }

    // Drawing

    /// Draws the lines in view and takes the pointer and the keyboard's input over them, and asks
    /// the server for as many columns and rows as fit.
    fn stage(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let viewer = this.entity_id();
        let (store, book, id, focus) =
            (self.store.downgrade(), self.book.clone(), self.terminal_id.clone(), self.focus.clone());
        let (from_bottom, marked) = (self.from_bottom, self.marked.clone());
        let selection = self.ordered();
        let watched_id = id.clone();
        canvas(
            move |bounds, window, cx| {
                let font_size: Pixels = theme::CODE_SIZE.into();
                let measured = window.text_system().shape_line("M".into(), font_size, &[plain_run(1)], None);
                let cell = f32::from(measured.width).max(1.);
                let line = (f32::from(font_size) * LINE_SPACING).round();
                let cols = ((f32::from(bounds.size.width) - 2. * PADDING) / cell).floor().max(2.) as u16;
                let rows = ((f32::from(bounds.size.height) - 2. * PADDING) / line).floor().max(1.) as u16;
                let terminal_id = watched_id;
                if let Some(store) = store.upgrade() {
                    cx.defer(move |cx| {
                        store.update(cx, |store, _| store.watch_terminal(viewer, &terminal_id, (cols, rows)))
                    });
                }
                let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
                (cell, line, hitbox)
            },
            move |bounds, (cell, line, hitbox), window, cx| {
                window.handle_input(&focus, ElementInputHandler::new(bounds, this.clone()), cx);
                window.set_cursor_style(CursorStyle::IBeam, &hitbox);
                let c = colors(cx);
                let focused = focus.is_focused(window);
                let Some(frame) = Frame::of(book.read(cx).screens.get(&id), bounds, cell, line, from_bottom) else {
                    return;
                };
                let metrics = frame.metrics;
                this.update(cx, |view, _| view.metrics = Some(metrics));
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    for (offset, drawn) in frame.lines.iter().enumerate() {
                        let index = frame.first + offset;
                        let place = metrics.dropped + index as u64;
                        let selected = selection.and_then(|(from, to)| {
                            let columns = selected_in(place, from, to)?;
                            let end = columns.end.min(frame.cols.max(1));
                            (columns.start < end).then_some(columns.start..end)
                        });
                        paint_line(drawn, index, selected, &metrics, c, window, cx);
                    }
                    if let Some(cursor) = frame.cursor {
                        paint_cursor(&cursor, focused, marked.as_deref(), &metrics, c, window, cx);
                    }
                });
                register_pointer(&this, &hitbox, window);
            },
        )
        .size_full()
    }
}

/// The lines in view of a terminal, taken out of it so that they can be drawn.
struct Frame {
    metrics: Metrics,
    first: usize,
    lines: Vec<Line>,
    cols: u16,
    cursor: Option<CursorAt>,
}

struct CursorAt {
    index: usize,
    col: u16,
    shape: CursorShape,
    /// What is under it, drawn in the background's colour on a block.
    under: String,
}

impl Frame {
    fn of(
        screen: Option<&TerminalScreen>,
        bounds: Bounds<Pixels>,
        cell: f32,
        line: f32,
        from_bottom: f32,
    ) -> Option<Self> {
        let screen = screen.filter(|screen| screen.shown)?;
        let height = f32::from(bounds.size.height) - 2. * PADDING;
        let most = most_scrolled(screen, line, height);
        let top = (most - from_bottom).max(0.);
        let first = (top / line).floor() as usize;
        let last = (((top + height) / line).ceil() as usize + 1).min(screen.len());
        let lines = (first..last).filter_map(|index| screen.line(index).cloned()).collect();
        let metrics = Metrics { bounds, cell, line, top, dropped: screen.dropped, history: screen.history.len() };
        let cursor =
            (screen.status == TerminalStatus::Showing && screen.cursor.shape != CursorShape::Hidden).then(|| {
                let index = screen.history.len() + screen.cursor.row as usize;
                let under =
                    screen.line(index).map(cells).and_then(|cells| cells.get(screen.cursor.col as usize).cloned());
                CursorAt { index, col: screen.cursor.col, shape: screen.cursor.shape, under: under.unwrap_or_default() }
            });
        Some(Self { metrics, first, lines, cols: screen.cols, cursor })
    }
}

/// How far the lines scroll down from their first, in points, in a view `height` high. Scrolled to
/// the bottom, the screen starts at the view's top and what is left of a row goes under it, so no
/// history shows above the screen, as after `clear`.
fn most_scrolled(screen: &TerminalScreen, line: f32, height: f32) -> f32 {
    (screen.len() as f32 * line - height).max(screen.history.len() as f32 * line)
}

/// The columns of the line that are selected, the last one included.
fn selected_in(place: u64, from: Place, to: Place) -> Option<Range<u16>> {
    if place < from.line || place > to.line {
        return None;
    }
    let start = if place == from.line { from.col } else { 0 };
    let end = if place == to.line { to.col.saturating_add(1) } else { u16::MAX };
    Some(start..end)
}

/// What each column of the line shows: a wide character in its first column and nothing in its
/// second.
fn cells(line: &Line) -> Vec<String> {
    let mut cells: Vec<String> = Vec::new();
    for run in &line.runs {
        while cells.len() < run.col as usize {
            cells.push(" ".into());
        }
        if run.wide {
            cells.push(run.text.clone());
            cells.push(String::new());
            continue;
        }
        cells.extend(run.text.chars().map(String::from));
    }
    cells
}

fn plain_run(len: usize) -> TextRun {
    TextRun {
        len,
        font: font(theme::mono_font(), FontWeight::NORMAL, false),
        color: transparent_black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

/// One of the 256 colours a program asks for: the first 16 are the theme's, then xterm's cube of
/// colours and its grays.
fn palette(index: u32, c: &Colors) -> Hsla {
    let named = [
        c.terminal_black,
        c.terminal_red,
        c.terminal_green,
        c.terminal_yellow,
        c.terminal_blue,
        c.terminal_magenta,
        c.terminal_cyan,
        c.terminal_white,
        c.terminal_bright_black,
        c.terminal_bright_red,
        c.terminal_bright_green,
        c.terminal_bright_yellow,
        c.terminal_bright_blue,
        c.terminal_bright_magenta,
        c.terminal_bright_cyan,
        c.terminal_bright_white,
    ];
    match index {
        0..=15 => named[index as usize],
        16..=231 => {
            let level = |value: u32| if value == 0 { 0 } else { 55 + value * 40 };
            let cube = index - 16;
            rgb((level(cube / 36) << 16) | (level(cube / 6 % 6) << 8) | level(cube % 6)).into()
        }
        _ => {
            let gray = 8 + (index.min(255) - 232) * 10;
            rgb((gray << 16) | (gray << 8) | gray).into()
        }
    }
}

pub(crate) fn color(value: Option<u32>, default: Hsla, c: &Colors) -> Hsla {
    match value {
        None => default,
        Some(value) if value >= RGB => rgb(value - RGB).into(),
        Some(index) => palette(index, c),
    }
}

/// A run's colours, the foreground and the background, with its style worked in.
fn colors_of(fg: Option<u32>, bg: Option<u32>, style: u8, c: &Colors) -> (Hsla, Option<Hsla>) {
    let (fore, back) = (color(fg, c.foreground, c), bg.map(|bg| color(Some(bg), c.background, c)));
    let (fore, back) = if style & INVERSE != 0 { (back.unwrap_or(c.background), Some(fore)) } else { (fore, back) };
    let fore = if style & DIM != 0 { fore.opacity(c.opacity(Opacity::Disabled)) } else { fore };
    (fore, back)
}

fn paint_line(
    line: &Line,
    index: usize,
    selected: Option<Range<u16>>,
    metrics: &Metrics,
    c: &Colors,
    window: &mut Window,
    cx: &mut App,
) {
    for run in &line.runs {
        let (_, back) = colors_of(run.fg, run.bg, run.style, c);
        if let Some(back) = back {
            window.paint_quad(fill(metrics.cell_bounds(index, run.col, run.width()), back));
        }
    }
    if let Some(columns) = selected {
        let width = (columns.end - columns.start) as usize;
        window.paint_quad(fill(metrics.cell_bounds(index, columns.start, width), c.terminal_selection));
    }
    let font_size: Pixels = theme::CODE_SIZE.into();
    for run in &line.runs {
        if run.text.trim().is_empty() {
            continue;
        }
        let (fore, _) = colors_of(run.fg, run.bg, run.style, c);
        let weight = if run.style & BOLD != 0 { FontWeight::BOLD } else { FontWeight::NORMAL };
        let mut style = TextRun {
            font: font(theme::mono_font(), weight, run.style & ITALIC != 0),
            color: fore,
            ..plain_run(run.text.len())
        };
        if run.style & UNDERLINE != 0 {
            style.underline = Some(UnderlineStyle { thickness: px(1.), color: Some(fore), wavy: false });
        }
        if run.style & STRIKETHROUGH != 0 {
            style.strikethrough = Some(StrikethroughStyle { thickness: px(1.), color: Some(fore) });
        }
        let shaped = window.text_system().shape_line(run.text.clone().into(), font_size, &[style], None);
        let at = metrics.cell_bounds(index, run.col, run.width());
        let _ = shaped.paint(at.origin, px(metrics.line), TextAlign::Left, None, window, cx);
    }
}

fn paint_cursor(
    cursor: &CursorAt,
    focused: bool,
    marked: Option<&str>,
    metrics: &Metrics,
    c: &Colors,
    window: &mut Window,
    cx: &mut App,
) {
    let font_size: Pixels = theme::CODE_SIZE.into();
    let cell = metrics.cell_bounds(cursor.index, cursor.col, 1);
    // What the keyboard composes shows where it will be typed.
    if let Some(marked) = marked.filter(|marked| !marked.is_empty()) {
        let style = TextRun {
            color: c.foreground,
            underline: Some(UnderlineStyle { thickness: px(1.), color: Some(c.foreground), wavy: false }),
            ..plain_run(marked.len())
        };
        let shaped = window.text_system().shape_line(marked.to_string().into(), font_size, &[style], None);
        window.paint_quad(fill(Bounds::new(cell.origin, size(shaped.width, cell.size.height)), c.background));
        let _ = shaped.paint(cell.origin, px(metrics.line), TextAlign::Left, None, window, cx);
        return;
    }
    match cursor.shape {
        CursorShape::Block if focused => {
            window.paint_quad(fill(cell, c.foreground));
            if !cursor.under.trim().is_empty() {
                let style = TextRun { color: c.background, ..plain_run(cursor.under.len()) };
                let shaped = window.text_system().shape_line(cursor.under.clone().into(), font_size, &[style], None);
                let _ = shaped.paint(cell.origin, px(metrics.line), TextAlign::Left, None, window, cx);
            }
        }
        CursorShape::Block => window.paint_quad(outline(cell, c.foreground, BorderStyle::Solid)),
        CursorShape::Beam => {
            window.paint_quad(fill(Bounds::new(cell.origin, size(px(2.), cell.size.height)), c.foreground))
        }
        CursorShape::Underline => {
            let origin = point(cell.origin.x, cell.origin.y + cell.size.height - px(2.));
            window.paint_quad(fill(Bounds::new(origin, size(cell.size.width, px(2.))), c.foreground));
        }
        CursorShape::Hidden => {}
    }
}

/// Selecting with the pointer and scrolling over the lines.
fn register_pointer(this: &Entity<TerminalView>, hitbox: &Hitbox, window: &mut Window) {
    let (on, hovered) = (this.downgrade(), hitbox.clone());
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble || event.button != MouseButton::Left || !hovered.is_hovered(window) {
            return;
        }
        let _ = on.update(cx, |view, cx| view.press(event.position, window, cx));
        cx.stop_propagation();
    });
    let on = this.downgrade();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
        if phase != DispatchPhase::Bubble {
            return;
        }
        let _ = on.update(cx, |view, cx| view.drag(event.position, cx));
    });
    let on = this.downgrade();
    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
        if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
            return;
        }
        let _ = on.update(cx, |view, cx| {
            if view.selecting {
                view.release(cx);
            }
        });
    });
    let (on, hovered) = (this.downgrade(), hitbox.clone());
    window.on_mouse_event(move |event: &ScrollWheelEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble || !hovered.should_handle_scroll(window) {
            return;
        }
        let _ = on.update(cx, |view, cx| view.scroll(event, cx));
        cx.stop_propagation();
    });
}

impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let marked: Vec<u16> = self.marked.as_deref().unwrap_or_default().encode_utf16().collect();
        let range = range.start.min(marked.len())..range.end.min(marked.len());
        *adjusted = Some(range.clone());
        Some(String::from_utf16_lossy(&marked[range]))
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let end = self.marked.as_deref().map_or(0, |marked| marked.encode_utf16().count());
        Some(UTF16Selection { range: end..end, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_deref().map(|marked| 0..marked.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        if text.is_empty() {
            return cx.notify();
        }
        self.type_in(TerminalInput::Text { text: text.to_string() }, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = (!text.is_empty()).then(|| text.to_string());
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let metrics = self.metrics?;
        let cursor = self.screen(cx)?.cursor;
        Some(metrics.cell_bounds(metrics.history + cursor.row as usize, cursor.col, 1))
    }

    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        None
    }
}

impl Render for TerminalView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let background = colors(cx).background;
        let (status, message, shown) = self.screen(cx).map_or((TerminalStatus::Connecting, None, false), |screen| {
            (screen.status, screen.message.clone(), screen.shown)
        });
        let cover = match (status, message) {
            (TerminalStatus::Ended, Some(message)) => Some(panel_message(message, false, cx)),
            (TerminalStatus::Failed, Some(message)) => Some(panel_message(message, true, cx)),
            _ => (!shown).then(|| panel_loading(cx)),
        };
        div()
            .id("terminal")
            .key_context("TerminalInput")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .bg(background)
            // Under the cover too, as drawing it is what asks the server for the terminal.
            .child(self.stage(cx))
            .children(cover.map(|cover| div().absolute().inset_0().bg(background).child(cover)))
    }
}

/// Whether a terminal has the keyboard.
pub fn has_keyboard(window: &Window, cx: &App) -> bool {
    let view = FOCUSED.with_borrow(|focused| focused.as_ref().and_then(WeakEntity::upgrade));
    view.is_some_and(|view| view.read(cx).focus.is_focused(window))
}

/// Hands the key to the terminal that has the keyboard, before the app's shortcuts see it: `None`
/// when no terminal has it, or when it is the app's or the keyboard's to type.
pub fn take_key(keystroke: &Keystroke, window: &Window, cx: &mut App) -> Option<bool> {
    let view = FOCUSED.with_borrow(|focused| focused.as_ref().and_then(WeakEntity::upgrade))?;
    if !view.read(cx).focus.is_focused(window) {
        return None;
    }
    view.update(cx, |view, cx| view.take_key(keystroke, cx))
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Hsla, rgb};
    use motile_protocol::terminal::Run;

    use super::{INVERSE, Line, RGB, cells, color, colors_of, most_scrolled, palette};
    use crate::store::terminals::TerminalScreen;
    use crate::theme;

    #[test]
    fn scrolled_to_the_bottom_the_screen_starts_at_the_top() {
        let mut screen = TerminalScreen {
            history: vec![Line::default(); 3].into(),
            screen: vec![Line::default(); 2],
            ..TerminalScreen::default()
        };
        assert_eq!(most_scrolled(&screen, 10., 25.), 30.);
        screen.screen = vec![Line::default(); 4];
        assert_eq!(most_scrolled(&screen, 10., 25.), 45.);
    }

    #[test]
    fn a_wide_character_takes_two_columns() {
        let line = Line {
            runs: vec![
                Run { col: 0, text: "ab".into(), ..Run::default() },
                Run { col: 3, text: "漢".into(), wide: true, ..Run::default() },
                Run { col: 5, text: "c".into(), ..Run::default() },
            ],
            wrapped: false,
        };
        assert_eq!(cells(&line).concat(), "ab 漢c");
        assert_eq!(cells(&line)[5], "c");
    }

    #[test]
    fn colours_come_from_the_theme_and_xterm_s_palette() {
        let c = *theme::DARK;
        assert_eq!(color(None, c.foreground, &c), c.foreground);
        assert_eq!(color(Some(1), c.foreground, &c), c.terminal_red);
        assert_eq!(color(Some(RGB | 0xff0000), c.foreground, &c), Hsla::from(rgb(0xff0000)));
        assert_eq!(palette(16, &c), Hsla::from(rgb(0x000000)));
        assert_eq!(palette(231, &c), Hsla::from(rgb(0xffffff)));
        assert_eq!(palette(232, &c), Hsla::from(rgb(0x080808)));
        let (fore, back) = colors_of(None, None, INVERSE, &c);
        assert_eq!((fore, back), (c.background, Some(c.foreground)));
    }
}
