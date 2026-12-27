//! The backup's settings changed while a pass runs, against `scripts/fake-s3`, which holds a
//! request of the pass until the test has changed them.

use std::collections::BTreeSet;
use std::process::Stdio;

use motile_protocol::wire::{Access as Allowed, Agent, BotFace, NewBot};
use tokio::io::{AsyncBufReadExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout};

use super::tests::{account, add_thread, file, store, thread_ids};
use super::*;
use crate::agents::environment::Environment;

/// Long past what any wait takes, so that only a server that hangs reaches it.
const HANGS: Duration = Duration::from_secs(120);

struct FakeS3 {
    folder: tempfile::TempDir,
    port: String,
    told: ChildStdin,
    says: Lines<BufReader<ChildStdout>>,
    _process: Child,
}

impl FakeS3 {
    async fn start() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/fake-s3");
        let path = std::env::var_os("PATH").unwrap_or_default();
        let python = crate::platform::find_executable("python", std::env::split_paths(&path));
        let mut command = match python.filter(|_| cfg!(windows)) {
            Some(python) => {
                let mut command = crate::platform::command(python);
                command.arg(script);
                command
            }
            None => crate::platform::command(script),
        };
        let mut process = command
            .args(["0", "--told"])
            .env("FAKE_S3_DIR", folder.path().join("buckets"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(std::fs::File::create(folder.path().join("requests")).unwrap())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut says = BufReader::new(process.stdout.take().unwrap()).lines();
        let port = says.next_line().await.unwrap().unwrap();
        Self { folder, port, told: process.stdin.take().unwrap(), says, _process: process }
    }

    fn bucket(&self, name: &str) -> Bucket {
        Bucket {
            endpoint: format!("http://127.0.0.1:{}", self.port),
            bucket: name.into(),
            access_key: "key".into(),
            secret_key: "secret".into(),
            ..Bucket::default()
        }
    }

    /// Goes on once what `line` says is in place, past what was held until then.
    async fn tell(&mut self, line: &str) {
        self.told.write_all(format!("{line}\n").as_bytes()).await.unwrap();
        self.told.flush().await.unwrap();
        while self.said().await != "told" {}
    }

    async fn held(&mut self) {
        assert_eq!(self.said().await, "held");
    }

    async fn said(&mut self) -> String {
        let said = tokio::time::timeout(HANGS, self.says.next_line()).await.expect("the fake bucket says nothing");
        said.unwrap().expect("the fake bucket ended")
    }

    fn objects(&self, bucket: &str) -> BTreeSet<String> {
        let root = self.folder.path().join("buckets").join(bucket);
        let mut found = BTreeSet::new();
        let mut folders = vec![root.clone()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    found.insert(path.strip_prefix(&root).unwrap().to_str().unwrap().replace('\\', "/"));
                }
            }
        }
        found
    }

    /// What was answered of `bucket` so far, as in `PUT me/server.json` and `LIST me/media/`.
    fn requests(&self, bucket: &str) -> Vec<String> {
        let log = std::fs::read_to_string(self.folder.path().join("requests")).unwrap();
        let request = |line: &str| {
            let (method, rest) = line.strip_prefix('"')?.split_once(' ')?;
            let target = rest.split(' ').next()?.strip_prefix(&format!("/{bucket}"))?;
            let (path, query) = target.split_once('?').unwrap_or((target, ""));
            let key = path.trim_start_matches('/');
            if method != "GET" || !key.is_empty() {
                return Some(format!("{method} {key}"));
            }
            let prefix = query.split('&').find_map(|pair| pair.strip_prefix("prefix=")).unwrap_or_default();
            Some(format!("LIST {}", prefix.replace("%2F", "/")))
        };
        log.lines().filter_map(request).collect()
    }

    fn puts(&self, bucket: &str, of: &str) -> Vec<String> {
        let mut puts: Vec<String> =
            self.requests(bucket).into_iter().filter(|request| request.starts_with(&format!("PUT me/{of}"))).collect();
        puts.sort();
        puts
    }
}

