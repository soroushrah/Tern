#!/bin/sh
# Builds the native Tern and packages it: installer/Tern-Native-<version>.pkg → /Applications/Tern Native.app
# It installs next to today's Tern (its own bundle id), so both can be used while comparing.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$HOME/.cargo/bin:$PATH"
VERSION=$(grep '^version' Cargo.toml | head -1 | cut -d'"' -f2)
[ "$1" = "--no-build" ] || cargo build --release
APP="target/release/Tern Native.app"
rm -rf "$APP"; mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/tern-native "$APP/Contents/MacOS/tern-native"
cp ../src-tauri/icons/icon.icns "$APP/Contents/Resources/Tern.icns"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Tern Native</string>
  <key>CFBundleDisplayName</key><string>Tern Native</string>
  <key>CFBundleIdentifier</key><string>dev.tern.native</string>
  <key>CFBundleExecutable</key><string>tern-native</string>
  <key>CFBundleIconFile</key><string>Tern</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
  <key>CFBundleDocumentTypes</key><array><dict>
    <key>CFBundleTypeName</key><string>Folder or file</string><key>CFBundleTypeRole</key><string>Editor</string><key>LSHandlerRank</key><string>Alternate</string>
    <key>LSItemContentTypes</key><array><string>public.folder</string><string>public.text</string><string>public.source-code</string><string>public.data</string></array>
  </dict></array>
</dict></plist>
PLIST
codesign --force --deep -s - "$APP" >/dev/null 2>&1 || true
OUT="installer"; STAGE="$OUT/.stage"; rm -rf "$STAGE"; mkdir -p "$STAGE/pkgroot/Applications" "$STAGE/scripts"
cp -R "$APP" "$STAGE/pkgroot/Applications/Tern Native.app"
cat > "$STAGE/scripts/postinstall" <<'POST'
#!/bin/sh
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "/Applications/Tern Native.app" >/dev/null 2>&1
exit 0
POST
chmod 755 "$STAGE/scripts/postinstall"
pkgbuild --analyze --root "$STAGE/pkgroot" "$STAGE/components.plist" >/dev/null
plutil -replace 0.BundleIsRelocatable -bool NO "$STAGE/components.plist"
pkgbuild --root "$STAGE/pkgroot" --component-plist "$STAGE/components.plist" --scripts "$STAGE/scripts" --identifier dev.tern.native.pkg --version "$VERSION" --install-location / "$OUT/Tern-Native-$VERSION.pkg" >/dev/null
rm -rf "$STAGE"
ls -lh "$OUT"
