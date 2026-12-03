#!/bin/sh
# Builds Tern and packages it two ways (macOS only):
#   Tern-<version>.pkg  double-click installer: Tern.app -> /Applications and the `tern` command -> /usr/local/bin
#   Tern-<version>.dmg  drag-to-Applications disk image (run "Install 'tern' Command…" from the Tern menu afterwards)
set -e
cd "$(dirname "$0")/.."
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"
VERSION=$(node -p "require('./src-tauri/tauri.conf.json').version")
[ "$1" = "--no-build" ] || npm run tauri build -- --bundles app
APP="src-tauri/target/release/bundle/macos/Tern.app"
[ -d "$APP" ] || { echo "Tern.app not found; build first"; exit 1; }
OUT="installer"; STAGE="$OUT/.stage"; rm -rf "$OUT"; mkdir -p "$STAGE/pkgroot/Applications" "$STAGE/pkgroot/usr/local/bin" "$STAGE/scripts" "$STAGE/dmg"

# --- .pkg
cp -R "$APP" "$STAGE/pkgroot/Applications/Tern.app"
cp scripts/tern "$STAGE/pkgroot/usr/local/bin/tern"; chmod 755 "$STAGE/pkgroot/usr/local/bin/tern"
cat > "$STAGE/scripts/postinstall" <<'POST'
#!/bin/sh
# make Spotlight and Launch Services notice the app right away
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f /Applications/Tern.app >/dev/null 2>&1
mdimport /Applications/Tern.app >/dev/null 2>&1
exit 0
POST
chmod 755 "$STAGE/scripts/postinstall"
pkgbuild --analyze --root "$STAGE/pkgroot" "$STAGE/components.plist" >/dev/null
plutil -replace 0.BundleIsRelocatable -bool NO "$STAGE/components.plist"   # always replace /Applications/Tern.app, never a stray copy
pkgbuild --root "$STAGE/pkgroot" --component-plist "$STAGE/components.plist" --scripts "$STAGE/scripts" \
  --identifier dev.tern.ide.pkg --version "$VERSION" --install-location / "$OUT/Tern-$VERSION.pkg" >/dev/null

# --- .dmg
cp -R "$APP" "$STAGE/dmg/Tern.app"; ln -s /Applications "$STAGE/dmg/Applications"
hdiutil create -quiet -volname "Tern" -srcfolder "$STAGE/dmg" -ov -format UDZO "$OUT/Tern-$VERSION.dmg"
rm -rf "$STAGE"
ls -lh "$OUT"