/// The server `me`, with a thread, a bot and pictures its thread shows.
struct Studio {
    s3: FakeS3,
    backup: Arc<Backup>,
    bot: String,
    _folder: tempfile::TempDir,
}

impl Studio {
    async fn new(pictures: usize) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let path = |name: &str| folder.path().join(name);
        let store = Store::open(&path("motile.sqlite")).unwrap();
        add_thread(&store, "thread", 3);
        let environment = Environment::fixed(HashMap::new(), HashMap::new());
        let (media, uploads, trees) = (path("media"), path("attachments"), path("worktrees"));
        let hub = Hub::new(store, media.clone(), uploads, trees, path("none"), path("driver"), environment).unwrap();
        let bot = uuid::Uuid::new_v4().to_string();
        let new = NewBot {
            id: Some(bot.clone()),
            name: "Scout".into(),
            face: BotFace::default(),
            agent: Agent::Claude,
            agent_account: None,
            model: None,
            effort: None,
            access: Allowed::Full,
            time_zone: "UTC".into(),
        };
        // Its first turn has no agent to run, which the backup doesn't need.
        let _ = hub.create_bot(new).await;
        assert_eq!(hub.bots().len(), 1);
        std::fs::create_dir_all(&media).unwrap();
        let access = Access::new(Vec::new(), None);
        access.list_servers(account(&["me", "other"])).await;
        let studio = Self {
            s3: FakeS3::start().await,
            backup: Backup::new(hub, access, "me".into(), media),
            bot,
            _folder: folder,
        };
        for number in 0..pictures {
            studio.add_picture(&format!("picture {number}"));
        }
        studio
    }

    fn add_picture(&self, contents: &str) -> String {
        let mut namer = Namer::default();
        namer.update(contents.as_bytes());
        let id = namer.id("png");
        std::fs::write(self.backup.media.join(&id), contents).unwrap();
        id
    }

    fn store(&self) -> &Store {
        self.backup.hub.store()
    }

    fn state(&self) -> Option<BackupState> {
        self.backup.hub.server_info().backup
    }

    async fn set(&self, bucket: &str) {
        self.backup.set(Some(self.s3.bucket(bucket))).await.unwrap();
    }

    /// Starts a pass and waits until the fake bucket holds the first of its `requests`.
    async fn pass_held_at(&mut self, requests: &str) -> tokio::task::JoinHandle<()> {
        self.s3.tell(&format!("hold {requests}")).await;
        let backup = self.backup.clone();
        let pass = tokio::spawn(async move { backup.pass().await });
        self.s3.held().await;
        pass
    }

    async fn let_go(&mut self, pass: tokio::task::JoinHandle<()>) {
        self.s3.tell("hold").await;
        tokio::time::timeout(HANGS, pass).await.expect("the pass hangs").unwrap();
    }

    fn media_in(&self, bucket: &str) -> BTreeSet<String> {
        self.s3.objects(bucket).iter().filter_map(|key| key.strip_prefix("me/media/")).map(String::from).collect()
    }

    fn pictures(&self) -> BTreeSet<String> {
        let entries = std::fs::read_dir(&self.backup.media).unwrap();
        entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect()
    }

    /// Has another server take over from the bucket, which needs everything there.
    async fn assert_restores(&self, bucket: &str, at: &str) {
        assert_eq!(self.media_in(bucket), self.pictures(), "{at}");
        let opened = open(&self.s3.bucket(bucket)).unwrap();
        let (_folder, elsewhere) = store();
        copy_all(&elsewhere, opened.as_ref()).await;
        assert_eq!(thread_ids(&elsewhere, "me"), thread_ids_of(self.store()), "{at}");
        let copied = elsewhere.origin_watermark("me").unwrap().unwrap().change;
        assert_eq!(copied, self.store().watermark().unwrap().change, "{at}");
        let home = tempfile::tempdir().unwrap();
        homes::download(opened.as_ref(), "me", &self.bot, &home.path().join("home")).await.unwrap();
        assert!(home.path().join("home/AGENTS.md").is_file(), "{at}");
    }

    /// The settings say that all of it is in `bucket`, and nothing else.
    fn assert_backed_up(&self, bucket: &str, at: &str) {
        let state = self.state().unwrap();
        assert_eq!(state.bucket.bucket, bucket, "{at}");
        assert!(state.backed_up_at.is_some() && state.progress.is_none() && state.error.is_none(), "{at}: {state:?}");
    }
}

