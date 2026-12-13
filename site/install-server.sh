#!/bin/sh
# Install Tern Server on this Linux machine (no root needed):
#   curl -fsSL https://github.com/soroushrah/Tern/releases/latest/download/install-server.sh | sh
# It downloads the newest tern-server for this machine, checks its SHA-256, puts it in ~/.local/bin, starts it as a
# service (systemd user service with lingering, else in the background), and shows a pairing string for Tern on your
# laptop. TERN_NO_SERVICE=1: install only. TERN_DL: another download place (tests).
set -eu
BASE="${TERN_DL:-https://github.com/soroushrah/Tern/releases/latest/download}"
say() { printf '%s\n' "$*"; }
[ "$(uname -s)" = Linux ] || { say "This installs Tern Server on Linux. On a Mac, Tern Server is the Tern app itself:"; say "  /Applications/Tern.app/Contents/MacOS/Tern --server service install"; exit 1; }
case "$(uname -m)" in x86_64|amd64) A=x86_64 ;; aarch64|arm64) A=aarch64 ;; *) say "No Tern Server for $(uname -m) yet (x86_64 and aarch64 only)."; exit 1 ;; esac
for c in curl tar; do command -v "$c" >/dev/null 2>&1 || { say "Needs $c: install it first (e.g. sudo apt install $c)"; exit 1; }; done
SUM=""; if command -v sha256sum >/dev/null 2>&1; then SUM="sha256sum"; elif command -v shasum >/dev/null 2>&1; then SUM="shasum -a 256"; fi
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
say "Downloading Tern Server for linux-$A…"
curl -fsSL "$BASE/tern-server-linux-$A.tar.gz" -o "$T/ts.tgz"
curl -fsSL "$BASE/tern-server-linux-$A.tar.gz.sha256" -o "$T/ts.sha256"
if [ -n "$SUM" ]; then
  [ "$($SUM "$T/ts.tgz" | cut -d' ' -f1)" = "$(tr -d ' \n' < "$T/ts.sha256")" ] || { say "The download is not the one the release names (its SHA-256 differs): stopped."; exit 1; }
else say "(no sha256sum here: the download is not checked)"; fi
tar -xzf "$T/ts.tgz" -C "$T"
mkdir -p "$HOME/.local/bin"
install -m 755 "$T/tern-server" "$HOME/.local/bin/tern-server"
TS="$HOME/.local/bin/tern-server"
say "Installed: $("$TS" version) in $TS"
case ":$PATH:" in *":$HOME/.local/bin:"*) ;; *) say "(add ~/.local/bin to your PATH to type just tern-server: echo 'export PATH=\"\$HOME/.local/bin:\$PATH\"' >> ~/.profile)" ;; esac
if [ "${TERN_NO_SERVICE:-}" != 1 ]; then
  # installed again while it runs: the running one becomes the new one
  if "$TS" status 2>/dev/null | grep -q '^Running'; then "$TS" service restart || true; fi
  "$TS" service install || say "The service did not start: $TS doctor tells more"
fi
say ""
"$TS" doctor || true
say ""
# a GitHub codespace set up from Tern: Tern connects by itself (no pairing code needed; none left in its log)
if [ "${CODESPACES:-}" = true ] && [ -n "${TERN_SERVER_DIR:-}" ]; then
  say "Tern connects to this codespace by itself: nothing to pair. (Another way in: run  tern-server pair  here.)"
else
  "$TS" pair
fi
