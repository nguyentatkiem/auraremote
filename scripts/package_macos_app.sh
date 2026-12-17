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

# Bundle GPU ScreenCaptureKit 30-60 FPS fast-path helper
SCK_SRC="$ROOT_DIR/target/release/auraremote-sck"
if [ ! -f "$SCK_SRC" ] && command -v swiftc >/dev/null 2>&1; then
  swiftc -O -parse-as-library -module-cache-path /tmp/swift-cache "$ROOT_DIR/scripts/sck_stream.swift" -o "$SCK_SRC"
fi
if [ -f "$SCK_SRC" ]; then
  cp "$SCK_SRC" "$APP_DIR/Contents/MacOS/auraremote-sck"
  chmod +x "$APP_DIR/Contents/MacOS/auraremote-sck"
fi

# Launcher script opens Terminal with AuraRemote QR + connection info
cat > "$APP_DIR/Contents/MacOS/AuraRemote" << 'EOF'
#!/usr/bin/env bash
DIR="$(cd "$(dirname "$0")" && pwd)"
osascript -e "tell application \"Terminal\" to do script \"'$DIR/auraremote-bin'\""
osascript -e 'tell application "Terminal" to activate'
EOF
chmod +x "$APP_DIR/Contents/MacOS/AuraRemote"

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
  <string>0.3.0</string>
  <key>CFBundleShortVersionString</key>
  <string>0.3.0</string>
  <key>CFBundleExecutable</key>
  <string>AuraRemote</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>LSMinimumSystemVersion</key>
  <string>13.0</string>
  <key>NSScreenCaptureUsageDescription</key>
  <string>AuraRemote streams your desktop securely over P2P Tailscale/LAN and enables AI Vision features.</string>
  <key>NSAppleEventsUsageDescription</key>
  <string>AuraRemote uses Accessibility events to control your mouse and keyboard remotely.</string>
</dict>
</plist>
EOF

echo "Packaged macOS app bundle at: $APP_DIR"
du -sh "$APP_DIR"
