//! What two windows keep of the texts and the drafts written in them, on the same preferences.

use core::prelude::v1::test;

use gpui_kit::gpui::{AppContext as _, Context, Entity, TestAppContext};
use motile_core::api::{Event, ProjectView, Section, ThreadView};
use motile_core::outbox::Outgoing;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::{ComposerScope, Selection, Store};

use crate::models::tests::studio;
use crate::models::{Activity, Server};
use crate::prefs::Prefs;

const MAIN: ComposerScope = ComposerScope::Main;

struct App {
    cx: TestAppContext,
    prefs: Prefs,
}

impl App {
    fn launch() -> Self {
        let folder = std::env::temp_dir().join(format!("motile-windows-{}", uuid::Uuid::new_v4()));
        Self { cx: TestAppContext::single(), prefs: Prefs::load(folder.join("preferences.json")) }
    }

    fn window(&mut self, first: bool, showed: Option<&str>) -> Entity<Store> {
        let (prefs, showed) = (self.prefs.clone(), showed.map(String::from));
        let window = self.cx.new(|cx| Store::with_prefs(prefs, first, showed, cx));
        self.apply(&window, threads());
        window
    }

    fn two_windows(&mut self) -> (Entity<Store>, Entity<Store>) {
        (self.window(true, None), self.window(false, None))
    }

    /// Opens the windows again as they were, the first one first.
    fn relaunch(&mut self, showed: [&str; 2]) -> (Entity<Store>, Entity<Store>) {
        let saved =
            |selection: &str, main: bool| json!({ "selection": selection, "frame": [0, 0, 9, 9], "main": main });
        self.prefs.set("windows", json!([saved(showed[0], true), saved(showed[1], false)]));
        self.prefs.set("selection", showed[0]);
        (self.window(true, None), self.window(false, Some(showed[1])))
    }

    fn apply(&mut self, window: &Entity<Store>, event: Event) {
        window.update(&mut self.cx, |store, cx| store.apply_event(event, cx));
    }

    fn open(&mut self, window: &Entity<Store>, thread_id: &str) {
        window.update(&mut self.cx, |store, cx| store.select(Selection::Thread(thread_id.into()), cx));
    }

    fn write(&mut self, window: &Entity<Store>, text: &str) {
        window.update(&mut self.cx, |store, _| store.set_draft(&MAIN, text.into()));
    }

    fn new_thread(&mut self, window: &Entity<Store>) -> String {
        window.update(&mut self.cx, |store, cx| {
            store.open_empty_draft(cx);
            store.draft_key()
        })
    }

    fn shown(&mut self, window: &Entity<Store>) -> String {
        window.update(&mut self.cx, |store, _| store.draft(&MAIN))
    }

    /// What the window's drafts say, an empty one too.
    fn drafts(&mut self, window: &Entity<Store>) -> Vec<String> {
        window.update(&mut self.cx, |store, _| {
            let scope = |id: &str| ComposerScope::SideChat(id.into());
            store.thread_drafts.iter().map(|draft| store.draft(&scope(&draft.id))).collect()
        })
    }

    fn saved_text(&self, key: &str) -> Option<String> {
        self.prefs.get::<Value>("drafts")?.get(key)?.as_str().map(String::from)
    }

    fn saved_drafts(&self) -> Vec<Value> {
        self.prefs.get("threadDrafts").unwrap_or_default()
    }
}

fn threads() -> Event {
    let thread = |id: &str| ThreadView {
        thread: read(json!({
            "id": id, "title": id, "project_id": "api", "cwd": "", "agent": "claude", "model": null, "effort": null,
            "access": "full", "created_at": 1.0, "updated_at": 1.0, "done_at": null, "running": false,
            "needs_approval": false, "turn_ended_at": null, "rev": 0,
        })),
        server_id: "studio".into(),
        unread: false,
        woke: false,
        section: Section::Active,
        deleting: false,
        children: None,
        moved: None,
        moving_to: None,
        read_only: false,
        out_of_reach: false,
        forks: false,
        merges_into: None,
        goal_shown: None,
        long: false,
        pick: None,
    };
    Event::Threads { server_id: "studio".into(), threads: vec![thread("one"), thread("two")] }
}

