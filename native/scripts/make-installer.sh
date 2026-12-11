#!/bin/sh
# Builds Tern and packages it: installer/Tern-<version>.pkg → /Applications/Tern.app
# It replaces the old web-view Tern (same bundle id). Sessions and settings are imported from the old
# app's WebKit storage on first launch; that storage is left untouched.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$HOME/.cargo/bin:$PATH"
VERSION=$(grep '^version' Cargo.toml | head -1 | cut -d'"' -f2)
[ "$1" = "--no-build" ] || cargo build --release
APP="target/release/Tern.app"
rm -rf "$APP"; mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/tern-native "$APP/Contents/MacOS/Tern"
cp ../src-tauri/icons/icon.icns "$APP/Contents/Resources/Tern.icns"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Tern</string>
  <key>CFBundleDisplayName</key><string>Tern</string>
  <key>CFBundleIdentifier</key><string>dev.tern.ide</string>
  <key>CFBundleExecutable</key><string>Tern</string>
  <key>CFBundleIconFile</key><string>Tern</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSAppTransportSecurity</key><dict><key>NSAllowsArbitraryLoadsInWebContent</key><true/><key>NSAllowsLocalNetworking</key><true/></dict>
  <key>NSLocalNetworkUsageDescription</key><string>Tern finds your other Mac on this network to connect to it directly (remote projects).</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
  <key>CFBundleDocumentTypes</key><array><dict>
    <key>CFBundleTypeName</key><string>Folder or file</string><key>CFBundleTypeRole</key><string>Editor</string><key>LSHandlerRank</key><string>Alternate</string>
    <key>LSItemContentTypes</key><array><string>public.folder</string><string>public.text</string><string>public.source-code</string><string>public.data</string></array>
  </dict></array>
</dict></plist>
PLIST
codesign --force --deep -s - "$APP" >/dev/null 2>&1 || true
OUT="installer"; STAGE="$OUT/.stage"; rm -rf "$STAGE"; mkdir -p "$STAGE/pkgroot/Applications" "$STAGE/pkgroot/usr/local/bin" "$STAGE/scripts" "$STAGE/dmg"
cp -R "$APP" "$STAGE/pkgroot/Applications/Tern.app"
# the `tern` command: `tern .` opens the current folder (the same script as the web-view app's)
cp ../scripts/tern "$STAGE/pkgroot/usr/local/bin/tern"; chmod 755 "$STAGE/pkgroot/usr/local/bin/tern"
# The old app is removed first: installing over it would mix its files into the new bundle.
cat > "$STAGE/scripts/preinstall" <<'PRE'
#!/bin/sh
pkill -x tern >/dev/null 2>&1; pkill -x Tern >/dev/null 2>&1; sleep 1
rm -rf "/Applications/Tern.app" "/Applications/Tern Native.app"
exit 0
PRE
chmod 755 "$STAGE/scripts/preinstall"
cat > "$STAGE/scripts/postinstall" <<'POST'
#!/bin/sh
# the app belongs to the person using this Mac, so Tern can update itself without a password
U=$(/usr/bin/stat -f%Su /dev/console 2>/dev/null)
[ -n "$U" ] && [ "$U" != "root" ] && /usr/sbin/chown -R "$U" "/Applications/Tern.app"
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "/Applications/Tern.app" >/dev/null 2>&1
exit 0
POST
chmod 755 "$STAGE/scripts/postinstall"
pkgbuild --analyze --root "$STAGE/pkgroot" "$STAGE/components.plist" >/dev/null
plutil -replace 0.BundleIsRelocatable -bool NO "$STAGE/components.plist"
pkgbuild --root "$STAGE/pkgroot" --component-plist "$STAGE/components.plist" --scripts "$STAGE/scripts" --identifier dev.tern.ide.pkg --version "$VERSION" --install-location / "$OUT/Tern-$VERSION.pkg" >/dev/null
# .dmg: drag to Applications (then Tern menu → Install 'tern' Command…)
cp -R "$APP" "$STAGE/dmg/Tern.app"; ln -s /Applications "$STAGE/dmg/Applications"
# the designed window (background with the arrow and the first-launch help, icons in place): scripts/dmg/make-dmg.sh
# (Finder lays it out; a plain .dmg when Finder cannot be driven). hdiutil sometimes fails with "Resource busy" (it did
# on a GitHub runner for v0.1.5): try again
ok=0
for try in 1 2 3 4 5; do
  if scripts/dmg/make-dmg.sh "$STAGE/dmg/Tern.app" "$OUT/Tern-$VERSION.dmg"; then ok=1; break; fi
  echo "making the .dmg failed (try $try); trying again" >&2; sleep $((try * 3))
done
[ "$ok" = 1 ] || { echo "could not make the .dmg" >&2; exit 1; }
rm -rf "$STAGE"
ls -lh "$OUT"
