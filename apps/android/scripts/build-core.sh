#!/usr/bin/env bash
# Builds the Rust core for Android as libmotile_android.so, into app/build/jniLibs/<abi>, which
# Gradle packs into the app, and for this machine into app/build/hostLibs, which the unit tests lay
# programs out with. Gradle runs it before it builds the app.
#
#   scripts/build-core.sh [android|host [cargo arguments]]
#   MOTILE_ABIS=arm64-v8a,x86_64 MOTILE_PROFILE=release scripts/build-core.sh android
#
# Without an argument it builds both; the host's build takes more packages to build alongside.
# MOTILE_ABIS lists the ABIs, arm64-v8a without it: phones and the emulator on a Mac. MOTILE_PROFILE
# is Cargo's profile, quick (release without LTO) without it; CI's checks build dev.
# Needs cargo-ndk, the Android NDK and Rust's aarch64-linux-android or x86_64-linux-android target.
set -euo pipefail
cd "$(dirname "$0")/.."
ANDROID="$(pwd)"
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Library/Android/sdk}"

WHAT="${1:-both}"
shift || true
PROFILE="${MOTILE_PROFILE:-quick}"
# Where Cargo puts what the profile builds.
OUT="$PROFILE"
[ "$PROFILE" = dev ] && OUT=debug
ABIS="$(echo "${MOTILE_ABIS:-arm64-v8a}" | tr ',' ' ')"
cd ../..

if [ "$WHAT" != host ]; then
    export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$(ls -d "$ANDROID_HOME"/ndk/* | sort -V | tail -1)}"
    export ANDROID_NDK_ROOT="$ANDROID_NDK_HOME"
    # whisper-rs-sys links ggml-blas whenever it is built on a Mac, which Android has no use for.
    if [ "$(uname)" = Darwin ]; then
        blas="$(pwd)/target/android-no-blas"
        mkdir -p "$blas"
        printf '!<arch>\n' > "$blas/libggml-blas.a"
        export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="-L native=$blas"
        export CARGO_TARGET_X86_64_LINUX_ANDROID_RUSTFLAGS="-L native=$blas"
    fi
    targets=()
    for abi in $ABIS; do targets+=(-t "$abi"); done
    cargo ndk "${targets[@]}" --platform 29 build --profile "$PROFILE" -p motile-android

    # Only the core: cargo-ndk would copy every library the build made.
    rm -rf "$ANDROID/app/build/jniLibs"
    for abi in $ABIS; do
        case "$abi" in
            arm64-v8a) triple=aarch64-linux-android ;;
            x86_64) triple=x86_64-linux-android ;;
            *) echo "Unknown ABI $abi" >&2; exit 1 ;;
        esac
        mkdir -p "$ANDROID/app/build/jniLibs/$abi"
        cp "target/$triple/$OUT/libmotile_android.so" "$ANDROID/app/build/jniLibs/$abi/"
    done
fi

if [ "$WHAT" != android ]; then
    cargo build --profile "$PROFILE" -p motile-android "$@"
    rm -rf "$ANDROID/app/build/hostLibs"
    mkdir -p "$ANDROID/app/build/hostLibs"
    for library in "target/$OUT/libmotile_android.so" "target/$OUT/libmotile_android.dylib"; do
        if [ -f "$library" ]; then cp "$library" "$ANDROID/app/build/hostLibs/"; fi
    done
fi
