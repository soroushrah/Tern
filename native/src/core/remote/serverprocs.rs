//! (0.11.0) The programs of automations, on the machine that does the work: a **check** runs its program every so often
//! (any interval, seconds too; no Claude, no cost) and a **monitor** keeps its program running. Each line a program
//! prints is a card (plain text, or a JSON object with id / title / text / url / author); each card goes the way of the
//! automation (its rules, its limits, a run). Programs live in the automation's folder, run there with only the
//! variables it names, and only while the folder is as the person approved it. A monitor that stops is started again
//! after a wait that grows (1 s, doubling, 5 minutes at most), the count starting over after 10 minutes of running
//! fine; after 5 quick stops in 10 minutes it is left stopped and its automation says why (Needs you).
use super::host::{self, Inner};
use super::serverauto2::{self as a2, Auto2, Card};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

struct Running { stop: Arc<AtomicBool>, sig: String, pid: Arc<Mutex<u32>> }
static RUNNING: Mutex<Option<HashMap<String, Running>>> = Mutex::new(None);
/// The last lines a program printed (its own output and errors), for the automation's page.
static LAST: Mutex<Option<HashMap<String, std::collections::VecDeque<String>>>> = Mutex::new(None);

/// What its page shows of a program: its last lines.
pub fn last_lines(id: &str) -> Vec<String> { LAST.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(id)).map(|d| d.iter().cloned().collect()).unwrap_or_default() }
fn note(id: &str, line: &str) {
    let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let d = g.get_or_insert_with(HashMap::new).entry(id.to_string()).or_default();
    d.push_back(line.chars().take(500).collect()); while d.len() > 40 { d.pop_front(); }
}
/// Whether an automation's program runs now.
pub fn running(id: &str) -> bool { RUNNING.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|m| m.keys().any(|k| k.ends_with(&format!("|{id}")))) }
/// Programs are kept per machine (its folder) and automation: one machine's tidy-up never stops another's.
fn key(inner: &Inner, id: &str) -> String { format!("{}|{id}", host::dir_of(inner).to_string_lossy()) }

/// Start what should run and stop what should not (an automation turned off, paused, changed or deleted).
pub fn ensure(inner: &Arc<Inner>) {
    let paused = a2::paused(inner);
    let want: Vec<Auto2> = a2::automations(inner).into_iter().filter(|a| a.on && !paused && matches!(a.when.kind.as_str(), "check" | "monitor")).collect();
    let mut g = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.get_or_insert_with(HashMap::new);
    // what no longer should run, or runs another version of the automation: stopped
    let mine = key(inner, "");
    let keys: Vec<String> = m.keys().filter(|k| k.starts_with(&mine)).cloned().collect();
    for k in keys {
        let id = &k[mine.len()..];
        let keep = want.iter().find(|a| a.id == id).is_some_and(|a| m.get(&k).is_some_and(|r| r.sig == sig_of(a)) && a2::approved_now(inner, a));
        if !keep { if let Some(r) = m.remove(&k) { stop(&r); } }
    }
    for a in want {
        if m.contains_key(&key(inner, &a.id)) { continue }
        if !a2::approved_now(inner, &a) {
            let why = if a.approved.is_empty() { "Its programs wait for your approval (Approve)" } else { "Changed since you approved it: approve again (Approve)" };
            if a.last_error != why { a2::update_pub(inner, &a.id, |x| x.last_error = why.into()); }
            continue
        }
        let r = Running { stop: Arc::new(AtomicBool::new(false)), sig: sig_of(&a), pid: Arc::new(Mutex::new(0)) };
        let (stop_f, pid) = (r.stop.clone(), r.pid.clone());
        let i = inner.clone();
        let a3 = a.clone();
        std::thread::spawn(move || if a3.when.kind == "monitor" { monitor(&i, &a3, &stop_f, &pid) } else { check(&i, &a3, &stop_f, &pid) });
        m.insert(key(inner, &a.id), r);
    }
}
/// Stop every program of this machine (Pause all, the machine stopping).
pub fn stop_all(inner: &Inner) { let mine = key(inner, ""); if let Some(m) = RUNNING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() { let ks: Vec<String> = m.keys().filter(|k| k.starts_with(&mine)).cloned().collect(); for k in ks { if let Some(r) = m.remove(&k) { stop(&r); } } } }
fn stop(r: &Running) {
    r.stop.store(true, Ordering::SeqCst);
    let p = *r.pid.lock().unwrap_or_else(|e| e.into_inner());
    if p > 0 { unsafe { libc::kill(-(p as i32), libc::SIGTERM); libc::kill(p as i32, libc::SIGTERM); } }
}
/// What makes a program start again: its command, interval, variables and approval.
fn sig_of(a: &Auto2) -> String { format!("{}|{}|{}|{}|{}|{}", a.when.kind, a.when.command, a.every_ms(), a.vars.join(","), a.approved, a.root) }

