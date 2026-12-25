#![recursion_limit = "256"]
#[cfg(feature = "ui")] mod assets;
mod backend;
pub use backend::{claude_bin, extras};
mod core;
#[cfg(feature = "ui")] mod theme;
#[cfg(feature = "ui")] mod ui;
#[cfg(feature = "ui")] mod app;
/// Large pieces of memory go back to the system when they are free (core/mem.rs).
#[cfg(target_os = "macos")] #[global_allocator] static MEMORY: core::mem::Tern = core::mem::Tern;
#[cfg(all(test, feature = "ui"))] mod uihands;
#[cfg(all(test, feature = "ui"))] mod uitests;
#[cfg(all(test, feature = "ui"))] mod uitests_wins;
#[cfg(all(test, feature = "ui"))] mod uitests_open;
#[cfg(all(test, feature = "ui"))] mod uitests_parts;
#[cfg(all(test, feature = "ui"))] mod uitests_lists;
#[cfg(all(test, feature = "ui"))] mod uitests_suggest;
#[cfg(all(test, feature = "ui"))] mod uitests_says;
#[cfg(all(test, feature = "ui"))] mod uitests_install;
#[cfg(all(test, feature = "ui"))] mod uitests_termclose;
#[cfg(all(test, feature = "ui"))] mod uitests_projclose;
#[cfg(all(test, feature = "ui"))] mod uitests_light;
#[cfg(all(test, feature = "ui"))] mod uitests_picture;
#[cfg(all(test, feature = "ui"))] mod uitests_big;
#[cfg(all(test, feature = "ui"))] mod uitests_drops;
#[cfg(all(test, feature = "ui"))] mod uitests_codeacts;
#[cfg(all(test, feature = "ui"))] mod uitests_real;
#[cfg(feature = "tour")] mod uitour;


fn main() {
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
