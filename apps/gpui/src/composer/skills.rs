//! What the composer's text does with skills, as the Mac app's `ComposerTextMac.swift` does: it
//! says what is typed before its cursor, puts in the skill, the server, the model or the thread
//! picked from the menu, and makes chips of the `$name`s of skills, the side chat command it starts
//! with, the servers and the models it names, the threads it links to and the replies it quotes or
//! answers. The menu hangs over the transcript from the composer's top, as one of its strips.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::component::input::{InlineToken, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::render::markdown::utf16_len;
use motile_core::render::rows::{ChipMember, SkillChip};
use motile_protocol::auth_api::DEFAULT_SERVER_ICON;
use motile_protocol::server_groups;

use super::{Composer, strips};
use crate::store::ComposerScope;
use crate::store::skills::{PickKind, SkillPick, SkillRow, SkillSpan, skill_word, word_ended};
use crate::theme::{self, IconSize, Layer, Radius, Surface, colors};
use crate::ui::parts::{hidden_edges, with_edge_fades};
use crate::ui::{Chip, Spinner, icons, skill_chip};

const ROW_HEIGHT: f32 = 32.;
const INSET: f32 = 4.;
/// The room between the members to mention and the composer under them.
const MENTION_GAP: f32 = 8.;
/// As many rows as show before the rest scroll, the last cut in half to say there are more.
const SHOWN_ROWS: f32 = 7.5;
/// The fewest rows shown, however little room there is.
const FEWEST_ROWS: f32 = 1.5;
/// The room kept between the menu and the top bar.
const CLEARANCE: f32 = 8.;

#[derive(Default)]
pub struct SkillTyping {
    /// What was last said to be typed before the cursor.
    reported: Option<String>,
    /// The last skill picked from the menu that the text has put in.
    picked: u64,
    /// Text was just pasted, whose last `$name` or thread's link becomes a chip too.
    pub pasted: Rc<Cell<bool>>,
    scroll: UniformListScrollHandle,
    lit: usize,
    /// How far the composer's top was last drawn under the top bar, the room the menu has.
    room: Rc<Cell<f32>>,
}

impl SkillTyping {
    /// How far the composer's top was last drawn under the top bar.
    pub fn room(&self) -> f32 {
        self.room.get()
    }

    /// Before any skill is put in but the ones picked up to `picked`.
    pub fn after(picked: u64) -> Self {
        Self { picked, room: Rc::new(Cell::new(f32::INFINITY)), ..Self::default() }
    }
}

