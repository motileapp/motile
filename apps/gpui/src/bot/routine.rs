//! A routine made or changed by hand: its name, what the bot is told, and when it runs. The Mac
//! app's `RoutineForm`.

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::bots::RoutineView;
use motile_protocol::wire::{Day, MissedRuns, NewRoutine, RoutineChange, Trigger, WatchCheck, whole_days};

use super::form_field;
use crate::store::Store;
use crate::store::bots::time_zone;
use crate::theme::TextSize;
use crate::ui::modal::room;
use crate::ui::parts::FadingScroll;
use crate::ui::{ActionButton, InputField, Segmented, Select, TextArea, sharing, text_area_state};

pub const WIDTH: f32 = 480.;
const WHEN: [&str; 4] = ["Every Day", "Weekly", "Repeating", "Watch"];
const INTERVALS: [u32; 11] = [15, 30, 60, 120, 360, 720, 1440, 2880, 4320, 7200, 10_080];

/// "15 minutes", "1 hour", "3 days", "1 week".
fn interval_label(minutes: u32) -> String {
    let (size, unit) = [(10_080, "week"), (1440, "day"), (60, "hour")]
        .into_iter()
        .find(|(size, _)| minutes.is_multiple_of(*size))
        .unwrap_or((1, "minute"));
    let count = minutes / size;
    format!("{count} {unit}{}", if count == 1 { "" } else { "s" })
}

pub struct RoutineSheet {
    store: Entity<Store>,
    bot_id: String,
    bot_name: String,
    /// The routine it changes, as it was when it opened; none when it makes a new one.
    routine: Option<RoutineView>,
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

const STEP_MINUTES: i32 = 15;

/// "9:00" as the server takes it, "09:00". None for what isn't a time of day.
fn clock(time: &str) -> Option<String> {
    let (hour, minute) = time.trim().split_once(':')?;
    let (hour, minute): (u32, u32) = (hour.parse().ok()?, minute.parse().ok()?);
    (hour < 24 && minute < 60).then(|| format!("{hour:02}:{minute:02}"))
}

impl RoutineSheet {
    pub fn new(
        store: Entity<Store>,
        bot_id: String,
        routine_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let bot = store.read(cx).bot(&bot_id);
        let bot_name = bot.map(|view| view.bot.name.clone()).unwrap_or_default();
        let routine = routine_id.and_then(|id| bot?.routines.iter().find(|view| view.routine.id == id).cloned());
        let shown = Shown::of(routine.as_ref());
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Check the deploys").default_value(&shown.name));
        let prompt = text_area_state("Check last night's deploys and tell me how they went.", 3, 8, window, cx);
        prompt.update(cx, |prompt, cx| prompt.set_value(shown.prompt.clone(), window, cx));
        let time = cx.new(|cx| InputState::new(window, cx).placeholder("9:00").default_value(&shown.at));
        let check =
            cx.new(|cx| InputState::new(window, cx).placeholder("git log -1 --format=%h").default_value(&shown.check));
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
            routine,
            name,
            prompt,
            time,
            check,
            when: shown.when,
            days: shown.days,
            minutes: shown.minutes,
            creating: false,
            _subscriptions: subscriptions,
        }
    }

    /// Whether it repeats every so many whole days, which then run at a time of day.
    fn repeats_by_day(&self) -> bool {
        whole_days(self.minutes).is_some()
    }

