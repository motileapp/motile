//! A bot's tabs in the right panel, its pages, its routines and its memory, and a group chat's
//! members.

use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::api::Command;
use motile_core::bots::groups::{GroupView, MemberView};
use motile_core::bots::{BotView, PageView, RoutineView};
use motile_protocol::wire::{MemoryFile, MemoryFileKind, MemoryVersion, Trigger};

use super::ROW_MARGIN;
use super::state::Loaded;
use super::view::{BAR_GAP, RightPanelView};
use crate::store::pull_requests::{Text, read_blocks};
use crate::store::{Selection, Store};
use crate::theme::{IconSize, Radius, Surface, TextSize, colors};
use crate::ui::bot_face::{bot_face, face_color};
use crate::ui::menu::Menu;
use crate::ui::rich_text::OnLink;
use crate::ui::{ActionButton, Spinner, Switch, TextArea, beside, edges, highlight, icons};

/// How tall the first line of a row is, which its symbol and its switch centre on.
const LINE: f32 = 20.;
/// Between a memory file's icon and its name, and so where its preview starts.
const ICON_GAP: f32 = 10.;
/// Between the lines of `MEMORY.md`'s row, which lists entries rather than describing a file.
const ENTRY_GAP: f32 = 6.;
/// How many of a journal's latest entries a month shows at first, and each press shows more.
const JOURNAL_PAGE: u32 = 100;
/// What a memory file's link starts with, before its path.
const MEMORY_LINK: &str = "motile-memory:";

fn counted(count: usize, one: &str) -> String {
    if count == 1 { format!("1 {one}") } else { format!("{count} {one}s") }
}

fn bar_title(text: String, cx: &App) -> Div {
    div().text_size(TextSize::Xs).font_weight(FontWeight::MEDIUM).text_color(colors(cx).muted_foreground).child(text)
}

fn list(id: &'static str, rows: impl IntoIterator<Item = impl IntoElement>, inset: f32) -> AnyElement {
    div()
        .id(id)
        .size_full()
        .overflow_y_scroll()
        .child(div().px(px(inset)).py(px(6.)).pb(px(super::END_ROOM)).flex().flex_col().children(rows))
        .into_any_element()
}

/// Runs something on the store.
fn act(
    store: &Entity<Store>,
    run: impl Fn(&mut Store, &mut Context<Store>) + 'static,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let store = store.clone();
    move |_, cx| {
        store.update(cx, |store, cx| {
            run(store, cx);
            cx.notify();
        })
    }
}

// Pages

/// The bot's pages, the latest changed first; a click opens one.
pub fn pages_surface(bot: &BotView, store: &Entity<Store>, cx: &App) -> AnyElement {
    let bar = RightPanelView::bar(bar_title(counted(bot.pages.len(), "page"), cx), cx);
    if bot.pages.is_empty() {
        let text = format!("No pages yet. Ask {} to make one, like a dashboard it keeps current.", bot.bot.name);
        return RightPanelView::surface(bar, RightPanelView::message(text, false, cx));
    }
    let rows = bot.pages.iter().map(|page| page_row(&bot.bot.id, page, store, cx));
    RightPanelView::surface(bar, list("bot-pages", rows, 6.))
}

fn page_row(bot_id: &str, page: &PageView, store: &Entity<Store>, cx: &App) -> Stateful<Div> {
    let c = colors(cx);
    let group: SharedString = format!("page-{}", page.page.slug).into();
    let open = act(store, {
        let (bot_id, slug) = (bot_id.to_string(), page.page.slug.clone());
        move |store, cx| store.open_page(&bot_id, &slug, cx)
    });
    div()
        .id(group.clone())
        .group(group.clone())
        .relative()
        .px(px(10.))
        .py(px(8. + ROW_MARGIN))
        .flex()
        .items_start()
        .gap(px(10.))
        .child(highlight(group, Radius::MD, edges(ROW_MARGIN, 0., ROW_MARGIN, 0.), false, cx))
        .child(
            div()
                .relative()
                .h(px(LINE))
                .flex()
                .items_center()
                .child(icons::symbol("layout-dashboard", IconSize::Md).text_color(c.foreground)),
        )
        .child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .min_h(px(LINE))
                        .text_size(TextSize::Sm)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c.foreground)
                        .truncate()
                        .child(page.page.title.clone()),
                )
                .when(!page.page.description.is_empty(), |text| {
                    text.child(
                        div()
                            .text_size(TextSize::Xs)
                            .text_color(c.muted_foreground)
                            .truncate()
                            .child(page.page.description.clone()),
                    )
                })
                .child(
                    div()
                        .text_size(TextSize::Xs)
                        .text_color(c.muted_stronger_foreground)
                        .truncate()
                        .child(page.updated_text.clone()),
                ),
        )
        .on_click(move |_, window, cx| open(window, cx))
}

// Routines

/// The bot's routines: what each does by itself and when, switched on or off, and the way to a
/// new one.
pub fn routines_surface(bot: &BotView, store: &Entity<Store>, cx: &App) -> AnyElement {
    let bot_id = bot.bot.id.clone();
    let new = ActionButton::new("new-routine", "New")
        .symbol("plus")
        .ghost()
        .help("New routine")
        .disabled(bot.deleting || bot.out_of_reach)
        .on_click({
            let store = store.clone();
            move |_, _, cx| {
                store.update(cx, |store, cx| {
                    store.bots.new_routine = Some(bot_id.clone());
                    cx.notify();
                })
            }
        });
    let bar = RightPanelView::bar(
        div()
            .flex_1()
            .flex()
            .items_center()
            .gap(px(BAR_GAP))
            .child(bar_title(counted(bot.routines.len(), "routine"), cx))
            .child(div().flex_1())
            .child(new),
        cx,
    );
    if bot.routines.is_empty() {
        let text = format!("No routines yet. Ask {} to do something on a schedule, or make one here.", bot.bot.name);
        return RightPanelView::surface(bar, RightPanelView::message(text, false, cx));
    }
    let rows = bot.routines.iter().map(|routine| routine_row(&bot.bot.id, routine, store, cx));
    RightPanelView::surface(bar, list("bot-routines", rows, 0.))
}

