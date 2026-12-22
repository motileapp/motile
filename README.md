# Motile

The command center for coding agents. [Claude Code](https://docs.claude.com/en/docs/claude-code/overview), Codex, Antigravity and [OpenCode](https://opencode.ai) run on machines you own; a native client drives them from wherever you are. Open source, under the MIT license.

![A thread in Motile](docs/screenshots/thread.png)

| | |
| --- | --- |
| ![Starting a thread](docs/screenshots/new-thread.png) | ![An agent at work](docs/screenshots/working.png) |
| ![A turn waiting for approval](docs/screenshots/approval.png) | ![Dark mode, with a thread marked done](docs/screenshots/done-dark.png) |

- **Your machines do the work.** The Motile server is a small program that runs the agents on a Mac, a Linux machine or a Windows PC and keeps the threads there. A turn keeps running when you close the client.
- **No ports to open.** The client connects straight to your server over [iroh](https://www.iroh.computer), encrypted end to end. It works behind a home router, and falls back to a relay when a direct path isn't possible.
- **Opens where you left off.** The client keeps a local copy of every thread and shows it before it has connected to anything.
- **Built not to stall.** Long threads, long replies and big code blocks stay smooth: only the rows on screen exist, and parsing and highlighting happen off the main thread.

These are its programs:

| Program | Where it runs | What it does |
| --- | --- | --- |
| Motile.app (`apps/macos`) | Your Mac | The interface |
| Motile for iOS (`apps/ios`) | Your iPhone and iPad | The interface. In TestFlight for now |
| Motile for Android (`apps/android`) | Your Android phone and tablet | The interface |
| `motile` (`apps/server`) | Your Macs, Linux machines and Windows PCs | Runs the agents, stores the threads, serves your clients |
| Auth server (`apps/auth`) | auth.motile.app | Signs you in and records which devices are yours. It never sees a thread |
| Web app (`apps/web`) | [app.motile.app](https://app.motile.app) | Lists your servers and clients, adds a server, removes a device |
| Marketing site (`apps/marketing`) | [motile.app](https://motile.app) | The landing page, the download and the installer |

The clients share the Rust core they are all built on (`crates/core`).

## Getting started

### 1. Install the client

Download **Motile.zip** from [motile.app](https://motile.app) or the [latest release](https://github.com/motileapp/motile/releases/latest), unzip it and move Motile to Applications. It needs an Apple silicon Mac with macOS 14 or later. The client is signed and notarized, and updates itself from then on.

On Android (10 or later), download **Motile-android.apk** from the [latest release](https://github.com/motileapp/motile/releases/latest) and open it; Android asks to let your browser install it. The client updates itself from then on.

### 2. Sign in

Open the client and sign in with Google. This links the Mac to your account.

### 3. Add a server

With no server yet, the client shows one command. Run it on the Linux machine or the Mac where the agents should work:

```sh
curl -fsSL https://motile.app/i | sh -s -- <code>
```

The installer:

1. Downloads the `motile` binary to `~/.local/bin`, where the server updates itself without a password (`/usr/local/bin` when root installs it on Linux).
2. Installs what the server runs that is missing: Git, Claude Code, Codex, Antigravity, OpenCode and GitHub's CLI. It lists them all chosen, so Enter installs everything; `--yes` or a run without a terminal installs them without asking. Sign in to each once afterwards (`claude`, `codex login`, `agy acp --login`, `opencode auth login`, `gh auth login`).
3. Links the machine to your account with the code in the command.
4. Installs and starts a service that survives reboots and crashes. On Linux it is `motile.service`, a systemd user unit of the user who ran the installer, with that user's sign-ins, so each user of a machine can run their own server. Lingering (`loginctl enable-linger`) starts it at boot and keeps it running after they log out; turning it on needs `sudo` once, or an administrator. Root's server is a system unit. On a Mac it is `app.motile.server`, a launchd agent in that user's desktop session, so the agents can use the Keychain, the simulators and code signing.

The server appears in the client a moment later. The code works for one machine, for 15 minutes, and the client counts them down; **Thread → Add a Server…** gives you a new command for the next machine, and so does [app.motile.app](https://app.motile.app).

When the server runs as root on Linux, the service sets `IS_SANDBOX=1`. Claude Code refuses full access as root without it.

A Mac starts the service when you log in. For it to come back from a reboot on its own, turn on automatic login in System Settings → Users & Groups, and set the Mac to never sleep.

On the server, `motile status` shows its account, agents and service, `motile logs` follows its log, and `motile uninstall` removes the service. A Linux server installed before each user had their own unit moves to one when it updates, if `sudo` needs no password there, or when the install command is run again.

## Using it

- **Projects** are folders on a server. Add one from the top bar or the new thread screen; every thread works in a project. A project is shown with the favicon, icon or logo found in its folder, and you can choose another image from that folder, on the new thread screen or in Settings.
- **Threads** are listed in one sidebar across all projects and servers, each with its project and what it is doing. A thread gets a title generated from its first message. The search field narrows the list by title or project.
- **Replies** arrive a finished paragraph, list item or line of code at a time. Tool calls that follow one another are one row, such as "Read 3 files and ran 2 commands", which opens into them. Once a turn has ended, what led to its last message folds behind a row like "Worked for 42s"; click it to see everything the agent did.
- **Mark done** puts a thread away in the Done list at the bottom of the sidebar; **Mark undone** brings it back, and so does sending a message in it. Hover a thread for the button, or press `⇧⌘D`.
- **Models**: the model menu lists what the server's agents can run, under each of their accounts. Picking a model picks the agent and the account. A thread can switch to another model, account or agent once its agent has finished; where its session isn't kept, it starts a new one that is told what was said.
- **Accounts**: an agent's CLI keeps its sign-in in a folder, so a second Claude, Codex or OpenCode account is a second folder. Add it in **Settings → Agents**, then sign it in on the server with the command shown there, like `CLAUDE_CONFIG_DIR=~/.claude-personal claude auth login`. A Codex account can share sessions with the default one, keeping only its sign-in apart, so its threads move between the two without starting over. An OpenCode account signs in to the providers you pick, as many as you like, on your own server and never through Motile. An account can also give its agent variables, for an API key or a router; a sensitive one's value stays on the server and is shown as dots. Usage and limits are shown by account; OpenCode's limits are those of its own subscriptions.
- **Gateway**: a gateway holds your Claude Code and Codex accounts in one place, on a machine of yours that is always on. Run the `ghcr.io/motileapp/motile-gateway` image there with a volume at `/data`, then open **Settings → Agent Gateway → Add a Gateway** and run the command it shows, `motile-gateway setup <code>`, in a shell in the container; it joins your account at once. Run it again with a new code to link it again. Sign its accounts in from the same page, where you also set their priority, turn them off, and read its request log. Each server then has a **Gateway** account for Claude Code and one for Codex: a thread on it starts on the account that can carry it through the next hours and whose limits reset soonest, stays there while its cache is warm, and moves to another account when its own runs out. Antigravity and OpenCode always run on the server's own accounts.
- **MCP servers**: with a gateway, add your MCPs once in **Settings → MCP Gateway**, from the ones it knows or by their address, and sign in to each there (or give it a key). Every agent on every server and account gets their tools, as `mcp__<name>__<tool>`. Turn an MCP server or any of its tools off, try a tool, and read what agents called.
- **Access**: **Supervised** asks before commands and file changes (the turn waits until you allow or refuse each one), **Auto-accept edits**, **Auto** and **Full access**. When the agent proposes a plan, **Implement** lets it carry the plan out.
- **Updates**: the client offers a new version at the bottom of the sidebar, downloads it there and restarts into it. A server that is behind shows an **Update** button next to its name; it installs the new version and restarts, which it only does while no agent is working.
- A message sent while a turn is running waits and starts the next turn.
- **Monitoring**: Claude Code can keep watching something after its turn, such as a deploy or a pull request's checks. The thread then shows **Monitoring**; it answers messages right away and reports by itself when what it watches changes. **Stop** ends the watch.
- **Questions**: when the agent asks you something with options, pick one or type your own answer, and the turn goes on with it.
- **Attachments**: drop files anywhere on the window, paste a copied file or image, or use the paperclip. They are uploaded to the thread's server.
- **Images and videos**: when an agent shows an image or a video in its reply, it appears in the thread. The server keeps a copy of it as it was, so it still shows after the file has changed. Click an image to open it, or a video to play it. Your Mac keeps up to 2 GB of them so threads open with them; **Settings** shows how much that is and can clear it.

| Shortcut | Action |
| --- | --- |
| `↩` | Send |
| `⇧↩` or `⌥↩` | New line |
| `⌘K` | Command panel: commands, threads, projects, settings and messages; `>` for commands only |
| `⌘N` | New thread: choose the project to start in |
| `⌘P` | Go to a file of the thread's folder |
| `⇧⌘F` | Search the contents of the thread's files |
| `⇧⌘D` | Mark done or undone |
| `⌘.` | Stop the agent |
| `⌃⌘S` | Toggle the sidebar |

## Interactive answers

When a picture or a control says more than prose, an agent answers with a small program, which the client draws in the reply: charts, tables, forms, sliders, maps with pins and routes, flashcards, formulas, drawings and videos. It works the same on every client. A program reacts at once; a button can send your choices back to the agent, and a later reply can change the program. Where you leave its controls is kept with the thread.

A program can read from your own server, inside the thread's folder: its files, git status, history and diffs, pull requests, usage, and Linear or Ricrac issues. It runs a command there only when you press its button, and the client first shows you the exact command and asks, unless the thread has full access. Your server looks up a program's photos (on Bing's image search, then Wikipedia and Wikimedia Commons) and street routes (OSRM); the client fetches map tiles from OpenFreeMap.

## How it works

- **Devices**: every client and every server has an ed25519 key, which is also its iroh address. Signing in links a client's key to your account; the install command links a server's. A server asks the auth server which clients belong to its account and accepts only those.
- **A turn** is one run of the agent's CLI: `claude -p --output-format stream-json …`, `codex app-server` or `agy acp`, resumed with the agent's own session. OpenCode's turns run in one `opencode serve` for each account. The server turns all their outputs into the same transcript items.
- **Follow-ups**: a message sent while the agent works steers it: the agent takes it at once and carries on in the same turn. A setting has it wait in a queue on your server instead, until the turn ends, then start the next one. Until then it can be taken back, or sent now.
- **Sync**: every transcript item carries the revision that last changed it. A client asks for what changed after the revision it has, so opening a thread it already knows costs almost nothing, however long the thread is.
- **Copies**: each of your servers keeps a copy of your other servers' threads, which your clients carry between them while they are connected to both. Unlinking a server keeps its threads readable and searchable, and one can go on on another server; deleting it drops every copy. Media and attachments stay on the server they came from.
- **Backup**: with an S3 bucket of yours (AWS, R2, B2, MinIO), set up once in Settings → Servers, each server keeps its threads, images and files there and copies the others' from it by itself, with no client in between. A new server reads the bucket the first time it gets it, so the threads of a server you lost come back, read only, with their media.
- **Streaming**: the server holds a reply's text until a block of it is finished, and passes blocks on a few times a second, so text doesn't flicker in word by word.
- **Rendering**: the core parses Markdown, highlights code, groups tool calls and folds finished turns, and sends the client rows that are ready to draw. While a reply streams, only the rows that changed are sent, and code is highlighted incrementally.
- **The gateway** is a device of your account too, and serves only your account's servers and clients. A server's agents call it through a listener on the server's loopback interface, with their thread's token, which never leaves the server; the gateway passes each request on to Anthropic or OpenAI with an account's token, untranslated. The accounts' tokens are kept encrypted on its volume, and so are the MCP servers' logins: an agent's MCP requests reach the gateway the same way and pass on to the MCP server with its login.
- **Relays**: when a client and a server can't reach each other directly, Motile's relay at relay.motile.app carries the (still encrypted) traffic. An account can set a relay of its own in Settings.
- **On the web**: [app.motile.app](https://app.motile.app) shows the servers and clients on your account and removes the ones you no longer use. It can manage the account, but it isn't a device and can't connect to a server.
- **Titles** are generated by the thread's own agent (Claude Haiku, or Codex's lightest model). When the first message doesn't say what the thread is about, the title is generated again from the transcript once the first turn has ended.

## Running your own auth server

The client and the servers use auth.motile.app by default. To run your own:

1. Create a Google OAuth client with the redirect URI `https://<your-address>/auth/google/callback`.
2. Run `motile-auth` (from the release, or `docker build .`) with a Postgres database and these variables:

   | Variable | Value |
   | --- | --- |
   | `PUBLIC_URL` | `https://<your-address>`, no trailing slash |
   | `DATABASE_URL` | A Postgres connection string |
   | `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET` | From the Google OAuth client |
   | `WEB_URL` | Optional: the address of your web app, which may then start sign-ins |
   | `APNS_KEY`, `APNS_KEY_ID`, `APNS_TEAM_ID` | Optional: an APNs key's .p8 text, its ID and its team, to push to iPhones and iPads |
   | `FCM_SERVICE_ACCOUNT` | Optional: a Firebase service account's JSON, to push to Android phones |

   It listens on `PORT` (3000) and answers `/healthz`.
3. Build the client for it: `MOTILE_AUTH_URL=https://<your-address> apps/macos/scripts/build-app.sh`.
   The install command your auth server hands out already tells the installer to link servers with your address.
4. Optionally run the web app (`docker build -f apps/web/Dockerfile .`) with `AUTH_URL=https://<your-address>` and `PUBLIC_URL` set to its own address.

## Development

See [AGENTS.md](AGENTS.md) for how the code is laid out and how to run the checks.

```
apps/auth        The auth server
apps/marketing   The marketing site at motile.app, with the installer
apps/web         The web app at app.motile.app
apps/server      The server: agents, thread storage, the iroh endpoint, the installer's setup
apps/macos       The Mac app
apps/gpui        The Mac app in Rust with GPUI
apps/ios         The iOS app
apps/android     The Android app, in Kotlin with Jetpack Compose
packages/apple   The state and views the Mac and iOS apps share
crates/protocol  Messages, device keys and request signing, shared by every program
crates/core      What every client shares: account, connections, sync, cache, rendering
crates/openui    OpenUI Lang, the language of the programs agents show in their replies
scripts          fake-agent, which stands in for the agents in tests
fixtures         Recorded agent output
```

## License

MIT
