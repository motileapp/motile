# The account the dev apps are signed in to, which only exists on this Mac: PostgreSQL, an auth
# server with the dev login, and a server whose agents are scripts/fake-agent and
# scripts/fake-opencode, whose GitHub is scripts/fake-gh, whose Linear is scripts/fake-linear and whose Ricrac is scripts/fake-ricrac, with
# a project and a few threads, a second server, workshop, to link it to, and the account's gateway, whose Anthropic and OpenAI are
# scripts/fake-upstream, and a bucket to back up to on scripts/fake-s3. Its computer use driver is
# scripts/fake-cua-driver. MOTILE_DEV_LINEAR=real leaves Linear the real one, MOTILE_DEV_RICRAC=real
# Ricrac, to connect a workspace of yours, MOTILE_DEV_CUA=real downloads the real driver,
# MOTILE_DEV_ANTIGRAVITY=real runs the real `agy` signed in to your ~/.gemini,
# MOTILE_DEV_OPENCODE=real the real `opencode` with your ~/.local/share/opencode, and its screen
# is a moving stand-in (build/dev/screen) unless MOTILE_DEV_SCREEN=real shows the Mac's own; each
# takes hold when the server starts, so stop the stack first. MOTILE_DEV_SERVERS="vibe spark" sets up
# more servers of those names in build/dev/servers, for the links canvas; once set up, each runs with
# the stack until its folder is deleted. It lives in apps/macos/build/dev and is left running, so the
# Mac's and the iOS dev app in one tree share it. Sourced by their dev-app.sh; `start_stack` brings it up.

STACK_HOME="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ROOT="$(cd "$STACK_HOME/../.." && pwd)"
BIN="$ROOT/target/release"
DEV="$STACK_HOME/build/dev"
PROJECT="$DEV/api"
mkdir -p "$DEV"

if ! command -v initdb >/dev/null && command -v brew >/dev/null; then
    export PATH="$(brew --prefix postgresql@17)/bin:$PATH"
fi

CLAIMANT="$DEV"
# shellcheck disable=SC1091
source "$STACK_HOME/scripts/claims.sh"

# The ports are kept, since the server is set up against the auth server's, unless another tree
# claimed them; then the stack restarts on new ones.
# shellcheck disable=SC1091
[ ! -f "$DEV/ports" ] || source "$DEV/ports"
KEPT="PG_PORT=${PG_PORT:-} AUTH_PORT=${AUTH_PORT:-} SERVER_PORT=${SERVER_PORT:-} LINEAR_PORT=${LINEAR_PORT:-} RICRAC_PORT=${RICRAC_PORT:-} GATEWAY_PORT=${GATEWAY_PORT:-} UPSTREAM_PORT=${UPSTREAM_PORT:-} S3_PORT=${S3_PORT:-} WORKSHOP_PORT=${WORKSHOP_PORT:-}"
PORTS="PG_PORT=$(claim_port TCP "${PG_PORT:-5436}") AUTH_PORT=$(claim_port TCP "${AUTH_PORT:-3112}") SERVER_PORT=$(claim_port UDP "${SERVER_PORT:-47614}") LINEAR_PORT=$(claim_port TCP "${LINEAR_PORT:-3212}") RICRAC_PORT=$(claim_port TCP "${RICRAC_PORT:-3213}") GATEWAY_PORT=$(claim_port UDP "${GATEWAY_PORT:-47714}") UPSTREAM_PORT=$(claim_port TCP "${UPSTREAM_PORT:-3214}") S3_PORT=$(claim_port TCP "${S3_PORT:-3215}") WORKSHOP_PORT=$(claim_port UDP "${WORKSHOP_PORT:-47615}")"
PORTS_MOVED=0
if [ -n "${PG_PORT:-}" ] && [ "$PORTS" != "$KEPT" ]; then PORTS_MOVED=1; fi
echo "$PORTS" > "$DEV/ports"
# shellcheck disable=SC1091
source "$DEV/ports"

