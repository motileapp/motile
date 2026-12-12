//! A group chat's settings, a page in place of its chat: its title, its members and whether it
//! alerts. The Mac app's `GroupSettingsView`.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::bots::groups::GroupView;
use motile_protocol::wire::GroupChange;

use super::settings::FIELD_WIDTH;
use super::{MemberList, PageFrame, member_picker};
use crate::settings::layout::{self, Cut};
use crate::store::Store;
use crate::theme::{ControlSize, Surface};
use crate::ui::reorder::Handlers;
use crate::ui::{ActionButton, InputField, Switch};

const MEMBER_ORDER: Handlers<GroupSettingsRoute, String> = Handlers {
    reorder: |this| &mut this.members.reorder,
    moved: |this, bot_id, to, cx| {
        this.members.moved(bot_id, to);
        cx.notify();
    },
    clicked: Some(|this, bot_id, cx| {
        this.members.toggle(bot_id);
        cx.notify();
    }),
};

pub struct GroupSettingsRoute {
    store: Entity<Store>,
    pub group_id: String,
    server_id: String,
    /// What the group chat is called, for the row that deletes it.
    group_title: String,
    title: Entity<InputState>,
    /// What the title shows while empty: the members' names in their order.
    placeholder: String,
    opened_title: String,
    members: MemberList,
    opened_members: Vec<String>,
    muted: bool,
    opened_muted: bool,
    pub frame: PageFrame,
    focus: FocusHandle,
    _subscription: Subscription,
}

/// The members' names as a list, as the server titles a group chat: "Scout & Ledger", "Scout,
/// Ledger & Nap".
pub fn names(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} & {last}", rest.join(", ")),
    }
}