fn routine_symbol(trigger: &Trigger) -> &'static str {
    match trigger {
        Trigger::Watch { .. } => "eye",
        Trigger::Every { .. } => "repeat",
        _ => "clock",
    }
}

fn routine_row(bot_id: &str, view: &RoutineView, store: &Entity<Store>, cx: &App) -> Stateful<Div> {
    let c = colors(cx);
    let routine = &view.routine;
    let enabled = routine.enabled;
    let status = [Some(view.status_text.clone()), view.next_text.clone()].into_iter().flatten().collect::<Vec<_>>();
    let status_color = if view.paused {
        c.warning
    } else if view.running {
        c.process
    } else {
        c.muted_stronger_foreground
    };
    let (ids, menu_store) = ((bot_id.to_string(), routine.id.clone()), store.clone());
    let (running, built_in) = (view.running, routine.built_in);
    let switch = {
        let (store, (bot_id, routine_id)) = (store.clone(), ids.clone());
        Switch::new(SharedString::from(format!("routine-switch-{routine_id}")), enabled).on_change(move |on, _, cx| {
            store.update(cx, |store, cx| {
                store.enable_routine(&bot_id, &routine_id, on);
                cx.notify();
            })
        })
    };
    let symbol: AnyElement = if view.running {
        Spinner::new(IconSize::Md).render(cx).into_any_element()
    } else {
        icons::symbol(routine_symbol(&routine.trigger), IconSize::Md)
            .text_color(if enabled { c.foreground } else { c.muted_stronger_foreground })
            .into_any_element()
    };
    div()
        .id(SharedString::from(format!("routine-{}", routine.id)))
        .px(px(14.))
        .py(px(8.))
        .flex()
        .items_start()
        .gap(px(10.))
        .child(div().h(px(LINE)).flex().items_center().text_color(c.process).child(symbol))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .min_h(px(LINE))
                        .text_size(TextSize::Sm)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if enabled { c.foreground } else { c.muted_foreground })
                        .truncate()
                        .child(routine.name.clone()),
                )
                .child(div().text_size(TextSize::Xs).text_color(c.muted_foreground).child(view.trigger_text.clone()))
                .child(div().text_size(TextSize::Xs).text_color(status_color).child(status.join(" · "))),
        )
        .child(div().h(px(LINE)).flex().items_center().child(switch))
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            let (bot_id, routine_id) = ids.clone();
            let (run_bot, run_routine) = (bot_id.clone(), routine_id.clone());
            Menu::new()
                .item_if(
                    !running,
                    "Run Now",
                    act(&menu_store, move |store, _| store.run_routine(&run_bot, &run_routine)),
                )
                .when(!built_in, |menu| {
                    menu.danger_item(
                        "Delete",
                        act(&menu_store, move |store, _| store.delete_routine(&bot_id, &routine_id)),
                    )
                })
                .show(event.position, window, cx);
        })
}

// Memory

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// `MEMORY.md`, a topic's file name, or a journal's month: "December 2026".
fn memory_name(file: &MemoryFile) -> String {
    let name = file.path.rsplit('/').next().unwrap_or_default();
    if file.kind != MemoryFileKind::Journal {
        return name.to_string();
    }
    let Some((year, month)) = name.trim_end_matches(".md").split_once('-') else { return name.to_string() };
    let (Ok(year), Ok(month)) = (year.parse::<u32>(), month.parse::<usize>()) else { return name.to_string() };
    let Some(month) = month.checked_sub(1).and_then(|index| MONTHS.get(index)) else { return name.to_string() };
    format!("{month} {year}")
}