# The extra servers, those set up before and those MOTILE_DEV_SERVERS names, each on a port of its own.
mkdir -p "$DEV/servers"
EXTRA_SERVERS="$({ find "$DEV/servers" -mindepth 1 -maxdepth 1 -type d ! -name '*.*' -exec basename {} \;
    printf '%s\n' ${MOTILE_DEV_SERVERS:-}; } | { grep . || true; } | sort -u)"
TAKEN="$SERVER_PORT $GATEWAY_PORT $WORKSHOP_PORT"
EXTRA_MOVED=0
for name in $EXTRA_SERVERS; do
    kept="$(cat "$DEV/servers/$name.port" 2>/dev/null || true)"
    port="${kept:-47620}"
    while true; do
        port="$(claim_port UDP "$port")"
        case " $TAKEN " in *" $port "*) port=$((port + 1)) ;; *) break ;; esac
    done
    [ "$port" = "$kept" ] || EXTRA_MOVED=1
    echo "$port" > "$DEV/servers/$name.port"
    TAKEN="$TAKEN $port"
done
# shellcheck disable=SC2086
release_ports "$PG_PORT" "$AUTH_PORT" "$LINEAR_PORT" "$RICRAC_PORT" "$UPSTREAM_PORT" "$S3_PORT" $TAKEN
AUTH_URL="http://127.0.0.1:$AUTH_PORT"

# A pid file holds the process and the version of the program it runs.
version() { shasum "$1" | cut -d' ' -f1; }
pid_of() { cut -d' ' -f1 "$DEV/$1.pid" 2>/dev/null || true; }
# A process that has exited but was not collected still answers `kill -0`.
alive() {
    local pid state
    pid="$(pid_of "$1")"
    [ -n "$pid" ] || return 1
    state="$(ps -o stat= -p "$pid" 2>/dev/null)" || return 1
    [ -n "$state" ] && [ "${state#Z}" = "$state" ]
}
current() { alive "$1" && [ "$(cut -d' ' -f2 "$DEV/$1.pid")" = "$(version "$2")" ]; }
stop() {
    alive "$1" || return 0
    local pid
    pid="$(pid_of "$1")"
    kill "$pid" 2>/dev/null || true
    local waited=0
    while alive "$1"; do
        sleep 0.1
        waited=$((waited + 1))
        [ "$waited" -ne 50 ] || kill -9 "$pid" 2>/dev/null || true
    done
}
started() { echo "$2 $(version "$3")" > "$DEV/$1.pid"; }
field() { sed -n "s/.*\"$1\":\"\([^\"]*\)\".*/\1/p"; }
post() { curl -fsS "$AUTH_URL$1" -H 'content-type: application/json' "${@:2}"; }

# A web session of the dev account, which asks for install codes as the web app does.
dev_session() {
    local verifier challenge code
    verifier="$(openssl rand -hex 32)"
    challenge="$(printf %s "$verifier" | shasum -a 256 | cut -d' ' -f1)"
    code="$(post /api/dev/login -d "{\"email\":\"demo@motile.app\",\"challenge\":\"$challenge\",\"web\":true}" | field code)"
    post /api/sessions -d "{\"code\":\"$code\",\"verifier\":\"$verifier\"}" | field token
}

