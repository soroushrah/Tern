//! Tern open more than once (Tern menu → New Window), e.g. a project on each monitor. The first Tern is window 1; each
//! other one (`--instance N`) has its own open projects and sessions (state-N.json), starts with window 1's settings, and
//! leaves remote access and updates to window 1 (one Mac, one ID; one app to replace).
use std::sync::OnceLock;

static N: OnceLock<u32> = OnceLock::new();
pub const FLAG: &str = "--instance";

/// This Tern's number (1 unless started with --instance N).
pub fn n() -> u32 { *N.get().unwrap_or(&1) }
pub fn is_main() -> bool { n() == 1 }
/// Read --instance N from the command line (once, at start).
pub fn init(args: &[String]) {
    let v = args.iter().position(|a| a == FLAG).and_then(|i| args.get(i + 1)).and_then(|x| x.parse::<u32>().ok()).filter(|x| *x >= 2).unwrap_or(1);
    let _ = N.set(v);
    if v > 1 { hold(v); }
}
fn dir() -> std::path::PathBuf { std::path::Path::new(&std::env::var("HOME").unwrap_or_default()).join(".tern/native") }
fn alive(pid: u32) -> bool { std::process::Command::new("kill").args(["-0", &pid.to_string()]).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success()) }
/// Mark this number as taken while this Tern runs.
fn hold(n: u32) { let _ = std::fs::create_dir_all(dir()); let _ = std::fs::write(dir().join(format!("instance-{n}.pid")), std::process::id().to_string()); }
/// The lowest free number from 2.
pub fn next_free() -> u32 {
    (2..100).find(|n| std::fs::read_to_string(dir().join(format!("instance-{n}.pid"))).ok().and_then(|t| t.trim().parse::<u32>().ok()).is_none_or(|pid| !alive(pid))).unwrap_or(2)
}
/// Start another Tern (its own window and projects).
pub fn open_new_window() -> Result<u32, String> {
    let n = next_free();
    match super::update::running_app() {
        Some(app) => { std::process::Command::new("open").arg("-n").arg("-a").arg(&app).arg("--args").arg(FLAG).arg(n.to_string()).spawn().map_err(|e| e.to_string())?; }
        None => { let exe = std::env::current_exe().map_err(|e| e.to_string())?; std::process::Command::new(exe).arg(FLAG).arg(n.to_string()).spawn().map_err(|e| e.to_string())?; }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    /// Another window: its own state file and ID folder, the first window's settings, no import of old data.
    #[test]
    fn another_window_has_its_own_projects_and_the_first_windows_settings() {
        let _g = crate::core::store::STATE_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let home = std::env::temp_dir().join(format!("tern-inst-{}", std::process::id())); let _ = std::fs::remove_dir_all(&home);
        let d = home.join(".tern/native"); std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("state.json"), r##"{"projects":[{"id":"p","name":"one","root":"/x","color":"#7aa2ff","tabs":[],"sessions":[],"split":"1","panes":[]}],"activeId":"p","settings":{"theme":"light","fontSize":16,"claudeMode":"acceptEdits"},"layout":{"tree":264,"claude":600,"term":240,"claudeDock":"side","claudeH":320},"showTree":true}"##).unwrap();
        let (old_home, old_state) = (std::env::var("HOME").ok(), std::env::var("TERN_NATIVE_STATE").ok());
        unsafe { std::env::set_var("HOME", &home); std::env::remove_var("TERN_NATIVE_STATE"); }
        let path = crate::core::store::state_path_for(2);
        assert_eq!(path, d.join("state-2.json"));
        let s = crate::core::store::load_for(2);
        assert!(s.projects.is_empty(), "its own projects (none yet)");
        assert_eq!((s.settings.theme.as_str(), s.settings.font_size), ("light", 16.0), "the first window's settings");
        unsafe { match old_home { Some(h) => std::env::set_var("HOME", h), None => std::env::remove_var("HOME") } if let Some(v) = old_state { std::env::set_var("TERN_NATIVE_STATE", v); } }
        let _ = std::fs::remove_dir_all(&home);
    }
    #[test]
    fn the_number_comes_from_the_command_line() {
        let a = |v: &[&str]| { let s: Vec<String> = v.iter().map(|x| x.to_string()).collect(); s.iter().position(|a| a == super::FLAG).and_then(|i| s.get(i + 1)).and_then(|x| x.parse::<u32>().ok()).filter(|x| *x >= 2).unwrap_or(1) };
        assert_eq!(a(&["tern"]), 1);
        assert_eq!(a(&["tern", "--instance", "2"]), 2);
        assert_eq!(a(&["tern", "--instance", "1"]), 1, "1 is the first window");
        assert_eq!(a(&["tern", "--instance", "x"]), 1);
    }
}
