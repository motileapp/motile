//! A server's bots as the sidebar shows them.

pub mod face;
pub mod groups;
pub mod pages;
pub mod routines;

use std::collections::HashMap;

use motile_protocol::wire::{Bot, BotShape};
use serde::Serialize;

use crate::goals::GoalView;

pub use face::{FaceDrawing, drawing};
pub use pages::PageView;
pub use routines::RoutineView;

/// The part of the sidebar a bot is listed in. There is no section of bots: an awake one is among
/// the active threads, one that works among the working ones.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BotSection {
    Active,
    Working,
    Asleep,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct BotView {
    #[serde(flatten)]
    pub bot: Bot,
    pub server_id: String,
    pub drawing: FaceDrawing,
    /// The colour token its face is drawn in, as `bot-blue`.
    pub color: &'static str,
    pub section: BotSection,
    /// It waits for the user: an approval, a question or a system dialog.
    pub needs_you: bool,
    /// Its last turn ended since the user last looked at its chat on this device.
    pub unread: bool,
    /// The second line of its card: its latest message, or what it is for before it has said anything.
    pub preview: String,
    /// When it last said something, for the time on its card.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_at: Option<f64>,
    /// Its server was asked to delete it and hasn't yet.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub deleting: bool,
    /// Its server is out of reach: this is how the bot was when the client last reached it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub out_of_reach: bool,
    /// In place of the bot's own `routines`.
    pub routines: Vec<RoutineView>,
    /// In place of the bot's own `pages`, the latest first.
    pub pages: Vec<PageView>,
    /// What it does while it works: the name of the routine that runs, or nothing for a chat turn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub working: Option<String>,
    /// Which bot uses the server's one screen, for its Screen tab: "Atlas is using the screen".
    /// Omitted while none does, and where each bot has a screen of its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen_text: Option<String>,
    /// How the agents it started are doing, theirs too.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub children: Option<crate::api::Children>,
    /// Its goal as the line at the end of its transcript shows it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goal_shown: Option<GoalView>,
    /// Its `AGENTS.md` as this device last read it, which its settings open with at once while
    /// they read it again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
}

/// A shape the New Bot page offers, with how it is drawn.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct FaceChoice {
    pub shape: BotShape,
    pub drawing: FaceDrawing,
}

pub fn face_choices() -> Vec<FaceChoice> {
    BotShape::ALL.into_iter().map(|shape| FaceChoice { shape, drawing: drawing(shape) }).collect()
}

/// How the client shows the bot. `screen_holder` is the name of the bot of its server that holds the
/// server's one screen.
pub fn view(
    server_id: &str,
    bot: &Bot,
    seen_at: Option<f64>,
    out_of_reach: bool,
    screen_holder: Option<&str>,
) -> BotView {
    let (now, hour12) = (motile_protocol::now(), crate::render::clock::hour12());
    let view = view_at(server_id, bot, seen_at, out_of_reach, now, &chrono::Local, hour12);
    BotView { screen_text: screen_text(bot, screen_holder), ..view }
}

/// `view` with the agents its chat started: working ones keep an idle bot among the working.
pub fn with_children(view: BotView, children: Option<crate::api::Children>) -> BotView {
    let agents_work = children.as_ref().is_some_and(|children| children.running > 0);
    let section = match view.section {
        BotSection::Active if agents_work && !view.needs_you && !view.out_of_reach => BotSection::Working,
        section => section,
    };
    BotView { section, children, ..view }
}

/// The views that differ from how the client last showed each bot, noted in `shown` as shown now.
pub fn changed(shown: &mut HashMap<String, BotView>, views: Vec<BotView>) -> Vec<BotView> {
    let differ = |view: &BotView| shown.get(&view.bot.id) != Some(view);
    let changed: Vec<BotView> = views.into_iter().filter(differ).collect();
    for view in &changed {
        shown.insert(view.bot.id.clone(), view.clone());
    }
    changed
}

fn screen_text(bot: &Bot, holder: Option<&str>) -> Option<String> {
    let holder = holder.filter(|_| !bot.own_screen)?;
    Some(format!("{holder} is using the screen"))
}

