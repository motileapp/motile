//! The right side of the window: the open thread with the composer over its end, or the start
//! of a new one.

pub mod find_bar;
mod finding_in_chat;
pub mod prompts;
mod toast;

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::render::agents::AgentView;

use crate::composer::Composer;
use crate::composer::children::agent_bar;
use crate::composer::room::ComposerRoom;
use crate::main_view::{PANEL_BUTTONS_INSET, toolbar_button};
use crate::models::{AgentViewExt, Project};
use crate::store::{ComposerScope, PanelPage, Store};
use crate::theme::{self, ControlSize, IconSize, Radius, TextSize, colors};
use crate::transcript::view::TOP_PADDING;
use crate::ui::bot_face::{Mood, face_color, group_faces, moving_face};
use crate::ui::menu::Anchor;
use crate::ui::modal::{Answer, Confirmation, Modal, confirmation, present_sheet, presented};
use crate::ui::swipe_away::{self, EXIT, SwipeAway, TRAVEL};
use crate::ui::{ActionButton, Highlight, Spinner, TOOLBAR_WIDTH, icons, logos};

/// The room between the last row and the composer, which the transcript fades out in.
pub const COMPOSER_GAP: f32 = 80.;
/// How close under the top bar the composer and its strips may come, which is less than
/// `COMPOSER_GAP` so that a tall strip has room before it scrolls.
pub const OVERLAY_GAP: f32 = 16.;
const COMPOSER_BOTTOM_GAP: f32 = 16.;

/// The room under the composer, which its box doesn't reach.
pub fn composer_bottom_gap(in_panel: bool) -> f32 {
    if in_panel { theme::PANEL_COMPOSER_PADDING } else { COMPOSER_BOTTOM_GAP }
}

/// How far above the middle the start is, as a part of the window's height.
const START_LIFT: f32 = 0.03;
const HEADLINE_SIZE: TextSize = TextSize::Xxl;
/// The room over the headline's project where it goes under the words.
const HEADLINE_LINE_SPACE: f32 = 6.;
const TOAST_FADE: Duration = Duration::from_millis(150);
/// How far the thread's corner is from the pane's right side.
const CORNER_INSET: f32 = 14.;

/// How far the title starts from the pane's side beside the sidebar.
pub const BESIDE_SIDEBAR_INSET: f32 = 16.;
/// How far the light of the button before a top bar's title stays from it.
pub const BAR_BUTTON_GAP: f32 = 6.;
/// What puts the light of the large button before a top bar's title as far from the pane's side as
/// from the bar's top, beside the sidebar, counted from the title's inset.
pub const BAR_BUTTON_LEAD: f32 = (theme::TOP_BAR - ControlSize::Large.height()) / 2. - BESIDE_SIDEBAR_INSET;

pub struct ThreadPane {
    store: Entity<Store>,
    composer: Entity<Composer>,
    transcript: Entity<crate::transcript::view::TranscriptView>,
    /// The transcript of an agent the thread's agent started, shown in the thread's place.
    agent_transcript: Entity<crate::transcript::view::TranscriptView>,
    /// How far the title starts from the pane's left edge: past the window's buttons when the
    /// sidebar is hidden.
    pub title_inset: f32,
    /// The right panel is beside the pane, so the window's last button isn't over it.
    pub beside_panel: bool,
    /// It is the right panel's Chat tab, beside the bot's page: the panel's tabs are over it, and
    /// it keeps as close to the sides as the panel's side chats.
    in_panel: bool,
    /// What the window's buttons take of the top bar's end, where the app draws them.
    pub trailing_room: f32,
    /// How much of the pane's right side something lies over, which takes no files dropped.
    pub covered: f32,
    /// Files from outside are held over the pane.
    drop_over: bool,
    /// How tall the toast and the notice were last, which they drop in and rise out by.
    toast_height: Rc<Cell<f32>>,
    notice_height: Rc<Cell<f32>>,
    git_menu: Anchor,
    commit_sheet: Option<Entity<crate::git::CommitSheet>>,
    find_bar: Entity<find_bar::FindBar>,
    prompts: Entity<prompts::ThreadPrompts>,
    /// The title the window was last given.
    window_title: String,
    /// The thread's server's screen, floating over the thread.
    float: Option<Entity<crate::screen::float::ScreenFloat>>,
    _ticks: Task<()>,
}