impl Composer {
    /// Tells the store what is typed before the cursor, for the skills that fit it. While an
    /// input method composes, nothing is, so its keys stay its own.
    pub(super) fn report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = if self.composing(window, cx) { String::new() } else { self.typed(window, cx) };
        if self.skills.reported.as_ref() == Some(&before) {
            return;
        }
        self.skills.reported = Some(before.clone());
        let scope = self.scope.clone();
        self.store.update(cx, |store, cx| store.read_skill_menu(&scope, &before, cx));
    }

    /// The text before the cursor, while it is typed in.
    fn typed(&self, window: &Window, cx: &App) -> String {
        let text = self.text.read(cx);
        let selection = text.selected_range();
        if !text.focus_handle(cx).is_focused(window) || !selection.is_empty() {
            return String::new();
        }
        text.value().get(..selection.start).unwrap_or_default().to_string()
    }

    /// Another text was put in the composer: its menu closes, and its `$name`s and threads' links
    /// become chips.
    pub(super) fn loaded_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.skills.reported = Some(self.typed(window, cx));
        let scope = self.scope.clone();
        self.store.update(cx, |store, cx| {
            if store.skills.scope == scope {
                store.close_skill_menu(cx);
            }
        });
        self.chip_marks(window, cx);
        self.chipify(true, false, window, cx);
    }

    fn chip_marks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.text.read(cx).value().to_string();
        let spans = self.store.read(cx).attachment_spans(&self.scope, &text);
        if !spans.is_empty() {
            put_chips(&self.text, &text, spans, true, window, cx);
        }
    }

    /// Puts the marks of the files just attached at the cursor, each as its chip apart from the
    /// words around it.
    pub(super) fn put_added_marks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let scope = self.scope.clone();
        if !self.store.read(cx).has_added_marks(&scope) {
            return;
        }
        let marks = self.store.update(cx, |store, _| store.take_added_marks(&scope));
        self.text.update(cx, |text, cx| {
            for mark in marks {
                let end = text.selected_range().end;
                text.set_selected_range(end..end, cx);
                if text.value()[..end].chars().next_back().is_some_and(|before| !before.is_whitespace()) {
                    text.insert(" ", window, cx);
                }
                let at = text.cursor();
                let mark = token(mark.written, mark.label);
                if text.replace_range_with_token(at..at, mark, window, cx).is_err() {
                    continue;
                }
                if !text.value()[text.cursor()..].starts_with(char::is_whitespace) {
                    text.insert(" ", window, cx);
                }
            }
        });
    }

    /// After an edit, the `$name`s of skills and the threads' links that a space or a line follows
    /// become chips, and after a paste the one that ends the text too.
    pub(super) fn chipify_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pasted = self.skills.pasted.replace(false);
        let text = self.text.read(cx);
        let value = text.value();
        let spaced =
            value.get(..text.cursor()).and_then(|before| before.chars().next_back()).is_some_and(char::is_whitespace);
        if pasted || spaced {
            self.chipify(pasted, false, window, cx);
        }
    }

    /// Punctuation typed after the space a picked chip left stands against the chip, as it would
    /// against a word.
    pub(super) fn tighten_after_chip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.text.read(cx);
        let (value, cursor) = (text.value(), text.cursor());
        let spaced = |end: usize| {
            let after = value.get(end..)?.strip_prefix(' ')?;
            crate::ui::skill_chip::punctuated(after).then_some(end)
        };
        let Some(space) =
            text.tokens().iter().find_map(|kept| spaced(kept.range().end)).filter(|space| *space < cursor)
        else {
            return;
        };
        self.text.update(cx, |text, cx| {
            text.set_selected_range(space..space + 1, cx);
            text.replace("", window, cx);
            text.set_selected_range(cursor - 1..cursor - 1, cx);
        });
    }

    /// Makes chips of the text's `$name`s of skills and of the models, the servers, the bots and the
    /// threads it names: each once its word is finished, and with `at_end` the one that ends the text
    /// too. Skills still on their way become chips once they came, which `wait` waits for.
    fn chipify(&mut self, at_end: bool, wait: bool, window: &mut Window, cx: &mut Context<Self>) {
        let asked = self.text.read(cx).value().to_string();
        let (composer, handle, scope) = (cx.weak_entity(), window.window_handle(), self.scope.clone());
        self.store.update(cx, |store, cx| {
            store.read_skill_spans(&scope, asked.clone(), wait, cx, move |_, spans, waiting, cx| {
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |_, window, cx| {
                        composer.update(cx, |composer, cx| {
                            if composer.text.read(cx).value().as_ref() != asked {
                                if wait {
                                    composer.chipify(false, false, window, cx);
                                }
                                return;
                            }
                            put_chips(&composer.text, &asked, spans, at_end, window, cx);
                            if waiting {
                                composer.chipify(at_end, true, window, cx);
                            }
                        })
                    });
                });
            })
        });
    }

    /// Tells the store the chips of the skills and the command the main composer shows, which the
    /// message sent from it shows at once. The links it chips the text says itself.
    pub(super) fn report_chips(&self, cx: &mut Context<Self>) {
        if self.scope != ComposerScope::Main {
            return;
        }
        let text = self.text.read(cx);
        let value = text.value().to_string();
        let chips =
            text.tokens().iter().filter_map(|kept| skill_chip(&value, kept.range(), kept.token(), cx)).collect();
        self.store.update(cx, |store, _| store.skills.shown = Some((value, chips)));
    }

    /// Puts what the store says in the text: the skill picked, and keeps the lit row in sight.
    pub(super) fn follow_skills(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let skills = &self.store.read(cx).skills;
        if skills.scope != self.scope {
            return;
        }
        let (pick, highlight) = (skills.pick.clone(), skills.highlight);
        if highlight != self.skills.lit {
            self.skills.lit = highlight;
            self.skills.scroll.scroll_to_item(highlight, ScrollStrategy::Nearest);
        }
        let Some(pick) = pick.filter(|pick| pick.id != self.skills.picked && pick.scope == self.scope) else { return };
        self.skills.picked = pick.id;
        self.put(pick, window, cx);
    }

    /// Puts the picked skill, command or thread in place of the word typed before the cursor, as
    /// its chip with a space after.
    fn put(&mut self, pick: SkillPick, window: &mut Window, cx: &mut Context<Self>) {
        let chip = match pick.kind {
            PickKind::Skill => skill_token(&pick.name, pick.label, false),
            PickKind::Command => skill_token(&pick.name, pick.label, true),
            PickKind::Thread(link) | PickKind::Model(link) | PickKind::Server(link) => token(link, pick.label),
            PickKind::Mention(member) => mention_token(&member, pick.label),
        };
        self.text.update(cx, |text, cx| {
            let Some(typed) = skill_word(&text.value(), text.cursor()) else { return };
            if text.replace_range_with_token(typed, chip, window, cx).is_ok() {
                text.insert(" ", window, cx);
            }
        });
    }

    /// The skills that fit the word typed, on top of the composer: the best first, each with
    /// what it does and where it comes from, or that they are loading. It ends below the top bar,
    /// however little room it has.
    pub(super) fn skill_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = colors(cx);
        let skills = &self.store.read(cx).skills;
        let ours = skills.scope == self.scope;
        let mentions = self.scope == ComposerScope::Main
            && self.store.read(cx).selected_group().is_some()
            && skills.menu.as_ref().is_some_and(|menu| menu.typed.starts_with('@'));
        let content = match skills.menu.as_ref().filter(|_| ours) {
            Some(menu) => Some(self.skill_list(Rc::new(menu.rows.clone()), skills.highlight, cx)),
            None if ours && skills.loading => Some(loading_row(cx)),
            None => None,
        };
        let strip = content.map(|content| {
            let strip = strips::strip(true, None, cx)
                .id("skill-menu-strip")
                .occlude()
                .shadow(c.shadow(theme::ShadowSize::Lg, theme::Opacity::Shadow))
                .child(div().flex_1().min_w_0().child(content));
            // A group chat's mentions float apart from the composer, as a menu of their own.
            let strip =
                strip.when(mentions, |strip| strip.mb_0().pb_0().border_b_1().rounded(px(strips::STRIP_RADIUS)));
            div().absolute().bottom(px(if mentions { MENTION_GAP } else { 0. })).left_0().right_0().child(strip)
        });
        let room = self.skills.room.clone();
        let measure = canvas(
            move |bounds, window, _| {
                let top = crate::window_frame::content_bounds(window).top() + px(theme::TOP_BAR);
                let measured = f32::from(bounds.top() - top);
                if (room.get() - measured).abs() > 0.5 {
                    room.set(measured);
                    window.refresh();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        div().absolute().top_0().left_0().right_0().h(px(0.)).child(measure).children(strip).into_any_element()
    }

    fn skill_list(&self, rows: Rc<Vec<SkillRow>>, highlight: usize, cx: &mut Context<Self>) -> AnyElement {
        let fitting = ((self.skills.room.get() - CLEARANCE - INSET * 2.) / ROW_HEIGHT - 0.5).floor() + 0.5;
        let shown = (rows.len() as f32).min(SHOWN_ROWS).min(fitting.max(FEWEST_ROWS));
        let list = uniform_list(
            "skill-menu",
            rows.len(),
            cx.processor(move |this, range: Range<usize>, _, cx| {
                range.map(|index| this.skill_row(index, &rows[index], index == highlight, cx)).collect()
            }),
        )
        .track_scroll(&self.skills.scroll)
        .w_full()
        .h(px(shown * ROW_HEIGHT + INSET * 2.))
        .py(px(INSET));
        let hidden = hidden_edges(&self.skills.scroll.0.borrow().base_handle);
        with_edge_fades(div().relative().w_full().child(list), hidden, colors(cx).composer).into_any_element()
    }

    fn skill_row(&self, index: usize, row: &SkillRow, lit: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let c = colors(cx);
        let click = self.store.clone();
        // Motile's own commands, the members, the servers, the models and the threads aren't
        // skills, and say what they are.
        let size = IconSize::text(skill_chip::TEXT_SIZE);
        let lead = match (&row.model, &row.link, row.source.as_str()) {
            _ if let Some(member) = &row.member => {
                let color = crate::ui::bot_face::face_color(&member.color, cx);
                crate::ui::bot_face::bot_face(&member.drawing, color, size.side()).into_any_element()
            }
            _ if let Some(server) = &row.server => {
                icons::symbol(crate::models::mention_icon(&server.icon, server.group), size)
                    .text_color(c.foreground)
                    .into_any_element()
            }
            (Some(model), _, _) => crate::ui::logos::agent_icon(model.agent, size, cx),
            (None, Some(link), _) => crate::transcript::thread_links::icon(&thread_address(link), size, c.process, cx),
            (None, None, "Motile") => icons::symbol(row.symbol.as_str(), size).text_color(c.process).into_any_element(),
            (None, None, _) => icons::symbol(skill_chip::SYMBOL, size).text_color(c.skill).into_any_element(),
        };
        div()
            .id(("skill", index))
            .w_full()
            .h(px(ROW_HEIGHT))
            .px(px(INSET))
            .flex()
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if !*hovered {
                    return;
                }
                // Lit already, so the list doesn't scroll to it: only the keys scroll it.
                this.skills.lit = index;
                this.store.update(cx, |store, cx| {
                    if store.skills.highlight != index {
                        store.skills.highlight = index;
                        cx.notify();
                    }
                });
            }))
            .on_click(move |_, _, cx| click.update(cx, |store, cx| store.pick_skill(Some(index), cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(Radius::MD))
                    .when(lit, |row| row.bg(Surface::Composer.layer(Layer::Row, c)))
                    .text_size(skill_chip::TEXT_SIZE)
                    .child(lead)
                    .child(
                        div()
                            .flex_none()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(c.foreground)
                            .whitespace_nowrap()
                            .child(row.label.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(c.muted_foreground)
                            .truncate()
                            .child(row.description.clone()),
                    )
                    .when(!row.source.is_empty(), |line| {
                        line.child(div().w(px(8.)).flex_none()).child(
                            Chip::new(row.source.clone())
                                .icon(match row.source_symbol.as_str() {
                                    "motile" => "icons/motile-symbol.svg".to_string(),
                                    symbol => symbol.to_string(),
                                })
                                .surface(Surface::Composer)
                                .row(lit.then_some(Layer::Row))
                                .wide(true),
                        )
                    }),
            )
    }
}