fn view_at<Tz: chrono::TimeZone>(
    server_id: &str,
    bot: &Bot,
    seen_at: Option<f64>,
    out_of_reach: bool,
    now: f64,
    zone: &Tz,
    hour12: bool,
) -> BotView {
    let needs_you = needs_you(bot);
    let works = bot.busy() && !needs_you && !out_of_reach;
    let section = match () {
        _ if bot.asleep_at.is_some() => BotSection::Asleep,
        _ if works => BotSection::Working,
        _ => BotSection::Active,
    };
    let unread = !bot.busy() && matches!((bot.turn_ended_at, seen_at), (Some(at), Some(seen)) if at > seen);
    let preview = bot.latest.as_ref().map_or_else(|| bot.description.clone(), |latest| latest.text.clone());
    let running = bot.running_routine.as_deref().filter(|_| bot.running);
    let routines = bot
        .routines
        .iter()
        .map(|routine| routines::view(routine, running == Some(routine.id.as_str()), now, zone, hour12));
    let routines: Vec<RoutineView> = routines.collect();
    let working = routines.iter().find(|routine| routine.running).map(|routine| routine.routine.name.clone());
    BotView {
        drawing: drawing(bot.face.shape),
        color: bot.face.color.token(),
        server_id: server_id.to_string(),
        section,
        needs_you,
        unread,
        preview,
        last_at: bot.latest.as_ref().map(|latest| latest.at),
        deleting: false,
        out_of_reach,
        routines,
        working,
        pages: bot.pages.iter().map(|page| pages::view(page, now, zone, hour12)).collect(),
        screen_text: None,
        children: None,
        goal_shown: None,
        instructions: None,
        bot: Bot { routines: Vec::new(), pages: Vec::new(), ..bot.clone() },
    }
}