impl ThreadPane {
    pub fn new(
        store: Entity<Store>,
        prompts: Entity<prompts::ThreadPrompts>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_in(&store, window, |this, store, window, cx| {
            this.follow_commit_sheet(&store, window, cx);
            cx.notify();
        })
        .detach();
        let composer = cx.new(|cx| Composer::new(store.clone(), ComposerScope::Main, window, cx));
        let find_bar = cx.new(|cx| find_bar::FindBar::new(store.clone(), window, cx));
        let model = store.read(cx).transcript.clone();
        let transcript = cx.new(|cx| crate::transcript::view::TranscriptView::new(store.clone(), model, false, cx));
        let model = store.read(cx).agent_transcript.clone();
        let agent_transcript =
            cx.new(|cx| crate::transcript::view::TranscriptView::new(store.clone(), model, true, cx));
        // The time of the agent shown goes on while it works.
        let ticks = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let Ok(working) = this
                    .read_with(cx, |this, cx| this.store.read(cx).shown_agent().is_some_and(|agent| agent.working()))
                else {
                    break;
                };
                if working && this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        Self {
            store,
            composer,
            transcript,
            agent_transcript,
            title_inset: BESIDE_SIDEBAR_INSET,
            trailing_room: 0.,
            beside_panel: false,
            in_panel: false,
            covered: 0.,
            drop_over: false,
            toast_height: Rc::new(Cell::new(60.)),
            notice_height: Rc::new(Cell::new(40.)),
            git_menu: Anchor::default(),
            commit_sheet: None,
            find_bar,
            prompts,
            window_title: String::new(),
            float: None,
            _ticks: ticks,
        }
    }

    /// The commit sheet is up while the store says which project commits.
    fn follow_commit_sheet(&mut self, store: &Entity<Store>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = store.read(cx).committing_project.clone() else {
            self.commit_sheet = None;
            return;
        };
        if self.commit_sheet.is_none() {
            self.commit_sheet = Some(cx.new(|cx| crate::git::CommitSheet::new(store.clone(), project, window, cx)));
        }
    }

    pub fn set_in_panel(&mut self, in_panel: bool, cx: &mut Context<Self>) {
        if self.in_panel == in_panel {
            return;
        }
        self.in_panel = in_panel;
        for transcript in [&self.transcript, &self.agent_transcript] {
            transcript.update(cx, |transcript, cx| transcript.set_in_panel(in_panel, cx));
        }
    }

    fn composer_padding(&self) -> f32 {
        if self.in_panel { theme::PANEL_COMPOSER_PADDING } else { theme::COMPOSER_PADDING }
    }

    /// How wide the pane is, which decides how much the composer's controls say.
    pub fn set_width(&mut self, width: f32, cx: &mut Context<Self>) {
        let widest = theme::COMPOSER_WIDTH;
        let composer = (width - 2. * self.composer_padding()).min(widest);
        self.composer.update(cx, |view, cx| {
            if (view.width - composer).abs() > 0.5 {
                view.width = composer;
                cx.notify();
            }
        });
    }

