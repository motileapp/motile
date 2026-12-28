//! How much of their plans the agents' accounts have used: a section for each account, its windows in
//! one card, each with a bar of what was used, and the limit resets it holds.

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::models::agent_name;
use crate::store::Store;
use crate::store::usage::{LimitWindow, LimitsReport, LimitsSection, Pace, ResetQuestion, Resets, Tone};
use crate::theme::{ControlSize, IconSize, Layer, Opacity, Radius, Surface, TextSize, colors};
use crate::ui::menu::Menu;
use crate::ui::{ActionMenu, Chip, Variant, card_default, divider_on, icons, logos, tabular_numbers, tooltip};

/// Narrower than this, a window puts its bar under its numbers.
pub const BESIDE_WIDTH: f32 = 520.;
const BAR_HEIGHT: f32 = 28.;
const NUMBERS_WIDTH: f32 = 168.;

pub fn limits(report: &LimitsReport, store: &Entity<Store>, width: f32, cx: &App) -> AnyElement {
    let c = colors(cx);
    let beside = width >= BESIDE_WIDTH;
    div()
        .flex()
        .flex_col()
        .gap(px(40.))
        .when(report.sections.is_empty() && report.notes.is_empty(), |view| {
            view.child(super::note("No provider is installed on these servers.", cx))
        })
        .children(report.sections.iter().enumerate().map(|(index, section)| {
            let windows = (!section.windows.is_empty()).then(|| {
                let last = section.windows.len() - 1;
                let resets = section.resets.as_ref().map(|resets| {
                    let reload = |store: &mut Store| store.refresh_usage();
                    let row = resets_row(index, resets, store, reload, cx);
                    [divider_on(Surface::Card, cx).into_any_element(), row]
                });
                card_default(div().flex().flex_col(), cx)
                    .children(section.windows.iter().enumerate().flat_map(|(place, window)| {
                        let row = limit_row((index, place), window, beside, cx);
                        let divider = (place < last).then(|| divider_on(Surface::Card, cx).into_any_element());
                        std::iter::once(row).chain(divider)
                    }))
                    .children(resets.into_iter().flatten())
            });
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(header(section, cx))
                .when_some(section.note.clone(), |section, note| {
                    section.child(card_default(
                        div().w_full().p(px(16.)).text_size(TextSize::Xs).text_color(c.muted_foreground).child(note),
                        cx,
                    ))
                })
                .children(windows)
        }))
        .children(
            report
                .notes
                .iter()
                .map(|note| div().text_size(TextSize::Xxs).text_color(c.muted_foreground).child(note.clone())),
        )
        .into_any_element()
}

fn header(section: &LimitsSection, cx: &App) -> Div {
    let c = colors(cx);
    let parts: Vec<String> = [section.name.clone(), section.account.clone()].into_iter().flatten().collect();
    let account = (!parts.is_empty()).then(|| parts.join(" · "));
    div()
        .px(px(4.))
        .pb(px(2.))
        .flex()
        .items_center()
        .gap(px(8.))
        .child(logos::agent_icon(section.agent, IconSize::Md, cx))
        .child(
            div()
                .flex_shrink_0()
                .text_size(TextSize::Md)
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.foreground)
                .child(agent_name(section.agent)),
        )
        .when_some(section.plan.clone(), |header, plan| header.child(Chip::new(plan)))
        .when(section.gateway, |header| header.child(Chip::new("Gateway").icon("waypoints")))
        .when_some(account, |header, account| {
            header.child(
                div()
                    .min_w_0()
                    .text_size(TextSize::Xs)
                    .text_color(c.muted_foreground)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis_middle()
                    .child(crate::ui::control::dotted(account, c)),
            )
        })
}

/// One window of a plan: what was used of it, how that compares with the time passed, and a bar
/// with when it starts over.
pub fn limit_row(id: (usize, usize), window: &LimitWindow, beside: bool, cx: &App) -> AnyElement {
    let c = colors(cx);
    let tone = match window.tone {
        Tone::Success => c.success,
        Tone::Pending => c.pending,
        Tone::Warning => c.warning,
    };
    let numbers = div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .text_size(TextSize::Sm)
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.foreground)
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(window.label.clone()),
        )
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(5.))
                .child(
                    div()
                        .text_size(TextSize::Xxl)
                        .font_weight(FontWeight::SEMIBOLD)
                        .font_features(tabular_numbers())
                        .text_color(c.foreground)
                        .child(window.used.clone()),
                )
                .child(div().text_size(TextSize::Sm).text_color(c.muted_foreground).child("used")),
        )
        .when_some(window.pace, |numbers, pace| {
            let (symbol, label, help) = match pace {
                Pace::Limited => ("clock", "Limit reached", "Waits until the window starts over"),
                Pace::Ahead => ("trending-up", "Ahead of pace", "Used faster than the window passes"),
                Pace::On => ("gauge", "On pace", "Used as fast as the window passes"),
                Pace::Under => ("trending-down", "Under pace", "Room left for the rest of the window"),
            };
            numbers.child(
                div()
                    .id(("pace", id.0 * 100 + id.1))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_size(TextSize::Xs)
                    .text_color(c.muted_stronger_foreground)
                    .child(icons::symbol(symbol, IconSize::Sm))
                    .child(label)
                    .tooltip(tooltip(help)),
            )
        });
    let bar = limit_bar(id, window, tone, cx);
    let row = div().px(px(16.)).py(px(14.)).flex();
    let row = if beside {
        row.items_center().gap(px(24.)).child(numbers.w(px(NUMBERS_WIDTH)).flex_shrink_0()).child(bar)
    } else {
        row.flex_col().gap(px(12.)).child(numbers).child(bar)
    };
    row.into_any_element()
}

