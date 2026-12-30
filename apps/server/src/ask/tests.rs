use std::path::Path;

use motile_protocol::ask::{AskRow, LookIn, Lookup, Order, Question, Sighting};
use motile_protocol::wire::{Item, Speaker};
use rusqlite::Connection;
use serde_json::{Value, json};

use super::*;
use crate::store::{MIGRATIONS, Store};

const DAY: u64 = 86_400;

fn item(id: &str, seq: u64, said: Value) -> Item {
    let mut said = said;
    said["id"] = id.into();
    said["seq"] = seq.into();
    said["rev"] = seq.into();
    if said["created_at"].is_null() {
        said["created_at"] = (seq as f64).into();
    }
    serde_json::from_value(said).unwrap()
}

fn user(text: &str) -> Value {
    json!({"type": "user", "text": text, "attachments": []})
}

fn agent(text: &str) -> Value {
    json!({"type": "assistant", "text": text})
}

/// A server with these threads, each what was said in it in turn.
fn store(threads: &[(&str, &[Value])]) -> (tempfile::TempDir, Store) {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(&folder.path().join("motile.db")).unwrap();
    for (id, said) in threads {
        add_thread(&store.connection(), id);
        for (seq, said) in said.iter().enumerate() {
            store.save_item(id, &item(&format!("{id}-{seq}"), seq as u64, said.clone())).unwrap();
        }
    }
    (folder, store)
}

fn add_thread(connection: &Connection, id: &str) {
    let add = "INSERT INTO threads (id, title, title_source, project_id, cwd, agent, access, created_at, updated_at)
               VALUES (?1, 'Untitled', 'user', 'p-' || ?1, '/tmp', 'claude', 'full', 0, 1)";
    connection.execute(add, [id]).unwrap();
}

fn lookup(look_in: LookIn, ideas: &[&[&str]]) -> Lookup {
    let ideas = ideas.iter().map(|idea| idea.iter().map(|search| search.to_string()).collect()).collect();
    Lookup { look_in, ideas, ..Lookup::default() }
}

fn items(found: &[Sighting]) -> Vec<&str> {
    found.iter().map(|found| found.item_id.as_str()).collect()
}

fn look(store: &Store, lookup: &Lookup) -> Vec<Sighting> {
    store.look_up(lookup, 20, &[]).unwrap()
}

#[test]
fn a_thread_with_every_idea_in_different_messages_comes_first_at_the_message_with_the_rarest() {
    let (_folder, store) = store(&[
        ("model", &[user("Which model writes the titles?"), agent("The 3D model is in the scene.")]),
        (
            "router",
            &[
                user("Put two eSIMs behind one router"),
                agent("The router joins both hotspots. Any router will do."),
                user("Create me a 3D scene of how these connect"),
                agent("Here is the 3d scene. The router blinks."),
            ],
        ),
        ("cascade", &[user("Fix the Arcade3d routers' cascade")]),
    ]);
    let asked =
        Lookup { said_by: Some(Speaker::User), ..lookup(LookIn::Threads, &[&["router", "hotspot"], &["3d", "scene"]]) };

    let found = look(&store, &asked);

    assert_eq!(items(&found)[0], "router-2");
    assert_eq!((found[0].ideas, found[0].words.as_str()), (2, "Create me a 3D scene of how these connect"));
    assert!(found[1..].iter().all(|other| other.ideas == 1), "{found:?}");
}

#[test]
fn a_short_word_is_found_as_a_word_of_its_own_and_a_longer_one_where_a_word_starts() {
    let (_folder, store) = store(&[
        ("whole", &[user("Print it in 3D")]),
        ("inside", &[user("Commit a3d7 of the arcade")]),
        ("cad", &[user("Open the CAD file")]),
    ]);

    assert_eq!(items(&look(&store, &lookup(LookIn::Threads, &[&["3d"]]))), ["whole-0"]);
    assert_eq!(items(&look(&store, &lookup(LookIn::Threads, &[&["cad"]]))), ["cad-0"]);
    assert_eq!(items(&look(&store, &lookup(LookIn::Threads, &[&["print 3d"]]))), ["whole-0"]);
    assert!(look(&store, &lookup(LookIn::Threads, &[&["arcade 3d"]])).is_empty());
}