    /// The thread's project and name and its git button, drawn in the window's top bar over
    /// this pane. Without a git button, a folder that is no repository can be made one, and a draft
    /// whose worktree would start from the remote's base can pull it.
    fn top_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let store = self.store.read(cx);
        let project = store.composer_project(&ComposerScope::Main);
        let parts = store.composer_project_line();
        let title = self.title(cx);
        let git_project = store.git_project();
        let chat_title = self.chat_title(cx);
        let settings = self.chat_settings_button(cx);
        let chat_settings = settings.is_some();
        let control: Option<AnyElement> = if let Some(button) = settings {
            Some(button.into_any_element())
        } else if let Some(button) = crate::git::git_button(&self.store, &self.git_menu, cx) {
            Some(button)
        } else if let Some(project) = git_project.filter(|project| store.can_initialize_git(project)) {
            Some(crate::git::initialize_git_button(&self.store, &project, cx).into_any_element())
        } else {
            store
                .draft_base_to_pull()
                .map(|base| crate::git::pull_base_button(&self.store, &base, cx).into_any_element())
        };
        let merge = self.merge_button(cx);
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(theme::TOP_BAR))
            .pl(px(self.title_inset))
            // Room for the button that shows the right panel, which is at the window's edge. A
            // chat's settings button touches it, so that no click falls between the two.
            .pr(px(if self.beside_panel {
                4.
            } else {
                TOOLBAR_WIDTH + if chat_settings { PANEL_BUTTONS_INSET } else { 12. } + self.trailing_room
            }))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(ControlSize::Regular.padding()))
                    .children(self.back_button(cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .min_w_0()
                            .when_some(chat_title, |line, chat| line.child(chat))
                            .when(
                                !self.store.read(cx).chat_open() || self.store.read(cx).shown_agent().is_some(),
                                |line| {
                                    line.when_some(parts, |title, parts| {
                                        title.child(project_line(project.as_ref(), &parts, cx))
                                    })
                                    .child(
                                        div()
                                            .min_w_0()
                                            .text_size(TextSize::Sm)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(c.foreground)
                                            .truncate()
                                            .child(title),
                                    )
                                },
                            )
                            // Only a right click is the title's; the top bar under it takes the others.
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                                    let Some(menu) = prompts::title_menu(&this.store, &this.prompts, cx) else {
                                        return;
                                    };
                                    cx.stop_propagation();
                                    menu.show(event.position, window, cx);
                                }),
                            ),
                    ),
            )
            .children(merge)
            .children(control)
    }

    /// Merges a fork back, while there is something new in it to merge.
    fn merge_button(&self, cx: &App) -> Option<ActionButton> {
        let store = self.store.read(cx);
        let fork = store.selected_thread().filter(|_| store.shown_agent().is_none())?;
        let source = store.threads.get(fork.merges_into.as_ref()?)?;
        let (store, fork_id) = (self.store.clone(), fork.id.clone());
        let button = toolbar_button("merge-back", "git-merge", format!("Merge back into {}", source.title));
        Some(button.on_click(move |_, _, cx| store.update(cx, |store, _| store.merge_back(&fork_id))))
    }

    /// A bot's face, its name, and what it is for on its server; a group chat's faces, its title,
    /// and who is in it or answers now.
    fn chat_title(&self, cx: &App) -> Option<Div> {
        let c = colors(cx);
        let store = self.store.read(cx);
        if store.shown_agent().is_some() {
            return None;
        }
        let side = IconSize::Xxl.side();
        let (face, name, subtitle) = if let Some(bot) = store.selected_bot() {
            let face = moving_face(&bot.drawing, face_color(bot.color, cx), side, Mood::of(bot));
            (face, bot.bot.name.clone(), store.bot_subtitle(bot))
        } else {
            let group = store.selected_group()?;
            let faces: Vec<_> =
                group.faces.iter().map(|member| (member.drawing.clone(), face_color(member.color, cx))).collect();
            let subtitle = group.subtitle.clone();
            (group_faces(&faces, side, c.background), group.group.title.clone(), subtitle)
        };
        Some(
            div().min_w_0().flex().items_center().gap(px(10.)).child(face).child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(TextSize::Sm)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c.foreground)
                            .truncate()
                            .child(name),
                    )
                    .when(!subtitle.is_empty(), |text| {
                        text.child(
                            div().text_size(TextSize::Xs).text_color(c.muted_foreground).truncate().child(subtitle),
                        )
                    }),
            ),
        )
    }

    /// In place of the git button, the open bot's or group chat's settings.
    fn chat_settings_button(&self, cx: &App) -> Option<ActionButton> {
        let store = self.store.read(cx);
        if store.shown_agent().is_some() {
            return None;
        }
        let handle = self.store.clone();
        if let Some(bot) = store.selected_bot() {
            let bot_id = bot.bot.id.clone();
            return Some(
                toolbar_button("chat-settings", "sliders-horizontal", format!("{}'s settings", bot.bot.name)).on_click(
                    move |_, _, cx| {
                        handle.update(cx, |store, cx| {
                            store.open_bot_settings(&bot_id);
                            cx.notify();
                        })
                    },
                ),
            );
        }
        let group_id = store.selected_group()?.group.id.clone();
        Some(toolbar_button("chat-settings", "sliders-horizontal", "The group chat's settings").on_click(
            move |_, _, cx| {
                handle.update(cx, |store, cx| {
                    store.open_group_settings(&group_id);
                    cx.notify();
                })
            },
        ))
    }

    /// Before the title, the way back to the thread from the agent shown in its place, or to the
    /// thread whose agent started the open one. Its light is as far from the pane's side as from
    /// the bar's top, beside the sidebar, and stays `BAR_BUTTON_GAP` short of the title.
    fn back_button(&self, cx: &App) -> Option<Div> {
        let store = self.store.read(cx);
        let handle = self.store.clone();
        let button = if store.shown_agent().is_some() {
            ActionButton::icon("parent-thread", "corner-left-up", "Back to the thread").large().on_click(
                move |_, _, cx| {
                    handle.update(cx, |store, cx| {
                        store.show_agents(cx);
                        cx.notify();
                    })
                },
            )
        } else {
            let parent = store.parent_thread()?;
            let id = parent.id.clone();
            ActionButton::icon("parent-thread", "corner-left-up", format!("Open {}", parent.title)).large().on_click(
                move |_, _, cx| {
                    handle.update(cx, |store, cx| {
                        store.open_started_thread(&id, cx);
                        cx.notify();
                    })
                },
            )
        };
        Some(
            div()
                .flex_none()
                .ml(px(BAR_BUTTON_LEAD))
                .mr(px(BAR_BUTTON_GAP - ControlSize::Regular.padding()))
                .child(button),
        )
    }

    /// The thread's name, or the agent's when one is shown in its place.
    fn title(&self, cx: &App) -> String {
        let store = self.store.read(cx);
        if let Some(agent) = store.shown_agent() {
            return agent.title.clone();
        }
        store.selected_thread().map_or_else(|| "New Thread".into(), |thread| thread.title.clone())
    }

    /// The empty state of a new thread: a question, and the composer a little above the middle
    /// of the window.
    fn start(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lift = f32::from(crate::window_frame::content_size(window).height) * START_LIFT * 2.;
        div()
            .size_full()
            .pb(px(lift))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(self.start_block(window, cx))
    }

    fn start_block(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let store = self.store.read(cx);
        let no_projects = store.recent_projects().is_empty() && store.live_no_projects().next().is_none();
        let connected = store.servers.iter().any(|server| server.connected());
        let add = self.store.clone();
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(26.))
            .when(no_projects, |start| {
                start.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(10.))
                        .child(div().text_size(TextSize::Xxl).child("Add a project to start"))
                        .child(
                            div()
                                .text_size(TextSize::Md)
                                .text_color(c.muted_foreground)
                                .child("A project is a folder on your server that threads work in."),
                        )
                        .child(
                            div().pt(px(8.)).child(
                                ActionButton::new("add-first-project", "Add Project")
                                    .symbol("folder-plus")
                                    .primary()
                                    .large()
                                    .disabled(!connected)
                                    .on_click(move |_, _, cx| {
                                        add.update(cx, |store, cx| {
                                            store.add_project();
                                            cx.notify();
                                        })
                                    }),
                            ),
                        ),
                )
            })
            .when(!no_projects, |start| {
                start.child(self.headline(window, cx)).child(
                    div().w_full().px(px(theme::COMPOSER_PADDING)).flex().justify_center().child(self.composer.clone()),
                )
            })
    }

    fn headline(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The room between the words is a space of the headline's type.
        let word_space = crate::ui::text_width(" ", HEADLINE_SIZE, FontWeight::NORMAL, window);
        let c = colors(cx);
        let store = self.store.read(cx);
        let selected = store.project(store.selected_draft().and_then(|draft| draft.project_id.as_deref())).cloned();
        let handle = self.store.clone();
        let (lead, name) = Project::headline(selected.as_ref());
        div()
            .w_full()
            .px(px(theme::COMPOSER_PADDING))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap_x(px(word_space))
            .gap_y(px(HEADLINE_LINE_SPACE))
            .text_size(HEADLINE_SIZE)
            .text_color(c.foreground)
            .child(div().flex_none().whitespace_nowrap().child(lead))
            .child(
                div()
                    .id("headline-project")
                    .group("headline-project")
                    .relative()
                    .max_w_full()
                    .rounded(px(Radius::LG))
                    .border_1()
                    .border_color(c.border)
                    .child(Highlight::new().radius(Radius::LG).render("headline-project", cx))
                    .child(
                        div()
                            .relative()
                            .pl(px(9.))
                            .pr(px(11.))
                            .py(px(3.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(logos::project_icon(selected.as_ref(), IconSize::text(HEADLINE_SIZE), cx))
                            .child(div().min_w_0().truncate().child(name))
                            .child(icons::symbol("chevron-down", IconSize::Md).text_color(c.muted_stronger_foreground)),
                    )
                    .on_click(move |_, _, cx| {
                        handle.update(cx, |store, cx| {
                            store.open_panel(PanelPage::DraftProject);
                            cx.notify();
                        })
                    }),
            )
    }

    /// Asks before a project leaves the clients, and lets it go only when the user says so.
    fn removal(&self, project: &Project, cx: &mut Context<Self>) -> Modal {
        let store = self.store.read(cx);
        let server =
            store.server(Some(&project.server_id)).map_or("its server".to_string(), |server| server.short_name.clone());
        let message =
            format!("{} leaves your clients. Its folder stays on {server} with everything in it.", project.name);
        let (remove, cancel, removed) = (self.store.clone(), self.store.clone(), project.clone());
        let asked = Confirmation::new(format!("Remove “{}”?", project.name)).message(message).answer(
            Answer::new("Remove", move |_, cx| {
                remove.update(cx, |store, cx| {
                    store.remove_project(&removed);
                    cx.notify();
                })
            })
            .danger(),
        );
        confirmation(
            "remove-project",
            asked,
            move |_, cx| {
                cancel.update(cx, |store, cx| {
                    store.removing_project = None;
                    cx.notify();
                })
            },
            cx,
        )
    }

    /// Covers the thread while files are held over it, to say they can be dropped. It fades in
    /// and out.
    fn drop_cover(&self, shown: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        div()
            .absolute()
            .top(px(theme::TOP_BAR))
            .left_0()
            .right_0()
            .bottom_0()
            .opacity(shown)
            .bg(c.background)
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .absolute()
                    .inset(px(8.))
                    .rounded(px(Radius::XL))
                    .border(px(1.5))
                    .border_dashed()
                    .border_color(c.primary),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.))
                    .text_color(c.foreground)
                    .child(icons::symbol("paperclip", IconSize::Display))
                    .child(div().text_size(TextSize::Xl).font_weight(FontWeight::SEMIBOLD).child("Drop files here")),
            )
    }
}

