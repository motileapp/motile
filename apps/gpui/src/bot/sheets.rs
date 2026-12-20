//! The modals of bots and group chats, as the store asks for them: a new routine, a new group
//! chat, and asking before deleting either. Their settings are pages in place of the chat.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::group_settings::names;
use super::routine::{self, RoutineSheet};
use super::{MemberList, form_field, member_picker};
use crate::store::Store;
use crate::store::bots::NewGroupForm;
use crate::theme::{ControlSize, TextSize};
use crate::ui::modal::{Answer, Confirmation, confirmation, modal, presented};
use crate::ui::reorder::Handlers;
use crate::ui::{ActionButton, InputField, sharing};

const NEW_GROUP_WIDTH: f32 = 480.;

const NEW_GROUP_ORDER: Handlers<BotSheets, String> = Handlers {
    reorder: |this| &mut this.group_members.reorder,
    moved: |this, bot_id, to, cx| {
        this.group_members.moved(bot_id, to);
        this.put_members(cx);
    },
    clicked: Some(|this, bot_id, cx| {
        this.group_members.toggle(bot_id);
        this.put_members(cx);
    }),
};

pub struct BotSheets {
    store: Entity<Store>,
    routine: Option<Entity<RoutineSheet>>,
    /// The new group chat's members, while it is made.
    group_members: MemberList,
    /// The server the new group chat's members were picked of.
    group_server: Option<Option<String>>,
    /// The new group chat's name, made again each time the form opens.
    group_title: Option<Entity<InputState>>,
    /// What the name shows while empty: the picked members' names.
    group_placeholder: String,
    _subscription: Subscription,
    _title_subscription: Option<Subscription>,
}

impl BotSheets {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe_in(&store, window, |this, _, window, cx| {
            this.follow_store(window, cx);
            cx.notify();
        });
        Self {
            store,
            routine: None,
            group_members: MemberList::new(Vec::new()),
            group_server: None,
            group_title: None,
            group_placeholder: String::new(),
            _subscription: subscription,
            _title_subscription: None,
        }
    }

    fn follow_store(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let new_group = store.bots.new_group.as_ref();
        let server = new_group.map(|form| form.server_id.clone());
        if server != self.group_server {
            self.group_members = MemberList::new(new_group.map(|form| form.members.clone()).unwrap_or_default());
            let opened = self.group_server.is_none() && server.is_some();
            self.group_server = server;
            if opened {
                self.open_group_title(window, cx);
            }
        }
        let store = self.store.read(cx);
        let bot_id = store.bots.routine_bot.clone().filter(|id| store.bot(id).is_some());
        let routine = bot_id.map(|bot_id| (bot_id, store.bots.editing_routine.clone()));
        let shown = self.routine.as_ref().map(|sheet| sheet.read(cx).shows());
        if routine != shown {
            let store = self.store.clone();
            self.routine = routine
                .map(|(bot_id, routine_id)| cx.new(|cx| RoutineSheet::new(store, bot_id, routine_id, window, cx)));
        }
    }

    fn closing(&self, close: impl Fn(&mut Store) + 'static) -> impl Fn(&mut Window, &mut App) + 'static {
        let store = self.store.clone();
        move |_, cx| {
            store.update(cx, |store, cx| {
                close(store);
                cx.notify();
            })
        }
    }

    fn open_group_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.group_placeholder = String::new();
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("Optional"));
        title.update(cx, |title, cx| title.focus(window, cx));
        let store = self.store.clone();
        self._title_subscription =
            Some(cx.subscribe_in(&title, window, move |_, input, event: &InputEvent, _, cx| match event {
                InputEvent::PressEnter { .. } => store.update(cx, |store, cx| {
                    store.create_group();
                    cx.notify();
                }),
                InputEvent::Change => {
                    let value = input.read(cx).value().to_string();
                    store.update(cx, |store, cx| {
                        if let Some(form) = store.bots.new_group.as_mut() {
                            form.title = value;
                        }
                        cx.notify();
                    });
                }
                _ => {}
            }));
        self.group_title = Some(title);
    }

    /// Shows the picked members' names in the empty name, as the group chat is called without one.
    fn name_placeholder(&mut self, members: &[String], window: &mut Window, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let picked: Vec<String> =
            members.iter().filter_map(|id| store.bot(id).map(|view| view.bot.name.clone())).collect();
        let placeholder = if picked.is_empty() { "Optional".to_string() } else { names(&picked) };
        if placeholder == self.group_placeholder {
            return;
        }
        self.group_placeholder = placeholder.clone();
        if let Some(title) = &self.group_title {
            title.update(cx, |title, cx| title.set_placeholder(placeholder, window, cx));
        }
    }

    /// Tells the store the new group chat's members, as the list orders them.
    fn put_members(&mut self, cx: &mut Context<Self>) {
        let members = self.group_members.members();
        self.store.update(cx, |store, cx| {
            if let Some(form) = store.bots.new_group.as_mut() {
                form.members = members;
            }
            cx.notify();
        });
    }

    fn new_group(&mut self, form: &NewGroupForm, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.name_placeholder(&form.members, window, cx);
        let view = cx.weak_entity();
        let store = self.store.read(cx);
        let servers: Vec<_> =
            store.bot_servers().into_iter().filter(|server| !store.bots_of_server(&server.id).is_empty()).collect();
        let bots = form.server_id.as_ref().map(|id| store.bots_of_server(id)).unwrap_or_default();
        let server = (servers.len() > 1).then(|| {
            let handle = self.store.clone();
            let select = super::server_field(
                "new-group-server",
                &servers,
                form.server_id.as_ref(),
                ControlSize::Regular,
                false,
                move |picked, _, cx| {
                    handle.update(cx, |store, cx| {
                        let Some(form) = store.bots.new_group.as_mut() else { return };
                        if Some(&picked) != form.server_id.as_ref() {
                            form.server_id = Some(picked);
                            form.members.clear();
                        }
                        cx.notify();
                    })
                },
                cx,
            );
            div().pb(px(16.)).child(form_field("Server", None, select, cx))
        });
        let members = if bots.len() < 2 {
            div()
                .py(px(8.))
                .px(px(4.))
                .text_size(TextSize::Sm)
                .text_color(crate::theme::colors(cx).muted_foreground)
                .child("A group chat needs two bots of one server. Make another bot first.")
        } else {
            let picker =
                member_picker("new-group-member", &bots, &mut self.group_members, view, NEW_GROUP_ORDER, window, cx);
            div().child(div().id("new-group-members").max_h(px(360.)).overflow_y_scroll().child(picker))
        };
        let caption = "Drag to reorder, or @mention who should answer.";
        let cancel = self.closing(|store| store.bots.new_group = None);
        let create = self.store.clone();
        div()
            .p(px(20.))
            .flex()
            .flex_col()
            .child(div().pb(px(16.)).text_size(TextSize::Lg).font_weight(FontWeight::SEMIBOLD).child("New Group Chat"))
            .children(
                self.group_title
                    .as_ref()
                    .map(|title| div().pb(px(16.)).child(form_field("Name", None, InputField::new(title), cx))),
            )
            .children(server)
            .child(form_field("Members", Some(caption.into()), members, cx))
            .child(
                div()
                    .pt(px(20.))
                    .flex()
                    .justify_end()
                    .child(
                        ActionButton::new("new-group-cancel", "Cancel")
                            .ghost()
                            .margin(sharing(8., 0, 2))
                            .on_click(move |_, window, cx| cancel(window, cx)),
                    )
                    .child(
                        ActionButton::new("new-group-create", "Create")
                            .primary()
                            .pending(form.creating)
                            .disabled(form.members.len() < 2)
                            .margin(sharing(8., 1, 2))
                            .on_click(move |_, _, cx| {
                                create.update(cx, |store, cx| {
                                    store.create_group();
                                    cx.notify();
                                })
                            }),
                    ),
            )
    }
}

