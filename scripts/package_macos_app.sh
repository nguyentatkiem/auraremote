#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
APP_DIR="$ROOT_DIR/dist/AuraRemote.app"
BIN_SRC="$ROOT_DIR/target/release/auraremote"

if [ ! -f "$BIN_SRC" ]; then
  echo "Release binary not found. Building..."
  cargo build --release --manifest-path "$ROOT_DIR/Cargo.toml"
fi

rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

cp "$BIN_SRC" "$APP_DIR/Contents/MacOS/auraremote-bin"
chmod +x "$APP_DIR/Contents/MacOS/auraremote-bin"

# Compile & bundle GPU ScreenCaptureKit 30-60 FPS + System Audio helper
SCK_SRC="$ROOT_DIR/target/release/auraremote-sck"
if command -v swiftc >/dev/null 2>&1; then
  swiftc -O -parse-as-library -module-cache-path /tmp/swift-cache "$ROOT_DIR/scripts/sck_stream.swift" -o "$SCK_SRC"
  cp "$SCK_SRC" "$APP_DIR/Contents/MacOS/auraremote-sck"
  chmod +x "$APP_DIR/Contents/MacOS/auraremote-sck"

  # Compile native macOS Menu Bar UI (zero Terminal windows, native QR code popover!)
  swiftc -O -module-cache-path /tmp/swift-cache "$ROOT_DIR/scripts/menubar_app.swift" -o "$APP_DIR/Contents/MacOS/AuraRemote"
  chmod +x "$APP_DIR/Contents/MacOS/AuraRemote"
else
  cp "$BIN_SRC" "$APP_DIR/Contents/MacOS/AuraRemote"
  chmod +x "$APP_DIR/Contents/MacOS/AuraRemote"
fi

cat > "$APP_DIR/Contents/Info.plist" << 'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key>
  <string>AuraRemote</string>
  <key>CFBundleDisplayName</key>
  <string>AuraRemote</string>
  <key>CFBundleIdentifier</key>
  <string>dev.auraremote.host</string>
  <key>CFBundleVersion</key>
  <string>1.0.0</string>
  <key>CFBundleShortVersionString</key>
  <string>1.0.0</string>
  <key>CFBundleExecutable</key>
  <string>AuraRemote</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>LSUIElement</key>
  <true/>
  <key>LSMinimumSystemVersion</key>
  <string>13.0</string>
  <key>NSScreenCaptureUsageDescription</key>
  <string>AuraRemote streams your desktop &amp; audio securely over P2P Tailscale/LAN/Internet and enables AI Vision.</string>
  <key>NSAppleEventsUsageDescription</key>
  <string>AuraRemote uses Accessibility events to control your mouse and keyboard remotely.</string>
</dict>
</plist>
EOF

echo "Packaged macOS Menu Bar app bundle at: $APP_DIR"
du -sh "$APP_DIR"
