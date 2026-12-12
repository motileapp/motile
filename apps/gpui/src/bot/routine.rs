//! A routine made by hand: its name, what the bot is told, and when it runs. The Mac app's
//! `NewRoutineForm`.

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_protocol::wire::{Day, MissedRuns, NewRoutine, Trigger, WatchCheck};

use super::form_field;
use crate::store::Store;
use crate::theme::TextSize;
use crate::ui::{ActionButton, InputField, Segmented, Select, TextArea, sharing, text_area_state};

pub const WIDTH: f32 = 480.;
const WHEN: [&str; 4] = ["Every Day", "Weekly", "Repeating", "Watch"];
const INTERVALS: [(u32, &str); 6] = [
    (15, "Every 15 min"),
    (30, "Every 30 min"),
    (60, "Every hour"),
    (120, "Every 2 hours"),
    (360, "Every 6 hours"),
    (720, "Every 12 hours"),
];

pub struct NewRoutineSheet {
    store: Entity<Store>,
    pub bot_id: String,
    bot_name: String,
    name: Entity<InputState>,
    prompt: Entity<TextareaState>,
    time: Entity<InputState>,
    check: Entity<InputState>,
    when: usize,
    days: Vec<Day>,
    minutes: u32,
    creating: bool,
    _subscriptions: Vec<Subscription>,
}

const TIME_WIDTH: f32 = 92.;
const STEP_MINUTES: i32 = 15;

/// "9:00" as the server takes it, "09:00". None for what isn't a time of day.
fn clock(time: &str) -> Option<String> {
    let (hour, minute) = time.trim().split_once(':')?;
    let (hour, minute): (u32, u32) = (hour.parse().ok()?, minute.parse().ok()?);
    (hour < 24 && minute < 60).then(|| format!("{hour:02}:{minute:02}"))
}

impl NewRoutineSheet {
    pub fn new(store: Entity<Store>, bot_id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let bot_name = store.read(cx).bot(&bot_id).map(|view| view.bot.name.clone()).unwrap_or_default();
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Check the deploys"));
        let prompt = text_area_state("Check last night's deploys and tell me how they went.", 3, 8, window, cx);
        let time = cx.new(|cx| InputState::new(window, cx).placeholder("9:00").default_value("09:00"));
        let check = cx.new(|cx| InputState::new(window, cx).placeholder("git log -1 --format=%h"));
        name.update(cx, |name, cx| name.focus(window, cx));
        let mut subscriptions: Vec<Subscription> = [&name, &time, &check]
            .into_iter()
            .map(|input| {
                cx.subscribe_in(input, window, |this, _, event: &InputEvent, _, cx| match event {
                    InputEvent::PressEnter { .. } => this.submit(cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                })
            })
            .collect();
        subscriptions.push(cx.subscribe(&prompt, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        }));
        Self {
            store,
            bot_id,
            bot_name,
            name,
            prompt,
            time,
            check,
            when: 0,
            days: vec![Day::Mon],
            minutes: 60,
            creating: false,
            _subscriptions: subscriptions,
        }
    }

    fn trigger(&self, cx: &App) -> Option<Trigger> {
        let at = || clock(&self.time.read(cx).value());
        match self.when {
            0 => Some(Trigger::Daily { at: at()? }),
            1 => {
                let days = Day::ALL.into_iter().filter(|day| self.days.contains(day)).collect();
                Some(Trigger::Weekly { days, at: at()? })
            }
            2 => Some(Trigger::Every { minutes: self.minutes }),
            _ => {
                let check = self.check.read(cx).value().trim().to_string();
                if check.is_empty() {
                    return None;
                }
                let web = check.starts_with("http://") || check.starts_with("https://");
                let check = if web { WatchCheck::Url(check) } else { WatchCheck::Command(check) };
                Some(Trigger::Watch { check, every_minutes: self.minutes })
            }
        }
    }

    fn routine(&self, cx: &App) -> Option<NewRoutine> {
        let name = self.name.read(cx).value().trim().to_string();
        let prompt = self.prompt.read(cx).value().trim().to_string();
        if name.is_empty() || prompt.is_empty() {
            return None;
        }
        let trigger = self.trigger(cx)?;
        Some(NewRoutine { id: None, name, prompt, trigger, time_zone: None, missed: MissedRuns::default() })
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.creating {
            return;
        }
        let Some(routine) = self.routine(cx) else { return };
        self.creating = true;
        let (bot_id, sheet) = (self.bot_id.clone(), cx.weak_entity());
        self.store.update(cx, |store, _| {
            store.create_routine(&bot_id, routine, move |store, made, cx| {
                let _ = sheet.update(cx, |sheet, cx| {
                    sheet.creating = false;
                    cx.notify();
                });
                if made {
                    store.bots.new_routine = None;
                }
            })
        });
        cx.notify();
    }

    fn close(&self, cx: &mut App) {
        self.store.update(cx, |store, cx| {
            store.bots.new_routine = None;
            cx.notify();
        });
    }