fn thread_ids_of(store: &Store) -> Vec<String> {
    let mut ids: Vec<String> = store
        .load_threads()
        .unwrap()
        .into_iter()
        .filter(|stored| stored.bot_id.is_none())
        .map(|stored| stored.thread.id)
        .collect();
    ids.sort();
    ids
}

async fn copy_all(store: &Arc<Store>, bucket: &dyn ObjectStore) {
    copy_others(store, bucket, "elsewhere", &account(&["me"]), &HashSet::new(), |_, _| {}, || true).await.unwrap();
}

/// Puts the threads of the account's other server in the bucket.
async fn put_other(s3: &FakeS3, bucket: &str) {
    let (_folder, other) = store();
    add_thread(&other, "theirs", 1);
    let opened = open(&s3.bucket(bucket)).unwrap();
    upload_log(&other, opened.as_ref(), "other", bucket, None, &file(), |_| {}, || true).await.unwrap();
}

/// The first request of every phase of a pass.
const PHASES: [&str; 10] = [
    "LIST a/me/media",
    "PUT a/me/log",
    "PUT a/me/server.json",
    "PUT a/me/media",
    "LIST a/me/bot-files",
    "LIST a/me/bots",
    "PUT a/me/bot-files",
    "PUT a/me/bots",
    "GET a/other/server.json",
    "GET a/other/log",
];

