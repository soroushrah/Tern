#![recursion_limit = "256"]
#[cfg(feature = "ui")] mod assets;
mod backend;
pub use backend::{claude_bin, extras, net_for_cli};
#[path = "../../src-tauri/src/clieng.rs"] #[allow(dead_code)] mod clieng;
#[path = "../../src-tauri/src/tap.rs"] #[allow(dead_code)] mod tap;
mod core;
#[cfg(feature = "ui")] mod theme;
#[cfg(feature = "ui")] mod ui;
#[cfg(feature = "ui")] mod app;
#[cfg(all(test, feature = "ui"))] mod uitests;
#[cfg(feature = "tour")] mod uitour;


fn main() {
    // calls from Claude Code itself (hooks, status line): answer and exit, no window
    if std::env::args().any(|a| a == clieng::HOOK_FLAG) { clieng::hook_main(); return }
    if std::env::args().any(|a| a == clieng::STATUS_FLAG) { clieng::status_main(); return }
    // a developer tool: check the installed Claude Code against native/claude-commands.toml (scripts/check-claude-cli.sh)
    // ssh asking for a database tunnel's password: Tern answers from the Keychain (never on a command line)
    // (0.10.0) a database's SSH going through one of your machines: Tern is ssh's ProxyCommand
    if let Some(i) = std::env::args().position(|a| a == core::db::tunnel::CONNECT_FLAG) { let a: Vec<String> = std::env::args().skip(i + 1).collect(); std::process::exit(core::db::tunnel::connect_main(&a)) }
    if std::env::var_os(core::db::tunnel::ASKPASS_ENV).is_some() { std::process::exit(core::db::tunnel::askpass_main()) }
    // Claude's database tools, started by Claude Code for a session (MCP on stdin/stdout, answered by the running Tern)
    if std::env::args().any(|a| a == core::db::mcp::FLAG) { std::process::exit(core::db::mcp::serve_stdio()) }
    if std::env::args().any(|a| a == core::cli_check::FLAG) { std::process::exit(core::cli_check::main(std::env::args().any(|a| a == "--update"))) }
    // Tern Server: the app with --server (a Mac), or the program built without the window (Linux: tern-server)
    let args: Vec<String> = std::env::args().collect();
    // a run's MCP server, started by Claude Code through Tern: its secrets added here, never written in its config
    if let Some(i) = args.iter().position(|a| a == "--tern-connector") { std::process::exit(core::remote::serverauto2::connector_main(&core::remote::dir(), &args[i + 1..])) }
    if !cfg!(feature = "ui") || args.iter().any(|a| a == core::server::FLAG) { std::process::exit(core::server::main(&args)) }
    #[cfg(feature = "tour")] if let Some(i) = args.iter().position(|a| a == "--ui-tour") { uitour::run(args.get(i + 1).map(String::as_str)); return }
    // the window (the Mac app)
    #[cfg(feature = "ui")] app::run();
}
