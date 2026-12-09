#!/bin/sh
# Ship a new Tern version.
#
#   scripts/release.sh                     next patch version (0.1.1 → 0.1.2); asks for the notes in your editor
#   scripts/release.sh 0.2.0 "- New thing" "- Fixed thing"     a given version, notes as lines
#   scripts/release.sh minor               0.1.4 → 0.2.0
#   scripts/release.sh --local ...         build and publish from this Mac instead of GitHub Actions
#   scripts/release.sh --setup             once: create the public releases repo and the CI secret
#
# Normal path: bumps the version, commits it, tags vX.Y.Z (the tag's message = the release notes) and pushes only the tag.
# GitHub Actions (.github/workflows/release-native.yml) then builds, tests and publishes; every Tern sees it within hours
# (or at once with Settings → Check for updates).
set -e
cd "$(dirname "$0")/.."
REPO=${RELEASES_REPO:-soroushrah/tern-releases}
SRC_REPO=${SOURCE_REPO:-soroushrah/Tern}
command -v gh >/dev/null || { echo "Install the GitHub CLI first: brew install gh" >&2; exit 1; }
gh auth status >/dev/null 2>&1 || { echo "Sign in to GitHub first: gh auth login" >&2; exit 1; }

if [ "$1" = "--setup" ]; then
  if ! gh repo view "$REPO" >/dev/null 2>&1; then
    gh repo create "$REPO" --public --description "Tern releases (built apps only). Install: download the .pkg from the latest release." --add-readme
  fi
  echo "The release workflow needs a token that can create releases on $REPO."
  echo "Paste a fine-grained token (github.com/settings/personal-access-tokens: repository $REPO, Contents: read and write),"
  printf "or press Enter to use your current gh sign-in token: "
  read -r TOK
  [ -n "$TOK" ] || TOK=$(gh auth token)
  printf %s "$TOK" | gh secret set RELEASES_TOKEN -R "$SRC_REPO"
  echo "Done: $REPO exists and $SRC_REPO has the RELEASES_TOKEN secret."
  exit 0
fi

LOCAL=0; [ "$1" = "--local" ] && { LOCAL=1; shift; }
CUR=$(grep '^version' Cargo.toml | head -1 | cut -d'"' -f2)
BUMP=${1:-patch}; [ $# -gt 0 ] && shift
NEW=$(python3 - "$CUR" "$BUMP" <<'PY'
import sys, re
cur, b = sys.argv[1], sys.argv[2]
M, m, p = (int(x) for x in cur.split("-")[0].split("."))
if b == "patch": print(f"{M}.{m}.{p+1}")
elif b == "minor": print(f"{M}.{m+1}.0")
elif b == "major": print(f"{M+1}.0.0")
elif re.fullmatch(r"\d+\.\d+\.\d+(-[0-9A-Za-z.]+)?", b.lstrip("v")): print(b.lstrip("v"))
else: sys.exit(f"not a version: {b}")
PY
)
TAG="v$NEW"
git rev-parse "$TAG" >/dev/null 2>&1 && { echo "$TAG already exists" >&2; exit 1; }
[ -z "$(git status --porcelain -- . ../src-tauri/src)" ] || { echo "Commit or stash your changes first (native/ and src-tauri/src must be clean)." >&2; exit 1; }

NOTES=$(mktemp)
if [ $# -gt 0 ]; then
  for l in "$@"; do echo "$l" >> "$NOTES"; done
else
  LAST=$(git describe --tags --abbrev=0 --match 'v*' 2>/dev/null || true)
  { echo "# What's new in Tern $NEW — one change per line, starting with '- '. Lines starting with # are ignored."
    echo "# Commits since ${LAST:-the beginning}:"
    git log --format='#   %s' ${LAST:+$LAST..}HEAD -- . ../src-tauri/src | head -40
    echo ""; echo "- "; } > "$NOTES"
  ${EDITOR:-vi} "$NOTES"
  grep -v '^#' "$NOTES" | sed '/^- *$/d' > "$NOTES.clean"; mv "$NOTES.clean" "$NOTES"
fi
[ -s "$NOTES" ] || { echo "No release notes: nothing shipped." >&2; exit 1; }
echo "Tern $CUR → $NEW"; cat "$NOTES"

sed -i '' "s/^version = \"$CUR\"/version = \"$NEW\"/" Cargo.toml
perl -0pi -e "s/(name = \"tern-native\"\nversion = )\"[^\"]*\"/\$1\"$NEW\"/" Cargo.lock
git add Cargo.toml Cargo.lock
git commit -q -m "Tern $NEW"
git tag -a "$TAG" -F "$NOTES"

if [ "$LOCAL" = 1 ]; then
  ./scripts/make-installer.sh
  ./scripts/package-release.sh "$NOTES"
  gh release create "$TAG" dist/* -R "$REPO" --title "Tern $NEW" --notes-file "$NOTES"
  echo "Published $TAG from this Mac."
else
  git push origin "$TAG"
  echo "Pushed $TAG. GitHub is building it now:"
  echo "  gh run watch -R $SRC_REPO \$(gh run list -R $SRC_REPO --workflow release-native.yml -L 1 --json databaseId -q '.[0].databaseId')"
fi
rm -f "$NOTES"