/// What was used of a window as the part of a bar it fills, cut by the bar's corners, and at its end
/// when the window starts over.
fn limit_bar(id: (usize, usize), window: &LimitWindow, tone: Hsla, cx: &App) -> Div {
    let c = colors(cx);
    let used = (window.used_percent / 100.).clamp(0., 1.) as f32;
    let end = div().text_size(TextSize::Xs).font_weight(FontWeight::MEDIUM).when_some(
        window.resets_in.clone(),
        |end, resets_in| {
            end.child(
                div()
                    .id(("resets", id.0 * 100 + id.1))
                    .child(resets_in.clone())
                    .tooltip(tooltip(format!("Starts over in {resets_in}"))),
            )
        },
    );
    div()
        .relative()
        .flex_1()
        .min_w_0()
        .w_full()
        .h(px(BAR_HEIGHT))
        .rounded(px(Radius::MD))
        .bg(Surface::Card.layer(Layer::Control, c))
        .child(used_fill(used, c.at(tone, Opacity::ColorTintChart)))
        .child(
            div()
                .relative()
                .size_full()
                .px(px(9.))
                .flex()
                .items_center()
                .gap(px(8.))
                .text_color(c.foreground)
                .font_features(tabular_numbers())
                .child(div().text_size(TextSize::Xs).font_weight(FontWeight::SEMIBOLD).child(window.used.clone()))
                .child(div().flex_1())
                .child(end),
        )
}

/// The bar's rounded shape up to `used` of its width, its end rounded alike: where a fill shorter than
/// its corners meets them, it follows the bar's edge rather than shrinking into a pill.
fn used_fill(used: f32, color: Hsla) -> Canvas<()> {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            const STEPS: usize = 16;
            let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let filled = width * used;
            let radius = Radius::MD.min(height / 2.);
            if filled < 0.5 {
                return;
            }
            let below_corner = |from_end: f32| match from_end < radius {
                true => radius - (radius * radius - (radius - from_end).powi(2)).max(0.).sqrt(),
                false => 0.,
            };
            let top = |x: f32| below_corner(x).max(below_corner(filled - x));
            let reach = radius.min(filled);
            let mut xs: Vec<f32> = (0..=STEPS)
                .flat_map(|step| {
                    let along = reach * step as f32 / STEPS as f32;
                    [along, filled - along]
                })
                .collect();
            xs.sort_by(f32::total_cmp);
            let points: Vec<_> = xs
                .iter()
                .map(|&x| bounds.origin + point(px(x), px(top(x))))
                .chain(xs.iter().rev().map(|&x| bounds.origin + point(px(x), px(height - top(x)))))
                .collect();
            let mut shape = PathBuilder::fill();
            shape.add_polygon(&points, true);
            if let Ok(path) = shape.build() {
                window.paint_path(path, color);
            }
        },
    )
    .absolute()
    .size_full()
}

/// The limit resets an account holds, under its windows: how many over when the first expires, and
/// the menu that uses one. `used` follows once one is used.
pub fn resets_row(index: usize, resets: &Resets, store: &Entity<Store>, used: fn(&mut Store), cx: &App) -> AnyElement {
    let c = colors(cx);
    let words = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.))
        .whitespace_nowrap()
        .overflow_hidden()
        .child(
            div()
                .text_size(TextSize::Sm)
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.foreground)
                .child(resets.title.clone()),
        )
        .when_some(resets.detail.clone(), |words, detail| {
            words.child(div().text_size(TextSize::Xs).text_ellipsis().text_color(c.muted_foreground).child(detail))
        });
    div()
        .pl(px(16.))
        .pr(px(12.))
        .py(px(12.))
        .flex()
        .items_center()
        .gap(px(10.))
        .child(icons::symbol("ticket", IconSize::Md).text_color(c.foreground))
        .child(words)
        .child(
            reset_menu(index, resets, store, Variant::Outline, None, used, cx)
                .button(|button| button.size(ControlSize::Large)),
        )
        .into_any_element()
}

/// The menu that uses one of an account's limit resets: each kind with what it refills, how many are
/// left and when they expire. One that waits for a limit is offered at one: in `thread`, which its
/// limit stopped.
pub fn reset_menu(
    index: usize,
    resets: &Resets,
    store: &Entity<Store>,
    variant: Variant,
    thread: Option<String>,
    used: fn(&mut Store),
    cx: &App,
) -> ActionMenu {
    let pending = store.read(cx).using_reset(resets);
    let (handle, resets) = (store.clone(), resets.clone());
    let at_limit = thread.is_some();
    ActionMenu::new(("use-reset", index), "Use Reset", move |_, _| {
        resets.options.iter().fold(Menu::new(), |menu, option| {
            let usable = option.usable || (at_limit && option.at_limit);
            let detail =
                if usable { option.detail.clone() } else { option.note.clone().unwrap_or(option.detail.clone()) };
            let (store, resets, option) = (handle.clone(), resets.clone(), option.clone());
            menu.detailed_item(usable, option.title.clone(), detail, move |_, cx| {
                let asked = ResetQuestion { resets: resets.clone(), option: option.clone(), used };
                store.update(cx, |store, cx| {
                    store.usage.asked_reset = Some(asked);
                    cx.notify();
                })
            })
        })
    })
    .button(|button| button.variant(variant).size(ControlSize::Regular).pending(pending))
}
