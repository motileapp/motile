## What is this?

Motile is the open-source command center for coding agents. The agents (Claude Code, Codex,
Antigravity and OpenCode) run on machines the user owns, called servers. Native clients connect
straight to their servers over [iroh](https://www.iroh.computer) and keep a local copy of every thread. There is no local
mode; a client always talks to a server.

| Program | Where it runs | What it does |
| --- | --- | --- |
| Auth server (`apps/auth`) | auth.motile.app | Signs people in with Google, records which devices belong to an account |
| Marketing site (`apps/marketing`) | motile.app, as static files | The landing page, privacy and terms, and the installer at `/i` |
| Web app (`apps/web`) | app.motile.app | Lists an account's servers and clients, adds servers, removes devices |
| Server (`apps/server`, the `motile` binary) | The user's Linux machines, Macs and Windows PCs | Runs the agents, stores threads in SQLite, serves the account's clients |
| Mac app (`apps/macos`) | The user's Mac | The interface |
| iOS app (`apps/ios`) | The user's iPhone and iPad | The interface |
| Apple kit (`packages/apple`) | Inside the Mac and the iOS app | Their state and their views |
| GPUI app (`apps/gpui`) | The user's Linux machines and Windows PCs | The Mac app again, in Rust with GPUI |
| Android app (`apps/android`) | The user's Android phones and tablets | The iOS app again, in Kotlin with Jetpack Compose |
| Core (`crates/core`) | Inside every client | Account, connections, sync, the local cache, rendering transcripts |
| Gateway (`apps/gateway`, the `motile-gateway` image) | A machine of the user's that is always on, in Docker | Holds the account's Claude Code and Codex sign-ins and its MCP servers' logins, and passes the agents' requests on with them |

Every device is an ed25519 key, which is also its iroh address. The auth server only says which
keys belong to one account; it never sees a thread. A server accepts connections only from its
account's clients. An account has at most one gateway, which serves only its account. The web app
is not a device: it holds a session, which can manage the account but never connect to a server.

Production is the `Motile` project on Unbind:

| Service | Address | What it runs |
| --- | --- | --- |
| `Marketing` | https://motile.app | The marketing site, built from `apps/marketing/Dockerfile` |
| `Web` | https://app.motile.app | The web app, built from `apps/web/Dockerfile` |
| `Auth` | https://auth.motile.app | The auth server, built from `Dockerfile` |
| `Postgres` | | The auth server's database |

## Repo Structure:

### crates/protocol

What the programs agree on.

- `wire.rs`: every message between a client and a server, and the change logs servers copy each
  other's threads with. Bump `PROTOCOL_VERSION` when an old client or server could no longer
  understand the other.
- `auth_api.rs`, `auth_client.rs`: the auth server's JSON and the client for it.
- `identity.rs`: the device key and request signing.
- `gateway_wire.rs`: what servers and clients say to the gateway.
- `link.rs`: what linked servers say to each other: a server's agents use another's `motile` tools,
  hear of the agents they started there, and move threads to it.
- `activity.rs`: the features the Activity tab counts.
- `alerts.rs`: what a server tells the devices of its threads (an agent finished, failed, needs the
  user), what its agents do, and sealing a push to a phone's own device key, converted to X25519, so
  that the auth server that delivers it never reads it.
- `highlights.rs`: where a passage is in a message, by its first and last words, whatever Markdown is in
  it. A highlight is the bytes of the message it was found in.
- `search.rs`: how a search through the messages matches, alike on servers and clients.
- `labels.rs`: what the lines across a thread say ("Context compacted", "Server restarted"), which the
  clients draw and the server finds in a thread. Their words are in no item, so a new one goes here.
- `ask.rs`: "Ask AI" in the command panel: what a server's writer makes of a question, what every
  server then looks for, and which of what they found comes first.
- `select.rs`: which account a new thread starts on, and which one a thread goes on with when its
  account reaches its limit.
- `models.rs`: a model's name from its id, the context window an id asks for (`gpt-6.3-astra[872k]`),
  and the newer one of its family that goes on for one its account no longer lists.
- `media.rs`, `skills.rs`: naming an agent's files by their contents; `$name` skills in a message.
- `file_links.rs`: the files a reply names, by a link or as a path in code. The server finds each
  (`apps/server/src/reply_files.rs`) and the clients show those it found as chips that open them.
- `thread_links.rs`: a thread named in a message, `[title](motile://thread/<server>/<thread>)`,
  which the clients show as a chip that opens it and the server tells the agent to read.
- `screen.rs`: the server's screen on a stream of its own: H.264 frames one way, the client's pointer
  and keys the other.
- `terminal.rs`: a thread's terminal on a stream of its own: what changed of its rows one way, the
  client's keys, pastes and size the other.
- `voice.rs`: dictation: a server's Whisper models and cloud providers, and a recording's stream.

### crates/openui

OpenUI Lang 1.0, the language of the programs agents show in their replies, for the server and
the core alike.

- `lexer.rs` … `serialize.rs`, `js.rs`: the language, streamed. `runtime.rs` is what a host drives,
  `fences.rs` finds a reply's programs, `summary.rs` reads a reply and its programs on one line.
- `motile.rs`, `components.rs`, `functions/`: Motile's library, open-intelligent-ui's.
  `prompt.rs` writes the prompt the agents are taught with.
- `LAYOUT.md`: every component's geometry and behaviour. Every client follows it.
- `fixtures/`: the spec's conformance cases, open-intelligent-ui's library and prompts, and the
  prompts this crate writes (`OPENUI_BLESS=1` rewrites them). The programs the clients and the
  fake agent show are the repo's `fixtures/openui`.

### crates/voice

Whisper for dictation, for the server and the core alike.

- `catalog.rs`: the models a machine can download, pinned with their sizes and SHA-256s, and the
  WhisperKit model Apple's clients run before macOS and iOS 26.
- `download.rs`, `models.rs`: fetching them, going on after a break; a machine's models and how it
  runs them. `whisper.rs` runs them with whisper.cpp. `MOTILE_DICTATION_URL` fetches from elsewhere.
- `dictate.rs`: writing out a recording as it comes, with previews while it goes on.

### apps/auth (Rust, Axum, sqlx on Postgres)

- `sign_in.rs`, `google.rs`: signing in. `/mcp/callback` is where an MCP server's sign-in comes back.
- `api.rs`: what clients, servers and the web app call.
- `push/`: the phones' push registrations and delivering the servers' sealed alerts and Live
  Activities through APNs and FCM (`APNS_*`, `FCM_SERVICE_ACCOUNT`).
- `config.rs`: the install command a token comes with. `pages.rs`: the pages a sign-in ends on.
- `migrations/`: the schema. `e2e/`: the real router on a fresh database per test.
- `DEV_LOGIN=1` lets anyone sign in as anyone. It is for tests, the demo and local work, and must
  never be set in production.

### apps/gateway (Rust, the `motile-gateway` image)

Runs from `ghcr.io/motileapp/motile-gateway` with a volume at `/data`, linked with
`motile-gateway setup <code>` or `MOTILE_ENROLL_CODE`. Behind a NAT devices can't get through, as
in a cluster, `MOTILE_GATEWAY_PORT` fixes its UDP port and `MOTILE_GATEWAY_EXTERNAL_ADDR` announces
the address that port is forwarded from, so devices reach it directly.

- `serve.rs`, `access.rs`: the iroh endpoint, for the account's servers and clients only.
- `router.rs`: which account a thread's requests go to.
- `upstream.rs`, `websocket.rs`: the HTTP requests and Codex's WebSockets.
- `oauth.rs`, `seal.rs`: the accounts' sign-ins and their sealed tokens.
- `limits.rs`, `usage.rs`, `pricing.rs`: the accounts' limits, usage and cost.
- `mcp/`: the account's MCP servers: passing calls through, permissions, sign-in.
- `store.rs`: its SQLite. `tests/e2e.rs`: the gateway against fake upstreams.

### packages/theme

`tokens.json` is the one source of every colour, opacity, shadow, radius and text size in the
repo. `pnpm tokens` writes it out for every program, and the map styles beside it. A colour only
one place needs is still added to the JSON, never written where it is used.

### apps/marketing (Astro, static) and apps/web (TanStack Start)

One pnpm workspace, both on shadcn/ui (preset `b1VlIvUO`): add a component with
`pnpm dlx shadcn@latest add <name>` in the app, then rewrite it on our tokens. Both take their
colours from `packages/theme/theme.css`; an opacity is one of the tokens
(`bg-overlay/(--opacity-overlay)`).

- `apps/marketing`: ships no JavaScript but the theme switch, the download button and the demo.
  `src/components/demo` is the Mac app's window in React. `public/i` is the server's installer,
  `public/w` its Windows one, `public/linux` the GPUI app's. `pnpm --filter motile-marketing icons`
  draws the icons and `pnpm --filter motile-marketing preview-image` the link preview; run that
  when the demo changes.
- `apps/web`: `src/server/auth.ts` holds the session, `src/lib/account.ts` the server functions,
  `src/routes/auth/` the sign-in.

### apps/server

- `hub.rs`, `hub/`: the live state of every thread. `hub/list.rs` is the thread list the clients
  follow, only what changed for one that comes back. `hub/children.rs` is the agents an agent
  starts, `hub/asks.rs` the bots and the threads it didn't start that an agent asks, whose replies
  come back to it, `hub/threads.rs` the motile tools that find and change threads, `hub/highlights.rs`
  the highlights, the agents' found in the thread's messages or as they write them, and the agents' lists of
  them across threads, `hub/side_chats.rs` the side chats the user starts beside a thread, `hub/forks.rs` the forks of a thread and merging them back, and
  `thread_links.rs` what a message that links to a
  thread, a side chat or any other, tells its agent. `hub/linked.rs` runs the tools for the agents of the servers that link to this
  one and sends this one's on, and `hub/moves.rs` moves a thread with its work to a linked server, its
  files and links as `hub/moved_work.rs` gathers and places them, which
  fetches the images, videos and files the thread shows behind the move (`hub/moved_media.rs`). `hub/restore.rs` takes over an
  unlinked server's bots from this server's copy and their homes from the bucket. `hub/renewals.rs`
  moves the threads, the bots, what new ones start with and what writes off a model its account no
  longer lists, on to the newest of its family. `hub/skill_watch.rs` lists a project's
  or a bot's skills again as soon as one is added or changed, for the clients that follow them.
- `mcp.rs`: the `motile` MCP server the agents call.
- `links.rs`: dialing the account's other servers. The account's links, on the auth server, say
  which may command which; a link goes one way.
- `alerts.rs`: which changes of a thread alert the user, sent to the connected clients and pushed
  to the phones, and what its agents do, for the Live Activities. No alert is pushed while the user
  is active on a client: a click, a scroll, a key or a touch there within 15 seconds of it, before or
  after, keeps it off the phones, unless they left the client since. What waits for the user, as an
  approval, takes one after it. Away from them for two minutes, it is pushed at once.
- `agents/`: running Claude Code, Codex, Antigravity (`agy acp`) and OpenCode, and parsing what they
  say. Google allows Antigravity only unmodified and signed in with its own `agy login`, so it
  runs on the server's own accounts and never through the gateway, and its usage limits aren't read.
  `agents/prompt.rs` is what a turn gives the agent: the user's words, and what the server says before
  and after them. A command such as `/goal` runs only from a block of its own with the user's words alone,
  so nothing of the server's becomes part of a goal.
  `agents/opencode/`: an account's threads share one `opencode serve` (`server.rs`); a thread's
  `link.rs` stands in for the process other agents have.
  It runs on the server's own accounts too, each signed in to its providers from the clients. A
  thread's agent asks for the computer use driver's tools with `use_screen` and keeps them, as
  OpenCode sends every tool with every request; on a model with very long answers it has them from
  the start.
- `agent_accounts.rs`, `sign_in.rs`: the agents' accounts and signing them in.
- `handoff.rs`: what an agent is told of a thread that went on without it, and what a side chat
  is told of its thread when it doesn't go on from the thread's session.
- `actors.rs`: who took each action in a thread, and labelling the ones from before.
- `forks.rs`: what a fork shows of the threads it was forked from, read from them rather than copied, who
  takes it over once one of them is deleted, and where each turn ended in its agent's session.
- `store.rs`: SQLite. `sync.rs`: the change log and the copies of other servers' logs.
- `bot_memory.rs`: a bot's memory: every version of `MEMORY.md` and `memory/<topic>.md`, which
  the user can restore, what a session is told changed since its last turn, and the journal in
  `memory/journal/` of the turns of the agents it started, each written once.
- `history.rs`: what a client is sent of a thread: its last turns on opening, earlier pages as it
  scrolls, and tool calls with their long output and input cut to their start.
- `find.rs`: Find in Thread: messages by their index (`item_search`), and what else reads as text from
  `item_lines`, which triggers keep and `LINES` fills in for the items from before.
- `activity.rs`, `search.rs`, `pricing.rs`, `limits.rs`: the activity, message search, prices and
  the accounts' limits.
- `ask.rs`, `ask/`: "Ask AI": reading a question with the writer of `generate.rs`, which sees no
  threads, and finding what it is about in the messages, the titles and the highlights, the copies of
  other servers' too. `ask/index.rs` fills in its tables for what was there before.
- `stats.rs`: what the machine does, sampled every few seconds, for a server's dropdown.
- `git.rs`, `pull_requests.rs`, `github.rs`: git, pull requests and GitHub.
- `linear.rs`, `ricrac.rs`: Linear and Ricrac. `MOTILE_LINEAR_URL`, `MOTILE_RICRAC_URL` stand in
  for them.
- `ui.rs`, `ui_tools.rs`, `ui_lookups.rs`: the programs agents show, the tools they call, their
  photos and routes.
- `files.rs`, `media.rs`, `icons.rs`: files, media and project icons. `reply_files.rs` finds the
  files a reply names: where it says as it is written, by name in the projects once its turn ends.
- `shown_media.rs`: which media the threads show, which the sweep and the backup keep. SQL triggers
  note each item's in a table; the items from before it are filled in behind, and read until then.
- `project_search.rs`: Go to File and Search Project Contents: a thread's folder's files by name,
  and the lines of its files that have what was typed.
- `title.rs`, `drafts.rs`, `generate.rs`: titles, commit messages, pull request texts, branch names.
- `access.rs`, `backup.rs`, `gateway.rs`: the account, the S3 backup, the gateway. `backup/homes.rs` keeps
  the bots' home folders in the bucket, each file once. `gateway.rs`
  also writes `way.json` in the Gateway accounts' folder, with its port and the token local apps call
  `/claude` and `/codex` with; that token never reaches the MCP servers.
- `computer_use.rs`, `computer_use/`: Cua Driver, which lets the agents see and use the apps on the
  server's screen: its pinned release, the screen it uses on Linux, the macOS permissions it needs.
  `computer_use/bots.rs` is the bots': a screen of each one's own on Linux, the Mac's lent to one at
  a time, through the server's `/bot/cua-driver`.
- `terminal.rs`, `terminal/`: the threads' terminals: the user's login shell behind a pseudo-terminal,
  run by `alacritty_terminal` on the server, so a client is sent only the rows that changed.
- `screen.rs`, `screen/`: the server's screen for the clients. On a Mac, ScreenCaptureKit and
  VideoToolbox, and screenshots of the lock screen while it is locked; on Linux, its X11 screen.
  `MOTILE_SCREEN_STAND_IN` makes it a moving test picture.
- `voice.rs`: dictation for the clients: the server's models, the cloud providers it forwards to
  with the keys it keeps, and cleaning up a dictation with the writer of `generate.rs`.
- `dialogs.rs`, `dialogs/`, `hub/dialogs.rs`: the system dialogs on a Mac's screen, such as the
  keychain asking for a password, read from its windows, and the threads whose commands they hold
  up, which show them and whose agents are told. With Answer System Dialogs on, the driver runs
  unrestricted, the agents may answer them, and a thread shows one only after a minute open.
- `config.rs`, `relocate.rs`: the server's folder, `~/.motile` (`MOTILE_HOME`, `--data-dir`), with the
  projects in its `projects`, and moving a server's folder there from `~/.local/share/motile` and its
  projects from `~/projects`, with what names them: the database, the worktrees, the agents' sessions
  and settings, and the service.
- `platform.rs`, `platform/`: every call that differs between Unix and Windows: processes in a
  group (a job object on Windows) that stop together, finding programs, links (junctions on
  Windows), Git Bash, which runs `sh` scripts on Windows, and refusing a path on another machine.
  Nothing else calls `libc` or `windows-sys` for these. A process that may run for a while is started
  with its `command`, so that on a Mac it holds no pipe of another's open.
- `pacing.rs`, `setup.rs`, `service.rs`, `update.rs`.
- `tests/e2e.rs`: the server against `scripts/fake-agent` over real iroh connections.

### crates/core

A static library for the clients (`ffi.rs`: JSON commands in, JSON events out) and a Rust library
for tests. `api.rs` is the JSON the client and the core exchange.

- `core.rs`: one loop that owns all state.
- `link.rs`, `away.rs`, `sync.rs`, `backup.rs`: connections, coming back, carrying threads between
  servers, the backup.
- `cache.rs`, `outbox.rs`, `follow.rs`, `media.rs`, `log.rs`: the local copy, messages on their
  way, media and the client's log.
- `picks.rs`: what the user picked for a thread's next message, which carries it to the server.
- `changes.rs`: the changes of threads on their way to a server, which go one after another in each thread.
- `told.rs`: how the clients were last told each thread, so that a server that comes back tells only
  what differs.
- `read_ahead.rs`: the files the replies on screen name, read before their chips are tapped, so
  that one opens at once while its server is asked again.
- `alerts.rs`: the notification settings, how each alert shows, the badge, the widgets' work and
  the phone's push registration.
- `engaged.rs`, `usage.rs`, `activity.rs`, `limits.rs`, `gateway.rs`, `mcp_servers.rs`: the usage
  view and the gateway pages.
- `pull_request.rs`, `linear.rs`, `ricrac.rs`, `git.rs`, `browse.rs`, `skills.rs`, `snooze.rs`,
  `search.rs`, `markup.rs`, `server_stats.rs`: what those parts of the clients show.
- `core/skill_lists.rs`: the skills the composers offer, at once as last heard, kept in the cache, and
  asked for again behind the answer. A project not heard of yet offers those its account has elsewhere.
- `palette/`: what the command panel (⌘K) and the sidebar's search find, ranked: commands,
  chats, projects, settings and messages. `core/panel.rs` keeps its searches, and
  `project_search.rs` makes Go to File's and Search Project Contents' answers ready to show.
- `ask.rs`: "Ask AI" in the command panel, a page of it: what goes to the servers and what they found
  as its rows. `core/ask.rs` asks one server to read the question and all of them to look, those that
  are away through another's copies.
- `voice.rs`: the voice settings and the dictations, on this device or a server; `voice/polish.rs`
  the dictionaries and the fillers every engine's text goes through.
- `sign_ins.rs`: the sign-ins that stopped working, of the servers' and the gateway's accounts and its
  MCP servers, which the clients put a dot on the way to the settings for and list at their top.
- `goals.rs`: the goal a thread's agent works towards, as the line at the end of its transcript shows it.
- `highlights.rs`: the words of messages the user highlighted, or an agent with `highlight_for_user`:
  where the rows show them, what a selection in a row is of the message, and a thread's, for the panel's
  Highlights tab, a page at a time.
- `gallery.rs`, `media_list.rs`: a thread's images and videos, for the panel's Media tab, loaded a
  page at a time as it scrolls: at once from the cache, checked with the server behind.
- `server_links.rs`: the links between the account's servers and where the canvas places them.
  `server_groups.rs`: the groups the canvas makes of them, which share their links, and which
  member a thread started from a group goes to: the one running the fewest threads.
  `server_map/` is the canvas the links are drawn and changed on: a client passes the pointer in
  and paints the scene that comes back, as with `markup.rs`.
- `preferences.rs`: the settings alike on every device, the newest of each, which every server
  keeps a copy of. The clients say what they mean; the core follows the servers' order, voice and
  the turns' changes itself.
- `terminal.rs`: a thread's terminal a view shows, as `terminal` events with what changed of it.
- `screen.rs`: a watched server's screen: its state as `screen` events, its frames to the client's
  decoder by a way of their own (`motile_screen_frames`), not as JSON.
- `render/`: transcripts as rows ready to draw. `tool_parts.rs` is what an opened tool call shows,
  `shell.rs` finds the scripts inside a command and `ansi.rs` reads an output's colours. `render/openui/` runs the programs and resolves
  them into the trees the clients draw; `canvas/` lays out charts and drawings, `map.rs` the map's
  camera. The golden trees are `fixtures/openui` (`OPENUI_BLESS=1` rewrites them). After changing
  the types or the font, run `scripts/ui-types.sh` and `scripts/lucide-names.mjs`.
- `fixtures/frames`: the layout references CI holds the clients to. `scripts/compare-frames.sh`
  compares them; `--bless` takes the Mac's and iOS's frames after a layout change.
- `examples/drive.rs` drives the core from a terminal; `examples/seed.rs` makes the dev data.

### packages/apple (Swift: SwiftUI, with AppKit and UIKit for the transcript)

`MotileKit`, the Swift package both clients are made of. `Shared` is what both use, `Mac` and
`iOS` what only one does. A view that has to be AppKit on the Mac and UIKit on iOS has a twin in
each, named alike (`KitMac.swift`, `KitIOS.swift`).

- `Shared/Platform`: `Platform.swift` hides what the systems do differently. Sizes are written as
  on the Mac; `Platform.scale` enlarges them on iOS. `Symbol.swift` is the icons, from Lucide's
  font; a new one is a case with its character from lucide-static's `font/codepoints.json`.
- `Shared/Core`: `CoreBridge.swift` calls the core, `AppStore.swift` is the state the views show.
  `Arrivals.swift` is the order the core's events are applied in: each thread's, the lists' and the
  large answers' are decoded apart, so that a slow one never keeps another thread from showing.
- `Shared/Theme/Theme.swift`: the tokens. Every colour, text size, opacity, shadow and radius is
  one of them. A view lies on a `Surface`, and what it draws takes that surface's accent.
- `Shared/Views/UI`: the components every view is made of. Every line to type in on the Mac is a
  `LineField`, with `onReturn` and `onLineKey`.
- `Shared/Views/Transcript`: the transcript. `TranscriptView.swift` only keeps views for the rows
  on screen, `Rows.swift` prepares them off the main thread, `RowViews.swift` draws them.
- `Shared/Views/…`: `Sidebar`, `Composer`, `Thread`, `Panel`, `Settings`, `Usage`, `Markup`,
  `Onboarding`, `CommandPanel.swift`.
- `Mac/`, `iOS/`: each client's layout, and `DemoDriver.swift`, `DemoDriverIOS.swift`.

### apps/android (Kotlin, Jetpack Compose)

The iOS app in Kotlin, from Android 10. Run `./gradlew` from `apps/android` with a JDK 21.
Package `app.motile`, application `app.motile.motile`. It does what the iOS app does, but looks like
Android where the systems differ: a sheet's bar is Android's top app bar (the title at the start, no
close button), and a list's rows are tiles of their own with no lines between them.

- `core/`: the core's JNI crate. `scripts/build-core.sh` builds it; Gradle runs it before every
  build, and `-Pmotile.skipCore` keeps the last one.
- `app/src/main/java/app/motile/`: `core/` is `Shared/Core`, `theme/` is `Theme.swift`,
  `platform/` is `Platform.swift` and `Symbol.swift`, `ui/` is the component kit, and the other
  folders are the views of the same names. `layout/` lays out phone and tablet.
- `app/src/test` tests the models, `gestures/` uses the client with fingers.
- `scripts/release.sh` builds the signed APK.

### apps/macos and apps/ios

- `apps/macos`: the Mac app's executable, `scripts/build-app.sh` and `scripts/ci-demo.sh`.
- `apps/ios`: the Xcode project, for iOS 18 and later. `scripts/build-core.sh`, `MotileUITests`,
  `scripts/testflight.sh`.

### apps/gpui (Rust: GPUI with GPUI Kit)

The Mac app in Rust, the client on Linux and Windows. A Cargo workspace of its own: run `cargo`
from `apps/gpui`. `scripts/package.sh` builds what a release carries.

GPUI, GPUI Kit's base and wgpu carry patches of ours in `patches/`. `scripts/patch-crates.sh`
unpacks them into the repo's `build/patched`; run it before `cargo`. To change a patch, edit its
crate there, then run `scripts/patch-crates.sh --save`.

- `bridge.rs`: runs the core, `arrivals.rs` orders its events as `Arrivals.swift` does. `store/` is
  the state the views show, as `AppStore.swift` is.
- `root.rs`, `main_view.rs`, `app_menu.rs`, `keyboard.rs`: the window, its layout, the menus and
  the keys.
- `theme.rs`: `Theme.swift` in Rust. `ui/`: the component library.
- `transcript/`, `composer/`, `sidebar/`, `thread/`, `panel/`, `settings/`, `media/`: the views.
- `scripts/dev-app.sh`, `scripts/shot.sh`, `scripts/do.sh`: its dev app on the Mac's dev stack;
  `--mac` opens the Mac's beside it.

## General Rules:

- Keep it simple. Do not overcomplicate things.
- The UI must never stall. Nothing slow runs on the main thread: parsing, highlighting, decoding
  and text layout preparation happen in the core or on a background queue, and the transcript
  only ever builds what is on screen. If a change touches how the transcript builds, lays out
  or scrolls its rows, run the macOS workflow and read the stall numbers in `checks.txt`.
- The auth server is security-critical. The sign-in code is only ever sent to `motile://auth` or
  to the web app's callback, works once, and only with the secret that started the sign-in. A
  code sent to the web app only opens a session and never links a device. Codes and tokens are
  stored hashed. Anything that changes this needs a test in `apps/auth/src/e2e`.
- A server runs agents with full access to its machine. It must only ever accept devices of its
  own account.
- A machine that runs agents is a server, in the code and in what the user reads. The auth server
  is always called the auth server.
- Rendering logic belongs in `crates/core`, not in a client, so that every client gets it.
- The marketing site's demo (`apps/marketing/src/components/demo`) shows the Mac app as it is.
  When a change alters anything it shows, update the demo in the same change.
- The Mac app, the iOS app, the GPUI app and the Android app do the same things. What one gets, the
  others get in the same change. What the two Apple clients do is written once, in
  `packages/apple/Sources/MotileKit/Shared`; the GPUI app writes it again in Rust as the Mac app
  does it, and the Android app in Kotlin as the iOS app does it.
- A button, a menu, a spinner, a chip or a field in the clients comes from
  `packages/apple/Sources/MotileKit/Shared/Views/UI`, `apps/gpui/src/ui` in the GPUI app, or
  `apps/android/app/src/main/java/app/motile/ui` in the Android app. Its
  size is a `ControlSize`, never a number, and nothing is smaller than `.small`. A view does not
  style a control by hand; what is missing is added to the component. A button inside something is
  as far from its top and bottom as from its side. A button that waits is `pending`: it shows the
  spinner, or turns its arrow if its symbol `turns`, and a spinner is never followed by "…".
- A gap between things of a kind side by side (a grid's cells, a chart's bars, segments, rows) is
  only drawn. What each one hovers, clicks and taps on grows to meet its neighbours', so the pointer
  never falls through between them.
- Every client capitalises alike. Title Case for what is pressed or names a place: menu items (the
  menu bar's, a right click's, a hold's, a pull-down's), buttons, command panel items, shortcut
  names, and sheet, page, tab, section and alert titles ("New Group Chat", "Search in Thread",
  "Close the Terminal?"). Sentence case for what is read: descriptions, captions, placeholders,
  tooltips, an alert's message, a toggle's or a checkbox's label, status, empty states and a heading
  that tells the user what to do ("Run this on your server"). A dot between parts (" · ") is a full
  stop: what follows it starts with a capital ("Memory saved · New session"), unless it is a name or
  a path. Title Case capitalises every word but articles, coordinating conjunctions and prepositions
  of four letters or fewer that are not first or last ("Turn into Project", "Move to Server"). No
  menu item or command panel item ends in "…".
- What lights under the pointer lights the same under a finger, the moment the finger lands, in a
  list or a scroll view too, never only as it lifts. On Apple it comes with `lightsAtOnce` in a
  button style, on Android with `pressesAtOnce`. Never build a pressable thing that skips them.
- Do not leave paragraphs of comments on top of the code. You should try to avoid them as much
  as possible with understandable function names and code. If they are necessary even then, make
  them concise. Remove such comments when you come by them in the codebase. Comments should
  always move with code, not be left behind.
- Use guard statement patterns in any code you write.
- Do not edit generated code: `Cargo.lock`, `pnpm-lock.yaml`, `apps/web/src/routeTree.gen.ts`,
  what `pnpm tokens` writes (`tokens.css`, `theme.css`, `Tokens.swift`, `apps/gpui/src/tokens.rs`,
  `Tokens.kt`, `res/values*/tokens.xml`, `map-style-*.json` and their copies), what
  `scripts/ui-types.sh` writes (`UiNodes.swift`, `UiNodes.kt`) and what `scripts/lucide-names.mjs`
  writes (`crates/core/src/render/openui/tree/lucide.rs`). The shadcn components in
  `src/components/ui` are ours once added. Never edit an applied migration; add a new one.
- Do not write useless tests; tests should cover input/output behaviour.
- What we take from another project keeps its licence beside it.
- Reinvent the wheel but do not reinvent the car. If you are solving a simple problem do not
  introduce a library. If you are solving a complex but common problem, there is likely a
  modern library for it, if so, use it.
- Do not start editing code in response to a question. We'll tell you when to edit code.
- Do not open a dev app or a simulator unless we ask for it or it's necessary for your work.
- The app's screenshots and videos you show us should be in dark mode unless we say otherwise.
- If we are missing a glaring issue when we ask you to do something, do not hesitate to
  point it out.
- Never commit or push code unless explicitly asked to do so.
- Never make a PR unless explicitly asked to do so.
- Do not insert yourself into our code, commits or PRs in any way. Our codebase is not your
  ad space.
- When a deploy changes required env vars, deploy the code first and change the variables
  after. Unbind restarts the running pod on every variable change.
- Do not slow the machine to a crawl; other sessions work on it too. Before a dev app, a simulator
  or a big build, check what runs and how much memory is free (`memory_pressure`,
  `xcrun simctl list devices booted`, `pgrep -fl build/dev`), and wait if there is no headroom.
  Use one simulator or emulator at a time.
- Leave nothing running when your work is done. Before you end, stop what you started: the dev apps
  (`scripts/dev-app.sh --stop`), simulators and emulators, dev servers (`pnpm dev`, `vite`,
  `cargo run`), the Gradle daemons after an Android build (`./gradlew --stop` in `apps/android`), and
  OrbStack (`orb stop`) if you started it and `docker ps -q` lists nothing. In a worktree, first
  remove its Postgres with its network and its volume, which `scripts/check.sh` keeps for its next
  run: `docker compose down -v`. In the main checkout leave out `-v`, as its volume may hold the
  user's own data. A command killed before it ends, as a timed out background command is, skips its
  cleanup, so check after one with `docker compose ps` and `pgrep -fl "$PWD"`.
- Before every push, run `scripts/check.sh` and push only once it passes. It runs what CI runs on
  what the branch changed, however small the change. Never decide a test can't be affected: the
  GPUI app and the Android app have tests of their own that `cargo test --workspace` doesn't reach.
- A change to a value a test pins (a size, a gap, a count, a string) updates that test in the same
  change. Search the tests for the old value before you push.
- A change must not break CI: the checks, the e2e tests, the iOS UI tests and the Mac app's demo
  (`DemoDriver.swift`). When a change touches what one of them does, update it in the same change
  and run it: `apps/macos/scripts/build-app.sh`, then `apps/macos/scripts/ci-demo.sh`, then read
  `screenshots/checks.txt`. A push to `main` with a red workflow blocks the release.

## Development

Needs Rust stable, Docker (for Postgres), and Node 24 with pnpm. The Mac and iOS apps need Xcode 26
or later, the iOS app also `rustup target add aarch64-apple-ios aarch64-apple-ios-sim`. The
Android app needs a JDK 21, the Android SDK with platform 37, the NDK, an emulator image,
`cargo install cargo-ndk` and `rustup target add aarch64-linux-android x86_64-linux-android`.

    orb start                                   # OrbStack on a Mac, which `docker` doesn't start
    docker compose up -d                        # Postgres on localhost:5435
    cargo run -p motile-auth                    # with the variables from .env.example exported
    pnpm install
    pnpm --filter motile-marketing dev          # the marketing site on localhost:4321
    pnpm --filter motile-web dev                # the web app on localhost:3001
    cargo run -p motile-server -- run           # a server, once linked with `motile setup <token>`
    cargo run -p motile-core --example drive    # the core, driven from a terminal
    apps/macos/scripts/build-app.sh --open      # the Mac app, to sign in with Google
    open apps/ios/Motile.xcodeproj              # the iOS app, to run on a device from Xcode

Checks: `scripts/check.sh` runs what CI runs on what the branch changed against `main`, committed or
not: fmt, clippy and the tests of the Rust workspace and of the GPUI app, the Android app's lint,
tests and build, the Apple kit's tests and the web projects' lint, typecheck and build. `--all` runs
everything. It takes minutes, so run it in the background. `cargo test` needs the compose Postgres,
which it starts. With `cargo-nextest` installed it runs the tests with it, every test binary at once.

Each worktree has a compose Postgres of its own. `scripts/check.sh` starts this tree's on a free port
and removes it again, all but its volume, so several trees' checks run at once; sharing one would not
do, as a test's database is named after the test. `docker compose up -d` puts it on 5435, for the
auth server by hand.
On a Mac, Docker is OrbStack, and a `docker` command doesn't start it: run `orb start` before either.

    scripts/check.sh                 # before every push
    scripts/compare-frames.sh        # after changing how a client lays out a program

The `Release` workflow runs the demo on every push to `main` that touches the client or the server:

    gh run watch                                      # then
    gh run download --name screenshots

### The dev apps

When we ask to see a UI change, or a layout change can't be judged from the code, use the dev
app. A change to a view both clients share is then looked at in both.

    # from apps/macos
    scripts/dev-app.sh             # builds what changed and opens the client
    scripts/dev-app.sh --stop      # stops everything
    scripts/shot.sh shot.png       # a picture of its window, two pixels per point on Retina
    scripts/click.sh 85 330        # a click, in points from the window's top left corner

    # from apps/ios, in the simulator; works with the Mac's screen locked
    scripts/dev-app.sh                      # builds what changed and opens the client
    scripts/shot.sh shot.png                # a picture of its screen
    scripts/do.sh "sidebar open"            # has the client do something; the steps are in DemoDriverIOS.swift
    scripts/do.sh "type run greet.py" send
    scripts/do.sh "slide Tip 1" "press Alex"  # drags a program's slider, presses its button
    scripts/ui-test.sh                      # the tests that swipe and tap (MotileUITests)
    MOTILE_SIM="iPad Pro 13-inch (M5)" scripts/dev-app.sh    # another simulator

    # from apps/android, in the emulator, which has no window; works with the Mac's screen locked
    scripts/dev-app.sh                      # builds what changed and opens the client
    scripts/shot.sh shot.png                # a picture of its screen
    scripts/do.sh "sidebar open"            # has the client do something; the steps are in DemoDriver.kt
    scripts/do.sh "slide Tip 1" "press Alex"  # drags a program's slider, presses its button
    scripts/ui-test.sh                      # the tests that swipe and tap (GestureTests.kt)
    scripts/check.sh [path]                 # compiles the Kotlin and lists its errors
    MOTILE_AVD=tablet scripts/dev-app.sh    # another emulator, made the first time

Both are signed in as `demo@motile.app` on a local auth server with the dev login. Their server,
`studio`, runs `scripts/fake-agent` and starts with a project and three finished threads. It all
lives in `apps/macos/build/dev`, with its ports in `build/dev/ports`. Other trees run their own
dev apps at the same time: never pick ports by hand, delete another tree's port claims, or stop a
process that isn't in your tree's `build/dev`. On the Mac, type with `osascript` and address the
client by the pid in `build/dev/app.pid`. Judge speed with `scripts/ci-demo.sh`, not the dev app.

### The fake agent

`scripts/fake-agent` stands in for Claude Code, Codex and Antigravity in the tests, the demo and
the dev clients. It replays the recorded output in `fixtures/` or makes up a turn, depending on the
prompt. As Antigravity (`acp`) it only looks around and answers, but for "run greet.py",
"which color" and "look over greet.py until I write":

| Prompt | What it does |
| --- | --- |
| "watch the deploy" | Stays after its turn, as Claude Code does while it monitors, and starts agents meanwhile when asked "ask agents in the background" |
| "run greet.py" | Under supervised access, asks before each tool call |
| "think it over" | Thinks in Markdown between its steps: a line with code, then a list, a link and a code block (Claude Code) |
| "show the screenshot" | Makes an image, reads it (the Read row shows it when opened) and shows it |
| "highlight the version" | Highlights what its reply will start with, "All three services run 1.4.2 now…", with `highlight_for_user`, then ends with that reply |
| "highlight the plan" | Highlights all of a long reply: paragraphs, a list, code and a quote (Claude Code) |
| "highlight it" | Says when the staging database runs out of space, then highlights that (Claude Code) |
| "highlight with {…}" | Says "It is up. It is up, and done.", calls `highlight_for_user` with that JSON and ends with what it answers (Claude Code) |
| "send the screenshot along the way" | Makes an image, sends it with `send_to_user`, runs the tests and ends with a short reply |
| "send a form along the way" | Sends a program with a form with `send_to_user`, checks a patch of it with `check_ui` and says whether it fits (Claude Code) |
| "show the logo" | Writes an SVG and shows it |
| "point at the files" | Writes `lib/greeting.py`, `cd`s into a style guide outside its folder, and answers with links to them and their lines, paths in code, a bare file name found by searching, a path of no file and a link that opens nothing, which show as file chips and text |
| "try every tool" | Writes a file with a heredoc, runs scripts inside commands, fails a command, reads a file, asks an MCP server and prints a long log in colours, for what an opened tool call shows (Claude Code) |
| "watch the tests" | Runs a command that prints a test every tenth of a second, `FAKE_AGENT_PRINTS` of them, and fails (Codex) |
| "show the icons" | Writes three 24-point SVG icons drawn in `currentColor`, a black one and a white one, and shows them on lines of their own |
| "show the recording" | Shows a video with its preview image |
| "send the report" | Sends a file to download |
| "resolve the package" | Runs `swift package resolve`, which opens a keychain dialog on the stand-in screen and waits until a click on its buttons closes it; says whether it was told of the dialog; allowed to answer dialogs, runs it in the background, denies the dialog and resolves with a token instead (Claude Code) |
| "use the calculator" | Works out 12 × 7 in Calculator through the computer use driver's tools, one of which shows a screenshot (Claude Code) |
| "greet by name" | Really changes files in its folder |
| "open and merge the pull request" | Renames its branch, commits, pushes, opens the pull request with `gh` without printing its link, merges it and leaves its folder detached on `main`, each a real command |
| "ask two agents" (Claude Code), "ask an agent" (Codex) | Starts agents that say what they do and report |
| "ask another account" | Starts Codex through `start_agent` to look over greet.py and waits for it (Claude Code) |
| "ask agents in the background" | Starts Codex and Claude Code through `start_agent` and ends; told one finished, says what it found (Claude Code) |
| "ask another server" | Lists the servers with `list_servers`, starts an agent on the first one its server links to that looks over greet.py, waits for it and says what it found (Claude Code) |
| "list the other server's projects" | Lists the projects of the first other server (Claude Code) |
| "ask an unlinked server" | Lists the projects of the first server its server doesn't link to, which asks the user to link them first (Claude Code) |
| "move to the other server" | Asks to move its thread to the first other server with `move_thread`, and ends; "slowly" has it run the tests for a while first (Claude Code) |
| "ask three agents" | Starts three agents through `start_agent`, the last of which fails (Claude Code) |
| "ask sixty agents" | Starts fifty-four agents that say hello and six that look over greet.py slowly, through `start_agent` (Claude Code) |
| "ask a supervised agent" | Starts a supervised agent that runs greet.py, which waits for the user's approval (Claude Code) |
| "ask a pinned agent" | Starts two agents that look over greet.py slowly, one pinned to one of the gateway's Claude Code accounts and one the gateway places, through `start_agent` (Claude Code) |
| "ask an agent which color" | Starts an agent that asks which color; told it asks, answers blue through `answer_agent` (Claude Code) |
| "ask an agent to change the settings" | Starts an agent that asks before it edits `.claude/settings.json` under any access; told it waits, allows it through `approve_agent` (Claude Code) |
| "ask a background agent" | Starts an agent in the background and ends its turn while it works; once the agent reports, wakes by itself and says what it found (Claude Code) |
| "look over" | Reads greet.py and runs the tests, a step every `FAKE_AGENT_CHILD_STEP` seconds, and says what it would change |
| A side chat's first turn (`/side <question>`) | Reads its main thread with `read_thread` and answers about it without going on with its task (Claude Code) |
| A message that links to a thread (`@`, or Add to chat on a side chat) | Reads the thread with `read_thread` and says what it will do (Claude Code) |
| A message that names a bot (`@`), to a thread or a bot | Asks it with `ask_bot` when the message starts with "ask", and reads its chat with `read_thread` otherwise; told its reply, says it (Claude Code) |
| "link a thread" | Lists the threads with `list_threads` and answers with the link of the first resting one, which shows as its chip (Claude Code) |
| "link a message" | Reads the oldest resting one of the last five threads with `read_thread` and answers with a link to what the user asked in it and one that quotes its last reply, which show as chips that bring them into sight (Claude Code) |
| "leave an agent working" | Starts an agent in the background that works until the process is stopped (Claude Code) |
| "go on with the agent" | In a process of its own, starts that agent again with `SendMessage` and waits for its report (Claude Code) |
| "run the workflow" | Runs a workflow of two phases, whose last agent fails (Claude Code) |
| "wait for more" | Sent now while it writes, waits for the next message sent now, which stops it before its answer, so it is never repeated (Claude Code) |
| "look over greet.py until I write" | Looks over greet.py and ends its turn only once told "too late" (Codex), or anything (Antigravity) |
| "look over greet.py until I stop you" | Looks over greet.py until it is stopped, and only then answers what it was sent, as if it had finished just before (Antigravity) |
| "after a while" | Takes a second before it says anything, until when it can't take another message (Antigravity) |
| "never answer" | Finishes its reply and never answers the prompt, as `agy` sometimes does, which ends the turn once it was quiet for ten seconds (Antigravity) |
| "too late" | Sent while it works, is refused once the turn ends, as a steer that comes as the turn ends is (Codex, Antigravity) |
| "which color" | Asks the user a question |
| "$goal <text>" | Sets the goal and works towards it: a check finds a test that fails, which it fixes, and the next finds the goal met. With "never" in the goal the check finds that it can't be met, and with "until I stop you" it goes on, a step every `FAKE_AGENT_CHILD_STEP` seconds (Claude Code) |
| "$compact", "/compact" | Compacts its context in a turn of its own, as Claude Code and Codex do |
| "compact along the way" | Compacts twice in its turn, the first time at the second try, each for two steps of `FAKE_AGENT_CHILD_STEP` seconds (Claude Code) |
| "compact until I write" | Compacts until a message sent now cuts it off (Claude Code) |
| "ask a few questions" | Asks three questions at once, one with a recommended option and one that takes several (Claude Code) |
| "plan the hello" | Presents a plan to approve |
| "hit the limit" | Is stopped by the usage limit, which resets `FAKE_AGENT_RESET` seconds later |
| "lose the sign-in" | Fails as its sign-in expired, and so does every turn after until the agent signs in again; `login --device-auth` signs Codex in as `codex login --device-auth` does |
| "agents hit the limit" | Is stopped by the usage limit while two agents it started work, which it stops after the turn (Claude Code) |
| "lose the model that writes" | Refuses to write the thread's title with any model it is told to, so its default writes it |
| Asked in the command panel (Ask AI) | Looks for the question's words: threads with them, messages for "message", quotes for "what did … say" or "quote", highlights for "highlight", or the settings for "where do I …"; "slowly" has it take `FAKE_AGENT_ASK_DELAY` seconds, and "fail to answer" fails (as the writer, Claude Code) |
| "crash before taking this" | Exits before it takes the prompt (Claude Code); in a group chat, "Scout, crash before taking this" only Scout's does |
| "show the ui <name>" | Shows the program `fixtures/openui/<name>.oui`, streamed |
| "show the dashboard" | Shows a program that reads `git_log` and `usage` with `Query` |
| "ask with a form" | Shows a form that sends its values with `@ToAssistant`; told them, says what they are |
| "show a broken ui" | Shows a program with an unknown component and a missing prop; told its errors, replies with a patch that fixes them (Claude Code) |
| "$ship-it", "$review" | Says it followed the skill: the project's in `.claude/skills` (`.agents/skills` for Codex), a bot's in its home's, or one it makes up |
| A bot's hidden first turn | Greets the user as the bot and asks what it should do |
| "remember …" (a bot) | Adds the line to the bot's `MEMORY.md` |
| "you are for …" (a bot) | Sets the bot's description with `update_bot` and rewrites its `AGENTS.md` |
| "fill your context" (a bot) | Answers with its context nearly full, which has the server save its memory and start a new session |
| "… every morning at 9" (a bot) | Makes the routine "Check the deploys", daily at 9:00, with `create_routine` |
| "watch the deploy" (a bot) | Stays after its turn while it monitors, then wakes by itself and says the deploy finished |
| "work for a while" (a bot) | Takes two seconds before it answers, so that a routine falls due behind it |
| "ask a background agent" (a bot) | Starts an agent in the background and ends its turn; once the agent reports, wakes by itself with no message of the user's, runs a command and says what it found; "and check again" has it start another agent first |
| "ask an agent", "ask another server" (a bot) | Starts an agent that looks over the deploys, on the first server its server controls for "another server", and waits for what it found |
| "highlight the version" (a bot) | Highlights which version is out with `highlight_for_user` in its answer; in a group chat Scout does |
| "make a page", "make a diagram page", "make a heatmap page", "make a shopping page", "make a long page" (a bot) | Saves a page with `save_page`: "CI health" (a card with a chart and a table), "Release pipeline" (a `Diagram`), "Activity" (a `Heatmap`), "Random shopping list" (`fixtures/openui/shopping-list.oui`), "Changelog" (120 cards, to scroll) |
| "make a broken page" (a bot) | Saves a page whose program Motile can't draw, is told why, and saves it again fixed |
| "list the hardware" (a bot) | Answers with prose around a program of a table of links, badges and prices; in a group chat Scout does, and the others say the total looks right |
| "compare the options" (a bot) | Answers with a heading, a table, code, a program of two pictures and prose, as one reply |
| "look into it" (a bot) | Says what it does between reading its `AGENTS.md` and running a command, then answers, all of it under the fold of what it did; "slowly" has it wait a few seconds before the command |
| "check the services one by one" (a bot) | Checks three services in calls that take a few steps of `FAKE_AGENT_CHILD_STEP` seconds, with words in between, for its working line to open onto; "then fail" ends it on an error |
| "how the deploys are going" (a bot) | Says all three deploys went out fine |
| "where are your instructions" (a bot) | Answers with links to its `AGENTS.md` and `MEMORY.md`, which show as file chips; in a group chat each member links its own `AGENTS.md` |
| "look it up" (a bot) | Reads its `AGENTS.md`, then answers in one line, under the fold of what it did |
| "write it out" (a bot) | Reads its `AGENTS.md`, then answers at length with a quote, lists and code, under the fold of what it did |
| "show the ui <name>" (a bot) | Answers with the program `fixtures/openui/<name>.oui` |
| "delete the page" (a bot) | Deletes the page changed longest ago with `delete_page` |
| "use the screen" (a bot) | Clicks through the computer use driver and says what the screen said; "for a while" keeps it on three seconds longer |
| A routine's run (a bot) | Calls `nothing_new` when the routine's prompt says "nothing", fails when it says "fail", updates the "CI health" page when it says "page", runs greet.py when it says "greet.py" (asking first under supervised access), tails the deploy log for a few seconds when it says "deploy log", and otherwise reports that the deploys went out fine |
| Anything else (a bot) | Answers with a short reply; "which color" asks as above |
| A member's turn in a group chat (a bot) | Answers in one line that names it, "Scout here: …"; "at length", in a few lines |
| "look it up" (a group chat's member) | Reads its `AGENTS.md`, then answers in one line that names it, so that its turn folds |
| "hand over" (a group chat's member, from the user) | @mentions the first other member, who answers after it; "slowly" has both read their `AGENTS.md` first, the other for a few seconds |
| "show a broken ui" (a group chat's member) | Scout shows a program with errors and, told of them, a patch that fixes them |
| "only <another member>" (a group chat's member) | Calls `nothing_new`, which the chat leaves out |

As `claude auth login` and `agy login` it takes any code without "wrong" in it. Without `--no-browser`,
`agy login` waits for Google's page to come back to it instead: paste the address in the link's
`redirect_uri` with `?code=any&state=` and the link's `state`.

`scripts/fake-opencode` stands in for `opencode`: its server, with sessions, approvals, subagents
that work in the background, compaction, skills and sign-ins. It knows "run greet.py", "which color",
"ask an agent", "look over", "link a thread", "hit the limit", "lose the sign-in",
"show the ui <name>", and some of its own. Signed in to OpenRouter, it lists 400 models, to try the
pickers with:

| Prompt | What it does |
| --- | --- |
| "work slowly" | Runs `sleep 4`, and `sleep 60` with "for long" |
| "ask an agent that runs greet.py" | The subagent asks first under supervised access; "slowly" has it take its time |
| "ask two agents that run greet.py" | Both ask first under supervised access, after the turn has ended |
| "ask an agent that runs two commands" | Both of its calls ask at once under supervised access, and refusing one refuses the other; it goes on for three seconds |
| "go on with the agent" | Has the subagent it started last run greet.py |
| "name your thread <title>" | A subagent names it with the thread's motile tools |
| "say your environment" | Prints its shell's environment, which must hold no secret of the server's |
| "hit the free limit" | Is stopped by the free models' limit, which refuses every later turn of the session too, and none of a new one |
| "use the calculator" | Clicks through the computer use driver and says what the screen said, asking for its tools with `use_screen` first when it hasn't them |
| "lose the stream" | Cuts the server's events and goes on meanwhile; "and the session" has its session deleted meanwhile, and "and the log" has its log end early |
| "crash" | The server exits, with every session it runs; "once told" has it wait for another message, which it doesn't read |

Other stand-ins in the dev apps: `scripts/fake-gh` for `gh` (its pull requests in
`build/dev/github.json`, which you can edit), `scripts/fake-s3` for S3 (endpoint
`http://127.0.0.1:<S3_PORT>`), `scripts/fake-linear` and `scripts/fake-ricrac` for Linear and
Ricrac (`MOTILE_DEV_LINEAR=real` or `MOTILE_DEV_RICRAC=real` after a `--stop` uses the real ones),
`scripts/fake-cua-driver` for Cua Driver, the computer use driver (`MOTILE_DEV_CUA=real` the real one),
the fake agent for Antigravity (`MOTILE_DEV_ANTIGRAVITY=real` the real `agy`, signed in to `~/.gemini`),
`scripts/fake-opencode` for OpenCode (`MOTILE_DEV_OPENCODE=real` the real one, with your sign-ins),
a moving picture for the server's screen in `build/dev/screen`, which locks while a `locked` file is
there, is the agents' empty screen while an `empty` file is, shows a system dialog saying what a
`dialog` file holds while it is there, and writes the input it gets to
`input.jsonl` (`MOTILE_DEV_SCREEN=real` shows the Mac's own), the macOS permissions in
`build/dev/permissions.json`, as `{"accessibility": false, "screen_recording": true,
"full_disk_access": false}`, all granted without it,
and `scripts/fake-upstream` for Anthropic, OpenAI and two MCP servers behind the dev gateway. Each
refuses a code or key with "wrong" in it.

## Releasing and deploying

Every push to `main` that touches the server, the auth server, the gateway, the Mac app, the GPUI
app or the Android app is a release: the `Release` workflow publishes everything as a GitHub
release. Its version is the first two numbers of `version` in `Cargo.toml` and the commit count as
the third (`scripts/release-version.sh`), so set `version` only to change the first two. The Mac
app is signed and notarized with the `APPLE_*` secrets, and carries the Developer ID profile in
`MACOS_PROVISIONING_PROFILE`, which lets a bot's alert show as a message from the bot; the
gateway's image, `ghcr.io/motileapp/motile-gateway`, is built from `apps/gateway/Dockerfile` once
the release exists.

The Android app is signed with the key in the `ANDROID_KEYSTORE`, `ANDROID_KEYSTORE_PASSWORD` and
`ANDROID_KEY_ALIAS` secrets. Every release must be signed with that one key, or installed clients
can't update. Without the secrets, a release carries no Android app.

Every push to `main` that touches the iOS app uploads it to TestFlight
(`apps/ios/scripts/testflight.sh`). Its signing certificate and profile, in the `IOS_*` secrets,
expire on 2027-10-04.

Unbind builds the `Marketing`, `Web` and `Auth` services from `main` and deploys them on every
push that touches their files.

## Commit Messages

Commit messages start with the part of the system they touched, followed by a short imperative
sentence describing the change:

    auth: Refuse a sign-in code that was started by another client
    macos: Show the server's round-trip time in the sidebar
    server | core | macos: Stream replies in finished blocks

The parts are the folders in `apps`, `crates` and `packages`: `auth`, `marketing`, `web`, `server`,
`macos`, `ios`, `android`, `apple`, `gpui`, `gateway`, `core`, `openui` and `protocol`. Use `ci` for the workflows and `docs` for README.md and AGENTS.md.

The title should be concise. Description should explain the work in more detail (only if
required) while still being concise. Use simple language, do not try to sound smart.