/// "14 lines · 2h ago · You", or a journal's "3 entries · 2h ago".
fn memory_detail(file: &MemoryFile) -> String {
    if file.bytes == 0 {
        return "Empty".into();
    }
    let count = match (file.kind, file.lines) {
        (MemoryFileKind::Journal, 1) => "1 entry".to_string(),
        (MemoryFileKind::Journal, lines) => format!("{lines} entries"),
        (_, lines) => counted(lines as usize, "line"),
    };
    [Some(count), Some(super::actions::ago_said(file.changed_at)), file.by.clone()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}

/// How much of a file to read: a journal's latest entries, or all of another.
fn first_page(kind: MemoryFileKind) -> Option<u32> {
    (kind == MemoryFileKind::Journal).then_some(JOURNAL_PAGE)
}

/// "Show 100 earlier entries", of those a journal's month leaves out, a page at most.
fn earlier_label(earlier: u32) -> String {
    match earlier.min(JOURNAL_PAGE) {
        1 => "Show 1 earlier entry".to_string(),
        count => format!("Show {count} earlier entries"),
    }
}

/// The file at `path` as the list has it, or as its path says it is.
fn memory_file_at(path: &str, files: &[MemoryFile]) -> MemoryFile {
    if let Some(file) = files.iter().find(|file| file.path == path) {
        return file.clone();
    }
    let kind = if path.starts_with("memory/journal/") {
        MemoryFileKind::Journal
    } else if path == "MEMORY.md" {
        MemoryFileKind::Index
    } else {
        MemoryFileKind::Topic
    };
    MemoryFile { path: path.to_string(), kind, bytes: 0, lines: 0, preview: String::new(), changed_at: 0., by: None }
}

/// A bot's memory as its files: `MEMORY.md`, its topics and its journal's months. A file opens as
/// it reads, and is edited in place; and the versions its server keeps can each be restored.
pub struct MemoryView {
    store: Entity<Store>,
    bot_id: String,
    files: Loaded<Vec<MemoryFile>>,
    /// The file shown in place of the list, with its text once read.
    file: Option<OpenedFile>,
    draft: Option<Entity<TextareaState>>,
    /// The text the draft began from, which a save asks the file still has.
    base: Option<String>,
    saving: bool,
    /// The versions, while they are shown: of the open file, or of every file.
    history: Option<Loaded<Vec<MemoryVersion>>>,
    /// The version shown, with its text once read.
    opened: Option<(MemoryVersion, Loaded<Vec<Text>>)>,
    restoring: bool,
    history_scroll: UniformListScrollHandle,
    /// The bot's `memory_changed_at` the view last read the memory at.
    seen_changed_at: f64,
    /// Counts of the reads of the list, the open file and the history, and of the edits: only the
    /// latest one's answer is taken.
    list_reads: u64,
    file_reads: u64,
    history_reads: u64,
    edits: u64,
}

struct OpenedFile {
    file: MemoryFile,
    text: Loaded<String>,
    blocks: Vec<Text>,
    /// How many of a journal's latest entries its text has.
    entries: Option<u32>,
    /// How many a read for more of the journal asks for, while it reads.
    paging: Option<u32>,
    /// The entries of a journal it leaves out.
    earlier: u32,
}

/// The path a `motile-memory:` link names, its percent-encoding undone once.
fn memory_link_path(url: &str) -> Option<String> {
    let encoded = url.strip_prefix(MEMORY_LINK)?.as_bytes();
    let mut bytes = Vec::with_capacity(encoded.len());
    let mut at = 0;
    while at < encoded.len() {
        let hex = encoded
            .get(at + 1..at + 3)
            .filter(|pair| encoded[at] == b'%' && pair.iter().all(u8::is_ascii_hexdigit))
            .and_then(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok());
        match hex {
            Some(byte) => {
                bytes.push(byte);
                at += 3;
            }
            None => {
                bytes.push(encoded[at]);
                at += 1;
            }
        }
    }
    String::from_utf8(bytes).ok()
}

/// Lists the bot's memory files into the view, unless it listed them again since. A failure keeps
/// the list it shows.
fn list_files(this: WeakEntity<MemoryView>, bot_id: &str, generation: u64, store: &mut Store) {
    store.memory_files(bot_id, move |_, read, cx| {
        let _ = this.update(cx, |view, cx| {
            if view.list_reads != generation {
                return;
            }
            match read {
                Ok(files) => view.files = Loaded::Ready(files),
                Err(_) if view.files.value().is_some() => {}
                Err(message) => view.files = Loaded::Failed(message),
            }
            cx.notify();
        });
    });
}

/// Reads the open file into the view, `entries` of a journal's, unless it was read again since.
/// What it shows stays until the text comes, and when the read fails.
fn read_file(
    this: WeakEntity<MemoryView>,
    bot_id: &str,
    path: &str,
    entries: Option<u32>,
    generation: u64,
    store: &mut Store,
) {
    store.read_memory(bot_id, path, entries, move |store, read, cx| {
        let _ = this.update(cx, |view, cx| {
            if view.file_reads != generation {
                return;
            }
            let Some(file) = view.file.as_mut() else { return };
            match read {
                Ok((text, earlier)) => view.show(text, earlier, entries, generation, store, cx),
                Err(message) if file.paging.is_some() => {
                    file.paging = None;
                    store.fail(message);
                }
                Err(_) if file.text.value().is_some() => {}
                Err(message) => file.text = Loaded::Failed(message),
            }
            cx.notify();
        });
    });
}

impl MemoryView {
    pub fn new(store: Entity<Store>, bot_id: String, cx: &mut Context<Self>) -> Self {
        let seen_changed_at = store.read(cx).bot(&bot_id).map_or(0., |bot| bot.bot.memory_changed_at);
        let mut view = Self {
            store,
            bot_id,
            files: Loaded::Loading,
            file: None,
            draft: None,
            base: None,
            saving: false,
            history: None,
            opened: None,
            restoring: false,
            history_scroll: UniformListScrollHandle::new(),
            seen_changed_at,
            list_reads: 0,
            file_reads: 0,
            history_reads: 0,
            edits: 0,
        };
        view.load_files(cx);
        view
    }

    fn bot_name(&self, cx: &App) -> String {
        self.store.read(cx).bot(&self.bot_id).map(|bot| bot.bot.name.clone()).unwrap_or_default()
    }

    fn load_files(&mut self, cx: &mut Context<Self>) {
        self.list_reads += 1;
        let (this, bot_id, generation) = (cx.entity().downgrade(), self.bot_id.clone(), self.list_reads);
        self.store.update(cx, |store, _| list_files(this, &bot_id, generation, store));
    }

    fn open_file(&mut self, file: MemoryFile, cx: &mut Context<Self>) {
        let entries = first_page(file.kind);
        self.file =
            Some(OpenedFile { file, text: Loaded::Loading, blocks: Vec::new(), entries, paging: None, earlier: 0 });
        self.read_again(cx);
        cx.notify();
    }

    /// Opens the file a memory link names, in place of the open one.
    fn open_path(&mut self, path: &str, cx: &mut Context<Self>) {
        let file = memory_file_at(path, self.files.value().map(Vec::as_slice).unwrap_or_default());
        self.open_file(file, cx);
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.file = None;
        self.file_reads += 1;
        self.drop_draft();
        self.load_files(cx);
        cx.notify();
    }

    fn drop_draft(&mut self) {
        self.draft = None;
        self.base = None;
        self.saving = false;
        self.edits += 1;
    }

    /// Reads the open file, as many of a journal's entries as it shows or asks for.
    fn read_again(&mut self, cx: &mut Context<Self>) {
        let Some(file) = &self.file else { return };
        let (path, entries) = (file.file.path.clone(), file.paging.or(file.entries));
        self.file_reads += 1;
        let (this, bot_id, generation) = (cx.entity().downgrade(), self.bot_id.clone(), self.file_reads);
        self.store.update(cx, |store, _| read_file(this, &bot_id, &path, entries, generation, store));
    }

    /// Reads a page more of the journal's earlier entries.
    fn show_earlier(&mut self, cx: &mut Context<Self>) {
        let Some(file) = self.file.as_mut().filter(|file| file.paging.is_none()) else { return };
        let Some(entries) = file.entries else { return };
        file.paging = Some(entries + JOURNAL_PAGE);
        self.read_again(cx);
        cx.notify();
    }

    /// Reads again what shows, keeping it until the new comes: the list, the history, and the open
    /// file unless it is being edited.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.load_files(cx);
        if self.history.is_some() {
            self.load_history(cx);
        }
        if self.draft.is_none() {
            self.read_again(cx);
        }
    }

    fn changed_at(&self, cx: &App) -> Option<f64> {
        self.store.read(cx).bot(&self.bot_id).map(|bot| bot.bot.memory_changed_at)
    }

    /// Reads the memory again once its files change on disk. Nothing is read while a version
    /// shows, which catches up as it closes.
    pub fn follow_changes(&mut self, cx: &mut Context<Self>) {
        let Some(changed_at) = self.changed_at(cx) else { return };
        if changed_at == self.seen_changed_at || self.opened.is_some() {
            return;
        }
        self.seen_changed_at = changed_at;
        self.refresh(cx);
    }

    /// Reads again what shows as the tab shows again, but for a version.
    pub fn revalidate(&mut self, cx: &mut Context<Self>) {
        if self.opened.is_some() {
            return;
        }
        self.catch_up(cx);
    }

    /// Reads again what was left as it was while a draft or a version showed, as of the bot's
    /// latest change.
    fn catch_up(&mut self, cx: &mut Context<Self>) {
        if let Some(changed_at) = self.changed_at(cx) {
            self.seen_changed_at = changed_at;
        }
        self.refresh(cx);
    }

    /// Shows the open file's text once the core has made its Markdown ready to draw, with the
    /// memory files it names linked, unless it was read again since.
    fn show(
        &mut self,
        text: String,
        earlier: u32,
        entries: Option<u32>,
        generation: u64,
        store: &mut Store,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity().downgrade();
        store.ask(Command::Markdown { text: text.clone(), memory: true }, move |_, reply, cx| {
            let _ = this.update(cx, |view, cx| {
                if view.file_reads != generation {
                    return;
                }
                let Some(file) = view.file.as_mut() else { return };
                file.blocks = reply.map(|answer| read_blocks(&answer["blocks"])).unwrap_or_default();
                file.text = Loaded::Ready(text);
                file.entries = entries;
                file.paging = None;
                file.earlier = earlier;
                cx.notify();
            });
        });
    }

    fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = &self.file else { return };
        let Some(text) = file.text.value().cloned() else { return };
        let placeholder = match file.file.kind {
            MemoryFileKind::Index => format!("What {} remembers", self.bot_name(cx)),
            _ => format!("What {} keeps in {}", self.bot_name(cx), memory_name(&file.file)),
        };
        self.edits += 1;
        self.file_reads += 1;
        self.base = Some(text.clone());
        let draft = cx.new(|cx| TextareaState::new(window, cx).placeholder(placeholder).default_value(text));
        cx.subscribe(&draft, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        draft.update(cx, |draft, cx| draft.focus(window, cx));
        self.draft = Some(draft);
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.drop_draft();
        self.catch_up(cx);
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let (Some(draft), Some(file)) = (&self.draft, &self.file) else { return };
        if self.saving {
            return;
        }
        let text = draft.read(cx).value().to_string();
        let (path, base, entries) = (file.file.path.clone(), self.base.clone(), file.entries);
        self.saving = true;
        self.file_reads += 1;
        let (this, bot_id) = (cx.entity().downgrade(), self.bot_id.clone());
        let (edit, generation) = (self.edits, self.file_reads);
        self.store.update(cx, |store, _| {
            store.write_memory(&bot_id, &path, text.clone(), base, move |store, written, cx| {
                let _ = this.update(cx, |view, cx| {
                    if view.edits != edit {
                        return;
                    }
                    cx.notify();
                    if !written {
                        return view.rebase(store, cx);
                    }
                    view.drop_draft();
                    view.show(text, 0, entries, generation, store, cx);
                });
            });
        });
        cx.notify();
    }

    /// After a refused save, takes the file's text as it is now as the draft's base and shows it
    /// under the draft, so that saving again replaces it. The save stays pending until then.
    fn rebase(&mut self, store: &mut Store, cx: &mut Context<Self>) {
        let Some(file) = &self.file else { return };
        let (path, entries) = (file.file.path.clone(), file.entries);
        self.file_reads += 1;
        let (this, edit, generation) = (cx.entity().downgrade(), self.edits, self.file_reads);
        store.read_memory(&self.bot_id, &path, entries, move |store, read, cx| {
            let _ = this.update(cx, |view, cx| {
                if view.edits != edit {
                    return;
                }
                view.saving = false;
                cx.notify();
                let Ok((text, earlier)) = read else { return };
                if view.file_reads != generation {
                    return;
                }
                view.base = Some(text.clone());
                view.show(text, earlier, entries, generation, store, cx);
            });
        });
    }

    fn open_history(&mut self, cx: &mut Context<Self>) {
        self.history = Some(Loaded::Loading);
        self.load_history(cx);
        cx.notify();
    }

    /// Lists the versions, keeping those shown until they come, and when the list fails.
    fn load_history(&mut self, cx: &mut Context<Self>) {
        self.history_reads += 1;
        let (this, bot_id, generation) = (cx.entity().downgrade(), self.bot_id.clone(), self.history_reads);
        self.store.update(cx, |store, _| {
            store.memory_history(&bot_id, move |_, read, cx| {
                let _ = this.update(cx, |view, cx| {
                    if view.history_reads != generation {
                        return;
                    }
                    let Some(history) = view.history.as_mut() else { return };
                    match read {
                        Ok(versions) => *history = Loaded::Ready(versions),
                        Err(_) if history.value().is_some() => {}
                        Err(message) => *history = Loaded::Failed(message),
                    }
                    cx.notify();
                });
            });
        });
    }

    /// The versions the history shows: the open file's, or every file's.
    fn versions(&self) -> Vec<&MemoryVersion> {
        let Some(Loaded::Ready(versions)) = &self.history else { return Vec::new() };
        let path = self.file.as_ref().map(|file| file.file.path.as_str());
        versions.iter().filter(|version| path.is_none_or(|path| version.path == path)).collect()
    }

    fn open_version(&mut self, version: MemoryVersion, cx: &mut Context<Self>) {
        if version.deleted {
            return;
        }
        let (this, bot_id, id) = (cx.entity().downgrade(), self.bot_id.clone(), version.id);
        self.opened = Some((version, Loaded::Loading));
        self.store.update(cx, |store, _| {
            store.read_memory_version(&bot_id, id, move |store, read, cx| {
                let text = match read {
                    Ok(text) => text,
                    Err(message) => {
                        let _ = this.update(cx, |view, cx| {
                            if let Some((_, text)) = view.opened.as_mut().filter(|(opened, _)| opened.id == id) {
                                *text = Loaded::Failed(message);
                            }
                            cx.notify();
                        });
                        return;
                    }
                };
                store.ask(Command::Markdown { text, memory: false }, move |_, reply, cx| {
                    let _ = this.update(cx, |view, cx| {
                        let Some((_, text)) = view.opened.as_mut().filter(|(opened, _)| opened.id == id) else {
                            return;
                        };
                        *text = match reply {
                            Ok(answer) => Loaded::Ready(read_blocks(&answer["blocks"])),
                            Err(error) => Loaded::Failed(error.message),
                        };
                        cx.notify();
                    });
                });
            });
        });
        cx.notify();
    }

    /// Leaves the version, reading again what changed while it showed.
    fn close_version(&mut self, cx: &mut Context<Self>) {
        self.opened = None;
        self.catch_up(cx);
        cx.notify();
    }

    fn restore(&mut self, cx: &mut Context<Self>) {
        let Some((version, _)) = &self.opened else { return };
        self.restoring = true;
        self.file_reads += 1;
        let (this, bot_id, id, path) = (cx.entity().downgrade(), self.bot_id.clone(), version.id, version.path.clone());
        self.store.update(cx, |store, _| {
            let asked = bot_id.clone();
            store.restore_memory_version(&asked, id, move |store, restored, cx| {
                let _ = this.update(cx, |view, cx| {
                    view.restoring = false;
                    cx.notify();
                    if !restored {
                        return;
                    }
                    view.opened = None;
                    view.history = None;
                    view.file_reads += 1;
                    match view.file.as_mut().filter(|file| file.file.path == path) {
                        Some(file) => {
                            file.text = Loaded::Loading;
                            let entries = file.paging.or(file.entries);
                            let generation = view.file_reads;
                            read_file(cx.entity().downgrade(), &bot_id, &path, entries, generation, store);
                        }
                        None => {
                            view.file = None;
                            view.drop_draft();
                        }
                    }
                    view.list_reads += 1;
                    list_files(cx.entity().downgrade(), &bot_id, view.list_reads, store);
                });
            });
        });
        cx.notify();
    }

    fn list_bar(&self, cx: &mut Context<Self>) -> Div {
        let title = match self.files.value() {
            Some(files) => counted(files.len(), "file"),
            None => "Memory".to_string(),
        };
        let (history, reload) = (cx.entity().downgrade(), cx.entity().downgrade());
        RightPanelView::bar(
            div()
                .flex_1()
                .flex()
                .items_center()
                .child(bar_title(title, cx))
                .child(div().flex_1().min_w(px(4.)))
                .child(
                    ActionButton::icon("memory-history", "rotate-ccw-clock", "The memory's history")
                        .margin(beside(0., BAR_GAP))
                        .on_click(move |_, _, cx| {
                            let _ = history.update(cx, |view, cx| view.open_history(cx));
                        }),
                )
                .child(ActionButton::icon("memory-reload", "rotate-cw", "Read the memory again").on_click(
                    move |_, _, cx| {
                        let _ = reload.update(cx, |view, cx| view.load_files(cx));
                    },
                )),
            cx,
        )
    }

    fn file_bar(&self, file: &OpenedFile, cx: &mut Context<Self>) -> Div {
        let c = colors(cx);
        let this = cx.entity().downgrade();
        let back = this.clone();
        let buttons = match &self.draft {
            Some(draft) => {
                let unchanged = file.text.value().is_some_and(|text| *text == draft.read(cx).value().as_ref());
                let (cancel, save) = (this.clone(), this);
                div()
                    .flex()
                    .items_center()
                    .child(
                        ActionButton::new("memory-cancel", "Cancel")
                            .ghost()
                            .margin(beside(0., BAR_GAP))
                            .disabled(self.saving)
                            .on_click(move |_, _, cx| {
                                let _ = cancel.update(cx, |view, cx| view.cancel(cx));
                            }),
                    )
                    .child(
                        ActionButton::new("memory-save", "Save")
                            .primary()
                            .pending(self.saving)
                            .disabled(unchanged)
                            .on_click(move |_, _, cx| {
                                let _ = save.update(cx, |view, cx| view.save(cx));
                            }),
                    )
            }
            None => {
                let journal = file.file.kind == MemoryFileKind::Journal;
                let (history, edit) = (this.clone(), this);
                div()
                    .flex()
                    .items_center()
                    .when(!journal, |buttons| {
                        buttons.child(
                            ActionButton::icon("memory-history", "rotate-ccw-clock", "This file's history")
                                .margin(beside(0., BAR_GAP))
                                .on_click(move |_, _, cx| {
                                    let _ = history.update(cx, |view, cx| view.open_history(cx));
                                }),
                        )
                    })
                    .when(!journal, |buttons| {
                        buttons.child(
                            ActionButton::icon("memory-edit", "pencil", "Edit it")
                                .disabled(file.text.value().is_none())
                                .on_click(move |_, window, cx| {
                                    let _ = edit.update(cx, |view, cx| view.edit(window, cx));
                                }),
                        )
                    })
            }
        };
        let content = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(BAR_GAP))
            .child(
                ActionButton::icon("memory-back", "arrow-left", "Back to the memory")
                    .disabled(self.draft.is_some())
                    .on_click(move |_, _, cx| {
                        let _ = back.update(cx, |view, cx| view.close(cx));
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(TextSize::Sm)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c.foreground)
                    .truncate()
                    .child(memory_name(&file.file)),
            )
            .child(buttons);
        RightPanelView::bar_leading_button(content, cx)
    }

    fn history_bar(&self, cx: &mut Context<Self>) -> Div {
        let c = colors(cx);
        let back = cx.entity().downgrade();
        let help = if self.file.is_some() { "Back to the file" } else { "Back to the memory" };
        let content = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(BAR_GAP))
            .child(ActionButton::icon("memory-back", "arrow-left", help).on_click(move |_, _, cx| {
                let _ = back.update(cx, |view, cx| {
                    view.history = None;
                    cx.notify();
                });
            }))
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(TextSize::Sm)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c.foreground)
                    .child("History"),
            )
            .when_some(self.file.as_ref(), |content, file| {
                content.child(
                    div()
                        .min_w_0()
                        .ml(px(6. - BAR_GAP))
                        .text_size(TextSize::Xs)
                        .text_color(c.muted_foreground)
                        .truncate()
                        .child(memory_name(&file.file)),
                )
            })
            .child(div().flex_1().min_w(px(4.)));
        RightPanelView::bar_leading_button(content, cx)
    }

    /// The bar over a version, with the button that restores it.
    fn version_bar(&self, version: &MemoryVersion, text: &Loaded<Vec<Text>>, cx: &mut Context<Self>) -> Div {
        let c = colors(cx);
        let (back, restore) = (cx.entity().downgrade(), cx.entity().downgrade());
        let content = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(BAR_GAP))
            .child(
                ActionButton::icon("memory-back", "arrow-left", "Back to the history")
                    .disabled(self.restoring)
                    .on_click(move |_, _, cx| {
                        let _ = back.update(cx, |view, cx| view.close_version(cx));
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(TextSize::Sm)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c.foreground)
                    .truncate()
                    .child(version.path.clone()),
            )
            .child(
                ActionButton::new("memory-restore", "Restore")
                    .primary()
                    .pending(self.restoring)
                    .disabled(text.value().is_none())
                    .on_click(move |_, _, cx| {
                        let _ = restore.update(cx, |view, cx| view.restore(cx));
                    }),
            );
        RightPanelView::bar_leading_button(content, cx)
    }

    fn list_body(&self, name: &str, cx: &mut Context<Self>) -> AnyElement {
        let files = match &self.files {
            Loaded::Loading => return RightPanelView::loading(cx),
            Loaded::Failed(message) => return RightPanelView::message(message.clone(), true, cx),
            Loaded::Ready(files) => files,
        };
        let of = |kind: MemoryFileKind| files.iter().filter(move |file| file.kind == kind);
        let empty = format!("{name} remembers nothing yet.");
        let mut rows: Vec<AnyElement> =
            of(MemoryFileKind::Index).map(|file| self.file_row(file, Some(&empty), cx).into_any_element()).collect();
        for (title, kind) in [("Topics", MemoryFileKind::Topic), ("Journal", MemoryFileKind::Journal)] {
            let count = of(kind).count();
            if count == 0 {
                continue;
            }
            rows.push(section_header(title, count, cx).into_any_element());
            rows.extend(of(kind).map(|file| self.file_row(file, None, cx).into_any_element()));
        }
        list("bot-memory-files", rows, 6.)
    }

    /// One of the memory's files: its name, its first lines, and how long it is and who changed it.
    fn file_row(&self, file: &MemoryFile, empty: Option<&str>, cx: &mut Context<Self>) -> Stateful<Div> {
        let c = colors(cx);
        let group: SharedString = format!("memory-file-{}", file.path).into();
        let symbol = match file.kind {
            MemoryFileKind::Index => "brain",
            MemoryFileKind::Topic => "file-text",
            MemoryFileKind::Journal => "calendar",
        };
        let index = file.kind == MemoryFileKind::Index;
        let lines: Vec<String> = match (file.preview.as_str(), empty) {
            ("", empty) => empty.map(str::to_string).into_iter().collect(),
            (preview, _) => preview.lines().take(if index { usize::MAX } else { 1 }).map(str::to_string).collect(),
        };
        let gap = if index { ENTRY_GAP } else { 2. };
        let this = cx.entity().downgrade();
        let opened = file.clone();
        div()
            .id(group.clone())
            .group(group.clone())
            .relative()
            .px(px(10.))
            .py(px(8. + ROW_MARGIN))
            .flex()
            .flex_col()
            .gap(px(gap))
            .child(highlight(group, Radius::MD, edges(ROW_MARGIN, 0., ROW_MARGIN, 0.), false, cx))
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(ICON_GAP))
                    .child(icons::symbol(symbol, IconSize::Md).text_color(c.foreground))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(TextSize::Sm)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(c.foreground)
                            .truncate()
                            .child(memory_name(file)),
                    ),
            )
            .child(
                div()
                    .relative()
                    .pl(px(IconSize::Md.side() + ICON_GAP))
                    .flex()
                    .flex_col()
                    .gap(px(gap))
                    .children(lines.into_iter().map(|line| {
                        div().text_size(TextSize::Xs).text_color(c.muted_foreground).truncate().child(line)
                    }))
                    .child(
                        div()
                            .text_size(TextSize::Xs)
                            .text_color(c.muted_stronger_foreground)
                            .truncate()
                            .child(memory_detail(file)),
                    ),
            )
            .on_click(move |_, _, cx| {
                let _ = this.update(cx, |view, cx| view.open_file(opened.clone(), cx));
            })
    }

    fn file_body(&self, file: &OpenedFile, name: &str, cx: &mut Context<Self>) -> AnyElement {
        if let Some(draft) = &self.draft {
            return div()
                .size_full()
                .p(px(12.))
                .child(TextArea::new(draft).fills(true).read_only(self.saving))
                .into_any_element();
        }
        match &file.text {
            Loaded::Loading => RightPanelView::loading(cx),
            Loaded::Failed(message) => RightPanelView::message(message.clone(), true, cx),
            Loaded::Ready(text) if text.trim().is_empty() => {
                let message = match file.file.kind {
                    MemoryFileKind::Index => {
                        format!("{name} remembers nothing yet. Tell it to remember something, or edit its memory.")
                    }
                    _ => "This file is empty.".to_string(),
                };
                RightPanelView::message(message, false, cx)
            }
            Loaded::Ready(_) => self.file_text(file, cx),
        }
    }

    /// The open file's text, whose memory links open their files here, under the button that
    /// shows a journal's earlier entries while it leaves some out.
    fn file_text(&self, file: &OpenedFile, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity().downgrade();
        let on_link: OnLink = Rc::new(move |url, _, cx| {
            let Some(path) = memory_link_path(url) else { return cx.open_url(url) };
            let _ = this.update(cx, |view, cx| view.open_path(&path, cx));
        });
        let earlier = (file.earlier > 0).then(|| {
            let this = cx.entity().downgrade();
            ActionButton::new("memory-earlier", earlier_label(file.earlier))
                .small()
                .fills(true)
                .pending(file.paging.is_some())
                .on_click(move |_, _, cx| {
                    let _ = this.update(cx, |view, cx| view.show_earlier(cx));
                })
        });
        let id = format!("bot-memory-file-{}", file.file.path);
        markdown(&id, &file.blocks, earlier, Some(on_link), cx)
    }

    fn history_body(&self, name: &str, cx: &mut Context<Self>) -> AnyElement {
        match &self.history {
            None | Some(Loaded::Loading) => return RightPanelView::loading(cx),
            Some(Loaded::Failed(message)) => return RightPanelView::message(message.clone(), true, cx),
            Some(Loaded::Ready(_)) => {}
        }
        let count = self.versions().len();
        if count == 0 {
            let message = match &self.file {
                Some(_) => "No versions of this file are kept yet. One is kept each time it changes.".to_string(),
                None => format!("No versions are kept yet. One is kept each time {name}'s memory changes."),
            };
            return RightPanelView::message(message, false, cx);
        }
        uniform_list(
            "memory-history",
            count,
            cx.processor(|view, range: std::ops::Range<usize>, _, cx| {
                view.versions()[range].iter().map(|version| view.version_row(version, cx)).collect()
            }),
        )
        .track_scroll(&self.history_scroll)
        .size_full()
        .px(px(6.))
        .py(px(6.))
        .pb(px(super::END_ROOM))
        .into_any_element()
    }

    /// A version of the memory: who changed it, when, which file and how much. A deletion can't be
    /// opened.
    fn version_row(&self, version: &MemoryVersion, cx: &mut Context<Self>) -> Stateful<Div> {
        let c = colors(cx);
        let group: SharedString = format!("memory-version-{}", version.id).into();
        let detail = version_detail(version, self.file.is_none());
        let counts = super::pull_request::line_counts(version.added, version.removed, cx);
        let deleted = version.deleted;
        let this = cx.entity().downgrade();
        let by = version.by.clone();
        let version = version.clone();
        div()
            .id(group.clone())
            .group(group.clone())
            .relative()
            .w_full()
            .px(px(10.))
            .py(px(8. + ROW_MARGIN))
            .flex()
            .flex_col()
            .gap(px(2.))
            .when(!deleted, |row| {
                row.child(highlight(group, Radius::MD, edges(ROW_MARGIN, 0., ROW_MARGIN, 0.), false, cx))
            })
            .child(
                div()
                    .relative()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(TextSize::Sm)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(c.foreground)
                            .truncate()
                            .child(by),
                    )
                    .children(counts.map(|counts| counts.flex_shrink_0().font_weight(FontWeight::MEDIUM))),
            )
            .child(div().relative().text_size(TextSize::Xs).text_color(c.muted_foreground).truncate().child(detail))
            .when(!deleted, |row| {
                row.on_click(move |_, _, cx| {
                    let _ = this.update(cx, |view, cx| view.open_version(version.clone(), cx));
                })
            })
    }
}

