#!/usr/bin/env bash
# Runs the client's scripted demo against a real auth server and a real server on this machine, with
# scripts/fake-agent as the server's agent, and collects screenshots in apps/macos/screenshots.
#
# Needs target/release/{motile,motile-auth}, build/Motile.app and a PostgreSQL to run.
set -euo pipefail
cd "$(dirname "$0")/.."

ROOT="$(cd ../.. && pwd)"
BIN="$ROOT/target/release"
# A copy with its own identifier, so the demo never touches the preferences of a Motile installed
# on this Mac.
IDENTIFIER=app.motile.motile.demo
OUT="$PWD/screenshots"
WORK="$(mktemp -d)"
LOCK="$HOME/Library/Caches/motile-dev/demo.lock"
CLAIMANT="$WORK"
source scripts/claims.sh

cleanup() {
    kill "${SERVER_PID:-}" "${AUTH_PID:-}" "${APP_PID:-}" 2>/dev/null || true
    [ -d "$WORK/pg" ] && pg_ctl -D "$WORK/pg" stop -m immediate >/dev/null 2>&1 || true
    release_ports
    [ "$(cat "$LOCK/pid" 2>/dev/null)" != $$ ] || rm -rf "$LOCK"
}
trap cleanup EXIT

# One demo runs at a time on this Mac: every run shares the demo client's preferences and the
# project folder, and another's load skews the stall numbers.
until mkdir "$LOCK" 2>/dev/null; do
    holder="$(cat "$LOCK/pid" 2>/dev/null || true)"
    if [ -n "$holder" ] && ! kill -0 "$holder" 2>/dev/null; then
        rm -rf "$LOCK"
        continue
    fi
    [ -n "${WAITED:-}" ] || echo "▸ Waiting for the demo another tree runs…"
    WAITED=1
    sleep 2
done
echo $$ > "$LOCK/pid"

PG_PORT="$(claim_port TCP 5435)"
AUTH_PORT="$(claim_port TCP 3111)"
SERVER_PORT="$(claim_port UDP 47613)"
AUTH_URL="http://127.0.0.1:$AUTH_PORT"
rm -rf "$OUT"
mkdir -p "$OUT"

echo "▸ Starting PostgreSQL…"
if ! command -v initdb >/dev/null; then
    brew install postgresql@17 >/dev/null
    export PATH="$(brew --prefix postgresql@17)/bin:$PATH"
fi
initdb -D "$WORK/pg" -U motile --auth=trust >/dev/null
pg_ctl -D "$WORK/pg" -o "-p $PG_PORT -k $WORK" -l "$OUT/postgres.log" -w start >/dev/null

echo "▸ Starting the auth server…"
PUBLIC_URL="$AUTH_URL" PORT="$AUTH_PORT" DATABASE_URL="postgres://motile@127.0.0.1:$PG_PORT/postgres" \
    GOOGLE_CLIENT_ID=demo GOOGLE_CLIENT_SECRET=demo DEV_LOGIN=1 "$BIN/motile-auth" > "$OUT/auth.log" 2>&1 &
AUTH_PID=$!
for _ in $(seq 1 50); do
    curl -fsS "$AUTH_URL/healthz" >/dev/null 2>&1 && break
    sleep 0.2
done

PROJECT=/tmp/motile-demo/api
# A project left by an earlier run has what the agent makes committed already.
rm -rf "$PROJECT"
mkdir -p "$PROJECT/src"
printf 'def greet(name):\n    print("Hello " + name)\n\ngreet("world")\n' > "$PROJECT/greet.py"
# The project's icon, in the demo's project colour with the mark as in the dark.
ICON_FILL="$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["colors"]["dark"][sys.argv[2]])' "$ROOT/packages/theme/tokens.json" chart-2)"
ICON_MARK="$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["colors"]["dark"][sys.argv[2]])' "$ROOT/packages/theme/tokens.json" emphasized-foreground)"
cat > "$PROJECT/favicon.svg" <<SVG
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><rect width="32" height="32" rx="7" fill="$ICON_FILL"/><path d="M9 20l5-9 4 6 2-3 3 6z" fill="$ICON_MARK"/></svg>
SVG
git -C "$PROJECT" init -q -b main 2>/dev/null || true
git -C "$PROJECT" config user.name Demo && git -C "$PROJECT" config user.email demo@motile.app
git -C "$PROJECT" -c user.name=Demo -c user.email=demo@motile.app add -A && git -C "$PROJECT" -c user.name=Demo -c user.email=demo@motile.app commit -q -m "Start" || true
git -C "$PROJECT" branch release 2>/dev/null || true

echo "▸ Starting the client…"
cp -R build/Motile.app "$WORK/Motile.app"
plutil -replace CFBundleIdentifier -string "$IDENTIFIER" "$WORK/Motile.app/Contents/Info.plist"
codesign --force --deep --sign - "$WORK/Motile.app" >/dev/null 2>&1
APP="$WORK/Motile.app/Contents/MacOS/Motile"
defaults delete "$IDENTIFIER" >/dev/null 2>&1 || true
defaults delete "$IDENTIFIER.drafts" >/dev/null 2>&1 || true
defaults write "$IDENTIFIER" adoptedFormerSettings -bool true
MOTILE_DEMO=1 MOTILE_DEMO_OUTPUT="$OUT" MOTILE_DEMO_TOKEN_FILE="$WORK/token" MOTILE_DEMO_PROJECT="$PROJECT" \
    MOTILE_DATA_DIR="$WORK/app" MOTILE_AUTH_URL="$AUTH_URL" MOTILE_LOCAL=1 MOTILE_SERVER_ADDR="127.0.0.1:$SERVER_PORT" \
    "$APP" > "$OUT/app.log" 2>&1 &
APP_PID=$!

# The client writes the token of the install command it shows; the server is set up with it, as
# the installer would.
for _ in $(seq 1 300); do
    [ -s "$WORK/token" ] && break
    kill -0 "$APP_PID" 2>/dev/null || break
    sleep 0.2
done
if [ -s "$WORK/token" ]; then
    echo "▸ Setting up the server…"
    export MOTILE_DATA_DIR="$WORK/server" MOTILE_CLAUDE_PATH="$ROOT/scripts/fake-agent" MOTILE_CODEX_PATH="$ROOT/scripts/fake-agent"
    export FAKE_AGENT_DELAY=0.03 FAKE_AGENT_WATCH=6
    MOTILE_AUTH_URL="$AUTH_URL" "$BIN/motile" setup "$(cat "$WORK/token")" --name studio --no-service --yes --no-install
    mkdir -p "$WORK/screen"
    MOTILE_SCREEN_STAND_IN="$WORK/screen" "$BIN/motile" run --local --port "$SERVER_PORT" > "$OUT/server.log" 2>&1 &
    SERVER_PID=$!
fi

for _ in $(seq 1 600); do
    kill -0 "$APP_PID" 2>/dev/null || break
    sleep 1
done
kill "$APP_PID" 2>/dev/null || true

ls -la "$OUT"
echo "Checks:"
cat "$OUT/checks.txt"
if grep -q '^FAIL' "$OUT/checks.txt"; then
    exit 1
fi