    fn trigger(&self, cx: &App) -> Option<Trigger> {
        let at = || clock(&self.time.read(cx).value());
        match self.when {
            0 => Some(Trigger::Daily { at: at()? }),
            1 => {
                let days = Day::ALL.into_iter().filter(|day| self.days.contains(day)).collect();
                Some(Trigger::Weekly { days, at: at()? })
            }
            2 => {
                let at = if self.repeats_by_day() { Some(at()?) } else { None };
                Some(Trigger::Every { minutes: self.minutes, at })
            }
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

    /// The bot and the routine it shows, which the sheets compare with the store's.
    pub fn shows(&self) -> (String, Option<String>) {
        (self.bot_id.clone(), self.routine.as_ref().map(|view| view.routine.id.clone()))
    }

    /// What of the routine it changes differs, with the device's zone when its times do.
    fn change(&self, made: NewRoutine) -> Option<RoutineChange> {
        let view = self.routine.as_ref()?;
        let was = &view.routine;
        let moved = made.trigger != view.shown_trigger;
        Some(RoutineChange {
            name: (made.name != was.name).then_some(made.name),
            prompt: (made.prompt != was.prompt).then_some(made.prompt),
            time_zone: moved.then(time_zone),
            trigger: moved.then_some(made.trigger),
            ..Default::default()
        })
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.creating {
            return;
        }
        let Some(made) = self.routine(cx) else { return };
        let sheet = cx.weak_entity();
        let done = move |store: &mut Store, done: bool, cx: &mut Context<Store>| {
            let _ = sheet.update(cx, |sheet, cx| {
                sheet.creating = false;
                cx.notify();
            });
            if done {
                store.close_routine_form();
            }
        };
        let bot_id = self.bot_id.clone();
        match self.change(made.clone()) {
            None => self.store.update(cx, |store, _| store.create_routine(&bot_id, made, done)),
            Some(change) if change == RoutineChange::default() => return self.close(cx),
            Some(change) => {
                let routine_id = self.shows().1.unwrap_or_default();
                self.store.update(cx, |store, _| store.update_routine(&bot_id, &routine_id, change, done))
            }
        }
        self.creating = true;
        cx.notify();
    }

    fn close(&self, cx: &mut App) {
        self.store.update(cx, |store, cx| {
            store.close_routine_form();
            cx.notify();
        });
    }

    fn changing<F: Fn(&mut Self, usize) + 'static>(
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

    /// The intervals offered, with the routine's own when it is none of them.
    fn intervals(&self) -> Vec<(u32, String)> {
        let mut intervals: Vec<(u32, String)> =
            INTERVALS.iter().map(|minutes| (*minutes, interval_label(*minutes))).collect();
        if !INTERVALS.contains(&self.minutes) {
            intervals.push((self.minutes, interval_label(self.minutes)));
        }
        intervals
    }

    fn interval(&self, cx: &Context<Self>) -> Select {
        let intervals = self.intervals();
        let options = intervals.iter().map(|(_, label)| SharedString::from(label.clone())).collect();
        let picked = intervals.iter().position(|(minutes, _)| *minutes == self.minutes);
        Select::new("routine-interval", options, picked).on_select(Self::changing(cx, move |sheet, index| {
            let Some((minutes, _)) = intervals.get(index) else { return };
            sheet.minutes = *minutes;
        }))
    }

    fn days(&self, cx: &Context<Self>) -> Segmented {
        let titles = Day::ALL.into_iter().map(|day| SharedString::from(day_title(day))).collect();
        let picked =
            Day::ALL.into_iter().enumerate().filter(|(_, day)| self.days.contains(day)).map(|(index, _)| index);
        Segmented::many("routine-days", titles, picked.collect()).fills(true).on_select(Self::changing(
            cx,
            |sheet, index| {
                let Some(day) = Day::ALL.get(index).copied() else { return };
                match sheet.days.iter().position(|picked| *picked == day) {
                    Some(index) if sheet.days.len() > 1 => {
                        sheet.days.remove(index);
                    }
                    Some(_) => {}
                    None => sheet.days.push(day),
                }
            },
        ))
    }
}

fn day_title(day: Day) -> &'static str {
    match day {
        Day::Mon => "Mon",
        Day::Tue => "Tue",
        Day::Wed => "Wed",
        Day::Thu => "Thu",
        Day::Fri => "Fri",
        Day::Sat => "Sat",
        Day::Sun => "Sun",
    }
}

/// What the form starts with: the routine's own, or a new one's.
struct Shown {
    name: String,
    prompt: String,
    when: usize,
    at: String,
    days: Vec<Day>,
    minutes: u32,
    check: String,
}

impl Shown {
    fn of(routine: Option<&RoutineView>) -> Self {
        let mut shown = Self {
            name: String::new(),
            prompt: String::new(),
            when: 0,
            at: "09:00".into(),
            days: vec![Day::Mon],
            minutes: 60,
            check: String::new(),
        };
        let Some(view) = routine else { return shown };
        shown.name = view.routine.name.clone();
        shown.prompt = view.routine.prompt.clone();
        match &view.shown_trigger {
            Trigger::Daily { at } => shown.at = at.clone(),
            Trigger::Weekly { days, at } => (shown.when, shown.days, shown.at) = (1, days.clone(), at.clone()),
            Trigger::Every { minutes, at } => {
                (shown.when, shown.minutes) = (2, *minutes);
                shown.at = at.clone().unwrap_or(shown.at);
            }
            Trigger::Watch { check, every_minutes } => {
                (shown.when, shown.check, shown.minutes) = (3, check.text().to_string(), *every_minutes)
            }
            Trigger::Unknown => {}
        }
        shown
    }
}

impl RoutineSheet {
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
        div().w_full().child(field)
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

impl Render for RoutineSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let when =
            Segmented::new("routine-when", WHEN.iter().map(|title| SharedString::from(*title)).collect(), self.when)
                .fills(true)
                .on_select(Self::changing(cx, |sheet, index| sheet.when = index));
        let at = || form_field("At", None, self.time_field(cx), cx);
        let timing: Vec<AnyElement> = match self.when {
            0 => vec![at().into_any_element()],
            1 => vec![form_field("On", None, self.days(cx), cx).into_any_element(), at().into_any_element()],
            2 => std::iter::once(form_field("Every", None, self.interval(cx), cx).into_any_element())
                .chain(self.repeats_by_day().then(|| at().into_any_element()))
                .collect(),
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
                form_field("Every", None, self.interval(cx), cx).into_any_element(),
            ],
        };
        let (cancel, create) = (cx.weak_entity(), cx.weak_entity());
        let ready = self.routine(cx).is_some();
        let editing = self.routine.is_some();
        let fields = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(form_field("Name", None, InputField::new(&self.name), cx))
            .child(form_field(
                format!("What {} does", self.bot_name),
                Some("What it is told each time the routine runs.".into()),
                TextArea::new(&self.prompt),
                cx,
            ))
            .child(form_field("When", None, when, cx))
            .children(timing);
        div()
            .p(px(20.))
            .max_h(room(window))
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(div().text_size(TextSize::Lg).font_weight(FontWeight::SEMIBOLD).child(if editing {
                "Edit Routine"
            } else {
                "New Routine"
            }))
            .child(FadingScroll::new("routine-fields", f32::from(room(window))).shrinks().child(fields))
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
                        ActionButton::new("routine-create", if editing { "Save" } else { "Create Routine" })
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
