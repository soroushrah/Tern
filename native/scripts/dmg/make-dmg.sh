#!/bin/sh
# Makes Tern's .dmg with its designed window: background (arrow, first-launch help), icons in place.
#   scripts/dmg/make-dmg.sh <Tern.app> <out.dmg>
# Finder itself lays the window out (AppleScript): since macOS 26 Finder shows a background only when it set it itself.
# If Finder cannot be driven (no permission), a plain .dmg is made instead.
set -e
APP="$1"; OUT="$2"; HERE="$(cd "$(dirname "$0")" && pwd)"
WORK="$(mktemp -d)"; trap 'hdiutil detach "$WORK/mnt" -quiet -force 2>/dev/null || true; rm -rf "$WORK"' EXIT
mkdir -p "$WORK/src/.background" "$WORK/mnt"
cp -R "$APP" "$WORK/src/Tern.app"; ln -s /Applications "$WORK/src/Applications"
tiffutil -cathidpicheck "$HERE/background.png" "$HERE/background@2x.png" -out "$WORK/src/.background/background.tiff" >/dev/null 2>&1 || cp "$HERE/background.png" "$WORK/src/.background/background.tiff"
SIZE=$(( $(du -sm "$WORK/src" | cut -f1) + 40 ))
plain() { rm -f "$OUT"; hdiutil create -quiet -volname "Tern" -srcfolder "$WORK/src" -ov -format UDZO "$OUT"; }
hdiutil create -quiet -size ${SIZE}m -fs HFS+ -volname "Tern" -srcfolder "$WORK/src" -format UDRW -ov "$WORK/rw.dmg"
DEV=$(hdiutil attach "$WORK/rw.dmg" -readwrite -noverify -noautoopen -mountpoint "$WORK/mnt" | grep -E '^/dev/' | head -1 | awk '{print $1}')
# the window: 660 × 440, no toolbar, icons 112 at their places on the background
if osascript <<OSA
tell application "Finder"
  set d to (POSIX file "$WORK/mnt") as alias
  open d
  set w to container window of d
  set current view of w to icon view
  set toolbar visible of w to false
  set statusbar visible of w to false
  set the bounds of w to {200, 140, 860, 608}
  set o to icon view options of w
  set arrangement of o to not arranged
  set icon size of o to 112
  set text size of o to 13
  set background picture of o to file ".background:background.tiff" of d
  set position of item "Tern.app" of d to {170, 196}
  set position of item "Applications" of d to {490, 196}
  update d without registering applications
  delay 1
  close w
end tell
OSA
then
  sync; sleep 1
  hdiutil detach "$DEV" -quiet || hdiutil detach "$DEV" -quiet -force
  rm -f "$OUT"; hdiutil convert "$WORK/rw.dmg" -quiet -format UDZO -o "$OUT"
  echo "dmg: designed window"
else
  echo "dmg: Finder could not be driven; making a plain one" >&2
  hdiutil detach "$DEV" -quiet -force || true
  plain
fi
