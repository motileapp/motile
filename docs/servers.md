# Running a server

A server is a Mac, a Linux machine or a Windows PC that runs your agents and keeps their threads. Add as many as you like: in the client, **Add Server** shows a command for each new machine, and so does [app.motile.app](https://app.motile.app). A command works for one machine, for 15 minutes.

## What the installer does

1. Puts the `motile` binary in `~/.local/bin`, where the server can update itself without a password. When root installs it on Linux, it goes to `/usr/local/bin`. On Windows it goes to `%LOCALAPPDATA%\Programs\Motile`.
2. Offers to install what is missing of Git, Claude Code, Codex, Antigravity, OpenCode and GitHub's CLI. `--yes`, or a run without a terminal, installs all of them without asking.
3. Links the machine to your account with the code in the command.
4. Starts a service that comes back after crashes and reboots.

Then sign in to what you use, on the server: `claude`, `codex login`, `opencode auth login`, `gh auth login`. Antigravity signs in from the client, in **Settings → Agent Providers**, or with `agy login` on the server.

`motile status` shows the server's account, agents and service, `motile logs` follows its log, and `motile uninstall` removes the service.

## By system

- **Linux**: the service is a systemd user unit, so each user of a machine can run a server of their own. Starting at boot and running on after you log out needs lingering, which the installer turns on; that takes `sudo` once. Installed as root, it is a system unit, and it sets `IS_SANDBOX=1`, which Claude Code needs to have full access as root.
- **Mac**: it needs Apple silicon. The service runs in your desktop session, so agents can use the Keychain, the simulators and code signing. It starts when you log in; for a Mac nobody sits at, turn on automatic login and set it to never sleep.
- **Windows**: the server is a scheduled task that starts when you log in and runs in your desktop session, without administrator rights.

## More than one account

Add a second Claude Code, Codex or OpenCode account in **Settings → Agent Providers**. An OpenCode account signs in to the providers you pick, as many as you like, on your own server and never through Motile. An account can have variables of its own too, for an API key or a router. The model menu lists every account, and a thread can move to another one once its agent has finished.

## A gateway

A gateway holds your Claude Code and Codex accounts in one place, for all your servers. A new thread starts on the account whose spare quota resets soonest, and moves to another when that one runs out. It also signs in to your MCP servers once, so that every agent on every server has their tools.

Run it in Docker on a machine that is always on:

```sh
docker run -d --name motile-gateway --restart unless-stopped \
  -v motile-gateway:/data ghcr.io/motileapp/motile-gateway
```

Then open **Settings → Agent Gateway → Add Gateway** and run the command it shows inside the container:

```sh
docker exec motile-gateway motile-gateway setup <code>
```

The accounts' tokens and the MCP servers' logins are kept encrypted on its volume. It serves only your own account's devices. Antigravity and OpenCode always run on a server's own sign-ins, never through the gateway.

If devices can't get through to it, as in a cluster, set `MOTILE_GATEWAY_PORT` to fix its UDP port and `MOTILE_GATEWAY_EXTERNAL_ADDR` to the address that port is forwarded from.

## Backups

Your servers keep copies of each other's threads. With an S3 bucket of yours (AWS, R2, B2 or MinIO), set up once in **Settings → Servers**, they also keep their threads, images and files there. If you lose a server, its threads come back, read only, on any other server that has the bucket.