impl Render for ThreadPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let is_start =
            store.selected_draft().is_some_and(|draft| store.transcript_is_empty && !store.is_sending(&draft.id));
        let pending_git = store.pending_git.clone();
        let toast = store.open_toast();
        let notice = store.notice.clone();
        let notice_key = store.notice_serial();
        let shows_finding = store.shows_finding(cx);
        let finding = store.find.shown && store.selected_thread().is_some() && !is_start;
        let removing = store.removing_project.clone();
        let title = store.selected_thread().map(|thread| thread.title.clone()).unwrap_or("New Thread".into());
        let shown_agent = store.shown_agent().cloned().filter(|_| !is_start);
        let welcome =
            crate::bot::welcome::chat_welcome(store, cx).filter(|_| store.transcript_is_empty && shown_agent.is_none());
        let takes_drops = store.composer_server(&ComposerScope::Main).is_some() && !store.open_thread_removed();
        if self.window_title != title {
            window.set_window_title(&title);
            self.window_title = title;
        }
        let pending_git = presented("git-confirm", pending_git, window, cx);
        let removing = presented("remove-project", removing, window, cx);
        let commit_sheet = present_sheet(
            "commit-sheet",
            self.commit_sheet.clone(),
            |sheet, leaving| sheet.leaving = leaving,
            window,
            cx,
        );
        if !cx.has_active_drag() {
            self.drop_over = false;
        }
        let held_over = takes_drops && self.drop_over;
        let cover = crate::ui::motion::eased(
            "drop-cover",
            if held_over { 1. } else { 0. },
            crate::ui::motion::QUICK,
            window,
            cx,
        );
        // The toast fades in as it comes down and out as it rises, and changes in place when another
        // follows it.
        let toast = crate::ui::motion::lingering("toast", toast, EXIT, window, cx);
        let toast_shown = swipe_away::shown("toast-shown", toast.as_ref().is_some_and(|(_, going)| !going), window, cx);
        let notice = crate::ui::motion::lingering("notice", notice, EXIT, window, cx);
        let notice_shown =
            swipe_away::shown("notice-shown", notice.as_ref().is_some_and(|(_, going)| !going), window, cx);
        let toast = toast.map(|(toast, _)| {
            let swipe = self.swipe_away("toast", toast.serial, Store::dismiss_toast_if);
            let card = toast::toast_view(&self.store, &toast, cx).into_any_element();
            Corner { swiped: swipe.render("toast-swipe", card, window, cx), shown: toast_shown }
        });
        let notice = notice.map(|(notice, _)| {
            let swipe = self.swipe_away("notice", notice_key, Store::dismiss_notice_if);
            let card = toast::notice_view(&notice, cx).into_any_element();
            Corner { swiped: swipe.render("notice-swipe", card, window, cx), shown: notice_shown }
        });
        let finding_shown = crate::ui::motion::eased_from(
            "finding-in-chat",
            0.,
            if shows_finding { 1. } else { 0. },
            TOAST_FADE,
            window,
            cx,
        );
        let float = self.follow_float(window, cx);
        let pane = div().id("thread-pane").size_full().relative();
        let pane = match is_start {
            true => pane.child(self.start(window, cx)).children(float.inspect(|float| {
                float.update(cx, |float, _| float.bottom_inset = 0.);
            })),
            false => pane.child(self.thread(shown_agent.as_ref(), welcome, float, cx)),
        };
        pane.when(!self.in_panel, |pane| pane.child(self.top_bar(cx)))
            .when(finding_shown > 0., |pane| pane.child(finding_in_chat::finding_in_chat(finding_shown, cx)))
            .when(finding || toast.is_some() || notice.is_some(), |pane| {
                pane.child(self.corner(finding, toast, notice, cx))
            })
            .when(cover > 0., |pane| pane.child(self.drop_cover(cover, cx)))
            .on_drag_move(cx.listener(|this, event: &DragMoveEvent<ExternalPaths>, _, cx| {
                let at = event.event.position;
                let inside = event.bounds.contains(&at) && at.x < event.bounds.right() - px(this.covered);
                if inside != this.drop_over {
                    this.drop_over = inside;
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                let held_over = std::mem::take(&mut this.drop_over);
                if !held_over || !takes_drops {
                    return;
                }
                let files = paths.paths().to_vec();
                this.store.update(cx, |store, cx| {
                    store.attach(&ComposerScope::Main, files);
                    cx.notify();
                });
            }))
            .children(commit_sheet)
            .when_some(pending_git, |pane, (pending, leaving)| {
                pane.child(crate::git::confirm_alert(&self.store, &pending, cx).leaving(leaving))
            })
            .when_some(removing, |pane, (project, leaving)| pane.child(self.removal(&project, cx).leaving(leaving)))
    }
}