impl Render for BotSheets {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let routine = presented("new-routine", self.routine.clone(), window, cx);
        let new_group = presented("new-group", self.store.read(cx).bots.new_group.clone(), window, cx);
        let store = self.store.read(cx);
        let deleting = store.bots.deleting.as_ref().and_then(|id| store.bot(id)).map(|view| view.bot.clone());
        let deleting_group =
            store.bots.deleting_group.as_ref().and_then(|id| store.group(id)).map(|view| view.group.clone());
        let deleting = presented("delete-bot", deleting, window, cx);
        let deleting_group = presented("delete-group", deleting_group, window, cx);
        div()
            .absolute()
            .when_some(routine, |sheets, (sheet, leaving)| {
                let close = self.closing(Store::close_routine_form);
                sheets.child(modal("new-routine", sheet, close).width(routine::WIDTH).leaving(leaving))
            })
            .when_some(new_group, |sheets, (form, leaving)| {
                let form = self.new_group(&form, window, cx);
                let close = self.closing(|store| store.bots.new_group = None);
                let create = self.store.clone();
                sheets.child(
                    modal("new-group", form, close)
                        .width(NEW_GROUP_WIDTH)
                        .leaving(leaving)
                        .on_return(move |_, cx| create.update(cx, |store, _| store.create_group())),
                )
            })
            .when_some(deleting, |sheets, (bot, leaving)| {
                let (store, close) = (self.store.clone(), self.closing(|store| store.bots.deleting = None));
                let asked = Confirmation::new(format!("Delete {}?", bot.name))
                    .message(
                        "Its chat, its memory, its home folder and the agents it started on its server are deleted.",
                    )
                    .typed(format!("I want to delete {}", bot.name))
                    .answer(
                        Answer::new("Delete", move |_, cx| store.update(cx, |store, cx| store.delete_bot(&bot.id, cx)))
                            .danger(),
                    );
                sheets.child(confirmation("delete-bot", asked, close, cx).leaving(leaving))
            })
            .when_some(deleting_group, |sheets, (group, leaving)| {
                let (store, close) = (self.store.clone(), self.closing(|store| store.bots.deleting_group = None));
                let asked = Confirmation::new(format!("Delete {}?", group.title))
                    .message("Its chat is deleted. Its bots stay.")
                    .typed(format!("I want to delete {}", group.title))
                    .answer(
                        Answer::new("Delete", move |_, cx| {
                            store.update(cx, |store, cx| store.delete_group(&group.id, cx))
                        })
                        .danger(),
                    );
                sheets.child(confirmation("delete-group", asked, close, cx).leaving(leaving))
            })
    }
}
