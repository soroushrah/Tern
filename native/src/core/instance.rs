//! Tern open more than once (Tern menu → New Window), e.g. a project on each monitor. The first Tern is window 1; each
//! other one (`--instance N`) has its own open projects and sessions (state-N.json), starts with window 1's settings, and
//! leaves remote access and updates to window 1 (one Mac, one ID; one app to replace).
use std::sync::OnceLock;

static N: OnceLock<u32> = OnceLock::new();
pub const FLAG: &str = "--instance";

/// This Tern's number (1 unless started with --instance N).
pub fn n() -> u32 { *N.get().unwrap_or(&1) }
pub fn is_main() -> bool { n() == 1 }
/// Read --instance N from the command line (once, at start). Some(number): the Tern that has its projects is quitting
/// and not gone yet: show that Tern waits (app.rs), and call `settle` with it, off the window's thread.
pub fn init(args: &[String]) -> Option<u32> {
    let v = args.iter().position(|a| a == FLAG).and_then(|i| args.get(i + 1)).and_then(|x| x.parse::<u32>().ok()).filter(|x| *x >= 2).unwrap_or(1);
    let ms = std::time::Duration::from_millis;
    match first(v, ms(3000), ms(500)) { Some(n) => { got(v, n); None } None => Some(v) }
}
/// The rest of `init`: waits for the quitting Tern (a minute at most), then this Tern has its number.
pub fn settle(v: u32) { got(v, take(v, std::time::Duration::from_secs(3), std::time::Duration::from_secs(60))); }
/// The number this Tern gets, when that is known soon. None: the Tern that has `want`'s files has said it is quitting
/// for `soon` now, and is not gone.
fn first(want: u32, wait: std::time::Duration, soon: std::time::Duration) -> Option<u32> {
    if std::env::var("TERN_NATIVE_STATE").is_ok() { return Some(want) }
    let (p, t0, mut quits) = (super::store::state_path_for(want), std::time::Instant::now(), None);
    loop {
        if super::chatstore::hold(&p) { return Some(want) }
        if super::chatstore::is_quitting(&p) { if quits.get_or_insert_with(std::time::Instant::now).elapsed() >= soon { return None } } else { quits = None; if t0.elapsed() >= wait { break } }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    Some(take(want, std::time::Duration::ZERO, std::time::Duration::ZERO))
}
fn got(v: u32, n: u32) {
    if n != v { super::store::tell(if super::chatstore::is_quitting(&super::store::state_path_for(v)) { "The Tern before this one has not ended yet. Quit and open Tern again for your projects" } else { "Tern is already running: this window has its own projects" }.into()); }
    let _ = N.set(n);
    if n > 1 { hold(n); }
}
/// (0.18.1) The number this Tern gets: `want`, or the lowest free one when another Tern has that number's projects and
/// conversations (started twice at the same moment, or by hand): two never write the same files. One that has not said
/// it is quitting gets `wait` to end; one that has (its last save on a slow disk) is waited for, up to `quit`.
fn take(want: u32, wait: std::time::Duration, quit: std::time::Duration) -> u32 {
    if std::env::var("TERN_NATIVE_STATE").is_ok() { return want } // (a file of its own: core/chatstore.rs sees to it)
    let mine = |n: u32| super::chatstore::hold(&super::store::state_path_for(n));
    let t0 = std::time::Instant::now();
    loop {
        if mine(want) { return want }
        if t0.elapsed() >= if super::chatstore::is_quitting(&super::store::state_path_for(want)) { quit } else { wait } { break }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    (2..100).find(|n| *n != want && free(*n) && mine(*n)).unwrap_or(want)
}
fn dir() -> std::path::PathBuf { std::path::Path::new(&std::env::var("HOME").unwrap_or_default()).join(".tern/native") }
fn alive(pid: u32) -> bool { std::process::Command::new("kill").args(["-0", &pid.to_string()]).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success()) }
/// Mark this number as taken while this Tern runs.
fn hold(n: u32) { let _ = std::fs::create_dir_all(dir()); let _ = std::fs::write(dir().join(format!("instance-{n}.pid")), std::process::id().to_string()); }
/// The lowest free number from 2.
pub fn next_free() -> u32 { (2..100).find(|n| free(*n)).unwrap_or(2) }
fn free(n: u32) -> bool { std::fs::read_to_string(dir().join(format!("instance-{n}.pid"))).ok().and_then(|t| t.trim().parse::<u32>().ok()).is_none_or(|pid| !alive(pid)) }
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
    /// (0.18.1) Two Terns with the same number would write the same conversations: the second gets the next free number,
    /// and a number asked for is given when nobody has it.
    #[test]
    fn a_second_tern_never_gets_the_same_files() {
        use std::os::unix::io::AsRawFd;
        let _g = crate::core::store::STATE_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let home = std::env::temp_dir().join(format!("tern-inst-two-{}", std::process::id())); let _ = std::fs::remove_dir_all(&home);
        let d = home.join(".tern/native"); std::fs::create_dir_all(&d).unwrap();
        let (old_home, old_state) = (std::env::var("HOME").ok(), std::env::var("TERN_NATIVE_STATE").ok());
        unsafe { std::env::set_var("HOME", &home); std::env::remove_var("TERN_NATIVE_STATE"); }
        // (a lock taken on another open file is another process to flock)
        let theirs = |n: &str| { let f = std::fs::File::create(d.join(n)).unwrap(); assert_eq!(unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) }, 0); f };
        let (one, two) = (theirs("state.lock"), theirs("state-2.lock")); let ms = std::time::Duration::from_millis;
        assert_eq!(super::take(1, ms(150), ms(5000)), 3, "1 and 2 are taken");
        assert_eq!(super::take(4, ms(0), ms(0)), 4);
        assert_eq!((super::first(1, ms(60), ms(0)), super::first(5, ms(0), ms(0))), (Some(3), Some(5)));
        drop(two); assert_eq!(super::take(2, ms(0), ms(0)), 2, "free again: the one that had it ended");
        // one that says it is quitting is waited for past the 3 seconds others get, but not without end
        std::fs::write(d.join("state.lock"), "quitting").unwrap();
        assert_eq!(super::first(1, ms(0), ms(60)), None, "it takes a while: said on screen, not a Tern that looks dead");
        assert_eq!(super::take(1, ms(0), ms(150)), 2, "it hangs: the next one");
        let t = std::thread::spawn(move || { std::thread::sleep(ms(400)); drop(one); });
        assert_eq!(super::take(1, ms(0), ms(20000)), 1, "it ended: its projects are here"); t.join().unwrap();
        // (the mark is gone with the one that made it, and this one makes its own when it quits)
        let p = crate::core::store::state_path_for(1); assert!(!crate::core::chatstore::is_quitting(&p));
        crate::core::chatstore::quitting(); assert!(crate::core::chatstore::is_quitting(&p));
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
