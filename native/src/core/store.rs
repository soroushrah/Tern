//! App state (port of src/lib/store.ts, grown feature by feature). Saved to ~/.tern/native/state.json.
use super::session::Convo;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const COLORS: [&str; 6] = ["#7aa2ff", "#5fd3a8", "#f2b66d", "#b794f6", "#f08aa0", "#5fd3d0"];

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Tab { pub path: String, #[serde(default)] pub dirty: bool }

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Worktree { pub path: String, pub branch: String, pub base: String, #[serde(rename = "baseSha")] pub base_sha: String, #[serde(default)] pub merged: bool }

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Session {
    pub id: String, pub title: String, #[serde(default)] pub unread: bool, pub mode: String,
    #[serde(skip_serializing_if = "Option::is_none")] pub wt: Option<Worktree>,
    #[serde(skip_serializing_if = "Option::is_none")] pub cwd: Option<String>,
    #[serde(rename = "modelPref", skip_serializing_if = "Option::is_none")] pub model_pref: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] pub effort: Option<String>,
    #[serde(rename = "addDirs", default)] pub add_dirs: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")] pub color: Option<String>,
    #[serde(default)] pub queue: Vec<String>,
    #[serde(default)] pub fork: bool, #[serde(default)] pub restart: bool,
    // (0.15.0) "engine" ("cli": the CLI engine, removed) is left unread: every session runs the one engine
    /// "manager" when the user made it the team's manager (others are workers)
    #[serde(default, skip_serializing_if = "Option::is_none")] pub role: Option<String>,
    /// its title was given (a worker, Agents setup): the first message does not rename it
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub named: bool,
    /// a session on another machine: Claude's whole messages this window has seen (the machine counts them too: more
    /// there means it went on while this window was away)
    #[serde(rename = "remoteRev", default, skip_serializing_if = "is_zero_u64")] pub remote_rev: u64,
    /// a session on another machine: its name as the machine last had it (a change there or here is told apart)
    #[serde(rename = "remoteTitle", default, skip_serializing_if = "String::is_empty")] pub remote_title: String,
    #[serde(flatten)] pub convo: Convo,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct TermTab { pub id: String, pub title: String, #[serde(default)] pub run: bool }

fn is_zero_u32(n: &u32) -> bool { *n == 0 }
fn is_zero_u64(n: &u64) -> bool { *n == 0 }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Project {
    pub id: String, pub name: String, pub root: String, pub color: String,
    #[serde(default)] pub tabs: Vec<Tab>, #[serde(default)] pub active: Option<String>,
    #[serde(default)] pub expanded: HashMap<String, bool>,
    /// (0.11.0) on a Tern Server where another person works: new sessions get their own copy (a worktree) or not;
    /// asked once per project
    #[serde(rename = "ownCopy", default, skip_serializing_if = "Option::is_none")] pub own_copy: Option<bool>,
    #[serde(default)] pub sessions: Vec<Session>, #[serde(rename = "activeSession", default)] pub active_session: Option<String>,
    #[serde(default)] pub terms: Vec<TermTab>, #[serde(rename = "activeTerm", default)] pub active_term: Option<String>,
    #[serde(default = "split1")] pub split: String, #[serde(default)] pub panes: Vec<String>,
    #[serde(rename = "lastActive", default)] pub last_active: u64,
    /// recently opened files, newest first (Search Everywhere's Recent; at most 50)
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub recent: Vec<String>,
    /// tasks the project's sessions handed each other, and finished work to review
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub team: Vec<crate::core::team::TeamTask>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub inbox: Vec<crate::core::team::InboxItem>,
    /// commands Tern runs itself to check finished work (e.g. "npm test", "cargo check")
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub checks: Vec<String>,
    /// when the checks fail on finished work, Tern sends it back with their output, up to this many times (0: never)
    #[serde(default, rename = "checksFix", skip_serializing_if = "is_zero_u32")] pub checks_fix: u32,
    /// the most a check command may run, in minutes (0: 10)
    #[serde(default, rename = "checksLimit", skip_serializing_if = "is_zero_u32")] pub checks_limit: u32,
    /// CI failing on a pull request from the Inbox goes back to the worker to fix, and its fix is pushed, up to this many times (0: Tern only shows it)
    #[serde(default, rename = "ciFix", skip_serializing_if = "is_zero_u32")] pub ci_fix: u32,
    /// (0.9.6) its network goes through a Tern machine (Claude, databases, pages, and commands if asked); None: this computer's
    /// (0.9.9: None = the same as all projects (Settings → Network); a machine "" = this computer's network, explicitly)
    #[serde(default, skip_serializing_if = "Option::is_none")] pub net: Option<crate::core::netvia::NetVia>,
    /// (0.9.9) its Claude account: None = the same as all projects (Settings → Claude → Account); "" = this Mac's own
    /// sign-in; else the name of one of this person's keys or tokens
    #[serde(rename = "claudeKey", default, skip_serializing_if = "Option::is_none")] pub claude_key: Option<String>,
    /// the project's database connections (passwords are in the Keychain)
    /// (0.15.0) git's changes, shared (never copied while drawing) and bounded (core/gitstat.rs)
    #[serde(skip)] pub git: std::sync::Arc<crate::core::gitstat::GitMap>, #[serde(skip)] pub branch: Option<String>, #[serde(skip)] pub touched: Vec<String>, #[serde(skip)] pub sel_dir: Option<String>,
    /// (0.15.0) dependency folders (".venv") git sees as new for which "Add to .gitignore?" was answered (Add or Not now)
    #[serde(rename = "gitignoreAsked", default, skip_serializing_if = "Vec::is_empty")] pub gitignore_asked: Vec<String>,
    /// (0.8.5) the "Install dependencies" bar was dismissed for this state of the lockfile (packages.rs Manager.sig)
    #[serde(rename = "depsDismissed", default, skip_serializing_if = "String::is_empty")] pub deps_dismissed: String,
    /// (0.9.1) the editor split into groups (Split Right / Down): the other groups' tabs (core/editx.rs)
    #[serde(rename = "editorSplit", default, skip_serializing_if = "Option::is_none")] pub editor_split: Option<crate::core::editx::EditorSplit>,
    /// (0.9.1) bookmarks in code (Toggle Bookmark): file and line
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub bookmarks: Vec<crate::core::editx::Bookmark>,
    /// (before 0.8.5) the project's JDK / Android SDK path: moved into its runtimes (core/runtimes.rs) where it is
    /// (0.18.2) the project's Go build tags ("integration,linux"), for its language helper
    #[serde(rename = "goTags", default, skip_serializing_if = "Option::is_none")] pub go_tags: Option<String>,
    #[serde(rename = "javaHome", default, skip_serializing_if = "Option::is_none")] pub java_home: Option<String>, #[serde(rename = "androidHome", default, skip_serializing_if = "Option::is_none")] pub android_home: Option<String>, #[serde(rename = "webBuild", default, skip_serializing_if = "Option::is_none")] pub web_build: Option<String>,
}
fn split1() -> String { "1".into() }
/// (0.15.0) What a frame needs to know of the shown project, taken instead of a copy of the whole project (its
/// sessions, messages and team came with it at every frame).
#[derive(Clone, Debug, Default)]
pub struct ProjectRef { pub root: String, pub active: Option<String>, pub id: String }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    pub theme: String, #[serde(rename = "fontSize")] pub font_size: f32, /** the mode new sessions start in ("": Default, see `start_mode`) */ #[serde(rename = "claudeMode")] pub claude_mode: String,
    /// (0.17.0) the mode last picked in a chat (Ask, Auto-edit or Auto; Plan and Skip permissions are for one session)
    #[serde(rename = "lastMode", default, skip_serializing_if = "String::is_empty")] pub last_mode: String,
    /// (0.17.0) read once: before, "acceptEdits" was written for everyone, chosen or not
    #[serde(rename = "startModeAsk", default)] pub start_mode_ask: bool,
    // (0.15.0) "claudeEngine", "cliLive" and "keepWarmMin" (the CLI engine and its helper) are gone: left unread
    #[serde(rename = "copyOnSelect", default = "yes")] pub copy_on_select: bool, #[serde(rename = "autoSave", default = "yes")] pub auto_save: bool,
    #[serde(rename = "formatOnSave", default)] pub format_on_save: bool,
    /// (0.9.3) the file tree follows the open file: its folders open, it is selected and scrolled to ("Always select opened file"; on, as Tern's web-view app always did)
    #[serde(rename = "treeFollow", default = "yes")] pub tree_follow: bool,
    /// (0.9.1) search leaves out what .gitignore lists (off: everything but build folders)
    #[serde(rename = "searchSkipGitignored", default)] pub search_skip_gitignored: bool, #[serde(default)] pub model: String, #[serde(default)] pub effort: String, /** (0.10.0) tool calls in the chat shown as one line each (name and what it did), no preview under them */ #[serde(rename = "toolOneLine", default)] pub tool_one_line: bool,
    #[serde(rename = "suggestPrompts", default = "yes")] pub suggest_prompts: bool,
    #[serde(rename = "showThinking", default = "yes")] pub show_thinking: bool, #[serde(rename = "chatSize", default = "chat14")] pub chat_size: f32,
    #[serde(rename = "chatFont", default = "sans")] pub chat_font: String, #[serde(rename = "vimInput", default)] pub vim_input: bool,
    #[serde(default)] pub chrome: bool,
    #[serde(rename = "uiZoom", default = "zoom11")] pub ui_zoom: f32,
    /// (0.18.0) how the next Markdown file opens: the one last chosen ("": Code, "split", "preview")
    #[serde(rename = "mdView", default, skip_serializing_if = "String::is_empty")] pub md_view: String,
    /// (0.18.0) Settings → General "Open links in": "tern", or this device's browser ("")
    #[serde(rename = "openLinks", default, skip_serializing_if = "String::is_empty")] pub open_links: String,
    /// (0.11.1) the terminal's font size (0: 13)
    #[serde(rename = "termFont", default, skip_serializing_if = "is_zero_u")] pub term_font: u32,
    /// (0.15.0) lines a terminal keeps above its screen (Settings → General "Terminal scrollback"; 0: the
    /// default, 1,000)
    #[serde(rename = "termScrollback", default, skip_serializing_if = "is_zero_u")] pub term_scrollback: u32,
    /// (0.15.0) the most changes git's status keeps (Settings → Editor "Git status limit"; 0: the default, 10,000); past it the tree shows folders and says so once
    #[serde(rename = "gitStatusLimit", default, skip_serializing_if = "is_zero_u")] pub git_status_limit: u32,
    #[serde(rename = "buildMode", default = "auto")] pub build_mode: String,
    #[serde(rename = "parallelBuilds", default = "auto")] pub parallel_builds: String,
    #[serde(rename = "javaHome", default)] pub java_home: String,
    #[serde(rename = "androidHome", default)] pub android_home: String,
    /// (0.8.4) language helpers turned off in Settings → Languages & Tools (their groups: "php", "ts", …)
    #[serde(rename = "lspOff", default, skip_serializing_if = "Vec::is_empty")] pub lsp_off: Vec<String>,
    /// (0.9.1) helpers that start only where a project asks for them (Ruff: its config) turned on for every project
    #[serde(rename = "lspOn", default, skip_serializing_if = "Vec::is_empty")] pub lsp_on: Vec<String>,
    /// The first-launch offer of the `tern` command was answered (added or "Not now"): it is not made again.
    #[serde(rename = "cliAsked", default)] pub cli_asked: bool,
    /// Keep the Mac awake: "off", "on" (screen too), "system" (the screen may sleep)
    #[serde(rename = "keepAwake", default = "off")] pub keep_awake: String,
    /// (0.8.0) this Mac's engine is not started (tasks of this Mac's projects are plain chats, as before 0.8.0)
    #[serde(rename = "engineOff", default, skip_serializing_if = "std::ops::Not::not")] pub engine_off: bool,
    /// (0.8.0) turning it off paused its automations: turning it on again resumes them
    #[serde(rename = "enginePaused", default, skip_serializing_if = "std::ops::Not::not")] pub engine_paused: bool,
    /// remote access: n0's lookup and relay servers for Macs outside this network (off: same network only)
    #[serde(rename = "remoteServers", default = "yes")] pub remote_servers: bool,
    /// (0.7.5) the names of this person's Claude API keys for servers (each kept in the Keychain), the one servers use
    /// by default ("" = off: a server's own account), and whether the one key of before 0.7.5 was moved in
    #[serde(rename = "claudeKeys", default, skip_serializing_if = "Vec::is_empty")] pub claude_keys: Vec<String>,
    #[serde(rename = "claudeDefault", default, skip_serializing_if = "String::is_empty")] pub claude_default: String,
    /// (0.9.9) the Claude account projects on this computer use unless they choose one: "" this Mac's own sign-in, or
    /// one of `claude_keys` (an API key or a `claude setup-token` token)
    #[serde(rename = "claudeLocal", default, skip_serializing_if = "String::is_empty")] pub claude_local: String,
    /// (0.9.10) other Macs kept their own sign-in when keys started going to every machine (not only Tern Servers)
    #[serde(rename = "macsKeepOwn", default, skip_serializing_if = "std::ops::Not::not")] pub macs_keep_own: bool,
    /// (0.9.9) the network projects on this computer use unless they choose one (None: this computer's)
    #[serde(rename = "netDefault", default, skip_serializing_if = "Option::is_none")] pub net_default: Option<crate::core::netvia::NetVia>,
    #[serde(rename = "claudeKeysMoved", default, skip_serializing_if = "std::ops::Not::not")] pub claude_keys_moved: bool,
    /// your shortcut changes (Settings → Shortcuts): action → its keys (empty: none); the rest are Tern's defaults
    #[serde(default)] pub shortcuts: std::collections::HashMap<String, Vec<String>>,
    /// (0.8.2) the keys of the editor you come from: "vscode", "jetbrains", "sublime", "zed", "classic"; none saved (a
    /// user from before 0.8.2): Tern classic, so nobody's keys change by themselves (core/keymap.rs)
    #[serde(rename = "keymapPreset", default, skip_serializing_if = "Option::is_none")] pub keymap_preset: Option<String>,
    /// (0.8.2) a new install: "Where do you come from?" is shown once
    #[serde(rename = "keymapWelcome", default, skip_serializing_if = "std::ops::Not::not")] pub keymap_welcome: bool,
    /// (0.8.2) ⌘-click in the editor adds a cursor (Sublime Text's way) instead of going to the definition
    #[serde(rename = "cmdClickCursor", default, skip_serializing_if = "std::ops::Not::not")] pub cmd_click_cursor: bool,
    /// (0.9.1) Settings → Editor "Inlay hints": parameter names and types from the language helper, drawn in the text
    #[serde(rename = "inlayHints", default = "yes")] pub inlay_hints: bool,
    /// (0.9.1) Settings → Editor "Organize imports on save": an explicit ⌘S first asks the language helper to organize
    /// the file's imports (gopls, Ruff…: `source.organizeImports`), then
    /// reformats when "Reformat on save" is on
    #[serde(rename = "organizeImportsOnSave", default, skip_serializing_if = "std::ops::Not::not")] pub organize_imports_on_save: bool,
    /// (0.9.1) Settings → Editor "Rust: check with Clippy": rust-analyzer runs `cargo clippy` instead of `cargo check`
    #[serde(rename = "rustClippy", default, skip_serializing_if = "std::ops::Not::not")] pub rust_clippy: bool,
    /// (0.18.2) Settings → Editor: suggestions while typing (⌃Space asks for them always), and a call's parameters shown after `(`
    #[serde(rename = "suggestTyping", default = "yes")] pub suggest_typing: bool,
    #[serde(rename = "paramHelp", default = "yes")] pub param_help: bool,
    /// (0.18.2) Go: hints in the text (parameter names, field names); off unless turned on
    #[serde(rename = "goHints", default, skip_serializing_if = "std::ops::Not::not")] pub go_hints: bool,
    /// (0.18.2) Python: every type problem, not only the sure ones
    #[serde(rename = "pyAll", default, skip_serializing_if = "std::ops::Not::not")] pub py_all: bool,
    /// (0.9.1) your snippets (Settings → Snippets), per language (core/snippets.rs)
    #[serde(rename = "userSnippets", default, skip_serializing_if = "Vec::is_empty")] pub user_snippets: Vec<crate::core::snippets::UserSnippet>,
    /// (0.9.1) Settings → Files: where "Download to This Mac" puts files ("" = the Mac's Downloads folder), and whether
    /// it asks where for each download instead (core/downloads.rs)
    #[serde(rename = "downloadDir", default, skip_serializing_if = "String::is_empty")] pub download_dir: String,
    #[serde(rename = "downloadAsk", default, skip_serializing_if = "std::ops::Not::not")] pub download_ask: bool,
    /// database connections shown in every project
    /// Macs connected to before (Connect to a Mac lists them)
    #[serde(rename = "remoteMacs", default)] pub remote_macs: Vec<RemoteMac>,
    /// (0.11.0) quitting with a codespace running was said once (codespaces keep running after Tern quits)
    #[serde(rename = "csQuitTold", default, skip_serializing_if = "std::ops::Not::not")] pub cs_quit_told: bool,
    /// (0.12.0) Settings → General "Drag tabs out to new windows" (on by default): off, a tab dragged out of its tab bar stays in it
    #[serde(rename = "dragOut", default = "yes")] pub drag_out: bool,
    /// (0.13.0, 0.14.2) where a project opens when the window already shows one: "" asks (This Tab / New Tab),
    /// "this-tab" (it takes the place of the project shown), "new-tab" (a project tab added to the window). A value an
    /// older Tern wrote is read as it means now (`open_in_now`), so the next save writes the new one.
    #[serde(rename = "openIn", default, deserialize_with = "open_in_now", skip_serializing_if = "String::is_empty")] pub open_in: String,
}
/// (0.14.2) "Open projects in" as it means now, whatever Tern version wrote it (0.14.1's "replace" / "new", 0.13's
/// "this"), the owner's decision: 0.14.1's This window (it replaced the project) is This Tab; 0.14.1's New window (a
/// separate window) is New Tab; 0.13's "this" (it added a project tab here) is New Tab, what it always did. Anything
/// else asks. The choices themselves are `ui::recentui::OPEN_IN`.
pub const OPEN_THIS_TAB: &str = "this-tab";
pub const OPEN_NEW_TAB: &str = "new-tab";
pub const OPEN_IN_OLD: [(&str, &str); 3] = [("replace", OPEN_THIS_TAB), ("new", OPEN_NEW_TAB), ("this", OPEN_NEW_TAB)];
fn open_in_now<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let s = String::deserialize(d)?;
    if s.is_empty() || s == OPEN_THIS_TAB || s == OPEN_NEW_TAB { return Ok(s) }
    Ok(OPEN_IN_OLD.iter().find(|x| x.0 == s).map(|x| x.1.to_string()).unwrap_or_default())
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct RemoteMac { pub id: String, pub name: String, #[serde(default)] pub last_ms: u64,
    /// a Tern Server's address (host:port, from its pairing string): reached there directly, without any lookup
    #[serde(default, skip_serializing_if = "String::is_empty")] pub addr: String,
    /// a Tern Server (not a Mac with Tern's window): says "server" in Tern
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub server: bool,
    /// a GitHub codespace's name (0.6.8): connecting starts it again when it was stopped
    #[serde(default, skip_serializing_if = "String::is_empty")] pub codespace: String,
    /// minutes with nobody connected before GitHub stops it
    #[serde(default, skip_serializing_if = "is_zero")] pub idle_min: u32,
    /// (0.7.4) when GitHub stops it (ms since the epoch; its last use as GitHub sees it plus its idle time); 0 unknown
    #[serde(default, skip_serializing_if = "is_zero64")] pub stop_at_ms: u64,
    /// (0.7.4) a codespace's server let this device in under this ID (not only worked out): the ID is known
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub reached: bool,
    /// the GitHub account a codespace belongs to (its entry is taken out only by that account's list)
    #[serde(default, skip_serializing_if = "String::is_empty")] pub gh_login: String,
    /// (0.7.5) the Claude account sessions use on this server: "" as the default, "off" (the server's own account), or
    /// the name of one of this person's keys
    #[serde(default, skip_serializing_if = "String::is_empty")] pub claude: String,
    /// (0.8.4) its key kept on that server (its runs go on after a restart), not only in its memory
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub keep_key: bool,
    /// (0.11.0) a codespace seen running since (ms; 0 not running): the globe's row says how long it has run
    #[serde(rename = "upMs", default, skip_serializing_if = "is_zero64")] pub up_ms: u64,
    /// (0.11.0) a codespace GitHub stops is started again at once while this device needs it (Start again; off by default)
    #[serde(rename = "csAgain", default, skip_serializing_if = "std::ops::Not::not")] pub cs_again: bool,
    /// (0.13.0) connected (Connect, or a project of it opened) and not disconnected since: the link stays with no
    /// project of it open, and comes back at the next start, until Disconnect
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub linked: bool,
    /// (0.13.0, review) ⏏ Disconnect was tapped and Connect not since: nothing connects to it by itself, also not at
    /// the next start with a project of it open
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub disconnected: bool }
fn is_zero(n: &u32) -> bool { *n == 0 }
fn is_zero_u(n: &u32) -> bool { *n == 0 }
fn is_zero64(n: &u64) -> bool { *n == 0 }
fn off() -> String { "off".into() }
fn yes() -> bool { true } fn zoom11() -> f32 { 1.1 } fn auto() -> String { "auto".into() } fn chat14() -> f32 { 14.0 } fn sans() -> String { "sans".into() }
impl Default for Settings {
    fn default() -> Self { serde_json::from_str(r#"{"theme":"dark","fontSize":14,"claudeMode":"","startModeAsk":true}"#).unwrap() }
}
impl Settings {
    /// (0.17.0) The mode a new session starts in, in this order: Tern's own setting, the mode last picked in a chat;
    /// "": Claude Code's settings on its machine, else Claude Code's default (`claude_update::start_mode`, there).
    pub fn start_mode(&self) -> &str { if self.claude_mode.is_empty() { &self.last_mode } else { &self.claude_mode } }
    /// Settings of before 0.17.0: "acceptEdits" was Tern's own default (nobody can tell it was chosen), so it becomes
    /// Default; any other mode was chosen and stays.
    fn start_mode_once(&mut self) { if !self.start_mode_ask { self.start_mode_ask = true; if self.claude_mode == "acceptEdits" { self.claude_mode.clear(); } } }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Layout { pub tree: f32, pub claude: f32, pub term: f32, #[serde(rename = "claudeDock")] pub claude_dock: String, #[serde(rename = "claudeH")] pub claude_h: f32, #[serde(rename = "claudeMax", default)] pub claude_max: bool, #[serde(rename = "claudeOpen", default)] pub claude_open: bool, #[serde(default = "db280")] pub db: f32,
    /// (0.18.2) the Structure panel under the file tree, and how high it is
    #[serde(default)] pub structure: bool, #[serde(rename = "structureH", default = "st240")] pub structure_h: f32 }
impl Default for Layout { fn default() -> Self { Layout { tree: 264., claude: 392., term: 240., claude_dock: "side".into(), claude_h: 320., claude_max: false, claude_open: false, db: 280., structure: false, structure_h: 240. } } }
fn st240() -> f32 { 240. }
fn db280() -> f32 { 280. }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Saved { pub projects: Vec<Project>, #[serde(rename = "activeId")] pub active_id: Option<String>, pub settings: Settings, pub layout: Layout, #[serde(rename = "showTree", default = "yes")] pub show_tree: bool,
    // (0.13.0) the window's own automations ("automations", "automationsPaused") are gone: automations live on a
    // machine (this device's engine, a server). An old state file's fields are left unread (never a parse error).
    /// the user's own automation ideas (Agents → New automation → My ideas)
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub ideas: Vec<crate::core::automation::Idea>,
    /// (0.11.1) the shell tabs of projects on this device, opened again at the next start: where,
    /// named what, and what their screen showed
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub terms: Vec<SavedTerm>,
    /// (0.12.0) where the main window was (display, place, size), opened there again at the next start
    #[serde(rename = "mainWindow", default, skip_serializing_if = "Option::is_none")] pub main_window: Option<WinPlace>,
    /// (0.12.0) the tabs moved into windows of their own, with each window's place: opened again at the next start
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub windows: Vec<SavedWin>,
    /// (0.13.0) the projects opened last, here and on machines (core/recent.rs): File → Open Recent, Switch Project,
    /// the welcome screen and the globe's menu
    #[serde(rename = "recentProjects", default, skip_serializing_if = "Vec::is_empty")] pub recent: Vec<crate::core::recent::RecentProject>,
    /// (0.18.1) sessions closed just now, until their messages are out of the files (core/chatstore.rs)
    #[serde(rename = "closedChats", default, skip_serializing_if = "Vec::is_empty")] pub closed: Vec<String>,
    /// (0.18.1) chats that are not open and have text that was not sent (the text itself: core/chatstore.rs)
    #[serde(rename = "unsentChats", default, skip_serializing_if = "Vec::is_empty")] pub unsent: Vec<Unsent>,
    /// (0.18.1) what was typed (empty: sent or cleared) while the chats' database could not be used, until it has it
    #[serde(rename = "unsentTexts", default, skip_serializing_if = "std::collections::BTreeMap::is_empty")] pub texts: std::collections::BTreeMap<String, String> }

/// (0.18.1) A chat that is not open and has text in its message box that was not sent. `tab`: its project was closed with
/// it open, and it is a tab again when that opens; else the person closed it, and the text is there when its conversation
/// is opened again (/resume).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Unsent { pub root: String, #[serde(default)] pub tab: bool, pub session: Session }
/// The most of them kept (the oldest goes first).
pub const UNSENT: usize = 100;
impl Saved {
    /// The chat `x` of `root` is not open any more and has text that was not sent.
    pub fn put_away(&mut self, root: &str, tab: bool, x: &Session) {
        let mut x = x.clone();
        // (its messages come back from Claude's transcript, on its machine too)
        x.queue.clear(); x.restart = false; x.remote_rev = 0;
        let c = std::mem::take(&mut x.convo);
        x.convo = super::session::Convo { cli_id: c.cli_id, model: c.model, ctx: c.ctx, window: c.window, usage: c.usage, cost: c.cost, last_total: c.last_total, turns: c.turns, ..Default::default() };
        self.unsent.retain(|u| u.session.id != x.id);
        self.unsent.push(Unsent { root: root.trim_end_matches('/').to_string(), tab, session: x });
        let over = self.unsent.len().saturating_sub(UNSENT); self.unsent.drain(..over);
    }
}

/// (0.12.0) What a window of its own holds: a tab or a panel. `kind`: "file" (id = its path), "session", "db" (a
/// database tab), "web" (a page), "term" (a terminal), "view" (a whole panel: id = "database", "web", "docker",
/// "agents", "review" or "debug"); `pid`: its project.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct Piece { pub kind: String, pub id: String, #[serde(default)] pub pid: String }
/// (0.12.0) A window's place: the display it was on (its lasting id), where and how large on that display (from its
/// top left), and whether it filled the screen.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct WinPlace { #[serde(default)] pub display: String, pub x: f32, pub y: f32, pub w: f32, pub h: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub full: bool, #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub max: bool }
/// (0.12.0) A window of its own as saved: its tabs (in order), the one shown, its place.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct SavedWin { pub pieces: Vec<Piece>, #[serde(default)] pub active: usize, #[serde(default, skip_serializing_if = "Option::is_none")] pub place: Option<WinPlace>,
    /// (0.13.0) a project window (its pieces are its projects)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub full: bool,
    /// (0.13.0) a window of its own torn out of a project window: a project of that window (it belongs to it again)
    #[serde(default, skip_serializing_if = "String::is_empty")] pub owner: String }
/// (0.12.0) The main window's saved place, read before the window opens (without reading the whole state).
pub fn main_window_place() -> Option<WinPlace> {
    #[derive(Deserialize)] struct Peek { #[serde(rename = "mainWindow", default)] main_window: Option<WinPlace> }
    let t = std::fs::read_to_string(state_path()).ok()?;
    serde_json::from_str::<Peek>(&t).ok()?.main_window
}

pub fn state_path() -> std::path::PathBuf {
    if let Ok(p) = std::env::var("TERN_NATIVE_STATE") { return p.into() }
    state_path_for(super::instance::n())
}
/// A file of this computer's Tern beside its state file, shared by every Tern window of this computer (`databases.json`,
/// `plan-limits.json`); a test's own state file gets its own (`<stem>.<name>`).
pub fn beside_state(name: &str) -> std::path::PathBuf {
    let s = state_path();
    let stem = s.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
    if stem == "state" || stem.starts_with("state-") { s.with_file_name(name) } else { s.with_file_name(format!("{stem}.{name}")) }
}
/// Tern open a second time (New Window): its own projects and sessions.
pub fn state_path_for(n: u32) -> std::path::PathBuf {
    let d = std::path::Path::new(&std::env::var("HOME").unwrap_or_default()).join(".tern/native");
    if n > 1 { d.join(format!("state-{n}.json")) } else { d.join("state.json") }
}
/// Tests that point TERN_NATIVE_STATE somewhere hold this, so they do not race (the UI tests' open() too).
#[cfg(test)] pub static STATE_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// (0.18.1) What the person must know about their saved sessions (kept aside, not saved…): the window shows it.
#[cfg(not(test))]
static TELL: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(vec![]);
#[cfg(not(test))]
fn to_tell<R>(f: impl FnOnce(&mut Vec<String>) -> R) -> R { f(&mut TELL.lock().unwrap_or_else(|e| e.into_inner())) }
// (tests run side by side in one process: each has its own, or another test's window takes them)
#[cfg(test)]
fn to_tell<R>(f: impl FnOnce(&mut Vec<String>) -> R) -> R { thread_local! { static TELL: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(vec![]) }; } TELL.with(|l| f(&mut l.borrow_mut())) }
pub fn tell(t: String) { to_tell(|l| if !l.contains(&t) { l.push(t); }) }
/// What there is to tell, once.
pub fn told() -> Option<String> {
    let l = to_tell(std::mem::take);
    (!l.is_empty()).then(|| l.join(" · "))
}

/// The window's state with its conversations, and what saves it from now on (only what changed: core/chatstore.rs).
/// Once, at the start: only this sets a file that cannot be read aside. Everything else reads with `load_quiet`.
pub fn open() -> (Saved, super::chatstore::Saver) { let (mut s, well) = load_well(super::instance::n()); let v = super::chatstore::Saver::open(&state_path(), &mut s, well); (s, v) }
#[cfg(test)] pub fn load_for(n: u32) -> Saved { load_well(n).0 }
/// The saved state without its conversations' messages (they are in the database beside it, see `open`; the first
/// time, what the web build had: projects, sessions, settings, layout), and whether it is what the file says (false: a new one, there was none or it could not be read).
fn load_well(n: u32) -> (Saved, bool) {
    let path = if n > 1 && std::env::var("TERN_NATIVE_STATE").is_err() { state_path_for(n) } else { state_path() };
    // another window: its own projects, with the first window's settings (never an import of old data)
    if n > 1 {
        let main = path.with_file_name("state.json");
        let settings = std::fs::read_to_string(&main).ok().and_then(|t| serde_json::from_str::<Saved>(&t).ok()).map(|s| (s.settings, s.layout));
        let (mut s, well) = match read_state(&path) { Some(Ok(s)) => (s, true), Some(Err(())) => { keep_aside(&path); (Saved::default(), false) } None => (Saved::default(), false) };
        if let Some((st, lay)) = settings { s.settings = st; s.settings.start_mode_once(); if s.projects.is_empty() { s.layout = lay; } }
        return (s, well)
    }
    load_file_well(&path, super::import::from_web)
}
/// The state file at `path`: none, or what it says, or it is there and cannot be read.
fn read_state(path: &std::path::Path) -> Option<Result<Saved, ()>> {
    match std::fs::read(path) {
        Ok(b) => Some(serde_json::from_slice::<Saved>(&b).map_err(|_| ())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => Some(Err(())),
    }
}
/// Never write over a file we cannot read: it is kept next to the new one with its conversations, so nothing is lost.
fn keep_aside(path: &std::path::Path) -> bool {
    let keep = path.with_file_name(format!("state.unreadable-{}.json", super::claude::now_ms()));
    let ok = std::fs::rename(path, &keep).is_ok();
    if ok { super::chatstore::move_aside(path, &keep); super::chatstore::private(&keep); to_tell(|l| l.insert(0, format!("Your saved sessions could not be read. The file was kept: {}", keep.to_string_lossy()))); }
    ok
}
/// The state file at `path`; when there is none, what `import` finds (the web build's data), else a new install. A
/// file that is there but cannot be read (broken JSON, not UTF-8, unreadable) is never written over: it is kept next
/// to the new one, and the person is an existing user (Tern classic keys, no first-run card), never a new install.
#[cfg(test)] pub fn load_file(path: &std::path::Path, import: impl FnOnce() -> Option<Saved>) -> Saved { load_file_well(path, import).0 }
fn load_file_well(path: &std::path::Path, import: impl FnOnce() -> Option<Saved>) -> (Saved, bool) {
    let existed = match read_state(path) {
        Some(Ok(mut s)) => { s.settings.start_mode_once(); return (s, true) }
        Some(Err(())) => { if !keep_aside(path) && path.exists() { return (existing_user(), false) } true } // (it stays where it is: nothing is written over it)
        None => false,
    };
    let s = import().unwrap_or_else(|| if existed { existing_user() } else { new_install() }); save_to(path, &s); (s, false)
}
/// Someone who used Tern before (their state could not be read): Tern classic keys, no "Where do you come from?".
pub fn existing_user() -> Saved { Saved::default() }
/// A new install (no state, nothing to import): VS Code's keys, and "Where do you come from?" once.
pub fn new_install() -> Saved { let mut s = Saved::default(); s.settings.keymap_preset = Some(super::keymap::NEW_INSTALL_PRESET.into()); s.settings.keymap_welcome = true; s }
impl Settings { pub fn preset(&self) -> &'static str { super::keymap::preset_id(self.keymap_preset.as_deref()) } }
/// The saved state as it is on disk (no import, no repair): for Claude's database tools.
pub fn load_quiet() -> Option<Saved> { std::fs::read_to_string(state_path()).ok().and_then(|t| serde_json::from_str(&t).ok()) }
/// (0.10.0) Every window's saved state as it is on disk (read only: never repaired, never moved aside), window 1's
/// first, then state-2.json, state-3.json… A window that is not open now counts too: its projects open again with it.
pub fn windows_quiet() -> Vec<(std::path::PathBuf, Saved)> {
    let first = if std::env::var("TERN_NATIVE_STATE").is_ok() { state_path() } else { state_path_for(1) };
    let mut files = vec![first.clone()];
    if first.file_name().is_some_and(|n| n == "state.json") {
        if let Some(rd) = first.parent().and_then(|d| std::fs::read_dir(d).ok()) {
            let mut more: Vec<(u32, std::path::PathBuf)> = rd.flatten().filter_map(|e| { let n = e.file_name().to_string_lossy().to_string();
                n.strip_prefix("state-").and_then(|x| x.strip_suffix(".json")).and_then(|x| x.parse::<u32>().ok()).filter(|x| *x > 1).map(|x| (x, e.path())) }).collect();
            more.sort();
            files.extend(more.into_iter().map(|(_, p)| p));
        }
    }
    files.into_iter().filter_map(|p| { let s = std::fs::read_to_string(&p).ok().and_then(|t| serde_json::from_str::<Saved>(&t).ok())?; Some((p, s)) }).collect()
}
/// (0.10.0) The other windows' saved states (not this one's). Tests that set no state file of their own read none,
/// never the developer's own.
pub fn other_windows_quiet() -> Vec<Saved> {
    if cfg!(test) && std::env::var("TERN_NATIVE_STATE").is_err() { return vec![] }
    let own = state_path();
    windows_quiet().into_iter().filter(|(p, _)| *p != own).map(|(_, s)| s).collect()
}
/// Save to the file the app opened (a test's file stays its own even when another test points TERN_NATIVE_STATE elsewhere).
pub fn save_to(p: &std::path::Path, s: &Saved) {
    if let Ok(t) = serde_json::to_string(s) { let _ = write_private(p, t.as_bytes(), false); }
}
/// A file replaced in one step (a crash in the middle leaves the one before), that only this person can read (0600:
/// conversations and settings are theirs). `sync`: on the disk itself before this returns (a power loss keeps it).
pub fn write_private(p: &std::path::Path, bytes: &[u8], sync: bool) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let dir = p.parent().unwrap_or(std::path::Path::new(".")); let _ = std::fs::create_dir_all(dir);
    let tmp = p.with_extension("tmp");
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
    super::chatstore::private(&tmp); // (one left by an older Tern)
    f.write_all(bytes)?;
    if sync { f.sync_all()?; }
    drop(f); std::fs::rename(&tmp, p)?;
    if sync { sync_dir(dir)?; }
    Ok(())
}
/// The names in a folder (a new or replaced file) on the disk itself.
pub fn sync_dir(d: &std::path::Path) -> std::io::Result<()> { std::fs::File::open(d)?.sync_all() }
/// (0.10.0) The project a session's folder belongs to: the longest project root that holds it, else a project whose
/// session works in that worktree (a remote one too), else the main checkout of a git worktree on this computer (Tern's
/// worktrees live in ~/.tern/worktrees, outside every project). None: no project of these (never "the one in view").
pub fn project_for_dir<'a>(projects: &'a [Project], dir: &str) -> Option<&'a Project> {
    let dir = dir.trim_end_matches('/');
    let under = |d: &str, r: &str| { let r = r.trim_end_matches('/'); !r.is_empty() && (d == r || d.starts_with(&format!("{r}/"))) };
    let by_root = |d: &str| projects.iter().filter(|p| under(d, &p.root)).max_by_key(|p| p.root.len());
    by_root(dir)
        .or_else(|| projects.iter().find(|p| p.sessions.iter().any(|s| s.wt.as_ref().is_some_and(|w| under(dir, &w.path)) || s.cwd.as_deref().is_some_and(|c| !c.is_empty() && under(dir, c)))))
        .or_else(|| (!super::remote::is_remote(dir)).then(|| super::remote::wt::main_root(dir)).flatten().and_then(|m| by_root(&m)))
}
/// (0.10.0) Where a session's task or command runs (tern_run): the project's folder for a session in it, the session's
/// own worktree (its top folder) for a worktree session, so a worker builds and tests its own changes, never the main
/// checkout's.
pub fn run_dir(p: &Project, cwd: &str) -> String {
    let cwd = cwd.trim_end_matches('/');
    let under = |d: &str, r: &str| { let r = r.trim_end_matches('/'); !r.is_empty() && (d == r || d.starts_with(&format!("{r}/"))) };
    if cwd.is_empty() || under(cwd, &p.root) { return p.root.clone() }
    if let Some(w) = p.sessions.iter().filter_map(|s| s.wt.as_ref()).find(|w| under(cwd, &w.path)) { return w.path.trim_end_matches('/').to_string() }
    if !super::remote::is_remote(cwd) && super::remote::wt::main_root(cwd).is_some_and(|m| m.trim_end_matches('/') == p.root.trim_end_matches('/')) {
        // the worktree's top folder: the one with the `.git` file
        let mut d = std::path::Path::new(cwd);
        loop { if d.join(".git").is_file() { return d.to_string_lossy().to_string() } match d.parent() { Some(x) => d = x, None => break } }
    }
    p.root.clone()
}
pub fn uid() -> String { let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0); format!("{:08x}", (n as u64).wrapping_mul(0x9E3779B97F4A7C15) >> 32) }

impl Default for Saved { fn default() -> Self { Saved { recent: vec![], projects: vec![], active_id: None, settings: Settings::default(), layout: Layout::default(), show_tree: true, ideas: vec![], terms: vec![], main_window: None, windows: vec![], closed: vec![], unsent: vec![], texts: Default::default() } } }
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct SavedTerm { /** (0.12.0) its tab's id, kept (a window of its own holding it opens again with it) */ #[serde(default, skip_serializing_if = "String::is_empty")] pub id: String, pub proj: String, pub title: String, pub cwd: String, #[serde(default)] pub text: String }

#[cfg(test)]
mod state_file_tests {
    /// (0.14.2) "Open projects in" written by an older Tern reads as it means now: 0.14.1's This window ("replace") is
    /// This Tab, its New window ("new") New Tab, 0.13's "this" New Tab; Ask stays Ask; the next save writes the new one.
    /// (0.17.0) "acceptEdits" was written for everyone before: it becomes Default, once; a chosen mode stays.
    #[test]
    fn the_start_mode_has_an_order() {
        let get = |m: &str| { let mut s: super::Settings = serde_json::from_str(&format!(r#"{{"theme":"dark","fontSize":14,"claudeMode":"{m}"}}"#)).unwrap(); s.start_mode_once(); s };
        let mut s = get("acceptEdits"); assert_eq!(s.start_mode(), "");
        assert_eq!(get("plan").start_mode(), "plan");
        s.last_mode = "auto".into(); assert_eq!(s.start_mode(), "auto");
        s.claude_mode = "acceptEdits".into(); s.start_mode_once(); assert_eq!(s.start_mode(), "acceptEdits", "chosen since: kept");
    }
    #[test]
    fn an_old_open_projects_in_choice_migrates() {
        for (old, now) in [("replace", "this-tab"), ("new", "new-tab"), ("this", "new-tab"), ("", ""), ("this-tab", "this-tab"), ("new-tab", "new-tab"), ("something", "")] {
            let mut v = serde_json::to_value(super::Saved::default()).unwrap();
            v["settings"]["openIn"] = serde_json::json!(old);
            let s: super::Saved = serde_json::from_value(v).expect("it opens");
            assert_eq!(s.settings.open_in, now, "{old}");
            let again = serde_json::to_value(&s).unwrap();
            assert_eq!(again["settings"]["openIn"].as_str().unwrap_or(""), now, "{old}: saved as {now}");
        }
    }
    /// (0.11.0) The git sounds are gone: a saved state from before still opens, its other settings kept, and the old
    /// "sounds" part is dropped on the next save.
    #[test]
    fn a_state_with_the_old_sounds_still_opens() {
        let mut v = serde_json::to_value(super::Saved::default()).unwrap();
        v["settings"]["sounds"] = serde_json::json!({"push": "/x/bomb.mp3", "tag": "", "mr": ""});
        v["settings"]["theme"] = serde_json::json!("light");
        let s: super::Saved = serde_json::from_value(v).expect("an old state opens");
        assert_eq!(s.settings.theme, "light");
        assert!(serde_json::to_value(&s).unwrap()["settings"].get("sounds").is_none());
    }
    /// (0.13.0) The window's own automations are gone: a state with an old `automations` array (and Pause all's flag)
    /// still opens, every other part kept, and nothing of them is written back.
    #[test]
    fn a_state_with_old_automations_still_opens() {
        let mut v = serde_json::to_value(super::Saved::default()).unwrap();
        v["automations"] = serde_json::json!([{ "id": "au1", "name": "Always answer on chat (fast)", "enabled": false, "project": "/x/shop",
            "trigger": { "kind": "watch", "prompt": "the newest unanswered message", "every_min": 1, "tools": ["mcp__chat__read"] },
            "steps": [{ "kind": "act", "prompt": "reply", "tools": ["mcp__chat__send"] }, { "kind": "unknown_kind", "x": 1 }],
            "runs": [{ "id": "r1", "started": 1, "steps": ["done"], "status": "done" }], "consent": ["mcp__chat__send"], "consent_at": 5 }]);
        v["automationsPaused"] = serde_json::json!(true);
        v["settings"]["theme"] = serde_json::json!("light");
        v["ideas"] = serde_json::json!([{ "id": "i1", "title": "Nightly", "words": "Every night…" }]);
        let s: super::Saved = serde_json::from_value(v.clone()).expect("a state with old automations opens");
        assert_eq!((s.settings.theme.as_str(), s.ideas.len()), ("light", 1));
        let back = serde_json::to_value(&s).unwrap();
        assert!(back.get("automations").is_none() && back.get("automationsPaused").is_none(), "nothing of them is written back");
        // and through the file loader (the path Tern takes at start): read, not set aside as unreadable
        let d = std::env::temp_dir().join(format!("tern-state-oldauto-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        let p = d.join("state.json"); std::fs::write(&p, serde_json::to_vec(&v).unwrap()).unwrap();
        let got = super::load_file(&p, || None);
        assert_eq!(got.settings.theme, "light");
        assert!(!std::fs::read_dir(&d).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains("unreadable")), "kept as it is, never set aside");
        let _ = std::fs::remove_dir_all(&d);
    }
    /// (0.15.0) The CLI engine is gone: a state whose sessions ran it (and whose settings chose it, its live streaming
    /// and its helper's warm minutes) opens with every session and setting kept, the sessions on the one engine, and
    /// nothing of the old fields is written back.
    #[test]
    fn a_state_with_cli_engine_sessions_still_opens() {
        let mut v = serde_json::to_value(super::Saved::default()).unwrap();
        v["settings"]["claudeEngine"] = serde_json::json!("cli"); v["settings"]["cliLive"] = serde_json::json!(false); v["settings"]["keepWarmMin"] = serde_json::json!(30);
        v["settings"]["theme"] = serde_json::json!("light");
        let mut sess = super::Session { id: "s1".into(), title: "Fix it".into(), mode: "acceptEdits".into(), ..Default::default() }; sess.convo.cli_id = Some("c1".into());
        let mut sv = serde_json::to_value(&sess).unwrap(); sv["engine"] = serde_json::json!("cli");
        v["projects"] = serde_json::json!([{ "id": "p1", "name": "shop", "root": "/x/shop", "color": "", "sessions": [sv] }]);
        let s: super::Saved = serde_json::from_value(v.clone()).expect("a state with CLI sessions opens");
        assert_eq!(s.settings.theme, "light");
        let sess = &s.projects[0].sessions[0];
        assert_eq!((sess.id.as_str(), sess.title.as_str(), sess.convo.cli_id.as_deref()), ("s1", "Fix it", Some("c1")), "the session and its conversation are kept");
        let back = serde_json::to_value(&s).unwrap();
        for k in ["claudeEngine", "cliLive", "keepWarmMin"] { assert!(back["settings"].get(k).is_none(), "{k} is not written back"); }
        assert!(back["projects"][0]["sessions"][0].get("engine").is_none(), "the session's engine is not written back");
        let d = std::env::temp_dir().join(format!("tern-state-cli-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        let p = d.join("state.json"); std::fs::write(&p, serde_json::to_vec(&v).unwrap()).unwrap();
        let got = super::load_file(&p, || None);
        assert_eq!((got.settings.theme.as_str(), got.projects[0].sessions.len()), ("light", 1));
        assert!(!std::fs::read_dir(&d).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains("unreadable")), "kept as it is, never set aside");
        let _ = std::fs::remove_dir_all(&d);
    }
    /// (0.10.0) tern_run of a worktree session runs in its own worktree (it ran in the main checkout and tested code it
    /// never changed); a session in the project runs in the project's folder.
    #[test]
    fn a_worktree_sessions_task_runs_in_its_worktree() {
        let d = std::env::temp_dir().join(format!("tern-rundir-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        let proj = d.join("shop"); let wt = d.join("worktrees/shop-w1");
        std::fs::create_dir_all(proj.join(".git/worktrees/w1")).unwrap(); std::fs::create_dir_all(wt.join("src")).unwrap();
        std::fs::write(wt.join(".git"), format!("gitdir: {}/.git/worktrees/w1\n", proj.display())).unwrap();
        let root = proj.to_string_lossy().to_string();
        let mut p: super::Project = serde_json::from_value(serde_json::json!({"id": "p", "name": "shop", "root": root, "color": "#7aa2ff", "tabs": [], "sessions": [], "split": "1", "panes": []})).unwrap();
        assert_eq!(super::run_dir(&p, &format!("{root}/src")), root, "a session in the project: its folder");
        assert_eq!(super::run_dir(&p, ""), root);
        assert_eq!(super::run_dir(&p, &wt.join("src").to_string_lossy()), wt.to_string_lossy(), "a worktree session: its worktree's top folder");
        // a remote project's worktree: the session's own one
        p.root = "tern://abc/home/me/shop".into();
        p.sessions.push(super::Session { id: "s1".into(), wt: Some(super::Worktree { path: "tern://abc/home/me/.tern/worktrees/shop-w2".into(), branch: "w2".into(), base: "main".into(), base_sha: String::new(), merged: false }), ..Default::default() });
        assert_eq!(super::run_dir(&p, "tern://abc/home/me/.tern/worktrees/shop-w2/app"), "tern://abc/home/me/.tern/worktrees/shop-w2");
        let _ = std::fs::remove_dir_all(&d);
    }
    /// A state file that is there but cannot be read is kept, and its owner stays an existing user: Tern classic, no
    /// first-run card (it looked like a new install: VS Code keys and the question).
    #[test]
    fn an_unreadable_state_file_is_kept_and_its_user_is_not_new() {
        let d = std::env::temp_dir().join(format!("tern-state-unreadable-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        for bad in [&b"{\"projects\": [ broken"[..], &[0xff, 0xfe, 0x00, 0x7b][..]] {
            let p = d.join("state.json"); std::fs::write(&p, bad).unwrap();
            let s = super::load_file(&p, || None);
            assert_eq!(s.settings.preset(), "classic"); assert!(!s.settings.keymap_welcome, "no first-run card for an existing user");
            let kept: Vec<_> = std::fs::read_dir(&d).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("state.unreadable-")).collect();
            assert!(kept.iter().any(|e| std::fs::read(e.path()).unwrap() == bad), "the unreadable file is kept as it was");
            for e in kept { let _ = std::fs::remove_file(e.path()); }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        // no file at all: a new install
        let p = d.join("none.json");
        let s = super::load_file(&p, || None);
        assert_eq!(s.settings.preset(), "vscode"); assert!(s.settings.keymap_welcome);
        let _ = std::fs::remove_dir_all(&d);
    }
    /// A user from before presets (no preset saved) keeps Tern classic; a new install gets VS Code and the question.
    #[test]
    fn an_existing_users_keys_never_change_by_themselves() {
        let old: super::Settings = serde_json::from_str(r#"{"theme":"dark","fontSize":14,"claudeMode":"acceptEdits","shortcuts":{"Find":["meta+f"]}}"#).unwrap();
        assert_eq!(old.preset(), "classic"); assert!(!old.keymap_welcome);
        let n = super::new_install();
        assert_eq!(n.settings.preset(), "vscode"); assert!(n.settings.keymap_welcome);
        let back: super::Settings = serde_json::from_str(&serde_json::to_string(&n.settings).unwrap()).unwrap();
        assert_eq!(back.keymap_preset.as_deref(), Some("vscode"));
    }
    #[test]
    fn an_unreadable_state_file_is_kept_not_overwritten() {
        let d = std::env::temp_dir().join(format!("tern-broken-{}", std::process::id())); std::fs::create_dir_all(&d).unwrap();
        let f = d.join("state.json"); std::fs::write(&f, "{ this is not json").unwrap();
        let _g = crate::core::store::STATE_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe { std::env::set_var("TERN_NATIVE_STATE", &f); }
        // (0.18.1) only the start sets it aside: what Claude's tools and the rest read while Tern runs leaves it and the
        // open database where they are
        let db = crate::core::chatstore::db_path(&f); std::fs::write(&db, "the open database").unwrap();
        let _ = crate::core::db::mcp::conns_for("/x"); let _ = crate::core::remote::servers_on();
        assert!(super::load_quiet().is_none() && super::windows_quiet().is_empty() && super::other_windows_quiet().is_empty());
        assert!(crate::core::db::mcp::auto_answer("/x", &serde_json::json!({ "request": { "subtype": "can_use_tool", "tool_name": "mcp__tern-db__docker_exec", "input": {} } })).is_none());
        assert_eq!((std::fs::read_to_string(&f).unwrap().as_str(), std::fs::read_to_string(&db).unwrap().as_str()), ("{ this is not json", "the open database"));
        let _ = super::load_for(1);
        unsafe { std::env::remove_var("TERN_NATIVE_STATE"); }
        assert!(!db.exists(), "the start took both aside");
        let kept: Vec<_> = std::fs::read_dir(&d).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.starts_with("state.unreadable-") && !n.ends_with(".chats.db")).collect();
        assert_eq!(kept.len(), 1, "the unreadable file is kept: {kept:?}");
        assert_eq!(std::fs::read_to_string(d.join(&kept[0])).unwrap(), "{ this is not json");
        assert!(super::told().is_some_and(|t| t.starts_with("Your saved sessions could not be read")));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A developer aid: `TERN_CHECK_STATE=/path/state.json cargo test check_a_state_file -- --ignored` says why a state file does not load.
    #[test] #[ignore]
    fn check_a_state_file() {
        let p = std::env::var("TERN_CHECK_STATE").expect("TERN_CHECK_STATE");
        let t = std::fs::read_to_string(&p).unwrap();
        if let Err(e) = serde_json::from_str::<super::Saved>(&t) { panic!("{p} does not load: {e}") }
    }
}
