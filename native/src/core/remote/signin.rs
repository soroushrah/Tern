//! Sign-ins through a browser, from any device (0.8.1). Many tools sign in by showing a link and a code (`gh auth
//! login`, `gcloud auth login`, OAuth's device flow) or by asking for the address the browser ended on. On a server
//! nobody sees that terminal, and on a tablet nobody should have to type in one. So the destination runs the sign-in
//! itself, in a terminal of its own, reads what it shows, and puts it up as a card on every device let in: the link
//! (its domain plain to see), the code with Copy, Open (the device's own browser), and a field to paste back into. It
//! answers the tool's "Press Enter" by itself. When the tool ends well, the card closes everywhere.
//!
//! The values never pass through Claude: Claude starts a sign-in (`tern_signin`), and learns only signed in, failed
//! or cancelled.
use super::host::Inner;
use super::vars_asks::{self, Ask};
use std::io::{Read, Write};
use std::sync::Mutex;

/// Sign-ins Tern knows (the command, what it signs in to): anything else is shown to the person to approve first.
pub fn recipe(name: &str) -> Option<(Vec<String>, &'static str)> {
    let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    Some(match name {
        "gh" | "github" => (v(&["gh", "auth", "login", "--web", "--hostname", "github.com", "--git-protocol", "https"]), "GitHub (gh)"),
        "glab" | "gitlab" => (v(&["glab", "auth", "login", "--hostname", "gitlab.com", "--web"]), "GitLab (glab)"),
        "gcloud" | "google" => (v(&["gcloud", "auth", "login", "--no-launch-browser"]), "Google Cloud (gcloud)"),
        "az" | "azure" => (v(&["az", "login", "--use-device-code"]), "Azure (az)"),
        "aws" => (v(&["aws", "sso", "login", "--no-browser"]), "AWS (aws sso)"),
        "vercel" => (v(&["vercel", "login"]), "Vercel"),
        "wrangler" | "cloudflare" => (v(&["wrangler", "login", "--browser=false"]), "Cloudflare (wrangler)"),
        _ => return None,
    })
}

struct Live { writer: Box<dyn Write + Send>, child: Box<dyn portable_pty::Child + Send + Sync> }
static LIVE: Mutex<Option<std::collections::HashMap<String, Live>>> = Mutex::new(None);
/// What the person pasted into each sign-in: never in what the card or Claude is told (the terminal echoes it).
static PASTED: Mutex<Option<std::collections::HashMap<String, Vec<String>>>> = Mutex::new(None);
fn unpasted(id: &str, s: &str) -> String { let mut out = s.to_string(); if let Some(v) = PASTED.lock().unwrap().as_ref().and_then(|m| m.get(id)) { for p in v.iter().filter(|p| p.len() >= 4) { out = out.replace(p.as_str(), "•••"); } } out }
/// Take a sign-in's process out (no lock held while it is ended and waited for).
fn take(id: &str) -> Option<Live> { LIVE.lock().unwrap().as_mut().and_then(|m| m.remove(id)) }
fn end(mut l: Live) { let _ = l.child.kill(); std::thread::spawn(move || { let _ = l.child.wait(); }); }
const LIMIT_S: u64 = 15 * 60;

/// What the output shows: the first web address, a code (XXXX-XXXX and the like), and whether it waits for a line.
pub fn read_screen(out: &str) -> (String, String, bool, bool) {
    let clean = strip_ansi(out);
    let url = clean.split_whitespace().find(|w| w.starts_with("https://")).map(|w| w.trim_end_matches(['.', ',', ')', '"', '\'']).to_string()).unwrap_or_default();
    let code = clean.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-')).find(|w| {
        let parts: Vec<&str> = w.split('-').collect();
        parts.len() == 2 && parts.iter().all(|p| p.len() >= 4 && p.len() <= 5 && p.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())) && w.chars().any(|c| c.is_ascii_alphabetic())
    }).unwrap_or("").to_string();
    let last = clean.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").to_lowercase();
    let enter = last.contains("press enter") || last.contains("press return");
    let paste = !enter && (last.contains("paste") || last.contains("enter the") || last.contains("verification code") || last.contains("authorization code") || last.ends_with(':'));
    (url, code, enter, paste)
}
fn strip_ansi(s: &str) -> String {
    let mut out = String::new(); let mut esc = false;
    for c in s.chars() { if esc { if c.is_ascii_alphabetic() { esc = false; } continue } if c == '\x1b' { esc = true; continue } if c == '\r' { continue } out.push(c); }
    out
}

