#!/bin/bash
# What Tern costs while something runs, and how long a key press takes to reach the screen (0.18.1).
#
#   scripts/measure-redraw.sh [path/to/tern-native] [seconds per scenario] [name]
#
# The binary must be built with the developer feature: cargo build --release --features measure
# (src/ui/measure.rs types into the window with real key events and writes one JSON line per scenario).
# Everything is made in a fresh temp folder: a project of 300 files with a 2,000-line file open, 12 sessions with long
# conversations (a saved state of ~8 MB, like a few weeks of work). Never ~/.tern/native/state.json; no Claude, no
# language servers (TERN_NO_ENGINE=1); a made-up HOME. The window is drawn at its full size with only a strip of it on
# the screen's edge, and never takes the keyboard: the computer can be used meanwhile, but not too busily (it counts).
# TERN_MEASURE_ONLY="silent running tab;idle" picks some.
# TERN_MEASURE_FILE=1000000: the open file is that many bytes. TERN_MEASURE_LSP=1: with its language server (rust-analyzer
# of the Rust toolchain on the PATH). TERN_MEASURE_AUTOSAVE=1: with Auto-save on, as people have it. TERN_SAMPLE=<file>: what every thread does, for 5 seconds from TERN_SAMPLE_AT.
# TERN_MEASURE_MOVES="idle;busy": instead, how long a click takes to show the new content (projects, files, chats,
# terminals, views, menus, a big folder) and what frames take while something scrolls or is dragged; "busy" with a silent tab, a server
# that prints and Claude writing.
set -euo pipefail
BIN="${1:-$(cd "$(dirname "$0")/.." && pwd)/target/release/tern-native}"
SECS="${2:-10}"; NAME="${3:-}"
[ -x "$BIN" ] || { echo "no Tern at $BIN (cargo build --release --features measure first)"; exit 1; }
TMP="$(mktemp -d "${TMPDIR:-/tmp}/tern-redraw.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/home"
[ -n "${TERN_MEASURE_LSP:-}" ] && printf 'export PATH="%s:$PATH"\n' "$(dirname "$(command -v rust-analyzer)")" | tee "$TMP/home/.zprofile" > "$TMP/home/.bash_profile"
python3 - "$TMP" <<'PY'
import json, os, subprocess, sys
tmp = sys.argv[1]; root = os.path.join(tmp, "shop")
for i in range(300):
    d = os.path.join(root, "src", f"area{i // 20}"); os.makedirs(d, exist_ok=True)
    open(os.path.join(d, f"part{i}.rs"), "w").write(f"pub fn part{i}() -> u32 {{ {i} }}\n")
big = os.path.join(root, "src", "main.rs")
with open(big, "w") as f:
    f.write("use std::collections::HashMap;\n\n") # (the keys go into this line)
    for i in range(400): f.write(f"/// Order number {i}: its lines are added up here.\npub fn total_{i}(lines: &[(u32, f64)], discount: f64) -> f64 {{\n    let sum: f64 = lines.iter().map(|(n, price)| *n as f64 * price).sum();\n    if discount > 0.0 {{ sum * (1.0 - discount) }} else {{ sum }}\n}}\n\n")