    fn change<F: Fn(&mut Self, usize) + 'static>(
        cx: &Context<Self>,
        change: F,
    ) -> impl Fn(usize, &mut Window, &mut App) + 'static + use<F> {
        let sheet = cx.weak_entity();
        move |index, _, cx| {
            let _ = sheet.update(cx, |sheet, cx| {
                change(sheet, index);
                cx.notify();
            });
        }
    }

    fn interval(&self, cx: &Context<Self>) -> Select {
        let options = INTERVALS.iter().map(|(_, label)| SharedString::from(*label)).collect();
        Select::new("routine-interval", options, INTERVALS.iter().position(|(minutes, _)| *minutes == self.minutes))
            .on_select(Self::change(cx, |sheet, index| {
                let Some((minutes, _)) = INTERVALS.get(index) else { return };
                sheet.minutes = *minutes;
            }))
    }

    fn days(&self, cx: &Context<Self>) -> Div {
        let buttons = Day::ALL.into_iter().map(|day| {
            let title = match day {
                Day::Mon => "Mon",
                Day::Tue => "Tue",
                Day::Wed => "Wed",
                Day::Thu => "Thu",
                Day::Fri => "Fri",
                Day::Sat => "Sat",
                Day::Sun => "Sun",
            };
            let sheet = cx.weak_entity();
            ActionButton::new(SharedString::from(format!("routine-day-{title}")), title)
                .ghost()
                .small()
                .selected(self.days.contains(&day))
                .on_click(move |_, _, cx| {
                    let _ = sheet.update(cx, |sheet, cx| {
                        match sheet.days.iter().position(|picked| *picked == day) {
                            Some(index) if sheet.days.len() > 1 => {
                                sheet.days.remove(index);
                            }
                            Some(_) => {}
                            None => sheet.days.push(day),
                        }
                        cx.notify();
                    });
                })
        });
        div().flex().items_center().gap(px(4.)).children(buttons)
    }
}

impl NewRoutineSheet {
    /// The time of day, typed or stepped a quarter of an hour at a time, as a time picker does.
    fn time_field(&self, cx: &Context<Self>) -> Div {
        let sheet = cx.weak_entity();
        let field = InputField::new(&self.time).stepper(move |by, window, cx| {
            let _ = sheet.update(cx, |sheet, cx| {
                let stepped = stepped(&sheet.time.read(cx).value(), by * STEP_MINUTES);
                sheet.time.update(cx, |time, cx| time.set_value(stepped, window, cx));
                cx.notify();
            });
        });
        div().w(px(TIME_WIDTH)).child(field)
    }
}

/// `time` moved `by` minutes round the clock, to the step before or after it.
fn stepped(time: &str, by: i32) -> String {
    let minutes = clock(time).and_then(|time| {
        let (hour, minute) = time.split_once(':')?;
        Some(hour.parse::<i32>().ok()? * 60 + minute.parse::<i32>().ok()?)
    });
    let minutes = minutes.unwrap_or(9 * 60);
    let next = (minutes.div_euclid(by.abs()) + by.signum()) * by.abs();
    let next = if minutes % by.abs() != 0 && by < 0 { minutes.div_euclid(by.abs()) * by.abs() } else { next };
    let next = next.rem_euclid(24 * 60);
    format!("{:02}:{:02}", next / 60, next % 60)
}

impl Render for NewRoutineSheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let when =
            Segmented::new("routine-when", WHEN.iter().map(|title| SharedString::from(*title)).collect(), self.when)
                .fills(true)
                .on_select(Self::change(cx, |sheet, index| sheet.when = index));
        let at = || form_field("At", None, self.time_field(cx), cx);
        let timing: Vec<AnyElement> = match self.when {
            0 => vec![at().into_any_element()],
            1 => vec![form_field("On", None, self.days(cx), cx).into_any_element(), at().into_any_element()],
            2 => vec![form_field("How often", None, self.interval(cx), cx).into_any_element()],
            _ => vec![
                form_field(
                    "Check",
                    Some(
                        "A command run in its home folder, or a web address. It runs when what this returns changes."
                            .into(),
                    ),
                    InputField::new(&self.check).monospaced(true),
                    cx,
                )
                .into_any_element(),
                form_field("How often", None, self.interval(cx), cx).into_any_element(),
            ],
        };
        let (cancel, create) = (cx.weak_entity(), cx.weak_entity());
        let ready = self.routine(cx).is_some();
        div()
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(div().text_size(TextSize::Lg).font_weight(FontWeight::SEMIBOLD).child("New Routine"))
            .child(form_field("Name", None, InputField::new(&self.name), cx))
            .child(form_field(
                format!("What {} does", self.bot_name),
                Some("What it is told each time the routine runs.".into()),
                TextArea::new(&self.prompt),
                cx,
            ))
            .child(form_field("When", None, when, cx))
            .children(timing)
            .child(
                div()
                    .pt(px(4.))
                    .flex()
                    .justify_end()
                    .child(ActionButton::new("routine-cancel", "Cancel").ghost().margin(sharing(8., 0, 2)).on_click(
                        move |_, _, cx| {
                            let _ = cancel.update(cx, |sheet, cx| sheet.close(cx));
                        },
                    ))
                    .child(
                        ActionButton::new("routine-create", "Create Routine")
                            .primary()
                            .pending(self.creating)
                            .disabled(!ready)
                            .margin(sharing(8., 1, 2))
                            .on_click(move |_, _, cx| {
                                let _ = create.update(cx, |sheet, cx| sheet.submit(cx));
                            }),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::clock;

    #[test]
    fn a_time_steps_to_the_quarter_hour_before_or_after_it_round_the_clock() {
        assert_eq!(super::stepped("09:00", 15), "09:15");
        assert_eq!(super::stepped("09:07", 15), "09:15");
        assert_eq!(super::stepped("09:07", -15), "09:00");
        assert_eq!(super::stepped("00:00", -15), "23:45");
        assert_eq!(super::stepped("23:50", 15), "00:00");
        assert_eq!(super::stepped("soon", 15), "09:15");
    }

    #[test]
    fn a_time_of_day_is_written_with_two_digit_hours() {
        assert_eq!(clock("9:00").as_deref(), Some("09:00"));
        assert_eq!(clock(" 18:30 ").as_deref(), Some("18:30"));
        assert_eq!(clock("24:00"), None);
        assert_eq!(clock("9"), None);
    }
}