/// The menu's one row while the skills are asked for.
fn loading_row(cx: &App) -> AnyElement {
    let c = colors(cx);
    div()
        .w_full()
        .h(px(ROW_HEIGHT + INSET * 2.))
        .px(px(INSET + 10.))
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(skill_chip::TEXT_SIZE)
        .text_color(c.muted_foreground)
        .child(Spinner::new(IconSize::text(skill_chip::TEXT_SIZE)).render(cx))
        .child("Loading skills")
        .into_any_element()
}

/// A chip that stands for `written` in the text.
fn token(written: String, label: impl Into<SharedString>) -> InlineToken {
    InlineToken::new(written.clone(), written).with_label(label)
}

/// A skill's chip, which stands for its `$name`, or a command's, which stands for its `/name`.
fn skill_token(name: &str, label: impl Into<SharedString>, command: bool) -> InlineToken {
    token(format!("{}{name}", if command { '/' } else { '$' }), label)
}

/// A bot's chip, which knows its bot by its id and stands for the link that names it, or for a group
/// chat's member its `@name`.
fn mention_token(member: &ChipMember, label: impl Into<SharedString>) -> InlineToken {
    let written = member.written.clone().unwrap_or_else(|| format!("@{}", member.name));
    InlineToken::new(crate::transcript::mention_cards::member_url(&member.bot_id), written).with_label(label)
}

