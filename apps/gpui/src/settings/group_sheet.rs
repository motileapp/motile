//! A server group's name, icon and servers, which the links canvas asks for once a group is made
//! and from its menu: a field for the name, blank to be called by its members', a grid of the
//! icons, and its servers, any of which but two it can take out.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::server_groups::{GROUP_ICON, joined};
use motile_protocol::auth_api::SERVER_ICONS;
use serde::Deserialize;
use serde_json::json;

use super::links::LinksCanvas;
use crate::bot::form_field;
use crate::theme::{ControlSize, IconSize, Surface, TextSize, colors};
use crate::ui::icons::symbol;
use crate::ui::modal::modal;
use crate::ui::{ActionButton, InputField, OptionCard, beside, card_default, divider_on};

const CAPTION: &str = "Shown on every device of your account.";
const MEMBERS_CAPTION: &str = "A group has two servers or more. One you remove keeps its connections.";
const ROW_EDGE: f32 = 6.;
const COLUMNS: usize = 4;
const GAP: f32 = 8.;

/// What the canvas asks for, as its frame's `edit_group` says.
#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct EditGroup {
    pub group: String,
    pub title: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub placeholder: String,
    pub icon: String,
    #[serde(default)]
    pub members: Vec<GroupMember>,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct GroupMember {
    pub id: String,
    pub name: String,
    pub icon: String,
}

/// The icons a group may have: its own, then every server's.
pub fn group_icons() -> impl Iterator<Item = (&'static str, &'static str)> {
    std::iter::once((GROUP_ICON, "Group")).chain(SERVER_ICONS)
}

pub struct GroupSheet {
    canvas: WeakEntity<LinksCanvas>,
    edit: EditGroup,
    name: Entity<InputState>,
    picked: &'static str,
    removed: Vec<String>,
    /// It has closed and fades out.
    pub leaving: bool,
}

impl GroupSheet {
    pub fn new(canvas: WeakEntity<LinksCanvas>, edit: EditGroup, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| {
            InputState::new(window, cx).default_value(edit.name.clone()).placeholder(edit.placeholder.clone())
        });
        cx.subscribe(&name, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        name.update(cx, |name, cx| {
            name.focus(window, cx);
            name.select_all(window, cx);
        });
        let picked = group_icons().map(|(icon, _)| icon).find(|icon| *icon == edit.icon).unwrap_or(GROUP_ICON);
        Self { canvas, edit, name, picked, removed: Vec::new(), leaving: false }
    }

    fn close(&self, cx: &mut App) {
        let _ = self.canvas.update(cx, |canvas, cx| canvas.close_group_sheet(cx));
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let command = json!({
            "name": "save_group", "group": self.edit.group, "title": self.name.read(cx).value().to_string(),
            "icon": self.picked, "removed": self.removed,
        });
        let _ = self.canvas.update(cx, |canvas, cx| canvas.save_group(command, window, cx));
    }

    /// Takes `id` out once saved, and has the blank name show the names of the servers that stay.
    fn remove(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.removed.push(id.to_owned());
        let names: Vec<String> = self
            .edit
            .members
            .iter()
            .filter(|member| !self.removed.contains(&member.id))
            .map(|member| member.name.clone())
            .collect();
        self.name.update(cx, |name, cx| name.set_placeholder(joined(&names), window, cx));
        cx.notify();
    }
}

impl Render for GroupSheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let tiles = group_icons().enumerate().map(|(index, (icon, label))| {
            let sheet = cx.weak_entity();
            OptionCard::new(("group-icon", index), label, icon == self.picked)
                .symbol(icon)
                .surface(Surface::Popover)
                .on_press(move |_, cx| {
                    let _ = sheet.update(cx, |sheet, cx| {
                        sheet.picked = icon;
                        cx.notify();
                    });
                })
        });
        let grid = div().grid().grid_cols(COLUMNS as u16).gap(px(GAP)).children(tiles);
        let members: Vec<&GroupMember> =
            self.edit.members.iter().filter(|member| !self.removed.contains(&member.id)).collect();
        let can_remove = members.len() > 2;
        let count = members.len();
        let rows = members.into_iter().enumerate().flat_map(|(index, member)| {
            let id = member.id.clone();
            let remove = can_remove.then(|| {
                ActionButton::icon(("group-remove", index), "x", "Remove from group")
                    .small()
                    .on_click(cx.listener(move |this, _, window, cx| this.remove(&id, window, cx)))
            });
            let row = div()
                .flex()
                .items_center()
                .gap(px(10.))
                .pl(px(12.))
                .pr(px(ROW_EDGE))
                .py(px(ROW_EDGE))
                .min_h(px(ControlSize::Small.height() + 2. * ROW_EDGE))
                .child(symbol(&member.icon, IconSize::Lg))
                .child(div().flex_1().min_w_0().truncate().text_size(TextSize::Sm).child(member.name.clone()))
                .children(remove);
            let line = (index + 1 < count).then(|| divider_on(Surface::Card, cx));
            std::iter::once(row.into_any_element()).chain(line.map(IntoElement::into_any_element))
        });
        let servers = card_default(div().flex().flex_col().children(rows.collect::<Vec<_>>()), cx);
        let cancel = ActionButton::new("group-cancel", "Cancel")
            .ghost()
            .margin(beside(0., 4.))
            .on_click(cx.listener(|this, _, _, cx| this.close(cx)));
        let save = ActionButton::new("group-save", "Save")
            .primary()
            .margin(beside(4., 0.))
            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx)));
        let content = div()
            .p(px(20.))
            .flex()
            .flex_col()
            .text_color(c.foreground)
            .child(div().text_size(TextSize::Lg).font_weight(FontWeight::SEMIBOLD).child(self.edit.title.clone()))
            .child(div().mt(px(4.)).text_size(TextSize::Sm).text_color(c.muted_foreground).child(CAPTION))
            .child(div().mt(px(16.)).child(form_field("Name", None, InputField::new(&self.name), cx)))
            .child(div().mt(px(16.)).child(form_field("Servers", Some(MEMBERS_CAPTION.into()), servers, cx)))
            .child(div().mt(px(16.)).child(form_field("Icon", None, grid, cx)))
            .child(div().mt(px(20.)).flex().justify_end().child(cancel).child(save));
        let (close, save) = (cx.weak_entity(), cx.weak_entity());
        modal("group-sheet", content, move |_, cx| {
            close.update(cx, |this, cx| this.close(cx)).ok();
        })
        .on_return(move |window, cx| {
            save.update(cx, |this, cx| this.save(window, cx)).ok();
        })
        .width(540.)
        .leaving(self.leaving)
    }
}

#[cfg(test)]
mod tests {
    use super::group_icons;

    #[test]
    fn a_group_may_have_its_own_icon_or_any_server_s_in_full_rows() {
        let icons: Vec<&str> = group_icons().map(|(icon, _)| icon).collect();
        assert_eq!(icons[0], "group");
        assert!(icons.contains(&"mac-mini"));
        assert_eq!(icons.len() % super::COLUMNS, 0);
    }
}