/// The program, in its folder, with a plain environment and only the variables it names.
fn command(inner: &Inner, a: &Auto2) -> std::process::Command {
    use std::os::unix::process::CommandExt;
    let dir = a2::folder(inner, &a.id);
    let _ = std::fs::create_dir_all(dir.join("data"));
    let mut c = std::process::Command::new("/bin/sh");
    c.arg("-c").arg(&a.when.command).current_dir(&dir).env_clear();
    for k in ["HOME", "USER", "LANG", "TMPDIR", "SHELL", "HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY", "http_proxy", "https_proxy", "no_proxy", "SSL_CERT_FILE", "SSL_CERT_DIR"] { if let Ok(v) = std::env::var(k) { c.env(k, v); } }
    c.env("PATH", crate::backend::extras::full_path());
    c.env("TERN_PROJECT", &a.root).env("TERN_AUTOMATION", &a.id).env("TERN_DATA", dir.join("data"));
    let vals = super::vars::all(&a2::agents_dir(inner));
    for name in &a.vars { if let Some(v) = super::vars::value_of(&vals, name) { c.env(name, v); } }
    c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    c.process_group(0);
    c
}
/// One line a program printed: a card (JSON with id/title/text/url/author, or plain text).
pub fn card_of(line: &str) -> Option<Card> {
    let l = line.trim();
    if l.is_empty() { return None }
    if let Ok(v) = serde_json::from_str::<Value>(l) {
        if v.is_object() {
            let s = |k: &str| match &v[k] { Value::String(x) => x.clone(), Value::Null => String::new(), x => x.to_string() };
            let id = if s("id").is_empty() { hash(l) } else { s("id") };
            return Some(Card { id, version: s("version"), title: s("title"), text: if s("text").is_empty() && s("title").is_empty() { l.to_string() } else { s("text") }, url: s("url"), author: s("author"), fields: v.clone() })
        }
    }
    Some(Card { id: hash(l), title: l.chars().take(200).collect(), text: l.chars().take(8000).collect(), ..Default::default() })
}
fn hash(s: &str) -> String { use sha2::{Digest, Sha256}; hex::encode(&Sha256::digest(s.as_bytes())[..8]) }
fn take(inner: &Arc<Inner>, id: &str, c: &Card) {
    let Some(a) = a2::get(inner, id) else { return };
    if !a.on || a2::paused(inner) { return }
    a2::take(inner, &a, c, false);
}

