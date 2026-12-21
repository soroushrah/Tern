//! Claude Code's `/` commands as Tern knows them: `native/claude-commands.toml` is the one list.
//! The chat's / menu, which commands open a Tern screen or run a Tern action, COMMANDS.md and the
//! `--check-claude-cli` check against a newly installed Claude Code all come from it.
use serde::Deserialize;
use serde_json::Value;
use std::sync::OnceLock;

pub const MANIFEST: &str = include_str!("../../claude-commands.toml");

#[derive(Deserialize, Debug, Clone)]
pub struct Manifest { pub cli: CliInfo, #[serde(rename = "command")] pub commands: Vec<Cmd> }

#[derive(Deserialize, Debug, Clone)]
pub struct CliInfo { pub version: String, pub checked: String }

#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Kind { Screen, Action, Skill, Cli }

/// What the chat answers when a command only Claude Code's interactive CLI has (kind "cli") is typed in it.
pub const CLI_ONLY: &str = "Run `claude` in a terminal for this one.";

#[derive(Deserialize, Debug, Clone)]
pub struct Cmd {
    pub name: String,
    pub kind: Kind,
    #[serde(default)] pub screen: Option<String>,
    #[serde(default)] pub aliases: Vec<String>,
    pub desc: String,
    #[serde(default)] pub args: Option<String>,
    #[serde(default)] pub data: Option<String>,
    #[serde(default)] pub fields: Vec<String>,
    #[serde(default)] pub interactive_only: bool,
    #[serde(default)] pub tern_only: bool,
    #[serde(default)] pub hidden: bool,
    #[serde(default)] pub wanted: Option<String>,
}

impl Cmd {
    /// The control request a screen reads (`data = "control:get_usage"` → "get_usage").
    pub fn control(&self) -> Option<&str> { self.data.as_deref().and_then(|d| d.strip_prefix("control:")) }
    /// Claude Code lists it in `claude -p` (so the check can see whether it still exists).
    pub fn checkable(&self) -> bool { !self.interactive_only && !self.tern_only }
}

pub fn parse(text: &str) -> Result<Manifest, String> { toml::from_str(text).map_err(|e| e.to_string()) }
pub fn manifest() -> &'static Manifest {
    static M: OnceLock<Manifest> = OnceLock::new();
    M.get_or_init(|| parse(MANIFEST).expect("claude-commands.toml"))
}
pub fn find(name: &str) -> Option<&'static Cmd> {
    manifest().commands.iter().find(|c| c.name == name || c.aliases.iter().any(|a| a == name))
}
/// The Tern screen a command opens (`/usage` → "usage", `/settings` → "config").
pub fn screen_for(name: &str) -> Option<&'static str> { find(name).filter(|c| c.kind == Kind::Screen).and_then(|c| c.screen.as_deref()) }
/// Tern runs it itself (resume, clear, compact, model…).
pub fn is_action(name: &str) -> bool { find(name).is_some_and(|c| c.kind == Kind::Action) }
/// Only Claude Code's interactive CLI has it: not in the chat's / menu; typed, the chat answers `CLI_ONLY`.
pub fn cli_only(name: &str) -> bool { find(name).is_some_and(|c| c.kind == Kind::Cli) }
/// The / menu: Tern's screens and actions first (in the file's order), then what Claude does in the chat (never what
/// only the interactive CLI has).
pub fn menu() -> Vec<(String, String, &'static str)> {
    let m = manifest();
    let ours = m.commands.iter().filter(|c| !c.hidden && matches!(c.kind, Kind::Screen | Kind::Action));
    let theirs = m.commands.iter().filter(|c| !c.hidden && c.kind == Kind::Skill);
    ours.map(|c| (c.name.clone(), c.desc.clone(), "built-in")).chain(theirs.map(|c| (c.name.clone(), c.desc.clone(), "Claude Code"))).collect()
}