#[test]
fn a_thread_is_found_by_its_title_alone() {
    let (_folder, store) = store(&[("a", &[user("Hello")]), ("b", &[user("Hi")])]);
    store.connection().execute("UPDATE threads SET title = 'Router for the van' WHERE id = 'b'", []).unwrap();

    let found = look(&store, &lookup(LookIn::Threads, &[&["router"]]));

    assert_eq!((found.len(), found[0].thread_id.as_str(), found[0].item_id.as_str()), (1, "b", ""));
    assert_eq!(found[0].excerpt, "Hi", "what it was asked first says what it is about");
}

#[test]
fn messages_are_only_those_of_who_when_and_where_was_asked() {
    let dated = |said: Value, day: u64| {
        let mut said = said;
        said["created_at"] = ((day * DAY) as f64).into();
        said
    };
    let (_folder, store) = store(&[
        ("a", &[dated(user("Deploy it"), 1), dated(agent("The deploy went out"), 2), dated(user("Deploy again"), 3)]),
        ("b", &[dated(user("Deploy the other"), 4)]),
    ]);
    let messages = lookup(LookIn::Messages, &[&["deploy"]]);
    let newest = Lookup { order: Order::Newest, ..messages.clone() };
    assert_eq!(items(&look(&store, &newest)), ["b-0", "a-2", "a-1", "a-0"]);

    let of_agent = Lookup { said_by: Some(Speaker::Agent), ..messages.clone() };
    assert_eq!(items(&look(&store, &of_agent)), ["a-1"]);
    let there = Lookup { projects: vec!["p-b".into()], ..messages.clone() };
    assert_eq!(items(&look(&store, &there)), ["b-0"]);
    let time = (Some((2 * DAY) as f64), Some((4 * DAY) as f64));
    let then = Lookup { from: time.0, until: time.1, thread_id: Some("a".into()), order: Order::Oldest, ..messages };
    assert_eq!(items(&look(&store, &then)), ["a-1", "a-2"]);

    let anything = Lookup { ideas: Vec::new(), ..then };
    assert_eq!(items(&look(&store, &anything)), ["a-1", "a-2"]);
    let threads = Lookup { look_in: LookIn::Threads, ideas: Vec::new(), ..Lookup::default() };
    assert_eq!(items(&look(&store, &threads)), ["b-0", "a-2"], "each thread once, by its last message");
}

#[test]
fn highlights_are_found_by_their_words_or_all_of_someones() {
    let highlighted = |text: &str, part: &str, by: Value, at: f64| {
        let start = text.find(part).unwrap();
        let highlight = json!({"id": part, "start": start, "end": start + part.len(), "by": by, "at": at});
        let mut said = agent(text);
        said["highlights"] = json!([highlight]);
        said
    };
    let of_user = json!({"type": "user", "client": {"type": "device", "key": "k"}});
    let of_agent = json!({"type": "agent", "thread_id": "t", "agent": "claude", "account": ""});
    let (_folder, store) = store(&[
        ("a", &[highlighted("The backup runs at **four**. All good.", "backup runs at **four**", of_user, 5.0)]),
        ("b", &[highlighted("Version 1.4.2 is out.", "Version 1.4.2", of_agent, 9.0)]),
    ]);

    let found = look(&store, &lookup(LookIn::Highlights, &[&["backup", "restore"]]));
    assert_eq!((items(&found), found[0].words.as_str()), (vec!["a-0"], "backup runs at four"));

    let all = Lookup { order: Order::Newest, ..lookup(LookIn::Highlights, &[]) };
    assert_eq!(items(&look(&store, &all)), ["b-0", "a-0"]);
    let agents = Lookup { highlighted_by: Some(Speaker::Agent), ..all };
    assert_eq!(items(&look(&store, &agents)), ["b-0"]);
}