/// Over the topics or the journal: what they are, and how many.
fn section_header(title: &'static str, count: usize, cx: &App) -> Div {
    let c = colors(cx);
    div()
        .px(px(10.))
        .pt(px(16.))
        .pb(px(4.))
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(TextSize::Xs)
        .child(div().font_weight(FontWeight::SEMIBOLD).text_color(c.foreground).child(title))
        .child(div().text_color(c.muted_stronger_foreground).child(count.to_string()))
}

/// Markdown in a scroll, under `above`. `on_link` opens its links where it isn't the browser.
fn markdown(id: &str, blocks: &[Text], above: Option<ActionButton>, on_link: Option<OnLink>, cx: &App) -> AnyElement {
    let text = match on_link {
        Some(on_link) => super::pull_request::text_blocks_opening(id, blocks, Surface::Background, on_link, cx),
        None => super::pull_request::text_blocks(id, blocks, Surface::Background, cx),
    };
    div()
        .id(SharedString::from(id.to_string()))
        .size_full()
        .overflow_y_scroll()
        .child(div().p(px(14.)).pb(px(super::END_ROOM)).flex().flex_col().gap(px(10.)).children(above).child(text))
        .into_any_element()
}

/// "5m ago · memory/trips.md · +2 −1", as a version's row says it under who changed it.
fn version_detail(version: &MemoryVersion, shows_path: bool) -> String {
    let mut parts = vec![super::actions::ago_said(version.saved_at)];
    if shows_path && version.path != "MEMORY.md" {
        parts.push(version.path.clone());
    }
    if version.deleted {
        parts.push("Deleted".to_string());
    }
    parts.join(" · ")
}