/// Does `v` have what a screen reads? Paths like "/rate_limits" or "/sections/*/rows/*/label";
/// `*` checks every item of an array (an empty array has nothing to check).
pub fn has_path(v: &Value, path: &str) -> bool {
    fn go(v: &Value, parts: &[&str]) -> bool {
        let Some((first, rest)) = parts.split_first() else { return true };
        if *first == "*" { return v.as_array().is_some_and(|a| a.iter().all(|x| go(x, rest))) }
        match v.get(*first) { Some(x) => go(x, rest), None => false }
    }
    go(v, &path.trim_start_matches('/').split('/').filter(|p| !p.is_empty()).collect::<Vec<_>>())
}

/// COMMANDS.md, generated from the list (a test keeps the file in the repo up to date).
pub fn markdown(m: &Manifest) -> String {
    let mut s = String::new();
    s.push_str("<!-- Generated from native/claude-commands.toml by `cargo test` (TERN_WRITE_DOCS=1). Edit the .toml, not this file. -->\n");
    s.push_str("# Claude Code commands in Tern\n\n");
    s.push_str(&format!("Checked against **Claude Code {}** on {}. To check a newer Claude Code: `native/scripts/check-claude-cli.sh`.\n\n", m.cli.version, m.cli.checked));
    s.push_str("How Tern shows each command:\n\n");
    s.push_str("- **Tern screen**: Tern's own view, in the chat's style.\n- **Tern action**: Tern does it itself.\n");
    s.push_str(&format!("- **Claude works**: a skill or prompt; Claude does the work in the chat.\n- **Claude Code CLI only**: only Claude Code's interactive CLI has it: not in the chat's / menu; typed, the chat answers \"{CLI_ONLY}\"\n\n"));
    let count = |k: Kind| m.commands.iter().filter(|c| !c.hidden && c.kind == k).count();
    s.push_str(&format!("{} Tern screens, {} Tern actions, {} handled by Claude, {} for the CLI only.\n\n",
        count(Kind::Screen), count(Kind::Action), count(Kind::Skill), count(Kind::Cli)));
    for (k, title) in [(Kind::Screen, "Tern screens"), (Kind::Action, "Tern actions"), (Kind::Skill, "Claude works"), (Kind::Cli, "Claude Code CLI only")] {
        s.push_str(&format!("## {title}\n\n| Command | What it does | Data | Notes |\n|---|---|---|---|\n"));
        let mut list: Vec<&Cmd> = m.commands.iter().filter(|c| !c.hidden && c.kind == k).collect();
        list.sort_by(|a, b| a.name.cmp(&b.name));
        for c in list {
            let mut name = format!("`/{}`", c.name);
            for a in &c.aliases { name.push_str(&format!(" `/{a}`")); }
            let mut notes = vec![];
            if c.tern_only { notes.push("Tern only".to_string()); }
            if c.interactive_only { notes.push("interactive CLI only".to_string()); }
            if let Some(w) = &c.wanted { notes.push(format!("wanted: {w}")); }
            let cell = |x: &str| x.replace('|', "\\|");
            s.push_str(&format!("| {} | {}{} | {} | {} |\n", name, cell(&c.desc), c.args.as_deref().map(|a| format!(" `{}`", cell(a))).unwrap_or_default(),
                c.data.as_deref().map(|d| format!("`{}`", cell(d))).unwrap_or_default(), notes.join("; ")));
        }
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_parses_and_names_are_unique() {
        let m = manifest();
        let mut seen = std::collections::HashSet::new();
        for c in &m.commands {
            for n in std::iter::once(&c.name).chain(&c.aliases) { assert!(seen.insert(n.clone()), "/{n} is listed twice"); }
            assert_eq!(c.kind == Kind::Screen, c.screen.is_some(), "/{}: a screen names its view, nothing else does", c.name);
            if !c.fields.is_empty() { assert!(c.control().is_some(), "/{}: fields need data = control:…", c.name); }
        }
    }

    /// Every screen the list names exists in the chat (screens.rs draws it).
    #[test]
    fn every_listed_screen_is_drawn() {
        let drawn = include_str!("../ui/chat/screens.rs");
        for c in &manifest().commands {
            if let Some(s) = &c.screen { assert!(drawn.contains(&format!("\"{s}\"")), "/{} opens screen {s:?}, which screens.rs does not draw", c.name); }
        }
    }

    /// The rule: every `/` command Tern handles is in claude-commands.toml (so the / menu, COMMANDS.md and the
    /// Claude Code check know it). A command handled in run_command but not listed fails here.
    #[test]
    fn every_command_tern_handles_is_listed() {
        let src = include_str!("../ui/chat/mod.rs");
        let start = src.find("pub fn run_command").expect("run_command");
        let body = &src[start..start + src[start..].find("\n    }\n").expect("end of run_command")];
        let arm = regex::Regex::new(r#"(?m)^\s+((?:"[a-z-]+"\s*\|\s*)*"[a-z-]+")\s*=>"#).unwrap();
        let name = regex::Regex::new(r#""([a-z-]+)""#).unwrap();
        let mut n = 0;
        for c in arm.captures_iter(body) { for m in name.captures_iter(&c[1]) {
            n += 1;
            assert!(find(&m[1]).is_some(), "/{} is handled in run_command but missing from native/claude-commands.toml: add it (or as an alias)", &m[1]);
        } }
        assert!(n > 10, "run_command's commands were not found ({n}): update this test");
    }

    #[test]
    fn commands_md_is_up_to_date() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../COMMANDS.md");
        let want = markdown(manifest());
        if std::env::var("TERN_WRITE_DOCS").is_ok() { std::fs::write(path, &want).unwrap(); }
        let have = std::fs::read_to_string(path).unwrap_or_default();
        assert!(have == want, "COMMANDS.md is out of date: run `TERN_WRITE_DOCS=1 cargo test commands_md` in native/");
    }

    /// The answers recorded from the real Claude Code (scripts/check-claude-cli.sh) still have what each screen reads.
    #[test]
    fn recorded_answers_have_what_the_screens_read() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/claude-cli");
        for c in manifest().commands.iter().filter(|c| !c.fields.is_empty()) {
            let sub = c.control().unwrap();
            let f = format!("{dir}/{sub}.json");
            let v: Value = serde_json::from_str(&std::fs::read_to_string(&f).unwrap_or_else(|_| panic!("no recording for /{} ({f}): run scripts/check-claude-cli.sh", c.name))).unwrap();
            for p in &c.fields { assert!(has_path(&v, p), "/{}: Claude Code's {sub} answer has no {p}", c.name); }
        }
    }

    #[test]
    fn paths_check_every_item() {
        let v = serde_json::json!({"a": {"b": 1}, "l": [{"x": 1}, {"x": 2}], "e": [], "bad": [{"x": 1}, {"y": 2}]});
        assert!(has_path(&v, "/a/b") && has_path(&v, "/l/*/x") && has_path(&v, "/e/*/x"));
        assert!(!has_path(&v, "/a/c") && !has_path(&v, "/bad/*/x") && !has_path(&v, "/a/b/c"));
    }

    #[test]
    fn lookups() {
        assert_eq!(screen_for("usage"), Some("usage"));
        assert_eq!(screen_for("settings"), Some("config"));
        assert_eq!(screen_for("rc"), Some("remote"));
        assert!(is_action("resume") && !is_action("usage"));
        assert!(screen_for("simplify").is_none() && !is_action("simplify"));
        let menu = menu();
        assert!(menu.iter().position(|x| x.0 == "resume").unwrap() < menu.iter().position(|x| x.0 == "simplify").unwrap());
        assert!(!menu.iter().any(|x| x.0 == "__remote-workflow"), "hidden commands stay out of the menu");
    }
}
