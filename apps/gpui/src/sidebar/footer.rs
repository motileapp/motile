//! Where the sidebar ends: the ways to the settings and the usage, or back from them, the account,
//! and a new version of the client. Settings ends its sidebar with it too.

use gpui_kit::prelude::*;
use gpui_kit::*;

use super::shelves::LINE_HEIGHT;
use super::updates::{AppUpdateRow, GatewayUpdateRow, UpdateLabel};
use super::{BUTTON_OUTSET, SIDEBAR_EDGE};

/// Its buttons are as far from its sides as from the line over it. It keeps its own distance from
/// the sides, apart from the list's.
const FOOTER_EDGE: f32 = 16.;
/// The room over and under what an update's row says, which makes it as tall as the servers' lines.
const UPDATE_INSET: f32 = (LINE_HEIGHT - ControlSize::Small.height()) / 2.;
use crate::models::sign_ins_summary;
use crate::store::Store;
use crate::theme::{ControlSize, IconSize, TextSize, colors};
use crate::ui::control::Alignment;
use crate::ui::menu::Menu;
use crate::ui::{ActionButton, ActionMenu, TOOLBAR_MARGIN, edges};
use crate::updater::UpdateState;

/// The room around each button that is its own, so the buttons touch.
fn reach() -> Edges<f32> {
    edges(4., TOOLBAR_MARGIN, 4., TOOLBAR_MARGIN)
}

/// How far a button's symbol draws from the button's sides: Lucide leaves a twelfth of its square
/// empty around it.
fn symbol_inset() -> f32 {
    let side = ControlSize::Regular.wordless_symbol().side();
    ((ControlSize::Regular.height() - side) / 2. + side / 12.).round()
}

pub struct SidebarFooter {
    store: Entity<Store>,
    _subscriptions: Vec<Subscription>,
}

impl SidebarFooter {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let subscriptions = vec![cx.observe(&store, |_, _, cx| cx.notify())];
        Self { store, _subscriptions: subscriptions }
    }

    /// The account as its picture, which opens a menu with who is signed in, the settings, the
    /// usage and the way to sign out.
    fn account_menu(&self, cx: &App) -> ActionMenu {
        let store = self.store.read(cx);
        let email = store.account.user.as_ref().map(|user| user.email.clone()).unwrap_or_default();
        let picture = account_picture(store, PICTURE.side(), cx);
        let handle = self.store.clone();
        let header = email.clone();
        ActionMenu::icon("account", "circle-user", email, move |_, _| {
            let (settings, usage, sign_out) = (handle.clone(), handle.clone(), handle.clone());
            Menu::new()
                .note(header.clone())
                .item("Settings", move |_, cx| {
                    settings.update(cx, |store, cx| {
                        store.open_settings(Default::default(), None);
                        cx.notify();
                    })
                })
                .item("Usage", move |_, cx| {
                    usage.update(cx, |store, cx| {
                        store.open_usage();
                        cx.notify();
                    })
                })
                .separator()
                .item("Sign Out", move |_, cx| {
                    sign_out.update(cx, |store, cx| {
                        store.sign_out(cx);
                        cx.notify();
                    })
                })
        })
        .button(|button| button.picture(picture).symbol_size(PICTURE).margin(reach()))
    }
}

/// The picture, which fills its button but for a margin.
const PICTURE: IconSize = IconSize::Xl;

/// The account's picture, or the first letter of its name on a disc until there is one.
pub fn account_picture(store: &Store, side: f32, cx: &App) -> AnyElement {
    let c = colors(cx);
    let (border, foreground) = (c.border, c.foreground);
    let email = store.account.user.as_ref().map(|user| user.email.as_str()).unwrap_or_default();
    let initial = store.account_name().unwrap_or(email).chars().next();
    let initial = initial.map(|first| first.to_uppercase().to_string()).unwrap_or_default();
    let disc = move || {
        div()
            .size(px(side))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(border)
            .text_color(foreground)
            .text_size(TextSize::nearest(side * 0.5))
            .font_weight(FontWeight::SEMIBOLD)
            .child(initial.clone())
            .into_any_element()
    };
    let Some(file) = store.account_picture.clone() else { return disc() };
    img(file).size(px(side)).rounded_full().object_fit(ObjectFit::Cover).with_fallback(disc).into_any_element()
}