#[tokio::test]
async fn an_empty_bucket_set_while_the_pass_uploads_to_another_gets_everything() {
    let mut studio = Studio::new(12).await;
    studio.set("a").await;
    studio.s3.tell("hold PUT a/me/media").await;
    studio.backup.start();
    studio.s3.held().await;

    studio.set("b").await;
    studio.s3.tell("hold").await;

    let backed_up = async {
        while !studio.state().is_some_and(|state| state.backed_up_at.is_some() && state.progress.is_none()) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(HANGS, backed_up).await.expect("it never backs up to the new bucket");
    studio.assert_backed_up("b", "after the switch");
    studio.assert_restores("b", "after the switch").await;
    assert_eq!(studio.s3.puts("a", "media").len(), 1, "the old bucket's pass stops at the next file");
}

#[tokio::test]
async fn a_pass_nobody_interrupts_asks_for_what_it_always_did() {
    let studio = Studio::new(2).await;
    put_other(&studio.s3, "a").await;
    studio.set("a").await;
    let before = studio.s3.requests("a").len();
    let kinds = |from: usize| {
        let kind = |request: &String| {
            let mut parts = request.split('/').take(2);
            format!("{}/{}", parts.next().unwrap(), parts.next().unwrap_or_default())
        };
        studio.s3.requests("a")[from..].iter().map(kind).collect::<Vec<_>>()
    };

    studio.backup.pass().await;
    let first = [
        "LIST me/media",
        "PUT me/log",
        "PUT me/server.json",
        "PUT me/media",
        "PUT me/media",
        "LIST me/bot-files",
        "LIST me/bots",
        "PUT me/bot-files",
        "PUT me/bot-files",
        "PUT me/bots",
        "LIST /",
        "GET other/server.json",
        "LIST other/log",
        "GET other/log",
    ];
    assert_eq!(kinds(before), first);
    let after = studio.s3.requests("a").len();
    studio.backup.pass().await;
    assert_eq!(kinds(after), ["PUT me/server.json", "LIST /", "GET other/server.json", "LIST other/log"]);
    studio.assert_backed_up("a", "after two passes");
    assert_eq!(studio.backup.origins(), ["other"]);
}

#[tokio::test]
async fn a_switch_in_any_phase_stops_the_old_pass_and_the_new_bucket_ends_with_everything() {
    for phase in PHASES {
        let mut studio = Studio::new(3).await;
        put_other(&studio.s3, "a").await;
        studio.set("a").await;
        let pass = studio.pass_held_at(phase).await;
        let before = studio.s3.requests("a").len();

        let old = studio.backup.kept().opened.clone().unwrap();
        studio.set("b").await;
        let switched = studio.state();
        studio.let_go(pass).await;
        let progress = BackupProgress { uploading: true, percent: 40 };
        studio.backup.report(&old, |state| state.progress = Some(progress));

        assert_eq!(studio.s3.requests("a").len(), before + 1, "{phase}: only what was asked already is answered");
        assert_eq!(studio.state(), switched, "{phase}: the old pass says nothing of the new bucket");
        assert!(studio.backup.origins().is_empty(), "{phase}: the new bucket has no other server");
        studio.backup.pass().await;
        studio.assert_backed_up("b", phase);
        studio.assert_restores("b", phase).await;
    }
}

/// Sets `by`, then the first bucket again, in each phase of a pass on it.
async fn assert_nothing_missed_or_put_twice(by: &str) {
    for phase in PHASES {
        let mut studio = Studio::new(3).await;
        put_other(&studio.s3, "a").await;
        studio.set("a").await;
        let pass = studio.pass_held_at(phase).await;
        studio.set(by).await;
        studio.set("a").await;
        studio.let_go(pass).await;

        studio.backup.pass().await;
        studio.assert_backed_up("a", phase);
        studio.assert_restores("a", phase).await;
        for of in ["log", "media", "bot-files", "bots"] {
            let puts = studio.s3.puts("a", of);
            assert_eq!(puts.iter().collect::<BTreeSet<_>>().len(), puts.len(), "{phase}: {puts:?}");
        }
    }
}

#[tokio::test]
async fn going_back_to_the_bucket_of_the_pass_misses_nothing_and_puts_nothing_twice() {
    assert_nothing_missed_or_put_twice("b").await;
}

#[tokio::test]
async fn setting_the_same_bucket_again_misses_nothing_and_puts_nothing_twice() {
    assert_nothing_missed_or_put_twice("a").await;
}

#[tokio::test]
async fn trying_another_bucket_and_going_back_to_a_whole_one_puts_nothing_there_again() {
    let mut studio = Studio::new(3).await;
    studio.set("a").await;
    studio.backup.pass().await;
    let puts = |studio: &Studio| ["log", "media", "bot-files", "bots"].map(|of| studio.s3.puts("a", of));
    let whole = puts(&studio);

    for phase in ["LIST b/me/media", "PUT b/me/log", "PUT b/me/server.json"] {
        studio.set("b").await;
        let pass = studio.pass_held_at(phase).await;
        studio.set("a").await;
        studio.let_go(pass).await;
        studio.backup.pass().await;
        studio.assert_backed_up("a", phase);
        assert_eq!(puts(&studio), whole, "{phase}");
    }
    studio.assert_restores("a", "after trying another").await;
}

#[tokio::test]
async fn a_big_file_on_its_way_is_given_up_and_leaves_no_parts_behind() {
    let mut studio = Studio::new(0).await;
    // Past what goes up in one piece.
    let id = studio.add_picture(&"big".repeat(5 << 20));
    studio.set("a").await;
    let pass = studio.pass_held_at("POST a/me/media").await;
    studio.set("b").await;
    studio.let_go(pass).await;

    let requests = studio.s3.requests("a");
    assert!(requests.contains(&format!("DELETE me/media/{id}")), "{requests:?}");
    assert!(studio.media_in("a").is_empty());
    studio.backup.pass().await;
    studio.assert_restores("b", "the big file").await;
}

#[tokio::test]
async fn a_backup_turned_off_stops_and_goes_on_once_it_is_on_again() {
    for phase in PHASES {
        let mut studio = Studio::new(3).await;
        put_other(&studio.s3, "a").await;
        studio.set("a").await;
        let pass = studio.pass_held_at(phase).await;
        let before = studio.s3.requests("a").len();

        studio.backup.set(None).await.unwrap();
        studio.let_go(pass).await;

        assert_eq!(studio.s3.requests("a").len(), before + 1, "{phase}");
        assert_eq!(studio.state(), None, "{phase}");
        studio.backup.pass().await;
        assert_eq!(studio.s3.requests("a").len(), before + 1, "{phase}: it stays off");
        studio.set("a").await;
        studio.backup.pass().await;
        studio.assert_backed_up("a", phase);
        studio.assert_restores("a", phase).await;
        assert_eq!(studio.s3.puts("a", "media").len(), 3, "{phase}: each file goes up once");
    }
}

#[tokio::test]
async fn a_long_log_goes_on_from_the_last_batch_when_the_same_bucket_is_set_again() {
    let mut studio = Studio::new(0).await;
    add_thread(studio.store(), "long", 5000);
    studio.set("a").await;
    let pass = studio.pass_held_at("PUT a/me/log").await;
    studio.set("a").await;
    studio.let_go(pass).await;
    let first = studio.s3.puts("a", "log");
    assert_eq!(first.len(), 1, "the pass stops at the next batch");

    studio.backup.pass().await;
    let puts = studio.s3.puts("a", "log");
    assert!(puts.len() > 2, "{puts:?}");
    assert_eq!(puts.iter().filter(|put| **put == first[0]).count(), 1, "{puts:?}");
    studio.assert_restores("a", "after going on").await;
}

#[tokio::test]
async fn deleted_media_leaves_the_bucket_it_is_in_and_what_a_thread_shows_stays() {
    let mut studio = Studio::new(4).await;
    for bucket in ["a", "b", "a"] {
        studio.set(bucket).await;
        studio.backup.pass().await;
    }
    let pictures: Vec<String> = studio.pictures().into_iter().collect();
    let shown = serde_json::json!({
        "id": "shown", "seq": 9, "rev": 10, "created_at": 0.0, "type": "assistant", "text": "Look",
        "media": [{ "id": pictures[0], "src": "shot.png", "video": false, "size": 9 }]
    });
    studio.store().save_item("thread", &serde_json::from_value(shown).unwrap()).unwrap();
    // The threads still show it, though this server has lost its copy.
    std::fs::remove_file(studio.backup.media.join(&pictures[0])).unwrap();
    studio.backup.hub.media.remove(&pictures[1]);
    studio.backup.hub.media.remove(&pictures[2]);

    let pass = studio.pass_held_at("POST a/").await;
    studio.set("b").await;
    studio.let_go(pass).await;
    let left = BTreeSet::from([pictures[0].clone(), pictures[3].clone()]);
    assert_eq!(studio.media_in("a").len(), 3, "the old pass stops at the next file");
    assert_eq!(studio.media_in("b").len(), 4, "and deletes nothing from the new bucket");

    studio.backup.pass().await;
    assert_eq!(studio.media_in("b"), left);
    studio.set("a").await;
    studio.backup.pass().await;
    assert_eq!(studio.media_in("a"), left);
}

#[tokio::test]
async fn a_failure_of_the_old_bucket_is_not_one_of_the_new() {
    for phase in PHASES {
        let mut studio = Studio::new(3).await;
        put_other(&studio.s3, "a").await;
        studio.set("a").await;
        let pass = studio.pass_held_at(phase).await;
        studio.set("b").await;
        let switched = studio.state();
        studio.s3.tell(&format!("refuse {phase}")).await;
        studio.let_go(pass).await;
        assert_eq!(studio.state(), switched, "{phase}");

        studio.backup.pass().await;
        studio.assert_backed_up("b", phase);
        studio.assert_restores("b", phase).await;
    }
}

#[tokio::test]
async fn a_failure_of_the_bucket_set_now_shows_until_a_pass_goes_through() {
    let mut studio = Studio::new(3).await;
    studio.set("a").await;
    studio.s3.tell("refuse PUT a/me/media").await;
    studio.backup.pass().await;
    let state = studio.state().unwrap();
    assert!(state.error.is_some_and(|error| error.contains("Access Denied")) && state.backed_up_at.is_none());

    studio.s3.tell("refuse").await;
    studio.backup.pass().await;
    studio.assert_backed_up("a", "once it is let in");
    studio.assert_restores("a", "once it is let in").await;
}