# The account's gateway, on scripts/fake-upstream, linked the first time by `motile-gateway setup`. The
# clients and the server are told where it is, since nothing looks it up here.
start_gateway() {
    local upstream="http://127.0.0.1:$UPSTREAM_PORT" code=""
    # Motile's releases are on scripts/fake-upstream too: the latest is this tree's version until
    # build/dev/release says another, whose files are in build/dev/releases.
    mkdir -p "$DEV/releases"
    [ -s "$DEV/release" ] || sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1 > "$DEV/release"
    export MOTILE_LATEST_URL="$upstream/releases/latest" MOTILE_DOWNLOAD_URL="$upstream/releases/download/latest"
    if ! current upstream "$ROOT/scripts/fake-upstream"; then
        stop upstream
        FAKE_RELEASE_FILE="$DEV/release" FAKE_RELEASE_DIR="$DEV/releases" \
            nohup "$ROOT/scripts/fake-upstream" "$UPSTREAM_PORT" > "$DEV/upstream.log" 2>&1 &
        started upstream $! "$ROOT/scripts/fake-upstream"
    fi
    # The proxy before it was the gateway is set up again as the gateway.
    if [ -e "$DEV/proxy" ] || [ -e "$DEV/proxy.key" ]; then
        stop proxy
        rm -rf "$DEV/proxy" "$DEV/proxy.key" "$DEV/proxy.log"
    fi
    if [ ! -f "$DEV/gateway.key" ]; then
        echo "▸ Setting up the gateway…"
        stop gateway
        rm -rf "$DEV/gateway"
        code="$(post /api/enroll-tokens -X POST -H "authorization: Bearer $(dev_session)" | field token)"
    fi
    if [ -n "$code" ] || ! current gateway "$BIN/motile-gateway"; then
        stop gateway
        [ -z "$code" ] || DATA_DIR="$DEV/gateway" "$BIN/motile-gateway" setup "$code" >/dev/null
        DATA_DIR="$DEV/gateway" MOTILE_GATEWAY_PORT="$GATEWAY_PORT" \
            MOTILE_ANTHROPIC_URL="$upstream" MOTILE_CLAUDE_AUTHORIZE_URL="$upstream/oauth/authorize" \
            MOTILE_CLAUDE_TOKEN_URL="$upstream/v1/oauth/token" MOTILE_CHATGPT_URL="$upstream/backend-api" \
            MOTILE_OPENAI_AUTH_URL="$upstream" MOTILE_PRICES_URL="$upstream/prices" NO_COLOR=1 \
            nohup "$BIN/motile-gateway" > "$DEV/gateway.log" 2>&1 &
        started gateway $! "$BIN/motile-gateway"
    fi
    if [ -n "$code" ]; then
        for _ in $(seq 1 100); do
            sed -n 's/.*serving its account key="\([0-9a-f]*\)".*/\1/p' "$DEV/gateway.log" | grep . > "$DEV/gateway.key" && break
            rm -f "$DEV/gateway.key"
            sleep 0.2
        done
    fi
    export MOTILE_GATEWAY_ADDR="127.0.0.1:$GATEWAY_PORT"
}

# A server's key, as `motile status` shows it.
server_key() { MOTILE_DATA_DIR="$1" "$BIN/motile" status 2>/dev/null | sed -n 's/^Key: *//p'; }

# Every device at its own address, for the clients and for the servers, which dial each other over
# their links: the gateway, studio, workshop and the extra servers.
export_addresses() {
    [ -f "$DEV/server.key" ] || server_key "$DEV/server" > "$DEV/server.key"
    [ -f "$DEV/workshop.key" ] || server_key "$DEV/workshop" > "$DEV/workshop.key"
    local addresses name
    addresses="$(cat "$DEV/gateway.key" 2>/dev/null)=$MOTILE_GATEWAY_ADDR,$(cat "$DEV/server.key")=127.0.0.1:$SERVER_PORT,$(cat "$DEV/workshop.key")=127.0.0.1:$WORKSHOP_PORT"
    for name in $EXTRA_SERVERS; do
        [ -f "$DEV/servers/$name.key" ] || server_key "$DEV/servers/$name" > "$DEV/servers/$name.key"
        addresses="$addresses,$(cat "$DEV/servers/$name.key")=127.0.0.1:$(cat "$DEV/servers/$name.port")"
    done
    export MOTILE_SERVER_ADDRS="$addresses"
}