impl Render for SidebarFooter {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let state = store.updater.state.clone();
        let checking = store.updater.checking;
        let route_open = store.shows_usage || store.settings.section.is_some();
        let gateway_update = GatewayUpdateRow::shows(store);
        let needs_sign_in = !store.sign_ins.is_empty();
        let settings_help = if needs_sign_in {
            sign_ins_summary(&store.sign_ins)
        } else {
            store.shortcuts.help("Settings", "settings.open")
        };
        let handle = self.store.clone();
        let account = self.account_menu(cx);
        let buttons = div()
            .flex()
            .items_center()
            .mx(px(-symbol_inset() - reach().left))
            .my(px(-reach().top))
            // The avatar sits 2 further in than the buttons beside it, which stay put.
            .child(div().ml(px(2.)).mr(px(-2.)).child(account))
            .when(route_open, |row| {
                let store = handle.clone();
                row.child(
                    div().flex_1().min_w_0().child(
                        ActionButton::new("back", "Back")
                            .symbol("arrow-left")
                            .help("Back to the threads (Esc)")
                            .ghost()
                            .fills(true)
                            .alignment(Alignment::Leading)
                            .margin(reach())
                            .on_click(move |_, _, cx| {
                                store.update(cx, |store, cx| {
                                    store.close_route();
                                    cx.notify();
                                })
                            }),
                    ),
                )
            })
            .when(!route_open, |row| {
                let (settings, usage) = (handle.clone(), handle.clone());
                row.child(
                    ActionButton::icon("settings", "settings", settings_help)
                        .margin(reach())
                        .when(needs_sign_in, |button| button.dot(colors(cx).warning))
                        .on_click(move |_, _, cx| {
                            settings.update(cx, |store, cx| {
                                store.open_settings(Default::default(), None);
                                cx.notify();
                            })
                        }),
                )
                .child(
                    ActionButton::icon(
                        "usage",
                        "chart-column",
                        "Usage: what the agents spent and what is left of their plans",
                    )
                    .margin(reach())
                    .on_click(move |_, _, cx| {
                        usage.update(cx, |store, cx| {
                            store.open_usage();
                            cx.notify();
                        })
                    }),
                )
                .child(div().flex_1())
            })
            .when(!route_open && state == UpdateState::UpToDate, |row| {
                row.child(div().pr(px(2.)).child(UpdateLabel::up_to_date(cx)))
            })
            .when(!route_open, |row| {
                let store = handle.clone();
                row.child(
                    ActionButton::icon("check-updates", "refresh-cw", "Check for updates")
                        .pending(checking)
                        .margin(reach())
                        .on_click(move |_, _, cx| {
                            store.update(cx, |store, cx| {
                                store.updater.check(true, cx);
                                cx.notify();
                            })
                        }),
                )
            });
        div()
            .w_full()
            .px(px(FOOTER_EDGE))
            .pb(px(FOOTER_EDGE - symbol_inset()))
            .flex()
            .flex_col()
            .when(gateway_update, |footer| {
                footer.child(
                    div()
                        .ml(px(SIDEBAR_EDGE - FOOTER_EDGE))
                        .mr(px(SIDEBAR_EDGE - FOOTER_EDGE - BUTTON_OUTSET))
                        .py(px(UPDATE_INSET))
                        .child(GatewayUpdateRow::new(&self.store)),
                )
            })
            .when(state.shows_row(), |footer| {
                footer.child(
                    div()
                        .ml(px(SIDEBAR_EDGE - FOOTER_EDGE))
                        .mr(px(SIDEBAR_EDGE - FOOTER_EDGE - BUTTON_OUTSET))
                        .py(px(UPDATE_INSET))
                        .child(AppUpdateRow::new(&self.store)),
                )
            })
            .child(
                div()
                    .when(!gateway_update && !state.shows_row(), |line| line.pt(px(FOOTER_EDGE - symbol_inset())))
                    .child(buttons),
            )
    }
}
