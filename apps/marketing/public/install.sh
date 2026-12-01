#!/bin/sh
# Installs the Motile server on this machine and links it to your account:
#
#   curl -fsSL https://motile.app/i | sh -s -- <code>
#
# The code comes from the install command the Motile client shows. /install.sh, its old address,
# serves the same script. MOTILE_AUTH_URL links the server
# with another auth server than Motile's, and MOTILE_DOWNLOAD_URL downloads it from another place
# than the latest release. The binary goes to ~/.local/bin, where the server can update itself
# without a password, and to /usr/local/bin when root installs it on Linux.
set -eu

DOWNLOAD_URL="${MOTILE_DOWNLOAD_URL:-https://github.com/motileapp/motile/releases/latest/download}"

fail() {
    echo "motile: $1" >&2
    exit 1
}

as_root() {
    if [ "$(id -u)" = 0 ]; then
        "$@"
        return
    fi
    command -v sudo >/dev/null 2>&1 || fail "installing to $BINARY needs root; run this as root or install sudo"
    sudo "$@"
}

download() {
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL "$1" -o "$2"
        return
    fi
    command -v wget >/dev/null 2>&1 || fail "curl or wget is needed"
    wget -qO "$2" "$1"
}

# Puts the binary in place in one step, so a running server is replaced, not overwritten.
place() {
    if mkdir -p "$(dirname "$BINARY")" 2>/dev/null && [ -w "$(dirname "$BINARY")" ]; then
        cp "$1" "$BINARY.new"
        mv -f "$BINARY.new" "$BINARY"
        return
    fi
    as_root cp "$1" "$BINARY.new"
    as_root mv -f "$BINARY.new" "$BINARY"
}

main() {
    BINARY="$HOME/.local/bin/motile"
    case "$(uname -s)-$(uname -m)" in
        Linux-x86_64 | Linux-amd64) target=x86_64-unknown-linux-musl ;;
        Linux-aarch64 | Linux-arm64) target=aarch64-unknown-linux-musl ;;
        Darwin-arm64) target=aarch64-apple-darwin ;;
        Darwin-*) fail "servers run on Apple silicon Macs; this Mac has an Intel processor" ;;
        *) fail "unsupported machine: $(uname -s) $(uname -m)" ;;
    esac
    if [ "$(uname -s)" = Linux ] && [ "$(id -u)" = 0 ]; then
        BINARY=/usr/local/bin/motile
    fi

    tmp="$(mktemp -d)"
    trap 'rm -rf "$tmp"' EXIT

    echo "Downloading Motile…"
    download "$DOWNLOAD_URL/motile-$target.tar.gz" "$tmp/motile.tar.gz" || fail "the download failed"
    tar -xzf "$tmp/motile.tar.gz" -C "$tmp"
    chmod 755 "$tmp/motile"

    place "$tmp/motile"

    "$BINARY" setup "$@"

    if [ "$(command -v motile 2>/dev/null)" != "$BINARY" ]; then
        echo "To use motile status and motile logs, add $(dirname "$BINARY") to your PATH, or open a new shell."
    fi
}

main "$@"