impl ThreadPane {
    /// The transcript under the top bar with the composer, or the bar of the agent shown, over its
    /// end, and the screen's box over both, each leaving room for the composer as it is now.
    fn thread(
        &self,
        shown_agent: Option<&AgentView>,
        welcome: Option<Div>,
        float: Option<Entity<crate::screen::float::ScreenFloat>>,
        cx: &mut Context<Self>,
    ) -> ComposerRoom {
        let transcript = if shown_agent.is_some() { self.agent_transcript.clone() } else { self.transcript.clone() };
        let loading = self.store.read(cx).transcript_is_loading && shown_agent.is_none();
        let below: AnyElement = match shown_agent {
            Some(agent) => agent_bar(&self.store, agent, cx).into_any_element(),
            None => self.composer.clone().into_any_element(),
        };
        let composer = div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .px(px(self.composer_padding()))
            .pt(px(COMPOSER_GAP))
            .pb(px(composer_bottom_gap(self.in_panel)))
            .flex()
            .justify_center()
            .child(below);
        let behind = move |room: Size<Pixels>, _: &mut Window, cx: &mut App| {
            let inset = f32::from(room.height);
            transcript.update(cx, |transcript, cx| transcript.set_bottom_inset(inset, cx));
            let clear = || div().absolute().top(px(theme::TOP_BAR)).left_0().right_0().bottom(px(inset));
            let spinner = loading.then(|| Spinner::regular().render(cx));
            div()
                .size_full()
                .child(div().absolute().top(px(theme::TOP_BAR)).left_0().right_0().bottom_0().child(transcript))
                .children(welcome.map(|welcome| clear().child(welcome)))
                .children(spinner.map(|spinner| {
                    let muted = colors(cx).muted_foreground;
                    clear().flex().items_center().justify_center().text_color(muted).child(spinner)
                }))
                .into_any_element()
        };
        ComposerRoom::new(composer, behind).when_some(float, |room, float| {
            room.over(move |room, _, cx| {
                float.update(cx, |float, _| float.bottom_inset = f32::from(room.height) - COMPOSER_GAP);
                div().size_full().child(float).into_any_element()
            })
        })
    }