/// A chip of `spans`: a server's or a model's stands for its mention, a member's for its `@name`,
/// a bot's, a thread's, a quote's or an answer's for its link, an attached file's for its mark.
fn span_token(span: SkillSpan) -> InlineToken {
    if let Some(attachment) = span.attachment {
        return token(attachment.written, span.label);
    }
    if let Some(server) = span.server {
        return token(server.written, span.label);
    }
    if let Some(member) = span.member {
        return mention_token(&member, span.label);
    }
    match (span.model, span.quote, span.thread) {
        (Some(model), _, _) => token(model.written, span.label),
        (None, Some(quote), _) => token(quote.written, span.label),
        (None, None, Some(thread)) => token(thread.written, span.label),
        (None, None, None) => skill_token(&span.name, span.label, span.command),
    }
}

/// The chip of a skill or of the command, as a message shows it, where it stands in `text`.
fn skill_chip(text: &str, range: Range<usize>, token: &InlineToken, cx: &App) -> Option<SkillChip> {
    let command = match kind_of(token, cx) {
        skill_chip::Kind::Skill => false,
        skill_chip::Kind::Command | skill_chip::Kind::Fork => true,
        _ => return None,
    };
    Some(SkillChip {
        start: utf16_len(text.get(..range.start)?),
        len: utf16_len(token.text()),
        name: token.text().get(1..)?.to_string(),
        label: token.label().to_string(),
        command,
        thread: None,
        file: None,
        quote: None,
        member: None,
        model: None,
        server: None,
        attachment: None,
    })
}