/// Start a sign-in here; its card is an ask every device shows. `cmd` is the program and its arguments.
pub fn start(inner: &std::sync::Arc<Inner>, cmd: Vec<String>, tool: &str, why: &str, by: &str) -> Result<String, String> {
    use portable_pty::{native_pty_system, CommandBuilder, PtySize};
    let Some(prog) = cmd.first().cloned() else { return Err("Say what signs in".into()) };
    let pair = native_pty_system().openpty(PtySize { rows: 30, cols: 120, pixel_width: 0, pixel_height: 0 }).map_err(|e| e.to_string())?;
    let mut c = CommandBuilder::new(&prog); c.args(&cmd[1..]);
    c.env("PATH", crate::backend::extras::full_path());
    // no browser here: a tool that would open one prints the link instead
    c.env("BROWSER", "echo"); c.env("NO_COLOR", "1"); c.env("TERM", "dumb");
    if let Ok(h) = std::env::var("HOME") { c.cwd(h); }
    let mut child = pair.slave.spawn_command(c).map_err(|e| format!("{prog} could not start here: {e} (Claude can install it first)"))?;
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
    let id = format!("ask-{}", crate::core::store::uid());
    let tool = if tool.is_empty() { prog.clone() } else { tool.to_string() };
    vars_asks::edit(inner, |v| v.push(Ask { id: id.clone(), kind: "signin".into(), why: why.chars().take(300).collect(), by: by.into(), created: now(), state: "open".into(), tool: tool.clone(), note: "Starting…".into(), ..Default::default() }));
    let pid = child.process_id();
    LIVE.lock().unwrap().get_or_insert_with(Default::default).insert(id.clone(), Live { writer, child: { let _ = &mut child; child } });
    let (i2, id2) = (inner.clone(), id.clone());
    let _keep = pair.master;
    // its time limit, even while it waits silently for a paste
    { let (i3, id3) = (inner.clone(), id.clone()); std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_secs(LIMIT_S)); if let Some(l) = take(&id3) { end(l); vars_asks::edit(&i3, |v| if let Some(a) = v.iter_mut().find(|a| a.id == id3 && a.state == "open") { a.state = "failed".into(); a.note = "It took longer than 15 minutes".into(); a.paste = false; }); } }); }
    std::thread::spawn(move || {
        let _master = _keep;
        let (mut out, mut buf, mut entered) = (String::new(), [0u8; 4096], false);
        let t0 = std::time::Instant::now();
        loop {
            let n = match reader.read(&mut buf) { Ok(0) | Err(_) => break, Ok(n) => n };
            out.push_str(&String::from_utf8_lossy(&buf[..n]));
            if out.len() > 64 * 1024 { out = out[out.len() - 32 * 1024..].to_string(); }
            let (url, code, enter, paste) = read_screen(&out);
            // its "Press Enter to open the browser": answered here (the link is shown on the card instead)
            if enter && !entered { entered = true; write_line(&id2, ""); }
            let tail: String = unpasted(&id2, &strip_ansi(&out)).lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").chars().take(200).collect();
            vars_asks::edit(&i2, |v| if let Some(a) = v.iter_mut().find(|a| a.id == id2) { if !url.is_empty() { a.url = url.clone(); } if !code.is_empty() { a.code = code.clone(); } a.paste = paste; a.note = super::vars::mask(&super::serverauto2::agents_dir(&i2), &tail); });
            if t0.elapsed().as_secs() > LIMIT_S { break }
        }
        // ended (or past the time limit): its result
        // taken out first: no lock held while it is waited for (a tool that closed its terminal but runs on)
        let ok = take(&id2).map(|mut l| { if t0.elapsed().as_secs() > LIMIT_S { let _ = l.child.kill(); } l.child.wait().map(|s| s.success()).unwrap_or(false) }).unwrap_or(false);
        let tail: String = unpasted(&id2, &strip_ansi(&out)).lines().filter(|l| !l.trim().is_empty()).rev().take(3).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" · ").chars().take(300).collect();
        vars_asks::edit(&i2, |v| if let Some(a) = v.iter_mut().find(|a| a.id == id2) { if a.state == "open" { a.state = if ok { "done".into() } else { "failed".into() }; a.note = if ok { "Signed in".into() } else { super::vars::mask(&super::serverauto2::agents_dir(&i2), &tail) }; a.paste = false; } });
        let _ = pid;
    });
    Ok(id)
}
fn now() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0) }
fn write_line(id: &str, line: &str) -> bool {
    let mut g = LIVE.lock().unwrap();
    let Some(l) = g.as_mut().and_then(|m| m.get_mut(id)) else { return false };
    l.writer.write_all(format!("{line}\r").as_bytes()).and_then(|_| l.writer.flush()).is_ok()
}
/// What the person pasted (a code, or the address the browser ended on): typed into the sign-in.
pub fn paste(inner: &Inner, id: &str, text: &str) -> Result<(), String> {
    let t = text.trim(); if t.is_empty() || t.len() > 8 * 1024 || t.contains('\n') { return Err("Paste one line".into()) }
    PASTED.lock().unwrap().get_or_insert_with(Default::default).entry(id.to_string()).or_default().push(t.to_string());
    if !write_line(id, t) { return Err("That sign-in is over".into()) }
    vars_asks::edit(inner, |v| if let Some(a) = v.iter_mut().find(|a| a.id == id) { a.paste = false; a.note = "Checking…".into(); });
    Ok(())
}
pub fn cancel(inner: &Inner, id: &str) {
    if let Some(l) = take(id) { end(l); }
    vars_asks::edit(inner, |v| if let Some(a) = v.iter_mut().find(|a| a.id == id && a.state == "open") { a.state = "dropped".into(); a.note = "Cancelled".into(); });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_device_code_and_its_link_are_read_from_the_screen() {
        let gh = "\x1b[0;33m!\x1b[0m First copy your one-time code: 1A2B-3C4D\nPress Enter to open https://github.com/login/device in your browser... ";
        let (url, code, enter, paste) = read_screen(gh);
        assert_eq!((url.as_str(), code.as_str(), enter, paste), ("https://github.com/login/device", "1A2B-3C4D", true, false));
        let gcloud = "Go to the following link in your browser:\n\n    https://accounts.google.com/o/oauth2/auth?response_type=code&client_id=x\n\nEnter authorization code: ";
        let (url, code, enter, paste) = read_screen(gcloud);
        assert!(url.starts_with("https://accounts.google.com/") && code.is_empty() && !enter && paste);
        assert_eq!(read_screen("Logged in as soroushrah\n").1, "", "no code in plain words");
    }
    #[test]
    fn known_sign_ins_have_their_commands() {
        assert_eq!(recipe("gh").unwrap().0[..3], ["gh".to_string(), "auth".into(), "login".into()]);
        assert!(recipe("rm").is_none(), "anything else is approved by the person first");
    }
}