    /// The box the thread's server's screen floats in, while the thread has one open.
    fn follow_float(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<crate::screen::float::ScreenFloat>> {
        let store = self.store.read(cx);
        let target =
            store.panel_target().filter(|target| store.shows_screen() && store.is_screen_floating(&target.key));
        let Some(target) = target else {
            self.float = None;
            return None;
        };
        let float = match &self.float {
            Some(float) if float.read(cx).shows(&target.key, &target.server_id, cx) => float.clone(),
            _ => {
                let store = self.store.clone();
                let float = cx
                    .new(|cx| crate::screen::float::ScreenFloat::new(store, target.key, target.server_id, window, cx));
                self.float = Some(float.clone());
                float
            }
        };
        Some(float)
    }

    /// What a toast's or a notice's swipe tells the store: that it is held, and that it went.
    fn swipe_away(
        &self,
        holder: &'static str,
        key: u64,
        dismiss: fn(&mut Store, u64, &mut Context<Store>),
    ) -> SwipeAway {
        let (held, gone) = (self.store.clone(), self.store.clone());
        SwipeAway {
            edges: Edges { top: true, right: true, bottom: false, left: false },
            under: Edges { top: true, right: false, bottom: false, left: false },
            key,
            on_hold: Rc::new(move |hold, key, cx| {
                held.update(cx, |store, cx| store.hold_toasts(hold, holder, key, cx))
            }),
            on_dismiss: Rc::new(move |key, cx| {
                gone.update(cx, |store, cx| {
                    dismiss(store, key, cx);
                    cx.notify();
                })
            }),
        }
    }

    /// The thread's top corner: the find bar, the toast under it and a shortcut's notice under
    /// that, on one plane. Every card's shadow is drawn before any card, so that none shades another.
    fn corner(&self, finding: bool, toast: Option<Corner>, notice: Option<Corner>, cx: &App) -> Div {
        let c = colors(cx);
        let bar_bounds = Rc::new(Cell::new(None));
        let bar_cell = bar_bounds.clone();
        let cards: Vec<(Corner, Rc<Cell<f32>>)> = [(toast, &self.toast_height), (notice, &self.notice_height)]
            .into_iter()
            .filter_map(|(card, height)| card.map(|card| (card, height.clone())))
            .collect();
        let bounds: Vec<PlacedCard> = cards.iter().map(|_| Rc::new(Cell::new(None))).collect();
        let faded: Vec<(PlacedCard, f32)> =
            cards.iter().zip(&bounds).map(|((card, _), cell)| (cell.clone(), card.shown * card.swiped.1)).collect();
        let under: Vec<PlacedCard> = bounds.clone();
        let band = Rc::new(Cell::new(px(0.)));
        let band_top = band.clone();
        let band_top_set = band.clone();
        let shadows = c.shadow(theme::ShadowSize::Lg, theme::Opacity::ShadowStronger);
        let shadow = canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let radii = Corners::all(px(Radius::LG));
                if let Some(bounds) = bar_cell.get() {
                    window.paint_drop_shadows(bounds, radii, &shadows);
                }
                for (cell, shown) in &faded {
                    let Some(bounds) = cell.get() else { continue };
                    let clear = f32::from(bounds.top() - band_top.get()) / TOP_PADDING;
                    let shown = shown * clear.clamp(0., 1.);
                    let faded: Vec<BoxShadow> = shadows
                        .iter()
                        .map(|shadow| BoxShadow { color: shadow.color.opacity(shown), ..shadow.clone() })
                        .collect();
                    window.paint_drop_shadows(bounds, radii, &faded);
                }
            },
        )
        .absolute()
        .inset_0();
        let recorded = |cell: Rc<Cell<Option<Bounds<Pixels>>>>, height: Option<Rc<Cell<f32>>>| {
            canvas(
                move |bounds, _, _| {
                    cell.set(Some(bounds));
                    if let Some(height) = &height {
                        height.set(f32::from(bounds.size.height));
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
        };
        // Faded over the band under the top bar as the rows are, when a card is dragged up into it.
        let background = c.background;
        let fade = canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let (top, bottom) = (band.get(), band.get() + px(TOP_PADDING));
                for cell in &under {
                    let Some(card) = cell.get() else { continue };
                    let (from, to) = (card.top().max(top), card.bottom().min(bottom));
                    if from >= to {
                        continue;
                    }
                    let alpha = |y: Pixels| 1. - f32::from(y - top) / TOP_PADDING;
                    let round = |rounded: bool| if rounded { px(Radius::LG) } else { px(0.) };
                    let (top_radius, bottom_radius) = (round(card.top() >= top), round(card.bottom() <= bottom));
                    let gradient = linear_gradient(
                        180.,
                        linear_color_stop(background.opacity(alpha(from)), 0.),
                        linear_color_stop(background.opacity(alpha(to)), 1.),
                    );
                    let area = Bounds::from_corners(point(card.left(), from), point(card.right(), to));
                    window.paint_quad(fill(area, gradient).corner_radii(Corners {
                        top_left: top_radius,
                        top_right: top_radius,
                        bottom_right: bottom_radius,
                        bottom_left: bottom_radius,
                    }));
                }
            },
        )
        .absolute()
        .inset_0();
        // Listed from the bottom up, so that each card is painted under the ones above it and
        // comes out from behind them. Each card's room and the gap under it grow and shrink with
        // it, so that the card below moves along instead of jumping.
        let cards = div()
            .absolute()
            .top(px(find_bar::GAP + find_bar::CLEAR_OF_TOP_BAR))
            .right(px(CORNER_INSET))
            .flex()
            .flex_col_reverse()
            .items_end()
            .child(shadow)
            .children(cards.into_iter().zip(bounds).rev().map(|((card, height), cell)| {
                let ((swiped, _), shown) = (card.swiped, card.shown);
                div().flex_none().h(px((height.get() + find_bar::GAP) * shown)).child(
                    div()
                        .relative()
                        .top(px(-(1. - shown) * TRAVEL))
                        .opacity(shown)
                        .child(swiped.block_mouse_except_scroll().child(recorded(cell, Some(height)))),
                )
            }))
            .when(finding, |corner| {
                corner.child(
                    div()
                        .flex_none()
                        .pb(px(find_bar::GAP))
                        .child(div().relative().child(self.find_bar.clone()).child(recorded(bar_bounds, None))),
                )
            });
        // Cut at the top bar, which a card thrown up goes under.
        div()
            .absolute()
            .top(px(theme::TOP_BAR))
            .left_0()
            .right_0()
            .bottom_0()
            .overflow_hidden()
            .child(canvas(move |bounds, _, _| band_top_set.set(bounds.top()), |_, _, _, _| {}).absolute().inset_0())
            .child(cards)
            .child(fade)
    }
}

/// Where a card of the corner was laid out, for its shadow.
type PlacedCard = Rc<Cell<Option<Bounds<Pixels>>>>;

/// A toast or a notice in the thread's corner: the card its swipe moves, with how opaque the swipe
/// leaves it, and how far it has come in.
struct Corner {
    swiped: (Stateful<Div>, f32),
    shown: f32,
}

/// The line over a thread's title: its project's icon, then its parts with muted dots between.
fn project_line(project: Option<&Project>, parts: &[String], cx: &App) -> impl IntoElement {
    let c = colors(cx);
    div().min_w_0().flex().items_center().gap(px(4.)).child(logos::project_icon(project, IconSize::Sm, cx)).child(
        div()
            .min_w_0()
            .text_size(TextSize::Xs)
            .text_color(c.muted_foreground)
            .truncate()
            .child(crate::ui::control::dotted(parts.join(" · "), c)),
    )
}