/// The address in a thread's link, as written in a message.
fn thread_address(link: &str) -> String {
    let found = motile_protocol::thread_links::links(link).into_iter().next();
    found.map_or_else(|| link.to_string(), |link| motile_protocol::thread_links::url(link.server, link.thread_id))
}

/// The address of the thread a chip links to, if it is a thread's.
fn thread_url(token: &InlineToken) -> Option<String> {
    let text = token.text();
    let link = motile_protocol::thread_links::links(text).into_iter().next()?;
    Some(motile_protocol::thread_links::url(link.server, link.thread_id))
}

/// What a chip leads with in place of its kind's symbol, a model's agent logo, a thread's project
/// icon or a member's face, and the colour a member's chip is washed in.
pub(super) fn chip_lead(token: &InlineToken, kind: skill_chip::Kind, cx: &App) -> (Option<AnyElement>, Option<Hsla>) {
    let side = skill_chip::SYMBOL_SIZE;
    match kind {
        skill_chip::Kind::Model(agent) => (Some(crate::ui::logos::agent_icon(agent, side, cx)), None),
        skill_chip::Kind::Thread => {
            let icon = thread_url(token)
                .map(|url| crate::transcript::thread_links::icon(&url, side, kind.color(colors(cx)), cx));
            (icon, None)
        }
        skill_chip::Kind::Member => match token
            .id()
            .strip_prefix(crate::transcript::mention_cards::MEMBER_SCHEME)
            .map(|bot_id| crate::transcript::thread_links::bot_lead(bot_id, cx))
        {
            Some(skill_chip::Lead::Face(drawing, color)) => {
                (Some(crate::ui::bot_face::bot_face(&drawing, color, side.side()).into_any_element()), Some(color))
            }
            _ => (None, None),
        },
        _ => (None, None),
    }
}

/// What the chip stands for: a member by its bot, or by what it writes: `/name`, a model's or a
/// server's mention, a quote's, an answer's or a thread's link, an attached file's mark, or `$name`.
pub(super) fn kind_of(token: &InlineToken, cx: &App) -> skill_chip::Kind {
    if crate::transcript::mention_cards::is_member(token.id()) {
        return skill_chip::Kind::Member;
    }
    let text = token.text();
    if let Some(mention) = motile_protocol::model_mentions::mentions(text).first().filter(|it| it.range.start == 0) {
        return skill_chip::Kind::Model(mention.agent);
    }
    if let Some(mention) = motile_protocol::server_mentions::mentions(text).first().filter(|it| it.range.start == 0) {
        return skill_chip::Kind::Server(server_icon(mention.key, mention.group, cx));
    }
    if let Some(kind) = motile_protocol::attachment_marks::kind_of(text) {
        return skill_chip::Kind::Attachment(kind);
    }
    match text.chars().next() {
        Some('/') => skill_chip::Kind::command(&text[1..]),
        Some('[') if text.contains(&format!("]({}", motile_protocol::quotes::QUOTE)) => skill_chip::Kind::Quote,
        Some('[') if text.contains(&format!("]({}", motile_protocol::quotes::REPLY)) => skill_chip::Kind::Reply,
        Some('[') => skill_chip::Kind::Thread,
        _ => skill_chip::Kind::Skill,
    }
}