impl GroupSettingsRoute {
    pub fn new(store: Entity<Store>, view: &GroupView, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let group = &view.group;
        let opened_title = if group.titled { group.title.clone() } else { String::new() };
        let placeholder = names(&view.faces.iter().map(|face| face.name.clone()).collect::<Vec<_>>());
        let title = cx
            .new(|cx| InputState::new(window, cx).placeholder(placeholder.clone()).default_value(opened_title.clone()));
        // The page has the keys, for ⌘S, until a field is clicked.
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let subscription = cx.subscribe_in(&title, window, |this, _, event: &InputEvent, _, cx| match event {
            InputEvent::PressEnter { .. } => this.save(cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        });
        Self {
            store,
            group_id: group.id.clone(),
            server_id: view.server_id.clone(),
            group_title: group.title.clone(),
            title,
            placeholder,
            opened_title,
            members: MemberList::new(group.members.clone()),
            opened_members: group.members.clone(),
            muted: group.muted,
            opened_muted: group.muted,
            frame: PageFrame::new(),
            focus,
            _subscription: subscription,
        }
    }

    /// What `update_group` is sent: only what changed since the settings opened.
    fn change(&self, cx: &App) -> GroupChange {
        let mut change = GroupChange::default();
        let title = self.title.read(cx).value().trim().to_string();
        if title != self.opened_title {
            change.title = Some(title);
        }
        let members = self.members.members();
        if members != self.opened_members && members.len() >= 2 {
            change.members = Some(members);
        }
        if self.muted != self.opened_muted {
            change.muted = Some(self.muted);
        }
        change
    }

    /// Whether Save saves: something changed, and two bots or more are members.
    fn ready(&self, cx: &App) -> bool {
        self.members.picked.len() >= 2 && self.change(cx) != GroupChange::default()
    }

    /// Saves what changed and leaves the page.
    fn save(&mut self, cx: &mut Context<Self>) {
        if !self.ready(cx) {
            return;
        }
        let (change, group_id) = (self.change(cx), self.group_id.clone());
        self.store.update(cx, |store, cx| {
            store.update_group(&group_id, change);
            store.bots.editing_group = None;
            cx.notify();
        });
    }

    fn profile(&self, cx: &Context<Self>) -> AnyElement {
        let field = div()
            .w(px(FIELD_WIDTH))
            .child(InputField::new(&self.title).size(ControlSize::Large).surface(Surface::Card));
        let caption = "Left empty, it is the members' names.";
        let label = layout::label("Title", Some(caption.into()), None, Cut::Wraps, cx);
        let rows = vec![layout::row(vec![label], vec![field.into_any_element()]).into_any_element()];
        layout::group("group.profile", "Profile", None, true, rows, cx)
    }

    fn notifications(&self, cx: &Context<Self>) -> AnyElement {
        let page = cx.weak_entity();
        let switch = Switch::new("group-muted", self.muted).on_change(move |muted, _, cx| {
            let _ = page.update(cx, |page, cx| {
                page.muted = muted;
                cx.notify();
            });
        });
        let caption = "No alerts or notifications from it. Its bots still answer in it.";
        let label = layout::label("Mute", Some(caption.into()), None, Cut::Wraps, cx);
        let rows = vec![layout::switch_row(vec![label], switch).into_any_element()];
        layout::group("group.notifications", "Notifications", None, true, rows, cx)
    }

    /// Deleting the group chat, which leaves the page for the question whether to.
    fn delete(&self, cx: &Context<Self>) -> AnyElement {
        let (store, group_id) = (self.store.clone(), self.group_id.clone());
        let button =
            ActionButton::new("group-delete", "Delete Group Chat").danger().large().on_click(move |_, _, cx| {
                store.update(cx, |store, cx| {
                    store.bots.editing_group = None;
                    store.bots.deleting_group = Some(group_id.clone());
                    cx.notify();
                })
            });
        let caption = "Its chat is deleted. Its bots stay. This can’t be undone.";
        let label = layout::label(format!("Delete {}", self.group_title), Some(caption.into()), None, Cut::Wraps, cx);
        let rows = vec![layout::row(vec![label], vec![button.into_any_element()]).into_any_element()];
        layout::group("group.delete", "Delete", None, true, rows, cx)
    }
}

impl Render for GroupSettingsRoute {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.clone();
        let bots = store.read(cx).bots_of_server(&self.server_id);
        let view = cx.weak_entity();
        let members = member_picker("group-member", &bots, &mut self.members, view, MEMBER_ORDER, window, cx);
        let named: Vec<String> = self
            .members
            .members()
            .iter()
            .filter_map(|id| bots.iter().find(|bot| bot.bot.id == *id).map(|bot| bot.bot.name.clone()))
            .collect();
        let placeholder = names(&named);
        if placeholder != self.placeholder {
            self.placeholder = placeholder.clone();
            self.title.update(cx, |title, cx| title.set_placeholder(placeholder, window, cx));
        }
        let caption = "Two bots or more of its server. Drag to reorder, or @mention who should answer.";
        // The rows' lights stand as far in from the card's sides as a row's words.
        let members = div().p(px(4.)).child(members).into_any_element();
        let groups = vec![
            self.profile(cx),
            layout::group("group.members", "Members", Some(caption), true, vec![members], cx),
            self.notifications(cx),
            self.delete(cx),
        ];
        let page = cx.weak_entity();
        let save = ActionButton::new("group-settings-save", "Save").primary().disabled(!self.ready(cx)).on_click(
            move |_, _, cx| {
                let _ = page.update(cx, |page, cx| page.save(cx));
            },
        );
        self.frame
            .render("group-settings", "Group Chat Settings".into(), save, groups, &self.store, cx)
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if super::is_save(event) {
                    this.save(cx);
                    cx.stop_propagation();
                }
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::names;

    #[test]
    fn the_members_names_read_as_a_list() {
        let list = |names: &[&str]| names.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        assert_eq!(names(&list(&["Scout", "Ledger"])), "Scout & Ledger");
        assert_eq!(names(&list(&["Scout", "Ledger", "Nap"])), "Scout, Ledger & Nap");
    }
}