impl Render for MemoryView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self.bot_name(cx);
        if let Some((version, text)) = &self.opened {
            let body = match text {
                Loaded::Loading => RightPanelView::loading(cx),
                Loaded::Failed(message) => RightPanelView::message(message.clone(), true, cx),
                Loaded::Ready(blocks) if blocks.is_empty() => {
                    RightPanelView::message("This version is empty.", false, cx)
                }
                Loaded::Ready(blocks) => markdown("bot-memory-version", blocks, None, None, cx),
            };
            return RightPanelView::surface(self.version_bar(version, text, cx), body);
        }
        if self.history.is_some() {
            let body = self.history_body(&name, cx);
            return RightPanelView::surface(self.history_bar(cx), body);
        }
        if let Some(file) = &self.file {
            let body = self.file_body(file, &name, cx);
            return RightPanelView::surface(self.file_bar(file, cx), body);
        }
        let body = self.list_body(&name, cx);
        RightPanelView::surface(self.list_bar(cx), body)
    }
}

// Members

/// A group chat's bots, in the order they answer; a click opens one's own chat.
pub fn members_surface(group: &GroupView, store: &Entity<Store>, cx: &App) -> AnyElement {
    let group_id = group.group.id.clone();
    let change = ActionButton::icon("change-members", "pencil", "Change the members").on_click({
        let store = store.clone();
        move |_, _, cx| {
            store.update(cx, |store, cx| {
                store.open_group_settings(&group_id);
                cx.notify();
            })
        }
    });
    let bar = RightPanelView::bar(
        div()
            .flex_1()
            .flex()
            .items_center()
            .child(bar_title(counted(group.faces.len(), "member"), cx))
            .child(div().flex_1())
            .child(change),
        cx,
    );
    if group.faces.is_empty() {
        return RightPanelView::surface(
            bar,
            RightPanelView::message("No bots are left in this group chat.", false, cx),
        );
    }
    let rows = group.faces.iter().map(|face| {
        let speaking = group.speaking_name.as_deref() == Some(face.name.as_str());
        member_row(face, speaking, store, cx)
    });
    RightPanelView::surface(bar, list("group-members", rows, 6.))
}