stop_stack() {
    stop server
    stop workshop
    for name in $EXTRA_SERVERS; do stop "servers/$name"; done
    stop gateway
    stop upstream
    stop linear
    stop ricrac
    stop s3
    stop auth
    [ -d "$DEV/pg" ] && pg_ctl -D "$DEV/pg" stop -m fast >/dev/null 2>&1 || true
}

start_stack() {
    if [ "$PORTS_MOVED" = 1 ]; then
        echo "▸ Another tree had this one's ports; restarting on $PORTS"
        stop app
        stop_stack
    fi

    echo "▸ Building the servers…"
    (cd "$ROOT" && cargo build --release -p motile-server -p motile-auth -p motile-gateway)

    if ! pg_ctl -D "$DEV/pg" status >/dev/null 2>&1; then
        echo "▸ Starting PostgreSQL…"
        command -v initdb >/dev/null || { echo "PostgreSQL is missing: brew install postgresql@17" >&2; exit 1; }
        [ -d "$DEV/pg" ] || initdb -D "$DEV/pg" -U motile --auth=trust >/dev/null
        pg_ctl -D "$DEV/pg" -o "-p $PG_PORT -k $DEV -c listen_addresses=127.0.0.1" -l "$DEV/postgres.log" -w start >/dev/null
    fi

    if ! current auth "$BIN/motile-auth"; then
        echo "▸ Starting the auth server…"
        stop auth
        PUBLIC_URL="$AUTH_URL" PORT="$AUTH_PORT" DATABASE_URL="postgres://motile@127.0.0.1:$PG_PORT/postgres" \
            GOOGLE_CLIENT_ID=dev GOOGLE_CLIENT_SECRET=dev DEV_LOGIN=1 \
            nohup "$BIN/motile-auth" > "$DEV/auth.log" 2>&1 &
        started auth $! "$BIN/motile-auth"
    fi
    for _ in $(seq 1 50); do
        curl -fsS "$AUTH_URL/healthz" >/dev/null 2>&1 && break
        sleep 0.2
    done

    export MOTILE_AUTH_URL="$AUTH_URL" MOTILE_LOCAL=1 MOTILE_SERVER_ADDR="127.0.0.1:$SERVER_PORT"

    if [ ! -d "$DEV/server" ]; then
        echo "▸ Setting up the server…"
        token="$(post /api/enroll-tokens -X POST -H "authorization: Bearer $(dev_session)" | field token)"
        MOTILE_DATA_DIR="$DEV/server.new" "$BIN/motile" setup "$token" --name studio --no-service --yes --no-install
        mv "$DEV/server.new" "$DEV/server"
    fi
    if [ ! -d "$DEV/workshop" ]; then
        echo "▸ Setting up workshop…"
        token="$(post /api/enroll-tokens -X POST -H "authorization: Bearer $(dev_session)" | field token)"
        MOTILE_DATA_DIR="$DEV/workshop.new" "$BIN/motile" setup "$token" --name workshop --no-service --yes --no-install
        mv "$DEV/workshop.new" "$DEV/workshop"
    fi
    for name in $EXTRA_SERVERS; do
        [ ! -d "$DEV/servers/$name" ] || continue
        echo "▸ Setting up ${name}…"
        token="$(post /api/enroll-tokens -X POST -H "authorization: Bearer $(dev_session)" | field token)"
        rm -rf "$DEV/servers/$name.new"
        MOTILE_DATA_DIR="$DEV/servers/$name.new" "$BIN/motile" setup "$token" --name "$name" --no-service --yes --no-install
        mv "$DEV/servers/$name.new" "$DEV/servers/$name"
    done
    # The servers learn each other's addresses as they start.
    if [ "$EXTRA_MOVED" = 1 ]; then
        stop server
        stop workshop
        for name in $EXTRA_SERVERS; do stop "servers/$name"; done
    fi

    start_gateway
    export_addresses

    local linear_url=""
    if [ "${MOTILE_DEV_LINEAR:-}" != real ]; then
        linear_url="http://127.0.0.1:$LINEAR_PORT"
        if ! current linear "$ROOT/scripts/fake-linear"; then
            stop linear
            FAKE_LINEAR_STATE="$DEV/linear.json" nohup "$ROOT/scripts/fake-linear" "$LINEAR_PORT" > "$DEV/linear.log" 2>&1 &
            started linear $! "$ROOT/scripts/fake-linear"
        fi
    fi

    local cua_driver="$ROOT/scripts/fake-cua-driver"
    [ "${MOTILE_DEV_CUA:-}" = real ] && cua_driver=""
    # The agents' CLIs, each linked to scripts/fake-agent by its own name, so that it says its own
    # version, from build/dev/<server>-agents.json, which its `update` raises to agent-latest.json's.
    # Updates fail while build/dev/update-fails exists.
    mkdir -p "$DEV/agents"
    for cli in claude codex agy; do ln -sf "$ROOT/scripts/fake-agent" "$DEV/agents/$cli"; done
    ln -sf "$ROOT/scripts/fake-opencode" "$DEV/agents/opencode"
    [ -f "$DEV/agent-latest.json" ] || echo '{"claude": "2.1.284", "codex": "0.177.3", "antigravity": "1.5.30", "opencode": "2.6.6"}' > "$DEV/agent-latest.json"
    for name in server workshop $(printf 'servers/%s ' $EXTRA_SERVERS); do
        [ -f "$DEV/$name-agents.json" ] || echo '{"claude": "2.1.284", "codex": "0.176.0", "antigravity": "1.5.30", "opencode": "2.6.6"}' > "$DEV/$name-agents.json"
    done
    local claude="$DEV/agents/claude" codex="$DEV/agents/codex"
    export MOTILE_AGENT_LATEST="$DEV/agent-latest.json" FAKE_AGENT_UPDATE_FAILS="$DEV/update-fails"
    local antigravity="$DEV/agents/agy" gemini="$DEV/gemini"
    if [ "${MOTILE_DEV_ANTIGRAVITY:-}" = real ]; then
        antigravity="$(command -v agy || echo "$HOME/.local/bin/agy")"
        gemini="$HOME/.gemini"
    fi
    # Each server's OpenCode has data of its own, as it would on a machine of its own.
    local opencode="$DEV/agents/opencode" opencode_data=""
    if [ "${MOTILE_DEV_OPENCODE:-}" = real ]; then
        opencode="$(command -v opencode || echo "$HOME/.opencode/bin/opencode")"
        opencode_data="$HOME/.local/share"
    fi
    local screen="$DEV/screen"
    [ "${MOTILE_DEV_SCREEN:-}" = real ] && screen=""
    [ -n "$screen" ] && mkdir -p "$screen"

    local ricrac_url=""
    if [ "${MOTILE_DEV_RICRAC:-}" != real ]; then
        ricrac_url="http://127.0.0.1:$RICRAC_PORT"
        if ! current ricrac "$ROOT/scripts/fake-ricrac"; then
            stop ricrac
            FAKE_RICRAC_STATE="$DEV/ricrac.json" nohup "$ROOT/scripts/fake-ricrac" "$RICRAC_PORT" > "$DEV/ricrac.log" 2>&1 &
            started ricrac $! "$ROOT/scripts/fake-ricrac"
        fi
    fi

    # A backup is set up in a client with the endpoint http://127.0.0.1:$S3_PORT.
    if ! current s3 "$ROOT/scripts/fake-s3"; then
        stop s3
        FAKE_S3_DIR="$DEV/s3" nohup "$ROOT/scripts/fake-s3" "$S3_PORT" > "$DEV/s3.log" 2>&1 &
        started s3 $! "$ROOT/scripts/fake-s3"
    fi

    # Claude Code's login in a folder of its own, which the server reads Claude's resets with from
    # scripts/fake-upstream, never the Mac's own.
    mkdir -p "$DEV/claude"
    [ -f "$DEV/claude/.credentials.json" ] ||
        echo '{"claudeAiOauth": {"accessToken": "claude-studio-0", "expiresAt": 4102444800000}}' > "$DEV/claude/.credentials.json"
    if ! current server "$BIN/motile"; then
        echo "▸ Starting the server…"
        stop server
        MOTILE_LINEAR_URL="$linear_url" MOTILE_RICRAC_URL="$ricrac_url" MOTILE_DATA_DIR="$DEV/server" MOTILE_CLAUDE_PATH="$claude" MOTILE_CODEX_PATH="$codex" MOTILE_ANTIGRAVITY_PATH="$antigravity" MOTILE_OPENCODE_PATH="$opencode" FAKE_AGENT_VERSIONS="$DEV/server-agents.json" \
            MOTILE_GH_PATH="$ROOT/scripts/fake-gh" MOTILE_CUA_DRIVER="$cua_driver" MOTILE_PERMISSIONS_STAND_IN="$DEV/permissions.json" MOTILE_SCREEN_STAND_IN="$screen" FAKE_GH_STATE="$DEV/github.json" FAKE_AGENT_DELAY=0.03 FAKE_AGENT_WATCH="${FAKE_AGENT_WATCH:-6}" \
            MOTILE_ANTHROPIC_URL="http://127.0.0.1:$UPSTREAM_PORT" CLAUDE_CONFIG_DIR="$DEV/claude" GEMINI_HOME="$gemini" XDG_DATA_HOME="${opencode_data:-$DEV/opencode/server}" FAKE_AGENT_RESETS_FILE="$DEV/codex-reset" FAKE_AGENT_LIMIT_FILE="$DEV/limited" \
            nohup "$BIN/motile" run --local --port "$SERVER_PORT" > "$DEV/server.log" 2>&1 &
        started server $! "$BIN/motile"
    fi
    if ! current workshop "$BIN/motile"; then
        echo "▸ Starting workshop…"
        stop workshop
        MOTILE_DATA_DIR="$DEV/workshop" MOTILE_CLAUDE_PATH="$claude" MOTILE_CODEX_PATH="$codex" MOTILE_ANTIGRAVITY_PATH="$antigravity" MOTILE_OPENCODE_PATH="$opencode" FAKE_AGENT_VERSIONS="$DEV/workshop-agents.json" \
            MOTILE_GH_PATH="$ROOT/scripts/fake-gh" FAKE_GH_STATE="$DEV/github.json" FAKE_AGENT_DELAY=0.03 \
            CLAUDE_CONFIG_DIR="$DEV/claude" GEMINI_HOME="$gemini" XDG_DATA_HOME="${opencode_data:-$DEV/opencode/workshop}" MOTILE_ANTHROPIC_URL="http://127.0.0.1:$UPSTREAM_PORT" \
            nohup "$BIN/motile" run --local --port "$WORKSHOP_PORT" > "$DEV/workshop.log" 2>&1 &
        started workshop $! "$BIN/motile"
    fi
    for name in $EXTRA_SERVERS; do
        current "servers/$name" "$BIN/motile" && continue
        echo "▸ Starting ${name}…"
        stop "servers/$name"
        MOTILE_DATA_DIR="$DEV/servers/$name" MOTILE_CLAUDE_PATH="$claude" MOTILE_CODEX_PATH="$codex" MOTILE_ANTIGRAVITY_PATH="$antigravity" MOTILE_OPENCODE_PATH="$opencode" FAKE_AGENT_VERSIONS="$DEV/servers/$name-agents.json" \
            MOTILE_GH_PATH="$ROOT/scripts/fake-gh" FAKE_GH_STATE="$DEV/github.json" FAKE_AGENT_DELAY=0.03 \
            CLAUDE_CONFIG_DIR="$DEV/claude" GEMINI_HOME="$gemini" XDG_DATA_HOME="${opencode_data:-$DEV/opencode/servers/$name}" MOTILE_ANTHROPIC_URL="http://127.0.0.1:$UPSTREAM_PORT" \
            nohup "$BIN/motile" run --local --port "$(cat "$DEV/servers/$name.port")" > "$DEV/servers/$name.log" 2>&1 &
        started "servers/$name" $! "$BIN/motile"
    done

    # The server starts out connected to the stand-ins' workspaces.
    if [ -n "$linear_url" ]; then
        grant='[{"access_token":"dev","refresh_token":"dev","expires_at":4102444800,"connection":{"id":"motile","workspace":"Motile","user":"Demo"}}]'
        for _ in $(seq 1 50); do
            sqlite3 "$DEV/server/motile.sqlite" "INSERT OR IGNORE INTO settings (name, value) VALUES ('linear', '$grant')" 2>/dev/null && break
            sleep 0.2
        done
    fi
    if [ -n "$ricrac_url" ]; then
        grant='[{"access_token":"dev","refresh_token":"dev","expires_at":4102444800,"connection":{"id":"studio","workspace":"Studio","user":"Demo"}}]'
        for _ in $(seq 1 50); do
            sqlite3 "$DEV/server/motile.sqlite" "INSERT OR IGNORE INTO settings (name, value) VALUES ('ricrac', '$grant')" 2>/dev/null && break
            sleep 0.2
        done
    fi

    if [ ! -d "$DEV/app" ]; then
        echo "▸ Signing in and making the threads…"
        mkdir -p "$PROJECT"
        printf 'def greet(name):\n    print("Hello " + name)\n\ngreet("world")\n' > "$PROJECT/greet.py"
        # Skills of the project's own, which Codex finds under .agents and Claude Code under .claude.
        mkdir -p "$PROJECT/.claude/skills/ship-it" "$PROJECT/.claude/skills/release-notes" "$PROJECT/.agents"
        printf -- '---\nname: ship-it\ndescription: Commit, push and open a pull request\n---\nCommit what changed, push it and open a pull request.\n' > "$PROJECT/.claude/skills/ship-it/SKILL.md"
        printf -- '---\nname: release-notes\ndescription: Write the release notes since the last tag\n---\nWrite the release notes for what changed since the last tag.\n' > "$PROJECT/.claude/skills/release-notes/SKILL.md"
        ln -s ../.claude/skills "$PROJECT/.agents/skills"
        # The project's icon, in the demo's project colour with the mark as in the dark.
        ICON_FILL="$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["colors"]["dark"][sys.argv[2]])' "$ROOT/packages/theme/tokens.json" chart-2)"
        ICON_MARK="$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["colors"]["dark"][sys.argv[2]])' "$ROOT/packages/theme/tokens.json" emphasized-foreground)"
        cat > "$PROJECT/favicon.svg" <<SVG
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><rect width="32" height="32" rx="7" fill="$ICON_FILL"/><path d="M9 20l5-9 4 6 2-3 3 6z" fill="$ICON_MARK"/></svg>
SVG
        git -C "$PROJECT" init -q -b main
        git -C "$PROJECT" -c user.name=Dev -c user.email=demo@motile.app add -A
        git -C "$PROJECT" -c user.name=Dev -c user.email=demo@motile.app commit -q -m "Start"
        git -C "$PROJECT" branch release
        # A remote of its own, so branches can be pushed and opened as pull requests.
        git init -q --bare -b main "$DEV/origin.git"
        git -C "$PROJECT" remote add origin "$DEV/origin.git"
        git -C "$PROJECT" push -q -u origin main release
        git -C "$PROJECT" remote set-head origin main
        rm -rf "$DEV/app.new"
        (cd "$ROOT" && cargo run --release -q -p motile-core --example seed -- "$DEV/app.new" "$AUTH_URL" "$PROJECT")
        mv "$DEV/app.new" "$DEV/app"
    fi
}
