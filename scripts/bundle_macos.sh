#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
APP_NAME="TinyHand"
VERSION="${TINYHAND_VERSION:-0.1.0}"
BUNDLE_DIR="$ROOT_DIR/dist/$APP_NAME.app"
CONTENTS="$BUNDLE_DIR/Contents"
MACOS_DIR="$CONTENTS/MacOS"
ENTITLEMENTS="$ROOT_DIR/packaging/entitlements.plist"
SIGN_IDENTITY="${SIGN_IDENTITY:--}"

echo "==> Building release binaries (tinyhand + tinyhand-ui)..."
cargo build --release --manifest-path "$ROOT_DIR/Cargo.toml"

echo "==> Creating macOS app bundle at $BUNDLE_DIR..."
rm -rf "$BUNDLE_DIR"
mkdir -p "$MACOS_DIR" "$CONTENTS/Resources"

cp "$ROOT_DIR/target/release/tinyhand" "$MACOS_DIR/tinyhand"
cp "$ROOT_DIR/target/release/tinyhand-ui" "$MACOS_DIR/tinyhand-ui"

if [ -f "$ROOT_DIR/packaging/AppIcon.icns" ]; then
    cp "$ROOT_DIR/packaging/AppIcon.icns" "$CONTENTS/Resources/AppIcon.icns"
fi

cat > "$CONTENTS/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>TinyHand</string>
    <key>CFBundleDisplayName</key>
    <string>TinyHand</string>
    <key>CFBundleIdentifier</key>
    <string>com.tinyhand.app</string>
    <key>CFBundleVersion</key>
    <string>${VERSION}</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
    <key>CFBundleExecutable</key>
    <string>tinyhand</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>LSUIElement</key>
    <true/>
    <key>NSMicrophoneUsageDescription</key>
    <string>TinyHand needs microphone access to transcribe your speech locally offline.</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
PLIST

# Sign inside-out (avoid deprecated --deep). Supports Developer ID + Hardened Runtime when SIGN_IDENTITY is set.
if [ "$SIGN_IDENTITY" = "-" ]; then
    echo "==> Ad-hoc code signing inner binaries and bundle..."
    codesign --force --sign - "$MACOS_DIR/tinyhand-ui"
    codesign --force --sign - "$MACOS_DIR/tinyhand"
    codesign --force --sign - "$BUNDLE_DIR"
else
    echo "==> Signing with Developer ID ($SIGN_IDENTITY) and Hardened Runtime..."
    codesign --force --options runtime --timestamp --entitlements "$ENTITLEMENTS" --sign "$SIGN_IDENTITY" "$MACOS_DIR/tinyhand-ui"
    codesign --force --options runtime --timestamp --entitlements "$ENTITLEMENTS" --sign "$SIGN_IDENTITY" "$MACOS_DIR/tinyhand"
    codesign --force --options runtime --timestamp --entitlements "$ENTITLEMENTS" --sign "$SIGN_IDENTITY" "$BUNDLE_DIR"
fi

codesign --verify --strict --verbose=2 "$BUNDLE_DIR"

echo "==> Done! Bundle ready at:"
echo "    $BUNDLE_DIR"
echo "    Run with: open \"$BUNDLE_DIR\""