fn member_row(face: &MemberView, speaking: bool, store: &Entity<Store>, cx: &App) -> Stateful<Div> {
    let c = colors(cx);
    let group: SharedString = format!("member-{}", face.bot_id).into();
    let description = store.read(cx).bot(&face.bot_id).map(|bot| bot.bot.description.clone()).unwrap_or_default();
    let detail =
        if speaking { Some("Answering".to_string()) } else { Some(description).filter(|text| !text.is_empty()) };
    let open = act(store, {
        let bot_id = face.bot_id.clone();
        move |store, cx| {
            let Some(chat_id) = store.bot(&bot_id).map(|bot| bot.bot.chat_id.clone()) else { return };
            store.select(Selection::Thread(chat_id), cx);
        }
    });
    div()
        .id(group.clone())
        .group(group.clone())
        .relative()
        .px(px(10.))
        .py(px(8. + ROW_MARGIN))
        .flex()
        .items_center()
        .gap(px(10.))
        .child(highlight(group, Radius::MD, edges(ROW_MARGIN, 0., ROW_MARGIN, 0.), false, cx))
        .child(div().relative().child(bot_face(&face.drawing, face_color(face.color, cx), IconSize::Xl.side())))
        .child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(TextSize::Sm)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c.foreground)
                        .truncate()
                        .child(face.name.clone()),
                )
                .when_some(detail, |text, detail| {
                    text.child(
                        div()
                            .text_size(TextSize::Xs)
                            .text_color(if speaking { c.process } else { c.muted_foreground })
                            .truncate()
                            .child(detail),
                    )
                }),
        )
        .on_click(move |_, window, cx| open(window, cx))
}