fn needs_you(bot: &Bot) -> bool {
    bot.needs_approval || bot.asking.is_some() || !bot.dialogs.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use motile_protocol::wire::{Access, Agent, BotFace, BotMessage};

    fn bot() -> Bot {
        Bot {
            id: "b".into(),
            chat_id: "c".into(),
            name: "Scout".into(),
            description: "Watches the deploys".into(),
            face: BotFace::default(),
            time_zone: "Europe/Istanbul".into(),
            home: "/home/me/.motile/bots/b".into(),
            agent: Agent::Claude,
            agent_account: String::new(),
            model: None,
            effort: None,
            access: Access::Auto,
            created_at: 1.0,
            updated_at: 1.0,
            asleep_at: None,
            muted: false,
            position: 1.0,
            working_position: 1.0,
            running: false,
            monitoring: false,
            needs_approval: false,
            asking: None,
            turn_ended_at: Some(10.0),
            last_run: None,
            interruption: None,
            dialogs: Vec::new(),
            goal: None,
            latest: None,
            rev: 1,
            routines: Vec::new(),
            running_routine: None,
            pages: Vec::new(),
            own_screen: false,
            holds_screen: false,
            agents: 0,
            memory_changed_at: 0.0,
        }
    }

    #[test]
    fn a_bot_sits_with_the_active_threads_until_it_works_sleeps_or_needs_the_user() {
        let section = |bot: &Bot, out_of_reach| view("s", bot, None, out_of_reach, None).section;
        assert_eq!(section(&bot(), false), BotSection::Active);
        assert_eq!(section(&Bot { running: true, ..bot() }, false), BotSection::Working);
        assert_eq!(section(&Bot { monitoring: true, ..bot() }, false), BotSection::Working);
        assert_eq!(section(&Bot { running: true, needs_approval: true, ..bot() }, false), BotSection::Active);
        assert_eq!(section(&Bot { running: true, ..bot() }, true), BotSection::Active);
        assert_eq!(section(&Bot { running: true, asleep_at: Some(2.0), ..bot() }, false), BotSection::Asleep);
        assert!(view("s", &Bot { needs_approval: true, ..bot() }, None, false, None).needs_you);

        let agents = || Some(crate::api::Children { running: 1, ..Default::default() });
        let with_agents = |bot: &Bot| with_children(view("s", bot, None, false, None), agents()).section;
        assert_eq!(with_agents(&bot()), BotSection::Working);
        assert_eq!(with_agents(&Bot { needs_approval: true, ..bot() }), BotSection::Active);
        assert_eq!(with_agents(&Bot { asleep_at: Some(2.0), ..bot() }), BotSection::Asleep);
        assert_eq!(with_children(view("s", &bot(), None, true, None), agents()).section, BotSection::Active);
        assert_eq!(with_children(view("s", &bot(), None, false, None), None).section, BotSection::Active);
    }

    #[test]
    fn a_bot_is_unread_once_a_turn_ends_after_it_was_seen_and_shows_its_latest_message() {
        assert!(view("s", &bot(), Some(5.0), false, None).unread);
        assert!(!view("s", &bot(), Some(15.0), false, None).unread);
        assert!(!view("s", &bot(), None, false, None).unread);
        assert!(!view("s", &Bot { running: true, ..bot() }, Some(5.0), false, None).unread);
        assert!(!view("s", &Bot { monitoring: true, ..bot() }, Some(5.0), false, None).unread);

        assert_eq!(view("s", &bot(), None, false, None).preview, "Watches the deploys");
        let said = Bot { latest: Some(BotMessage { text: "All green.".into(), at: 9.0 }), ..bot() };
        let shown = view("s", &said, None, false, None);
        assert_eq!((shown.preview.as_str(), shown.last_at), ("All green.", Some(9.0)));
    }

    #[test]
    fn a_bot_that_runs_a_routine_says_which_and_its_routines_come_with_their_texts() {
        use motile_protocol::wire::{MissedRuns, Routine, Trigger};
        let routine = Routine {
            id: "r".into(),
            name: "Check the deploys".into(),
            prompt: "Check them.".into(),
            trigger: Trigger::Every { minutes: 15, at: None },
            enabled: true,
            time_zone: "UTC".into(),
            missed: MissedRuns::RunOnce,
            failures: 0,
            next_run_at: None,
            last_run: None,
            checked: None,
            built_in: false,
            created_at: 0.0,
        };
        let runs = Bot { running: true, routines: vec![routine], running_routine: Some("r".into()), ..bot() };
        let shown = view("s", &runs, None, false, None);
        assert_eq!(shown.working.as_deref(), Some("Check the deploys"));
        assert_eq!(
            (shown.routines[0].trigger_text.as_str(), shown.routines[0].status_text.as_str()),
            ("Every 15 minutes", "Running now")
        );
        let json = serde_json::to_value(&shown).unwrap();
        assert_eq!(json["routines"][0]["name"], "Check the deploys", "the views stand in for the bot's own");
        let rests = Bot { running: false, ..runs };
        assert_eq!(view("s", &rests, None, false, None).working, None);
    }

    #[test]
    fn a_bot_is_shown_again_only_once_a_text_of_its_times_goes_on() {
        use motile_protocol::wire::{MissedRuns, Routine, Trigger};
        let now = 1_797_000_000.0;
        let routine = Routine {
            id: "r".into(),
            name: "Check the deploys".into(),
            prompt: "Check them.".into(),
            trigger: Trigger::Every { minutes: 15, at: None },
            enabled: true,
            time_zone: "UTC".into(),
            missed: MissedRuns::RunOnce,
            failures: 0,
            next_run_at: Some(now + 12.0 * 60.0),
            last_run: None,
            checked: None,
            built_in: false,
            created_at: 0.0,
        };
        let scheduled = Bot { id: "scheduled".into(), routines: vec![routine], ..bot() };
        let views = |at: f64| {
            [bot(), scheduled.clone()]
                .iter()
                .map(|bot| view_at("s", bot, None, false, at, &chrono::Utc, false))
                .collect()
        };
        let mut shown = HashMap::new();
        assert_eq!(changed(&mut shown, views(now)).len(), 2);
        assert!(changed(&mut shown, views(now + 10.0)).is_empty(), "nothing it says changed");
        let later = changed(&mut shown, views(now + 60.0));
        assert_eq!(later.iter().map(|view| view.bot.id.as_str()).collect::<Vec<_>>(), ["scheduled"]);
        assert_eq!(later[0].routines[0].next_text.as_deref(), Some("Next: In 11 min"));
    }

    #[test]
    fn a_bot_says_which_bot_uses_the_servers_one_screen() {
        assert_eq!(view("s", &bot(), None, false, None).screen_text, None);
        let shared = view("s", &bot(), None, false, Some("Atlas"));
        assert_eq!(shared.screen_text.as_deref(), Some("Atlas is using the screen"));
        let own = Bot { own_screen: true, ..bot() };
        assert_eq!(view("s", &own, None, false, Some("Atlas")).screen_text, None, "its screen is its own");
    }
}
