//! App state (port of src/lib/store.ts, grown feature by feature). Saved to ~/.tern/native/state.json.
use super::session::Convo;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const COLORS: [&str; 6] = ["#7aa2ff", "#5fd3a8", "#f2b66d", "#b794f6", "#f08aa0", "#5fd3d0"];

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Tab { pub path: String, #[serde(default)] pub dirty: bool }

#[derive(Clone, Debug, Serialize, Deserialize)]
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
    #[serde(skip_serializing_if = "Option::is_none")] pub engine: Option<String>,
    #[serde(skip)] pub cli_term: Option<String>, #[serde(skip)] pub cli_why: Option<String>, #[serde(skip)] pub cli_wait: Option<String>,
    #[serde(rename = "pendingMode", skip)] pub pending_mode: Option<String>,
    #[serde(flatten)] pub convo: Convo,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct TermTab { pub id: String, pub title: String, #[serde(default)] pub run: bool }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Project {
    pub id: String, pub name: String, pub root: String, pub color: String,
    #[serde(default)] pub tabs: Vec<Tab>, #[serde(default)] pub active: Option<String>,
    #[serde(default)] pub expanded: HashMap<String, bool>,
    #[serde(default)] pub sessions: Vec<Session>, #[serde(rename = "activeSession", default)] pub active_session: Option<String>,
    #[serde(default)] pub terms: Vec<TermTab>, #[serde(rename = "activeTerm", default)] pub active_term: Option<String>,
    #[serde(default = "split1")] pub split: String, #[serde(default)] pub panes: Vec<String>,
    #[serde(rename = "lastActive", default)] pub last_active: u64,
    #[serde(skip)] pub git: HashMap<String, String>, #[serde(skip)] pub branch: Option<String>, #[serde(skip)] pub touched: Vec<String>, #[serde(skip)] pub sel_dir: Option<String>,
    #[serde(rename = "javaHome", default, skip_serializing_if = "Option::is_none")] pub java_home: Option<String>, #[serde(rename = "androidHome", default, skip_serializing_if = "Option::is_none")] pub android_home: Option<String>, #[serde(rename = "webBuild", default, skip_serializing_if = "Option::is_none")] pub web_build: Option<String>,
}
fn split1() -> String { "1".into() }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    pub theme: String, #[serde(rename = "fontSize")] pub font_size: f32, #[serde(rename = "claudeMode")] pub claude_mode: String,
    #[serde(rename = "claudeEngine", default)] pub claude_engine: Option<String>, #[serde(rename = "cliLive", default)] pub cli_live: Option<bool>,
    #[serde(rename = "copyOnSelect", default = "yes")] pub copy_on_select: bool, #[serde(rename = "autoSave", default = "yes")] pub auto_save: bool,
    #[serde(rename = "formatOnSave", default)] pub format_on_save: bool, #[serde(default)] pub model: String, #[serde(default)] pub effort: String,
    #[serde(rename = "keepWarmMin", default = "warm")] pub keep_warm_min: u64, #[serde(rename = "suggestPrompts", default = "yes")] pub suggest_prompts: bool,
    #[serde(rename = "showThinking", default = "yes")] pub show_thinking: bool, #[serde(rename = "chatSize", default = "chat14")] pub chat_size: f32,
    #[serde(rename = "chatFont", default = "sans")] pub chat_font: String, #[serde(rename = "vimInput", default)] pub vim_input: bool,
    #[serde(default)] pub chrome: bool,
    #[serde(rename = "uiZoom", default = "zoom11")] pub ui_zoom: f32,
    #[serde(rename = "buildMode", default = "auto")] pub build_mode: String,
    #[serde(rename = "parallelBuilds", default = "auto")] pub parallel_builds: String,
    #[serde(rename = "javaHome", default)] pub java_home: String,
    #[serde(rename = "androidHome", default)] pub android_home: String,
}
fn yes() -> bool { true } fn zoom11() -> f32 { 1.1 } fn auto() -> String { "auto".into() } fn warm() -> u64 { 5 } fn chat14() -> f32 { 14.0 } fn sans() -> String { "sans".into() }
impl Default for Settings {
    fn default() -> Self { serde_json::from_str(r#"{"theme":"dark","fontSize":14,"claudeMode":"acceptEdits"}"#).unwrap() }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Layout { pub tree: f32, pub claude: f32, pub term: f32, #[serde(rename = "claudeDock")] pub claude_dock: String, #[serde(rename = "claudeH")] pub claude_h: f32, #[serde(rename = "claudeMax", default)] pub claude_max: bool, #[serde(rename = "claudeOpen", default)] pub claude_open: bool }
impl Default for Layout { fn default() -> Self { Layout { tree: 264., claude: 392., term: 240., claude_dock: "side".into(), claude_h: 320., claude_max: false, claude_open: false } } }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Saved { pub projects: Vec<Project>, #[serde(rename = "activeId")] pub active_id: Option<String>, pub settings: Settings, pub layout: Layout, #[serde(rename = "showTree", default = "yes")] pub show_tree: bool }

pub fn state_path() -> std::path::PathBuf { if let Ok(p) = std::env::var("TERN_NATIVE_STATE") { return p.into() } std::path::Path::new(&std::env::var("HOME").unwrap_or_default()).join(".tern/native/state.json") }
/// The saved state; the first time, what today's Tern (web build) had: projects, sessions, settings, layout.
pub fn load() -> Saved {
    if let Some(s) = std::fs::read_to_string(state_path()).ok().and_then(|t| serde_json::from_str(&t).ok()) { return s }
    let s = super::import::from_web().unwrap_or_default(); save(&s); s
}
pub fn save(s: &Saved) {
    let p = state_path(); let _ = std::fs::create_dir_all(p.parent().unwrap());
    if let Ok(t) = serde_json::to_string(s) { let tmp = p.with_extension("tmp"); if std::fs::write(&tmp, t).is_ok() { let _ = std::fs::rename(tmp, p); } }
}
pub fn uid() -> String { let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0); format!("{:08x}", (n as u64).wrapping_mul(0x9E3779B97F4A7C15) >> 32) }

impl Default for Saved { fn default() -> Self { Saved { projects: vec![], active_id: None, settings: Settings::default(), layout: Layout::default(), show_tree: true } } }