fn projects() -> Event {
    let project = ProjectView {
        project: read(json!({ "id": "api", "path": "/api", "name": "api", "branch": null, "created_at": 1.0 })),
        key: "api".into(),
        icon_path: None,
        git_control: None,
        worktree_controls: Default::default(),
    };
    Event::Projects { server_id: "studio".into(), projects: vec![project] }
}

fn message(thread_id: &str, starts: bool) -> Outgoing {
    let new_thread = json!({ "id": thread_id, "project_id": "api", "agent": "claude", "model": null, "effort": null,
        "access": "full" });
    read(json!({ "id": "m", "server_id": "studio", "thread_id": thread_id, "new_thread": starts.then_some(new_thread),
        "text": "sent", "attachments": [], "now": false, "shown": [], "sent_at": 1.0, "tries": 1, "error": null }))
}

fn unsent(thread_id: &str, starts: bool) -> Event {
    Event::Unsent { message: Box::new(message(thread_id, starts)), error: "No".into() }
}

fn read<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

#[test]
fn a_window_goes_back_to_a_thread_as_another_left_it() {
    let mut app = App::launch();
    let (first, second) = app.two_windows();
    app.open(&first, "one");
    app.write(&first, "first");
    app.open(&first, "two");
    app.open(&second, "one");
    assert_eq!(app.shown(&second), "first");
    app.write(&second, "first second");
    app.open(&second, "two");
    app.open(&first, "one");
    assert_eq!(app.shown(&first), "first second");

    // What another window emptied stays empty, and nothing of it comes back.
    app.write(&first, "");
    app.open(&first, "two");
    app.open(&second, "one");
    assert_eq!(app.shown(&second), "");
    assert_eq!(app.saved_text("one"), None);
}

#[test]
fn a_side_chat_says_what_another_window_wrote_in_it() {
    let mut app = App::launch();
    let (first, second) = app.two_windows();
    let side = ComposerScope::SideChat("side".into());
    first.update(&mut app.cx, |store, _| store.set_draft(&side, "beside".into()));
    second.update(&mut app.cx, |store, _| {
        assert_eq!(store.draft(&side), "beside");
        store.set_draft(&side, "beside it".into());
    });
    first.update(&mut app.cx, |store, _| assert_eq!(store.draft(&side), "beside it"));
}

#[test]
fn going_back_from_an_earlier_side_chat_shows_the_one_being_written() {
    let mut app = App::launch();
    let window = app.window(true, None);
    app.apply(&window, projects());
    app.open(&window, "one");
    window.update(&mut app.cx, |store, cx| {
        let shown = |store: &Store| store.panel_tabs().active.unwrap().side_chat().unwrap().to_string();
        store.open_side_chat("written".into(), cx);
        store.set_text("Are we using".into(), "written");
        store.switch_side_chat("written", "two".into(), cx);
        assert_eq!(shown(store), "two");
        store.show_side_chats("two", cx);
        assert_eq!(shown(store), "written");
        assert_eq!(store.text("written"), "Are we using");

        // One with nothing in it isn't kept.
        store.set_text(String::new(), "written");
        store.switch_side_chat("written", "two".into(), cx);
        store.show_side_chats("two", cx);
        assert_ne!(shown(store), "written");
    });
}

#[test]
fn a_later_message_of_a_side_chat_shows_its_agent_at_work_until_it_is_given_back() {
    let mut app = App::launch();
    let window = app.window(true, None);
    app.apply(&window, projects());
    app.open(&window, "one");
    window.update(&mut app.cx, |store, cx| {
        store.servers = vec![Server { id: "studio".into(), ..studio() }];
        let shown = |store: &Store, cx: &Context<Store>| {
            let transcript = store.side_transcript.read(cx);
            (store.side_chat.as_ref().unwrap().activity.clone(), transcript.activity.clone(), transcript.has_pending())
        };
        store.open_side_chat("two".into(), cx);
        store.set_text("sent".into(), "two");
        store.send_in_side_chat(false, cx);
        let (activity, drawn, pending) = shown(store, cx);
        assert!(activity.running && drawn.running && pending);
        store.apply_event(unsent("two", false), cx);
        assert_eq!(shown(store, cx), (Activity::default(), Activity::default(), false));
    });
}

