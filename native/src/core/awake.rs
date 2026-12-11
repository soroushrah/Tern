//! Keep the Mac awake (macOS `caffeinate`), for long Claude work or a Mac reached from another one. It is tied to
//! Tern's process (`-w`): when Tern quits, the Mac sleeps normally again.
use std::sync::Mutex;

static CHILD: Mutex<Option<(std::process::Child, String)>> = Mutex::new(None);

/// What to ask of macOS for a setting ("on": the Mac and its screen stay awake; "system": the screen may sleep) and
/// whether remote access is on (then the Mac stays awake, the screen may sleep). None: sleep as usual.
pub fn flags(mode: &str, remote_on: bool) -> Option<&'static str> {
    match mode { "on" => Some("-dimsu"), "system" => Some("-imsu"), _ if remote_on => Some("-imsu"), _ => None }
}

/// Start, change or stop it to match.
pub fn apply(mode: &str, remote_on: bool) {
    let want = flags(mode, remote_on);
    let mut g = CHILD.lock().unwrap();
    if g.as_ref().map(|(_, f)| f.as_str()) == want { if let Some((c, _)) = g.as_mut() { if matches!(c.try_wait(), Ok(None)) { return } } else { return } }
    if let Some((mut c, _)) = g.take() { let _ = c.kill(); let _ = c.wait(); }
    let Some(f) = want else { return };
    if std::env::var("TERN_NO_ENGINE").is_ok() { return } // tests: never hold the real Mac awake
    if let Ok(c) = std::process::Command::new("/usr/bin/caffeinate").args([f, "-w", &std::process::id().to_string()]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn() { *g = Some((c, f.to_string())); }
}
pub fn is_on() -> bool { CHILD.lock().unwrap().as_mut().is_some_and(|(c, _)| matches!(c.try_wait(), Ok(None))) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_setting_and_remote_access_decide() {
        assert_eq!(flags("off", false), None);
        assert_eq!(flags("on", false), Some("-dimsu"), "the screen stays on too");
        assert_eq!(flags("system", false), Some("-imsu"), "the screen may sleep");
        assert_eq!(flags("off", true), Some("-imsu"), "a Mac reached from another stays awake");
        assert_eq!(flags("on", true), Some("-dimsu"));
    }
}