if os.environ.get("TERN_MEASURE_FILE"):
    n = int(os.environ["TERN_MEASURE_FILE"]); text = open(big).read(); text = (text * (n // len(text) + 1))[:n]; open(big, "w").write(text[:text.rindex("\n") + 1])
if os.environ.get("TERN_MEASURE_LSP"): open(os.path.join(root, "Cargo.toml"), "w").write('[package]\nname = "shop"\nversion = "0.1.0"\nedition = "2021"\n')
env = dict(os.environ, GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@t", GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@t")
for c in (["git", "init", "-q"], ["git", "add", "-A"], ["git", "-c", "commit.gpgsign=false", "commit", "-qm", "init"]): subprocess.run(c, cwd=root, env=env, check=True)
if os.environ.get("TERN_MEASURE_MOVES"):
    text = open(big).read(); open(os.path.join(root, "src", "big.rs"), "w").write((text * 20)[:1_000_000])
    os.makedirs(os.path.join(root, "many"))
    for i in range(3000): open(os.path.join(root, "many", f"file{i:04}.txt"), "w").write("x\n")
open(os.path.join(root, "src", "area0", "part0.rs"), "a").write("// changed\n")
para = "The total is worked out from the order's lines, then the discount is taken off, and the result is rounded once at the end so that no cent is lost on the way. "
code = "```rust\nlet total = total_1(&lines, 0.1);\nassert!((total - 90.0).abs() < 1e-9);\n```\n"
def msgs(n):
    v = []
    for i in range(n):
        v.append({"kind": "user", "text": f"Question {i}: why is the total of order {i} different?"})
        v.append({"kind": "tool", "id": f"t{i}", "name": "Read", "summary": f"src/area0/part{i}.rs", "state": "done", "result": "pub fn part() {}\n" * 60, "input": {"file_path": f"{root}/src/area0/part{i}.rs"}})
        v.append({"kind": "text", "text": f"## Answer {i}\n\n" + para * 18 + "\n\n" + code + "\n- first point\n- second point\n\n" + para * 15})
    return v
u = {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0, "thinking": 0}
turns = lambda i: {1: 1, 2: 600}.get(i, 66) if os.environ.get("TERN_MEASURE_MOVES") else 66
def sess(i): return {"id": f"s{i}", "title": f"Session {i}", "mode": "acceptEdits", "msgs": msgs(turns(i)), "status": "done", "usage": u, "cost": 0.0, "turns": 66}
def proj(i, r, ss, tabs): return {"id": f"p{i}", "name": os.path.basename(r), "root": r, "color": "#7aa2ff", "tabs": [{"path": t} for t in tabs], "active": tabs[0] if tabs else None, "expanded": {os.path.join(r, "src"): True, os.path.join(r, "src", "area0"): True, os.path.join(r, "src", "area1"): True}, "sessions": ss, "activeSession": ss[0]["id"], "split": "1", "panes": [ss[0]["id"]]}
other = os.path.join(tmp, "docs"); os.makedirs(other); open(os.path.join(other, "a.md"), "w").write("# docs\n")
st = {"projects": [proj(0, root, [sess(i) for i in range(6)], [big]), proj(1, other, [sess(i) for i in range(6, 12)], [])], "activeId": "p0",
      "settings": {"theme": "dark", "fontSize": 14, "claudeMode": "acceptEdits", "autoSave": bool(os.environ.get("TERN_MEASURE_AUTOSAVE"))}, "layout": {"tree": 264, "claude": 520, "term": 240, "claudeDock": "side", "claudeH": 320, "claudeOpen": True}, "showTree": True}
json.dump(st, open(os.path.join(tmp, "state.json"), "w"))
PY
HOME="$TMP/home" TERN_NATIVE_STATE="$TMP/state.json" TERN_NO_ENGINE=1 TERN_MEASURE="$TMP/out.jsonl" TERN_MEASURE_SECS="$SECS" TERN_MEASURE_NAME="$NAME" "$BIN" >"$TMP/log" 2>&1 &
PID=$!
if [ -n "${TERN_SAMPLE:-}" ]; then sleep "${TERN_SAMPLE_AT:-12}"; sample $PID 5 -file "$TERN_SAMPLE" >/dev/null 2>&1 || true; fi
wait $PID || true
[ -s "$TMP/out.jsonl" ] || { echo "nothing measured:"; tail -20 "$TMP/log"; exit 1; }
[ -n "${TERN_MEASURE_OUT:-}" ] && cat "$TMP/out.jsonl" >> "$TERN_MEASURE_OUT"
python3 - "$TMP/out.jsonl" <<'PY'
import json, sys
rows = [json.loads(l) for l in open(sys.argv[1])]
if "move" in rows[0]:
    print(f"{'load':5} {'':34} {'p50 ms':>7} {'p95 ms':>7} {'max':>7} {'first':>7}  frames over 16.7 ms / dropped, frames a second, CPU %")
    for d in rows: print(f"{d['load']:5} {d['move']:34} {d['p50']:7} {d['p95']:7} {d['max']:7} {d.get('first', ''):>7}  " + (f"{d['over']} / {d['dropped']:.0f}, {d['fps']}, {d['cpu_pct']}" + ("" if d["hit"] else "  (NOTHING WAS DRAGGED)") if "fps" in d else f"{d['n']} times" + (f", {d['lost']} not seen" if d["lost"] else "")))
    sys.exit()
print(f"{'scenario':40} {'CPU %':>6} {'Minstr/s':>8} {'progs %':>7} {'main %':>6} {'draws/s':>7} {'draw ms':>8} {'key p50':>8} {'key p95':>8} {'max':>7} {'KB/s':>7}  keys")
for l in open(sys.argv[1]):
    d = json.loads(l)
    print(f"{d['scenario']:40} {d['cpu_pct']:6} {d.get('minstr_per_s', 0):8} {d['children_cpu_pct']:7} {d['main_thread_pct']:6} {d['draws_per_s']:7} {d['draw_ms_p50']:8} {d['key_ms_p50']:8} {d['key_ms_p95']:8} {d['key_ms_max']:7} {d['written_kb_per_s']:7.0f}  {d['keys_shown']}/{d['keys']}" + ("" if d["visible"] else "  (window hidden)"))
    if d["scenario"] == "after it is closed": print("   key ms, second by second:", d["key_ms_each_second"])
PY
