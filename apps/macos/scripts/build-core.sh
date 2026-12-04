#!/usr/bin/env bash
# Builds the core's static library for the Mac into target/release, and prints what it needs from
# the system to link, as rustc reports it. Everything on the Mac builds the core this way: another
# command line would build it again.
set -euo pipefail
cd "$(dirname "$0")/../../.."
cargo rustc --release -p motile-core --lib -- --print native-static-libs 2>&1 \
    | tee /dev/stderr | sed -n 's/.*native-static-libs: //p' | tail -1
