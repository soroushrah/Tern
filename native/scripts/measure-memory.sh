#!/bin/bash
# Tern's own memory with a light project, three projects, and a 30,000-file repository with no .gitignore (a .venv and a
# folder of unknown name, untracked: the owner's ~/ai-lab). The owner's wall: 200 MB in total, less for light projects.
#
#   scripts/measure-memory.sh [path/to/tern-native] [seconds per scenario]
#
# Fixtures and state files are made in a fresh temp folder (never ~/.tern/native/state.json); Tern runs with
# TERN_NO_ENGINE=1 (no Claude, no language servers) and a made-up HOME. Each scenario opens Tern on its own state, waits for it to settle
# (the file index builds in the background), samples its memory every second and prints the peak and the last value:
# macOS's "Footprint" (what Activity Monitor's Memory column shows) and RSS. macOS only (footprint, ps).
set -euo pipefail
BIN="${1:-$(cd "$(dirname "$0")/.." && pwd)/target/release/tern-native}"
SECS="${2:-25}"
[ -x "$BIN" ] || { echo "no Tern at $BIN (cargo build --release first)"; exit 1; }
command -v footprint >/dev/null || { echo "footprint is macOS's: run this on a Mac"; exit 1; }
TMP="$(mktemp -d "${TMPDIR:-/tmp}/tern-mem.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@t

# n files of a few lines under a folder, 500 per subfolder
files() { local dir="$1" n="$2" ext="${3:-py}"; python3 - "$dir" "$n" "$ext" <<'PY'
import os, sys
d, n, ext = sys.argv[1], int(sys.argv[2]), sys.argv[3]
for i in range(n):
    sub = os.path.join(d, f"d{i // 500}")
    if i % 500 == 0: os.makedirs(sub, exist_ok=True)
    with open(os.path.join(sub, f"f{i}.{ext}"), "w") as f: f.write(f"def f{i}():\n    return {i}\n")
PY
}
repo() { (cd "$1" && git init -q && git config commit.gpgsign false && git add -A && git commit -qm init); }

# a light project: 40 source files, one change
mk_light() { local d="$TMP/$1"; mkdir -p "$d/src"; files "$d/src" 40 rs; echo "# $1" > "$d/README.md"; repo "$d"; echo "// edit" >> "$d/src/d0/f0.rs"; }
# a medium web project: 2,000 files of its own, node_modules (5,000, gitignored)
mk_medium() { local d="$TMP/$1"; mkdir -p "$d/src"; files "$d/src" 2000 ts; echo "node_modules/" > "$d/.gitignore"; repo "$d"; files "$d/node_modules/pkg" 5000 js; }
# the owner's ai-lab: 20 tracked files, then a .venv of 25,000 files and a folder of 5,000 with a name no one knows,
# untracked, and no .gitignore at all
mk_big() { local d="$TMP/$1"; mkdir -p "$d/app"; files "$d/app" 20 py; repo "$d"; files "$d/.venv/lib/python3.12/site-packages" 25000 py; files "$d/experiments_out" 5000 txt; echo "# edit" >> "$d/app/d0/f0.py"; }

proj() { printf '{"id":"%s","name":"%s","root":"%s","color":"#7aa2ff","tabs":[],"sessions":[],"split":"1","panes":[]}' "$1" "$1" "$TMP/$1"; }
state() { local active="$1"; shift; local ps="" sep=""; for p in "$@"; do ps="$ps$sep$(proj "$p")"; sep=","; done
  printf '{"projects":[%s],"activeId":"%s","settings":{"theme":"dark","fontSize":14,"claudeMode":"acceptEdits"},"layout":{"tree":264,"claude":600,"term":240,"claudeDock":"side","claudeH":320,"claudeOpen":true},"showTree":true}' "$ps" "$active"; }

kb() { footprint -p "$1" 2>/dev/null | awk '/Footprint:/ { for (i=1;i<=NF;i++) if ($i=="Footprint:") { v=$(i+1); u=$(i+2); if (u=="MB") v*=1024; else if (u=="GB") v*=1048576; else if (u=="B") v/=1024; printf "%d", v; exit } }'; }
rss() { ps -o rss= -p "$1" 2>/dev/null | tr -d ' '; }

run() { local name="$1" st="$2"
  echo "$st" > "$TMP/$name.json"
  # (a made-up HOME, as the screen tour: never this computer's own Tern folder, Keychain or ID)
  mkdir -p "$TMP/home"
  HOME="$TMP/home" TERN_NATIVE_STATE="$TMP/$name.json" TERN_NO_ENGINE=1 "$BIN" >"$TMP/$name.log" 2>&1 &
  local pid=$! peak=0 peak_rss=0 last=0 last_rss=0
  for _ in $(seq 1 "$SECS"); do sleep 1; kill -0 $pid 2>/dev/null || break
    last=$(kb $pid); last_rss=$(rss $pid); [ -n "$last" ] || continue
    [ "$last" -gt "$peak" ] && peak=$last; [ "${last_rss:-0}" -gt "$peak_rss" ] && peak_rss=$last_rss
  done
  kill $pid 2>/dev/null || true; wait $pid 2>/dev/null || true
  printf "%-28s footprint peak %4d MB, settled %4d MB | RSS peak %4d MB, settled %4d MB\n" "$name" $((peak/1024)) $((last/1024)) $((peak_rss/1024)) $((last_rss/1024))
}

echo "Making the fixtures in $TMP…"
mk_light light; mk_light light2; mk_medium web; mk_big ai-lab
echo "Tern: $BIN ($SECS s per scenario)"
run "1 light project" "$(state light light)"
run "3 projects" "$(state web light web light2)"
run "30k-file repo, no .gitignore" "$(state ai-lab ai-lab)"
run "all 4 open (ai-lab shown)" "$(state ai-lab light web light2 ai-lab)"