#[cfg(test)]
mod tests {
    use motile_protocol::wire::{MemoryFile, MemoryFileKind};

    use super::{earlier_label, memory_detail, memory_file_at, memory_link_path, memory_name};

    fn file(path: &str, kind: MemoryFileKind, bytes: u64, lines: u32, ago: f64, by: Option<&str>) -> MemoryFile {
        MemoryFile {
            path: path.into(),
            kind,
            bytes,
            lines,
            preview: String::new(),
            changed_at: crate::models::now() - ago,
            by: by.map(str::to_string),
        }
    }

    #[test]
    fn a_memory_file_is_named_by_its_file_or_its_month() {
        let named = |path: &str, kind| memory_name(&file(path, kind, 1, 1, 0., None));
        assert_eq!(named("MEMORY.md", MemoryFileKind::Index), "MEMORY.md");
        assert_eq!(named("memory/trips.md", MemoryFileKind::Topic), "trips.md");
        assert_eq!(named("memory/journal/2026-12.md", MemoryFileKind::Journal), "December 2026");
        assert_eq!(named("memory/journal/2026-13.md", MemoryFileKind::Journal), "2026-13.md");
    }

    #[test]
    fn a_memory_file_says_how_long_it_is_and_who_changed_it() {
        let topic = file("memory/trips.md", MemoryFileKind::Topic, 300, 14, 7200., Some("You"));
        assert_eq!(memory_detail(&topic), "14 lines · 2h ago · You");
        let journal = file("memory/journal/2026-12.md", MemoryFileKind::Journal, 40, 1, 5., None);
        assert_eq!(memory_detail(&journal), "1 entry · just now");
        let empty = file("MEMORY.md", MemoryFileKind::Index, 0, 0, 5., Some("You"));
        assert_eq!(memory_detail(&empty), "Empty");
    }

