#!/bin/bash
# Restore a saved Claude Code session on this machine so you can continue it:  ./scripts/restore-session.sh path/to/<id>.jsonl
# Run it from the project folder (its path may differ from the old machine; that's fine).
set -e
f="${1:?usage: restore-session.sh <session>.jsonl}"; id="$(basename "$f" .jsonl)"
dir="$HOME/.claude/projects/$(pwd | sed 's#[/.]#-#g')"
mkdir -p "$dir" && cp "$f" "$dir/$id.jsonl"
echo "Restored. Continue with:  claude --resume $id"
