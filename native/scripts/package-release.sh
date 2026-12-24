#!/bin/sh
# Packages a built Tern for release: dist/Tern-<v>.zip (what the in-app updater installs), dist/Tern-<v>.pkg (first install)
# and dist/latest.json (what Tern checks). CI runs it on every pull request (ci.yml);
# publish.py adds the notes and Tern Server and publishes.
#   scripts/package-release.sh [notes-file]        (run after make-installer.sh)
# RELEASES_REPO (default tern-ide/Tern) and TERN_DL_BASE (a different download base, for tests) can be set.
set -e
cd "$(dirname "$0")/.."
V=$(grep '^version' Cargo.toml | head -1 | cut -d'"' -f2)
REPO=${RELEASES_REPO:-tern-ide/Tern}
BASE=${TERN_DL_BASE:-https://github.com/$REPO/releases/download/v$V}
APP="target/release/Tern.app"
[ -d "$APP" ] || { echo "build first: scripts/make-installer.sh" >&2; exit 1; }
[ "$(defaults read "$PWD/$APP/Contents/Info.plist" CFBundleShortVersionString)" = "$V" ] || { echo "the app is not version $V" >&2; exit 1; }
rm -rf dist; mkdir -p dist
ditto -c -k --keepParent "$APP" "dist/Tern-$V.zip"
cp "installer/Tern-$V.pkg" "dist/Tern-$V.pkg"
cp "installer/Tern-$V.dmg" "dist/Tern-$V.dmg"
# the same files under fixed names: releases/latest/download/Tern.dmg always serves the newest (the website links there)
cp "dist/Tern-$V.dmg" dist/Tern.dmg; cp "dist/Tern-$V.pkg" dist/Tern.pkg
SUM=$(shasum -a 256 "dist/Tern-$V.zip" | cut -d' ' -f1)
NOTES=""; [ -n "$1" ] && [ -f "$1" ] && NOTES=$(cat "$1")
SIZE=$(stat -f %z "dist/Tern-$V.zip")
python3 - "$V" "$BASE" "$SUM" "$NOTES" "$SIZE" > dist/latest.json <<'PY'
import json, sys, datetime
v, base, s, notes, size = sys.argv[1:6]
print(json.dumps({"version": v, "notes": notes, "zip": f"{base}/Tern-{v}.zip", "sha256": s, "size": int(size), "pkg": f"{base}/Tern-{v}.pkg",
                  "date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d")}, indent=2))
PY
ls -lh dist