/// The icon of the account's server with that key or of its group with that id, or the default one
/// of what it doesn't know.
fn server_icon(key: &str, group: bool, cx: &App) -> &'static str {
    let Some(store) = crate::transcript::thread_links::store(cx) else {
        return crate::models::mention_icon("", group);
    };
    let store = store.read(cx);
    if group {
        let icon = store.server_groups().iter().find(|it| it.id == key).map_or("", server_groups::icon);
        return crate::models::mention_icon(icon, true);
    }
    store.server(Some(key)).map_or(DEFAULT_SERVER_ICON, |server| server.icon)
}

/// Makes chips of the `spans` whose words are finished, and with `at_end` of the one that ends the
/// text, while the text is still what they were found in.
pub(super) fn put_chips(
    text: &Entity<TextareaState>,
    asked: &str,
    spans: Vec<(Range<usize>, SkillSpan)>,
    at_end: bool,
    window: &mut Window,
    cx: &mut App,
) {
    text.update(cx, |text, cx| {
        if text.value().as_ref() != asked {
            return;
        }
        let selection = text.selected_range();
        let ended = spans.into_iter().filter(|(range, _)| at_end || word_ended(asked, range.end));
        let mut changed = false;
        for (range, span) in ended.rev() {
            let chip = span_token(span);
            if text.tokens().iter().any(|kept| kept.range() == range && kept.token() == &chip) {
                continue;
            }
            changed |= text.replace_range_with_token(range, chip, window, cx).is_ok();
        }
        if changed {
            text.set_selected_range(selection, cx);
        }
    });
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;
    use crate::store::Store;

    #[test]
    fn attached_files_are_chips_where_the_cursor_is_apart_from_the_words_around_it() {
        let Some((mut cx, _)) = crate::ui::rich_text::tests::headless_window(|_| Empty) else { return };
        let folder = std::env::temp_dir().join(format!("motile-marks-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let prefs = crate::prefs::Prefs::load(folder.join("prefs"));
        let store = cx.update(|cx| cx.new(|cx| Store::with_prefs(prefs, true, None, cx)));
        let scope = ComposerScope::Main;
        cx.update(|cx| store.update(cx, |store, _| store.set_draft(&scope, "Make itlook new".into())));
        let window = cx
            .open_window(size(px(400.), px(200.)), |window, cx| {
                cx.new(|cx| Composer::new(store.clone(), ComposerScope::Main, window, cx))
            })
            .expect("a window");
        let written = cx
            .update_window(window.into(), |view, window, cx| {
                let composer = view.downcast::<Composer>().unwrap();
                composer.update(cx, |composer, cx| {
                    composer.text.update(cx, |text, cx| text.set_selected_range(7..7, cx));
                    composer
                        .store
                        .update(cx, |store, _| store.attach_uploaded(&["/up/a.png", "/up/notes.txt"], &scope));
                    composer.follow_store(window, cx);
                    composer.follow_store(window, cx);
                    let text = composer.text.read(cx);
                    {
                        let shown: Vec<String> =
                            text.tokens().iter().map(|token| token.token().label().to_string()).collect();
                        (text.value().to_string(), text.cursor(), shown)
                    }
                })
            })
            .expect("the composer");
        assert_eq!(
            written,
            ("Make it [Image #1] [File #1] look new".into(), 29, vec!["a.png".into(), "notes.txt".into()])
        );
        let _ = std::fs::remove_dir_all(&folder);
    }
}