#[test]
fn another_servers_messages_and_highlights_are_found_through_its_copies_when_asked() {
    let (_here, here) = store(&[("a", &[user("The router here")])]);
    let mut said = agent("The router there");
    said["highlights"] = json!([{"id": "h", "start": 4, "end": 10, "at": 1.0}]);
    let (_there, there) = store(&[("c", &[said])]);
    let copied = |after: u64| {
        let batch = there.changes(after).unwrap();
        here.apply("other", "Other", "linux", &batch.encode().unwrap(), false, true).unwrap();
        batch.up_to
    };
    let up_to = copied(0);
    let origins = ["other".to_string()];
    let (messages, highlights) = (lookup(LookIn::Messages, &[&["router"]]), lookup(LookIn::Highlights, &[]));

    assert_eq!(items(&look(&here, &messages)), ["a-0"]);
    let found = here.look_up(&messages, 20, &origins).unwrap();
    assert_eq!(found.iter().filter(|found| found.origin.as_deref() == Some("other")).count(), 1);
    assert_eq!(items(&here.look_up(&highlights, 20, &origins).unwrap()), ["c-0"]);

    there.save_item("c", &item("c-0", 0, agent("The router there"))).unwrap();
    copied(up_to);
    assert!(here.look_up(&highlights, 20, &origins).unwrap().is_empty(), "it was taken away");
}

fn older(path: &Path) {
    let connection = Connection::open(path).unwrap();
    let before = MIGRATIONS.iter().position(|migration| migration.contains("CREATE TABLE item_places")).unwrap();
    for (index, migration) in MIGRATIONS.iter().take(before).enumerate() {
        connection.execute_batch(&format!("{migration} PRAGMA user_version = {};", index + 1)).unwrap();
    }
    add_thread(&connection, "a");
    let said = |said: Value| serde_json::to_string(&item("a-0", 0, said)).unwrap();
    let add = "INSERT INTO items (thread_id, id, seq, rev, payload) VALUES ('a', 'a-0', 0, 0, ?1)";
    connection.execute(add, [said(user("Print it in 3D"))]).unwrap();
    let mut highlighted = agent("Printed in 3D");
    highlighted["highlights"] = json!([{"id": "h", "start": 0, "end": 7, "at": 1.0}]);
    let thread = json!({"title": "There", "project_id": "p", "updated_at": 1.0}).to_string();
    let add = "INSERT INTO copied_threads (origin, id, change, payload) VALUES ('other', 'a', 1, ?1)";
    connection.execute(add, [thread]).unwrap();
    let add =
        "INSERT INTO copied_items (origin, thread_id, id, seq, change, payload) VALUES ('other', 'a', 'a-0', 0, 2, ?1)";
    connection.execute(add, [said(highlighted)]).unwrap();
}

#[test]
fn what_was_there_before_the_index_is_found_once_it_was_read() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("motile.db");
    older(&path);
    let store = Store::open(&path).unwrap();
    let origins = ["other".to_string()];
    let messages = lookup(LookIn::Messages, &[&["3d"]]);
    assert!(store.message_index_fills().unwrap());

    store.fill_message_index().unwrap();

    assert!(!store.message_index_fills().unwrap());
    assert_eq!(store.look_up(&messages, 20, &origins).unwrap().len(), 2);
    assert_eq!(store.look_up(&lookup(LookIn::Highlights, &[]), 20, &origins).unwrap().len(), 1);

    store.connection().execute("DELETE FROM threads WHERE id = 'a'", []).unwrap();
    assert_eq!(store.look_up(&messages, 20, &[]).unwrap().len(), 0);
    assert!(!store.message_index_fills().unwrap());
}

#[test]
fn a_plan_keeps_only_what_the_question_offered() {
    let row = |id: &str| AskRow { id: id.into(), title: id.into(), detail: String::new() };
    let question = Question {
        text: "router?".into(),
        rows: vec![row("open-settings"), row("theme")],
        projects: vec!["Motile".into()],
        ..Question::default()
    };
    let answer = json!({
        "rows": ["theme", "made-up", "theme"], "look_in": "threads",
        "ideas": [["router", " ", "x".repeat(80)], []], "said_by": "user", "highlighted_by": "agent",
        "from_day": "2026-12-01", "to_day": "yesterday", "projects": ["Motile", "Other"], "servers": ["studio"],
        "this_thread": true, "order": "sideways",
    });

    let plan = plan(&answer, &question);

    assert_eq!((plan.rows, plan.look_in), (vec!["theme".to_string()], LookIn::Threads));
    assert_eq!(plan.ideas, [["router"]]);
    assert_eq!((plan.from_day.as_deref(), plan.to_day, plan.highlighted_by), (Some("2026-12-01"), None, None));
    assert_eq!((plan.projects, plan.servers), (vec!["Motile".to_string()], Vec::new()));
    assert!(!plan.this_thread, "no thread is open");
    assert_eq!(plan.order, Order::Best);
}