#[test]
fn a_message_given_back_goes_once_before_what_was_written_since() {
    for writer_first in [true, false] {
        let mut app = App::launch();
        let (first, second) = app.two_windows();
        app.open(&second, "one");
        app.write(&second, "since");
        let mut windows = [&second, &first];
        if !writer_first {
            windows.reverse();
        }
        for window in windows {
            app.apply(window, unsent("one", false));
        }
        assert_eq!(app.shown(&second), "sent\n\nsince");
        assert_eq!(app.saved_text("one").as_deref(), Some("sent\n\nsince"));
    }
}

#[test]
fn each_window_opens_again_with_its_own_draft() {
    let mut app = App::launch();
    let (first, second) = app.two_windows();
    app.write(&first, "of the first");
    app.write(&second, "left in the second");
    app.new_thread(&second);
    app.write(&second, "of the second");
    let showed = [&first, &second].map(|window| window.update(&mut app.cx, |store, _| store.draft_key()));

    let (first, second) = app.relaunch([&showed[0], &showed[1]]);
    assert_eq!(app.shown(&first), "of the first");
    assert_eq!(app.shown(&second), "of the second");
    let mut listed = app.drafts(&first);
    listed.sort();
    assert_eq!(listed, ["left in the second", "of the first"]);
    assert_eq!(app.drafts(&second), ["of the second"]);

    // Neither drops the other's as it saves its own.
    app.new_thread(&first);
    app.new_thread(&second);
    assert_eq!(app.saved_drafts().len(), 5);
}

#[test]
fn new_threads_in_two_windows_pile_up_no_empty_drafts() {
    let mut app = App::launch();
    let (first, second) = app.two_windows();
    for _ in 0..3 {
        app.new_thread(&first);
        app.new_thread(&second);
    }
    assert_eq!(app.saved_drafts().len(), 2);
    app.open(&first, "one");
    app.open(&second, "two");
    assert_eq!(app.saved_drafts().len(), 0);
}

#[test]
fn a_draft_sent_from_one_window_stays_its_own_when_it_comes_back() {
    let mut app = App::launch();
    let (first, second) = app.two_windows();
    let draft = second.update(&mut app.cx, |store, _| {
        store.set_draft_base("release".into());
        store.draft_key()
    });
    let sent = Event::Outbox { messages: vec![message(&draft, true)] };
    for window in [&first, &second] {
        app.apply(window, sent.clone());
    }
    for window in [&first, &second] {
        app.apply(window, unsent(&draft, true));
    }
    assert_eq!(app.shown(&second), "sent");
    let kept: Vec<Value> = app.saved_drafts().into_iter().filter(|kept| kept["id"] == draft.as_str()).collect();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0]["base"], "release");

    // The first window lists it too, and discarding it there leaves it to the second.
    first.update(&mut app.cx, |store, cx| {
        let listed = store.thread_drafts.iter().find(|listed| listed.id == draft).unwrap().clone();
        store.discard(&listed, cx);
        store.end_undo();
    });
    assert_eq!(app.shown(&second), "sent");
    assert!(app.saved_drafts().iter().any(|kept| kept["id"] == draft.as_str()));
}

#[test]
fn the_first_window_takes_what_is_written_in_one_that_closes() {
    let mut app = App::launch();
    let (first, second) = app.two_windows();
    app.write(&second, "written");
    app.new_thread(&second);
    let given = second.update(&mut app.cx, |store, _| store.give_drafts());
    first.update(&mut app.cx, |store, _| store.take_drafts(given));
    assert_eq!(app.drafts(&first), ["", "written"]);
    assert_eq!(app.saved_drafts().len(), 2);
}
