//! A group chat's settings: its title, its members and whether it alerts. The Mac app's
//! `GroupSettingsView`.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::bots::groups::GroupView;
use motile_protocol::wire::GroupChange;

use super::{FIELD_GAP, MemberList, form_field, member_picker, switch_row};
use crate::store::Store;
use crate::theme::TextSize;
use crate::ui::reorder::Handlers;
use crate::ui::{ActionButton, InputField, sharing};

pub const WIDTH: f32 = 520.;

const MEMBER_ORDER: Handlers<GroupSettingsSheet, String> = Handlers {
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

pub struct GroupSettingsSheet {
    store: Entity<Store>,
    pub group_id: String,
    server_id: String,
    title: Entity<InputState>,
    /// What the title shows while empty: the members' names in their order.
    placeholder: String,
    opened_title: String,
    members: MemberList,
    opened_members: Vec<String>,
    muted: bool,
    opened_muted: bool,
    _subscription: Subscription,
}

/// The members' names as a list: "Scout and Ledger", "Scout, Ledger and Nap".
/// The members' names as a list, as the server titles a group chat: "Scout & Ledger", "Scout,
/// Ledger & Nap".
pub fn names(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} & {last}", rest.join(", ")),
    }
}

impl GroupSettingsSheet {
    pub fn new(store: Entity<Store>, view: &GroupView, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let group = &view.group;
        let opened_title = if group.titled { group.title.clone() } else { String::new() };
        let placeholder = names(&view.faces.iter().map(|face| face.name.clone()).collect::<Vec<_>>());
        let title = cx
            .new(|cx| InputState::new(window, cx).placeholder(placeholder.clone()).default_value(opened_title.clone()));
        title.update(cx, |title, cx| title.focus(window, cx));
        let subscription = cx.subscribe_in(&title, window, |this, _, event: &InputEvent, _, cx| match event {
            InputEvent::PressEnter { .. } => this.save(cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        });
        Self {
            store,
            group_id: group.id.clone(),
            server_id: view.server_id.clone(),
            title,
            placeholder,
            opened_title,
            members: MemberList::new(group.members.clone()),
            opened_members: group.members.clone(),
            muted: group.muted,
            opened_muted: group.muted,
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

    fn save(&mut self, cx: &mut Context<Self>) {
        if self.members.picked.len() < 2 {
            return;
        }
        let (change, group_id) = (self.change(cx), self.group_id.clone());
        self.store.update(cx, |store, cx| {
            if change != GroupChange::default() {
                store.update_group(&group_id, change);
            }
            store.bots.editing_group = None;
            cx.notify();
        });
    }

    fn close(&self, cx: &mut App) {
        self.store.update(cx, |store, cx| {
            store.bots.editing_group = None;
            cx.notify();
        });
    }
}

impl Render for GroupSettingsSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.clone();
        let bots = store.read(cx).bots_of_server(&self.server_id);
        let (view, mute) = (cx.weak_entity(), cx.weak_entity());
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
        let mute = switch_row(
            "group-muted",
            "Mute",
            "No alerts or notifications from it. Its bots still answer in it.",
            self.muted,
            move |muted, _, cx| {
                let _ = mute.update(cx, |sheet, cx| {
                    sheet.muted = muted;
                    cx.notify();
                });
            },
            cx,
        );
        let fields = div()
            .id("group-settings-fields")
            .max_h(px(560.))
            .overflow_y_scroll()
            .pb(px(4.))
            .flex()
            .flex_col()
            .gap(px(FIELD_GAP))
            .child(form_field(
                "Title",
                Some("Left empty, it is the members' names.".into()),
                InputField::new(&self.title),
                cx,
            ))
            .child(form_field(
                "Members",
                Some("Two bots or more of its server. Drag to reorder, or @mention who should answer.".into()),
                members,
                cx,
            ))
            .child(mute);
        let (store, group_id) = (self.store.clone(), self.group_id.clone());
        let (cancel, save) = (cx.weak_entity(), cx.weak_entity());
        let ready = self.members.picked.len() >= 2 && self.change(cx) != GroupChange::default();
        div()
            .p(px(20.))
            .flex()
            .flex_col()
            .child(
                div()
                    .pb(px(16.))
                    .text_size(TextSize::Lg)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Group Chat Settings"),
            )
            .child(fields)
            .child(
                div()
                    .pt(px(20.))
                    .flex()
                    .items_center()
                    .child(ActionButton::new("group-delete", "Delete Group Chat").danger().on_click(move |_, _, cx| {
                        store.update(cx, |store, cx| {
                            store.bots.editing_group = None;
                            store.bots.deleting_group = Some(group_id.clone());
                            cx.notify();
                        })
                    }))
                    .child(div().flex_1())
                    .child(
                        ActionButton::new("group-settings-cancel", "Cancel")
                            .ghost()
                            .margin(sharing(8., 0, 2))
                            .on_click(move |_, _, cx| {
                                let _ = cancel.update(cx, |sheet, cx| sheet.close(cx));
                            }),
                    )
                    .child(
                        ActionButton::new("group-settings-save", "Save")
                            .primary()
                            .disabled(!ready)
                            .margin(sharing(8., 1, 2))
                            .on_click(move |_, _, cx| {
                                let _ = save.update(cx, |sheet, cx| sheet.save(cx));
                            }),
                    ),
            )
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
