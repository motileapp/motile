#!/usr/bin/env bash
# Builds Motile.app into apps/macos/build. Needs Xcode 26 or later and Rust.
#
#   scripts/build-app.sh [--open]
#
# MOTILE_AUTH_URL, if set, becomes the auth server the client signs in with (default https://auth.motile.app).
# MOTILE_SIGN_IDENTITY, if set, is the Developer ID certificate the client is signed with.
# MOTILE_DEV_BUILD=1 builds the dev app's client into build/Motile Dev.app instead, optimized but a file
# at a time, so on every core and only what changed. It isn't for judging speed.
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT="$(cd ../.. && pwd)"
APP="build/Motile.app"
SWIFT=(swift build -c release)
if [ -n "${MOTILE_DEV_BUILD:-}" ]; then
    APP="build/Motile Dev.app"
    SWIFT=(swift build -c debug -Xswiftc -O --scratch-path .build/dev)
fi
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)"

echo "▸ Building the core…"
LINK_FLAGS="$(scripts/build-core.sh)"
export MOTILE_CORE_LIB_DIR="$ROOT/target/release"
if [ -n "$LINK_FLAGS" ]; then
    export MOTILE_CORE_LINK_FLAGS="$LINK_FLAGS"
fi

echo "▸ Building the client…"
"${SWIFT[@]}"
BINARY="$("${SWIFT[@]}" --show-bin-path)/Motile"

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BINARY" "$APP/Contents/MacOS/Motile"
cp -R "$ROOT/packages/apple/Sources/MotileKit/Fonts" "$APP/Contents/Resources/Fonts"
cp -R "$ROOT/packages/apple/Sources/MotileKit/Map" "$APP/Contents/Resources/Map"

# The Icon Composer icon becomes Assets.car for macOS 26, and AppIcon.icns for the ones before.
xcrun actool "$PWD/Resources/AppIcon.icon" --compile "$PWD/$APP/Contents/Resources" \
    --platform macosx --target-device mac --minimum-deployment-target 14.0 \
    --app-icon AppIcon --output-partial-info-plist "$(mktemp)" >/dev/null
test -f "$APP/Contents/Resources/Assets.car" && test -f "$APP/Contents/Resources/AppIcon.icns"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Motile</string>
    <key>CFBundleDisplayName</key><string>Motile</string>
    <key>CFBundleExecutable</key><string>Motile</string>
    <key>CFBundleIdentifier</key><string>app.motile.motile</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$VERSION</string>
    <key>CFBundleVersion</key><string>$VERSION</string>
    <key>CFBundleIconFile</key><string>AppIcon</string>
    <key>CFBundleIconName</key><string>AppIcon</string>
    <key>LSMinimumSystemVersion</key><string>14.0</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
    <key>NSPrincipalClass</key><string>NSApplication</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSSupportsAutomaticTermination</key><false/>
    <key>NSLocalNetworkUsageDescription</key><string>Motile connects straight to your server when it is on the same network.</string>
    <key>NSMicrophoneUsageDescription</key><string>Motile writes out what you dictate, where you choose in Settings, Voice.</string>
    <key>NSSpeechRecognitionUsageDescription</key><string>Motile writes out what you dictate with this Mac’s speech recognition.</string>
    <key>CFBundleURLTypes</key>
    <array>
        <dict>
            <key>CFBundleURLName</key><string>app.motile.motile</string>
            <key>CFBundleURLSchemes</key><array><string>motile</string></array>
        </dict>
    </array>
    <key>MotileAuthURL</key><string>${MOTILE_AUTH_URL:-https://auth.motile.app}</string>
</dict>
</plist>
PLIST

if [ -n "${MOTILE_SIGN_IDENTITY:-}" ]; then
    codesign --force --options runtime --timestamp --entitlements Resources/Motile.entitlements --sign "$MOTILE_SIGN_IDENTITY" "$APP"
else
    codesign --force --deep --sign - "$APP" >/dev/null
fi
echo "✓ Built apps/macos/$APP"
if [ "${1:-}" = "--open" ]; then open "$APP"; fi
