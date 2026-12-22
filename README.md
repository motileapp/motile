<div align="center">

<img src="apps/marketing/public/icon-192.png" width="88" alt="">

# Motile

**The command center for coding agents**

Run Claude Code, Codex, Antigravity and OpenCode on your own machines.<br>
Steer them all from native apps on your desktop and your phone.

[Website](https://motile.app) · [Download](#get-started) · [Web app](https://app.motile.app) · [Docs](#docs)

</div>

![A thread in Motile, with the diff of what its agent changed](docs/screenshots/thread.webp)

- **Your machines do the work.** Agents run on your Mac, Linux box or Windows PC, with your tools and your sign-ins. They keep going after you close the app.
- **Every thread in one place.** One sidebar shows the threads of all your servers: what is working, what is done and what needs you.
- **Nothing in between.** Your devices connect straight to your servers over [iroh](https://www.iroh.computer), encrypted end to end, with no ports to open. We never see a thread.
- **Fast and native.** Every thread is kept on your device too, so it opens at once, even offline.

## Agents that work together

An agent can start others, on any of your accounts and on other servers you link. Have Codex review what Claude Code wrote while a third agent runs the slow tests, and follow each of them from the same thread.

![A thread whose agent started three others, two of them still working](docs/screenshots/agents.webp)

## Answers you can use

When a chart or a control says more than prose, an agent replies with a small program: dashboards, maps, forms, calculators. The apps draw it natively, right in the thread.

![A reply that is an interactive traffic dashboard](docs/screenshots/program.webp)

## Bots that keep at it

A bot is an agent with a name, a memory and routines. It can check your deploys every morning, keep a page up to date, or talk things over with other bots in a group chat.

![A bot's chat beside the CI health page it keeps up to date](docs/screenshots/bots.webp)

## In your pocket

The phone apps do what the desktop ones do. Get a notification when an agent needs you, approve a command, and send it on its way.

<p align="center">
  <img src="docs/screenshots/phone-threads.webp" width="30%" alt="The threads of every server on an iPhone">
  &nbsp;
  <img src="docs/screenshots/phone-approval.webp" width="30%" alt="A command waiting for approval">
  &nbsp;
  <img src="docs/screenshots/phone-group.webp" width="30%" alt="A group chat with two bots">
</p>

## And the rest

- **Git, start to finish**: worktrees, diffs, commits, pull requests and GitHub Actions
- **The whole machine**: a terminal, the files, and the server's screen to watch and control
- **Your level of trust**: approve each step, let edits through, or give full access
- **All your accounts**: switch between them mid-thread, and see their usage and limits
- **A gateway**: share your accounts and MCP servers with every server you have
- **Dictation**: on your device, on your server or with a cloud provider

## Get started

**1. Install the app** and sign in with Google.

| | |
| --- | --- |
| **macOS** | [Download](https://github.com/motileapp/motile/releases/latest/download/Motile.zip) (Apple silicon, macOS 14 or later) |
| **Windows** | Download for [Intel and AMD](https://github.com/motileapp/motile/releases/latest/download/Motile-GPUI-windows-x86_64.zip) or [ARM](https://github.com/motileapp/motile/releases/latest/download/Motile-GPUI-windows-aarch64.zip) |
| **Linux** | `curl -fsSL https://motile.app/linux \| sh` |
| **Android** | [Download](https://github.com/motileapp/motile/releases/latest/download/Motile-android.apk) (Android 10 or later) |
| **iOS** | In TestFlight for now |

**2. Add a server.** The app shows a command with a code in it. Run it on the machine your agents should work on, which can be the one you are at:

```sh
curl -fsSL https://motile.app/i | sh -s -- <code>
```

On Windows, the app gives you the same for PowerShell. It installs the server and any agents you are missing, and the server appears in the app a moment later.

**3. Pick a project** and tell an agent what to do.

## Docs

- [Running a server](docs/servers.md): what the installer does, accounts, the gateway and backups
- [Running your own auth server](docs/auth-server.md): to use Motile without ours
- [AGENTS.md](AGENTS.md): how the code is laid out, and how to build, run and check it

## License

[MIT](LICENSE)
