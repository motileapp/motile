#!/usr/bin/env bash
# Runs the checks CI runs on the parts of the repo this branch changes against origin/main,
# committed or not. Run it before every push, and push only once it passes.
#
#   scripts/check.sh          # what changed
#   scripts/check.sh --all    # everything
#   scripts/check.sh --parts  # the parts the files on stdin touch, one a line, for CI;
#                             # every part for "everything"
set -euo pipefail
cd "$(dirname "$0")/.."

# The files of each part, which its checks depend on.
shared='^(crates/|packages/theme/|fixtures/|Cargo\.(toml|lock)$)'
paths() {
    case "$1" in
        rust) echo "$shared|^apps/(server|auth|gateway)/|^scripts/fake-" ;;
        gpui) echo "$shared|^apps/gpui/" ;;
        android) echo "$shared|^apps/android/" ;;
        apple) echo "$shared|^packages/apple/|^apps/(macos|ios)/" ;;
        web) echo '^(apps/(web|marketing)/|packages/theme/|package\.json$|pnpm-)' ;;
    esac
}

touches() {
    [ "$changed" = everything ] || grep -qE "$(paths "$1")" <<<"$changed"
}

if [ "${1:-}" = --parts ]; then
    changed="$(cat)"
    for part in rust gpui android apple web; do
        if touches "$part"; then echo "$part"; fi
    done
    exit 0
fi

git fetch -q origin main || echo "Couldn't fetch origin/main; comparing with the last one fetched."
changed="$(
    git diff --name-only "$(git merge-base HEAD origin/main)"
    git ls-files --others --exclude-standard
)"
[ "${1:-}" = --all ] && changed="everything"

step() {
    printf '\n\033[1m== %s\033[0m\n' "$*"
    "$@"
}

# This worktree's compose Postgres where there is Docker, else one of its own, on a port claimed as
# the dev apps claim theirs. One Docker picks may be another program's: it only knows its own.
database() {
    [ -n "${DATABASE_URL:-}" ] && return
    CLAIMANT="$PWD/build/check"
    mkdir -p "$CLAIMANT"
    source apps/macos/scripts/claims.sh
    port="$(claim_port TCP 5500)"
    if command -v docker >/dev/null; then
        if [ -z "$(docker compose ps -q --status running postgres)" ]; then
            # Stopping it would keep its network, and Docker only has addresses for about 30 of them.
            trap 'docker compose down >/dev/null 2>&1; release_ports' EXIT
            MOTILE_POSTGRES_PORT="127.0.0.1:$port" step docker compose up -d --wait postgres
        else
            step docker compose up -d --wait --no-recreate postgres
        fi
        export DATABASE_URL="postgres://motile:motile@127.0.0.1:$(docker compose port postgres 5432 | sed 's/.*://')/motile"
        return
    fi
    command -v initdb >/dev/null || PATH="$(brew --prefix postgresql@17 2>/dev/null)/bin:$PATH"
    command -v initdb >/dev/null || { echo "The tests need Postgres: Docker, or brew install postgresql@17" >&2; exit 1; }
    pg="$PWD/build/check/pg"
    [ -d "$pg" ] || initdb -D "$pg" -U motile --auth=trust >/dev/null
    pg_ctl -D "$pg" -o "-p $port -k /tmp -c listen_addresses=127.0.0.1" -l "$pg.log" -w start >/dev/null
    trap 'pg_ctl -D "$pg" stop -m fast >/dev/null; release_ports' EXIT
    export DATABASE_URL="postgres://motile@127.0.0.1:$port/postgres"
}

ran=()

if touches rust; then
    ran+=(rust)
    database
    step cargo fmt --all --check
    step cargo clippy --workspace --all-targets -- -D warnings
    # The server's Windows code, which only CI's Windows job compiles otherwise.
    if command -v cargo-xwin >/dev/null && command -v clang-cl >/dev/null; then
        step cargo xwin clippy --target x86_64-pc-windows-msvc -p motile-server -p motile-protocol --all-targets -- -D warnings
    fi
    if command -v cargo-nextest >/dev/null; then
        step cargo nextest run --workspace --no-fail-fast
    else
        step cargo test --workspace
    fi
fi

if touches gpui; then
    ran+=(gpui)
    (
        cd apps/gpui
        step scripts/patch-crates.sh
        step cargo fmt --check
        step cargo clippy --all-targets -- -D warnings
        step cargo test
    )
fi

if touches android; then
    ran+=(android)
    [ -d /opt/homebrew/opt/openjdk@21 ] && export JAVA_HOME="${JAVA_HOME:-/opt/homebrew/opt/openjdk@21}"
    [ -d "$HOME/Library/Android/sdk" ] && export ANDROID_HOME="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
    (cd apps/android && step ./gradlew lintDebug testDebugUnitTest assembleDebug)
fi

if touches apple; then
    ran+=(apple)
    step packages/apple/scripts/check-ui.sh
    if [ "$(uname)" = Darwin ]; then
        # Without LTO, as CI builds it, which only the release needs.
        step cargo build --profile quick -p motile-core --lib
        export MOTILE_CORE_LIB_DIR="$PWD/target/quick"
        (cd apps/macos && step swift build --target Motile)
        step swift test --package-path packages/apple
    fi
fi

if touches web; then
    ran+=(web)
    step pnpm install --frozen-lockfile
    step pnpm -r lint
    step pnpm -r typecheck
    step pnpm -r build
fi

if [ ${#ran[@]} -eq 0 ]; then
    echo "Nothing CI checks changed."
    exit 0
fi
printf '\n\033[1;32mPassed: %s\033[0m\n' "${ran[*]}"