    #[test]
    fn a_memory_link_opens_the_listed_file_or_one_made_from_its_path() {
        let listed = [file("memory/trips.md", MemoryFileKind::Topic, 300, 14, 0., Some("You"))];
        assert_eq!(memory_file_at("memory/trips.md", &listed).bytes, 300);
        let made = |path: &str| {
            let file = memory_file_at(path, &listed);
            (file.path, file.kind, file.bytes, file.preview)
        };
        assert_eq!(made("memory/deploys.md"), ("memory/deploys.md".into(), MemoryFileKind::Topic, 0, String::new()));
        assert_eq!(made("memory/journal/2026-12.md").1, MemoryFileKind::Journal);
        assert_eq!(made("MEMORY.md").1, MemoryFileKind::Index);
    }

    #[test]
    fn a_memory_link_names_its_path_decoded_once() {
        assert_eq!(memory_link_path("motile-memory:memory/my%20notes.md").as_deref(), Some("memory/my notes.md"));
        assert_eq!(memory_link_path("motile-memory:memory/100%2525.md").as_deref(), Some("memory/100%25.md"));
        assert_eq!(memory_link_path("motile-memory:MEMORY.md").as_deref(), Some("MEMORY.md"));
        assert_eq!(memory_link_path("https://example.com/memory/deploys.md"), None);
    }

    #[test]
    fn a_journal_offers_its_earlier_entries_a_page_at_a_time() {
        assert_eq!(earlier_label(1), "Show 1 earlier entry");
        assert_eq!(earlier_label(42), "Show 42 earlier entries");
        assert_eq!(earlier_label(250), "Show 100 earlier entries");
    }
}
