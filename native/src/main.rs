#![recursion_limit = "256"]
#[cfg(feature = "ui")] mod assets;
mod backend;
pub use backend::{claude_bin, extras};
#[path = "../../src-tauri/src/clieng.rs"] #[allow(dead_code)] mod clieng;
#[path = "../../src-tauri/src/tap.rs"] #[allow(dead_code)] mod tap;
mod core;
#[cfg(feature = "ui")] mod theme;
#[cfg(feature = "ui")] mod ui;
#[cfg(feature = "ui")] mod app;
#[cfg(all(test, feature = "ui"))] mod uitests;


fn main() {
    // calls from Claude Code itself (hooks, status line): answer and exit, no window
    if std::env::args().any(|a| a == clieng::HOOK_FLAG) { clieng::hook_main(); return }
    if std::env::args().any(|a| a == clieng::STATUS_FLAG) { clieng::status_main(); return }
    // a developer tool: check the installed Claude Code against native/claude-commands.toml (scripts/check-claude-cli.sh)
    // ssh asking for a database tunnel's password: Tern answers from the Keychain (never on a command line)
    if std::env::var_os(core::db::tunnel::ASKPASS_ENV).is_some() { std::process::exit(core::db::tunnel::askpass_main()) }
    // Claude's database tools, started by Claude Code for a session (MCP on stdin/stdout, answered by the running Tern)
    if std::env::args().any(|a| a == core::db::mcp::FLAG) { std::process::exit(core::db::mcp::serve_stdio()) }
    if std::env::args().any(|a| a == core::cli_check::FLAG) { std::process::exit(core::cli_check::main(std::env::args().any(|a| a == "--update"))) }
    // the window (the Mac app); built without it, this is Tern's engine only (Tern Server: 0.6.2)
    #[cfg(feature = "ui")] app::run();
    #[cfg(not(feature = "ui"))] { eprintln!("Tern {} without its window: the server mode comes in 0.6.2.", core::update::current()); std::process::exit(2) }
}
