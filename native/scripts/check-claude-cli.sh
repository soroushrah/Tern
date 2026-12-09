#!/bin/sh
# Check the installed Claude Code against native/claude-commands.toml: new or removed `/` commands, and whether the data
# Tern's screens read is still there. Records Claude Code's answers in native/tests/claude-cli/ (personal details removed),
# which `cargo test` then keeps checking. No model turn is used, so it costs nothing.
#   scripts/check-claude-cli.sh            report
#   scripts/check-claude-cli.sh --update   also mark the list as checked against this version (when nothing is broken)
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$HOME/.cargo/bin:$PATH"
cargo build --release -q
TERN_SOURCE_DIR="$PWD" ./target/release/tern-native --check-claude-cli "$@"