/// A check: its program every so often; each line it printed is a card (one already seen is not taken again).
fn check(inner: &Arc<Inner>, a: &Auto2, stop_f: &AtomicBool, pid: &Mutex<u32>) {
    let every = a.every_ms().max(1000);
    while !stop_f.load(Ordering::SeqCst) {
        let t0 = std::time::Instant::now();
        match command(inner, a).spawn() {
            Ok(mut ch) => {
                *pid.lock().unwrap_or_else(|e| e.into_inner()) = ch.id();
                let out = ch.stdout.take(); let err = ch.stderr.take();
                let id = a.id.clone(); let e2 = std::thread::spawn(move || { if let Some(e) = err { use std::io::BufRead; for l in std::io::BufReader::new(e).lines().map_while(Result::ok) { note(&id, &format!("! {l}")); } } });
                // a check that runs longer than its interval (or a minute) is ended
                let limit = std::time::Duration::from_millis(every.max(60_000));
                let lines = std::sync::Arc::new(Mutex::new(vec![]));
                let l2 = lines.clone();
                let r = std::thread::spawn(move || { if let Some(o) = out { use std::io::BufRead; for l in std::io::BufReader::new(o).lines().map_while(Result::ok) { l2.lock().unwrap().push(l); } } });
                loop { if let Ok(Some(_)) = ch.try_wait() { break } if t0.elapsed() > limit || stop_f.load(Ordering::SeqCst) { unsafe { libc::kill(-(ch.id() as i32), libc::SIGTERM); } let _ = ch.wait(); break } std::thread::sleep(std::time::Duration::from_millis(50)); }
                let _ = r.join(); let _ = e2.join();
                *pid.lock().unwrap_or_else(|e| e.into_inner()) = 0;
                if stop_f.load(Ordering::SeqCst) { return }
                let got: Vec<String> = std::mem::take(&mut *lines.lock().unwrap());
                for l in &got { note(&a.id, l); if let Some(c) = card_of(l) { take(inner, &a.id, &c); } }
                a2::update_pub(inner, &a.id, |x| { x.last_check = crate::core::team::now(); if x.last_error.starts_with("Its program") { x.last_error.clear(); } });
            }
            Err(e) => a2::update_pub(inner, &a.id, |x| x.last_error = format!("Its program did not start: {e}")),
        }
        let wait = std::time::Duration::from_millis(every).saturating_sub(t0.elapsed());
        let until = std::time::Instant::now() + wait;
        while std::time::Instant::now() < until { if stop_f.load(Ordering::SeqCst) { return } std::thread::sleep(std::time::Duration::from_millis(100).min(until - std::time::Instant::now())); }
    }
}

/// When a monitor that stopped is started again, and whether it is given up: (wait, give up). `quick`: the times it
/// stopped within the last 10 minutes (after less than 10 minutes of running).
pub fn restart_after(quick: usize) -> (std::time::Duration, bool) {
    if quick >= 5 { return (std::time::Duration::ZERO, true) }
    (std::time::Duration::from_secs((1u64 << quick.min(9)).min(300)), false)
}

/// A monitor: its program keeps running; each line it prints is a card at once.
fn monitor(inner: &Arc<Inner>, a: &Auto2, stop_f: &AtomicBool, pid: &Mutex<u32>) {
    let mut stops: Vec<std::time::Instant> = vec![];
    while !stop_f.load(Ordering::SeqCst) {
        let started = std::time::Instant::now();
        match command(inner, a).spawn() {
            Ok(mut ch) => {
                *pid.lock().unwrap_or_else(|e| e.into_inner()) = ch.id();
                let err = ch.stderr.take();
                let id = a.id.clone(); std::thread::spawn(move || { if let Some(e) = err { use std::io::BufRead; for l in std::io::BufReader::new(e).lines().map_while(Result::ok) { note(&id, &format!("! {l}")); } } });
                if let Some(o) = ch.stdout.take() { use std::io::BufRead; for l in std::io::BufReader::new(o).lines().map_while(Result::ok) { if stop_f.load(Ordering::SeqCst) { break } note(&a.id, &l); if let Some(c) = card_of(&l) { let (i, id) = (inner.clone(), a.id.clone()); std::thread::spawn(move || take(&i, &id, &c)); } } }
                let st = ch.wait().map(|s| s.to_string()).unwrap_or_default();
                *pid.lock().unwrap_or_else(|e| e.into_inner()) = 0;
                if stop_f.load(Ordering::SeqCst) { return }
                note(&a.id, &format!("! it stopped ({st})"));
            }
            Err(e) => note(&a.id, &format!("! it did not start: {e}")),
        }
        // ran fine 10 minutes: its count starts over
        if started.elapsed() >= std::time::Duration::from_secs(600) { stops.clear(); }
        let now = std::time::Instant::now();
        stops.retain(|t| now.duration_since(*t) < std::time::Duration::from_secs(600));
        stops.push(now);
        let (wait, give_up) = restart_after(stops.len());
        if give_up {
            a2::update_pub(inner, &a.id, |x| { x.on = false; x.last_error = "Its monitor stopped 5 times in 10 minutes: turned off. Look at its last lines, then turn it on again.".into(); });
            return
        }
        a2::update_pub(inner, &a.id, |x| x.last_error = format!("Its monitor stopped; starting it again in {} s", wait.as_secs()));
        let until = std::time::Instant::now() + wait;
        while std::time::Instant::now() < until { if stop_f.load(Ordering::SeqCst) { return } std::thread::sleep(std::time::Duration::from_millis(100)); }
    }
}
#[allow(dead_code)] fn _h(_: &host::Cred) {}
