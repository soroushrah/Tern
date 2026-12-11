//! Sounds for git moments: a push, a new tag, a merge request.
//!
//! Pushes and tags are read from the repository itself, so they are heard whoever made them: Claude, Tern's terminal,
//! another terminal or another app. A push writes "update by push" into the reflog of the remote branch it updated
//! (`logs/refs/remotes/...`); a new tag is a new file under `refs/tags/`. Tags that arrive with a fetch or pull are not
//! yours: git writes `FETCH_HEAD` with them, and such tags are skipped. A tag pushed alone and a merge request leave no
//! trace in the repository: those are heard when Claude runs the command (`from_command`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GitEv { Push, Tag, Mr }

impl GitEv {
    pub fn key(self) -> &'static str { match self { GitEv::Push => "push", GitEv::Tag => "tag", GitEv::Mr => "mr" } }
}

/// How long a new tag waits before it counts, so a fetch still writing `FETCH_HEAD` is seen first.
const TAG_SETTLE: Duration = Duration::from_millis(1500);

/// One repository being watched. The first look only records what is there: nothing old makes a sound.
pub struct Watch {
    git: PathBuf,
    logs: HashMap<PathBuf, u64>,
    /// tag name → the loose file's change time (None: only in packed-refs)
    tags: HashMap<String, Option<SystemTime>>,
    /// new tags not decided yet: name → when the file was written
    pending: HashMap<String, SystemTime>,
}

/// The repository's shared git folder for a project folder (or one of its parents); a worktree's points to the main one.
pub fn git_dir(root: &Path) -> Option<PathBuf> {
    let mut d = Some(root);
    while let Some(p) = d {
        let g = p.join(".git");
        if g.is_dir() { return Some(g) }
        if g.is_file() {
            let t = std::fs::read_to_string(&g).ok()?;
            let gd = t.trim().strip_prefix("gitdir:")?.trim();
            let gd = if Path::new(gd).is_absolute() { PathBuf::from(gd) } else { p.join(gd) };
            return Some(match std::fs::read_to_string(gd.join("commondir")) { Ok(c) => { let c = c.trim(); if Path::new(c).is_absolute() { c.into() } else { gd.join(c) } } Err(_) => gd })
        }
        d = p.parent();
    }
    None
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() { let p = e.path(); if p.is_dir() { walk(&p, out) } else { out.push(p) } }
}

fn mtime(p: &Path) -> Option<SystemTime> { std::fs::metadata(p).and_then(|m| m.modified()).ok() }

impl Watch {
    pub fn new(root: &Path) -> Option<Watch> {
        let git = git_dir(root)?;
        let mut w = Watch { git, logs: HashMap::new(), tags: HashMap::new(), pending: HashMap::new() };
        w.logs = w.read_logs().into_iter().collect();
        w.tags = w.read_tags();
        Some(w)
    }
    fn read_logs(&self) -> Vec<(PathBuf, u64)> {
        let mut files = vec![]; walk(&self.git.join("logs/refs/remotes"), &mut files);
        files.into_iter().filter_map(|f| { let n = std::fs::metadata(&f).ok()?.len(); Some((f, n)) }).collect()
    }
    fn read_tags(&self) -> HashMap<String, Option<SystemTime>> {
        let mut out = HashMap::new();
        if let Ok(t) = std::fs::read_to_string(self.git.join("packed-refs")) {
            for l in t.lines() { if let Some((_, r)) = l.split_once(' ') { if let Some(n) = r.strip_prefix("refs/tags/") { out.insert(n.to_string(), None); } } }
        }
        let base = self.git.join("refs/tags"); let mut files = vec![]; walk(&base, &mut files);
        for f in files { if let Ok(n) = f.strip_prefix(&base) { out.insert(n.to_string_lossy().to_string(), mtime(&f)); } }
        out
    }
    /// What happened since the last look.
    pub fn poll(&mut self) -> Vec<GitEv> { self.poll_at(SystemTime::now()) }
    pub fn poll_at(&mut self, now: SystemTime) -> Vec<GitEv> { self.poll_some(now, true, true) }
    /// Only the checks whose sound is on: with the push sound off no reflog is read, with the tag sound off no tag.
    pub fn poll_some(&mut self, now: SystemTime, push: bool, tag: bool) -> Vec<GitEv> {
        let mut evs = vec![];
        if push { evs.extend(self.poll_push()); }
        if tag { evs.extend(self.poll_tags(now)); }
        evs
    }
    fn poll_push(&mut self) -> Vec<GitEv> {
        let mut evs = vec![];
        // pushes: new reflog lines of remote branches that say "update by push"
        let mut pushed = false;
        for (f, n) in self.read_logs() {
            let was = self.logs.get(&f).copied().unwrap_or(0);
            if n > was {
                if let Ok(b) = std::fs::read(&f) { let start = (was as usize).min(b.len()); if String::from_utf8_lossy(&b[start..]).lines().any(|l| l.trim_end().ends_with("update by push")) { pushed = true; } }
            }
            self.logs.insert(f, n);
        }
        if pushed { evs.push(GitEv::Push); }
        evs
    }
    fn poll_tags(&mut self, now: SystemTime) -> Vec<GitEv> {
        let mut evs = vec![];
        // tags: a new loose tag (git tag writes one; a name only in packed-refs came with a clone or pack-refs)
        let now_tags = self.read_tags();
        for (name, t) in &now_tags {
            let Some(t) = t else { continue };
            match self.tags.get(name) { Some(Some(old)) if old == t => {}, Some(None) => {}, _ => { self.pending.insert(name.clone(), *t); } }
        }
        self.tags = now_tags;
        let fetch = mtime(&self.git.join("FETCH_HEAD"));
        let mut made = false;
        self.pending.retain(|name, t| {
            if !self.tags.contains_key(name) { return false }
            if now.duration_since(*t).unwrap_or_default() < TAG_SETTLE { return true }
            // written by a fetch or pull: FETCH_HEAD was written with it
            let fetched = fetch.is_some_and(|f| f >= t.checked_sub(Duration::from_secs(2)).unwrap_or(*t));
            if !fetched { made = true; }
            false
        });
        if made { evs.push(GitEv::Tag); }
        evs
    }
}

/// A command Claude ran that finished without an error: a tag pushed alone and a merge request show only here.
pub fn from_command(cmd: &str, output: &str) -> Option<GitEv> {
    // each command of a chain on its own: `cd x && git push`, `git -C x push`; text that only mentions it does not count
    let re = regex::Regex::new(r"^(?:\w+=\S+\s+)*(?:(git)(?:\s+-C\s+\S+)?\s+push\b|(gh)\s+pr\s+create\b|(glab)\s+mr\s+create\b)").unwrap();
    let mut out = None;
    for part in cmd.split(['&', ';', '|', '\n']) {
        let Some(m) = re.captures(part.trim()) else { continue };
        if m.get(2).is_some() || m.get(3).is_some() || part.contains("merge_request.create") { return Some(GitEv::Mr) }
        if !output.contains("Everything up-to-date") { out = Some(GitEv::Push); }
    }
    out
}

/// Where chosen sounds are kept (next to the saved state): a copy, so moving the original breaks nothing.
pub fn sounds_dir() -> PathBuf { super::store::state_path().parent().map(|p| p.join("sounds")).unwrap_or_else(|| PathBuf::from("sounds")) }

/// Copy a chosen file in as the sound for this moment; returns the copy's path.
pub fn keep(ev: GitEv, src: &Path) -> Result<String, String> {
    let ext = src.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_else(|| "mp3".into());
    if !["mp3", "m4a", "wav", "aiff", "aif", "aac", "caf"].contains(&ext.as_str()) { return Err(format!("Tern plays mp3, m4a, wav, aiff, aac or caf files, not .{ext}")) }
    let dir = sounds_dir(); std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    forget(ev);
    // named after the moment and the original (push-fire.mp3), so Settings can show which sound it is
    let stem = src.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let dst = dir.join(format!("{}-{stem}.{ext}", ev.key()));
    std::fs::copy(src, &dst).map_err(|e| e.to_string())?;
    Ok(dst.to_string_lossy().to_string())
}

/// Remove the kept sound of this moment.
pub fn forget(ev: GitEv) {
    if let Ok(rd) = std::fs::read_dir(sounds_dir()) { for e in rd.flatten() { if e.file_name().to_string_lossy().starts_with(&format!("{}-", ev.key())) { let _ = std::fs::remove_file(e.path()); } } }
}
/// The name to show for a kept sound: the original file's name.
pub fn label(ev: GitEv, file: &str) -> String {
    let n = Path::new(file).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    n.strip_prefix(&format!("{}-", ev.key())).map(str::to_string).unwrap_or(n)
}

static LAST: std::sync::Mutex<Option<HashMap<GitEv, std::time::Instant>>> = std::sync::Mutex::new(None);

/// Play a sound file (macOS afplay), at most once in 5 seconds for one moment: a push seen in the repository and in
/// Claude's command is one push.
pub fn play(ev: GitEv, file: &str) -> bool {
    if file.is_empty() || !Path::new(file).exists() { return false }
    { let mut g = LAST.lock().unwrap(); let m = g.get_or_insert_with(HashMap::new);
      if m.get(&ev).is_some_and(|t| t.elapsed() < Duration::from_secs(5)) { return false }
      m.insert(ev, std::time::Instant::now()); }
    play_now(file); true
}
/// Play it now (Settings' ▶).
pub fn play_now(file: &str) {
    if std::env::var("TERN_NO_ENGINE").is_ok() || file.is_empty() { return } // tests: not heard
    let f = file.to_string();
    std::thread::spawn(move || { let _ = std::process::Command::new("afplay").arg(f).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status(); });
}

/// Every watched project: one Watch per folder, made the first time it is seen.
#[derive(Default)]
pub struct Watches { map: HashMap<String, Option<Watch>>, on: (bool, bool) }
impl Watches {
    /// Look for the moments whose sound is on. When one is turned on or off, every repository is looked at afresh,
    /// so what happened while a sound was off makes no sound later.
    pub fn poll(&mut self, roots: &[String], push: bool, tag: bool) -> Vec<GitEv> {
        if (push, tag) != self.on { self.map.clear(); self.on = (push, tag); }
        if !push && !tag { return vec![] }
        let keep: HashSet<&String> = roots.iter().collect(); self.map.retain(|k, _| keep.contains(k));
        let mut out = vec![];
        for r in roots {
            let w = self.map.entry(r.clone()).or_insert_with(|| Watch::new(Path::new(r)));
            if w.is_none() && Path::new(r).join(".git").exists() { *w = Watch::new(Path::new(r)); continue } // git init later
            if let Some(w) = w { for e in w.poll_some(SystemTime::now(), push, tag) { if !out.contains(&e) { out.push(e) } } }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    fn git(dir: &Path, args: &[&str]) -> String {
        let o = Command::new("git").args(args).current_dir(dir).env("GIT_AUTHOR_NAME", "t").env("GIT_AUTHOR_EMAIL", "t@t").env("GIT_COMMITTER_NAME", "t").env("GIT_COMMITTER_EMAIL", "t@t").output().unwrap();
        assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr)); String::from_utf8_lossy(&o.stdout).to_string()
    }
    fn later() -> SystemTime { SystemTime::now() + Duration::from_secs(5) }
    fn setup(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let d = std::env::temp_dir().join(format!("tern-gitsound-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        let remote = d.join("remote.git"); let a = d.join("a");
        git(&d, &["init", "-q", "--bare", "-b", "main", remote.to_str().unwrap()]);
        git(&d, &["clone", "-q", remote.to_str().unwrap(), a.to_str().unwrap()]);
        std::fs::write(a.join("f"), "1").unwrap(); git(&a, &["checkout", "-q", "-b", "main"]); git(&a, &["add", "."]); git(&a, &["commit", "-qm", "one"]); git(&a, &["push", "-q", "-u", "origin", "main"]);
        (d, remote, a)
    }

    #[test]
    fn a_push_and_a_new_tag_are_heard_and_old_ones_are_not() {
        let (d, _, a) = setup("push");
        let mut w = Watch::new(&a).unwrap();
        assert!(w.poll_at(later()).is_empty(), "what was already there makes no sound");
        std::fs::write(a.join("f"), "2").unwrap(); git(&a, &["commit", "-qam", "two"]);
        assert!(w.poll_at(later()).is_empty(), "a commit is not a push");
        git(&a, &["push", "-q"]);
        assert_eq!(w.poll_at(later()), vec![GitEv::Push]);
        assert!(w.poll_at(later()).is_empty(), "once");
        git(&a, &["tag", "v1"]);
        assert!(w.poll().is_empty(), "a new tag waits a moment (a fetch may be writing it)");
        assert_eq!(w.poll_at(later()), vec![GitEv::Tag]);
        git(&a, &["tag", "-a", "v2", "-m", "two"]);
        assert_eq!(w.poll_at(later()), vec![GitEv::Tag], "annotated tags too");
        git(&a, &["pack-refs", "--all"]);
        assert!(w.poll_at(later()).is_empty(), "packing tags is not a new tag");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn only_the_moments_with_a_sound_are_looked_at() {
        let (d, _, a) = setup("some");
        let roots = vec![a.to_string_lossy().to_string()];
        let mut ws = Watches::default();
        assert!(ws.poll(&roots, true, false).is_empty());
        git(&a, &["tag", "t1"]); std::thread::sleep(TAG_SETTLE + Duration::from_millis(200));
        assert!(ws.poll(&roots, true, false).is_empty(), "the tag sound is off: tags are not looked at");
        assert!(ws.poll(&roots, true, true).is_empty(), "turned on later: a tag made while it was off makes no sound");
        git(&a, &["tag", "t2"]); std::thread::sleep(TAG_SETTLE + Duration::from_millis(200));
        assert_eq!(ws.poll(&roots, true, true), vec![GitEv::Tag]);
        assert!(ws.poll(&roots, false, false).is_empty(), "all off: nothing is read");
        assert!(ws.map.is_empty(), "and nothing is kept");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn tags_and_branches_that_come_with_a_fetch_are_not_yours() {
        let (d, remote, a) = setup("fetch");
        let b = d.join("b"); git(&d, &["clone", "-q", remote.to_str().unwrap(), b.to_str().unwrap()]);
        let mut w = Watch::new(&b).unwrap();
        std::fs::write(a.join("f"), "3").unwrap(); git(&a, &["commit", "-qam", "three"]); git(&a, &["tag", "v9"]); git(&a, &["push", "-q", "origin", "main", "v9"]);
        git(&b, &["fetch", "-q", "--tags"]);
        assert!(w.poll_at(later()).is_empty(), "fetched work and tags are someone else's");
        git(&b, &["pull", "-q"]);
        assert!(w.poll_at(later()).is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn claudes_commands_say_what_the_repository_cannot() {
        assert_eq!(from_command("git push origin v1.2.0", "To github.com:x/y.git\n * [new tag] v1.2.0 -> v1.2.0"), Some(GitEv::Push));
        assert_eq!(from_command("cd /x && git push", "Everything up-to-date"), None);
        assert_eq!(from_command("gh pr create --title t --body b", "https://github.com/x/y/pull/3"), Some(GitEv::Mr));
        assert_eq!(from_command("glab mr create -f", ""), Some(GitEv::Mr));
        assert_eq!(from_command("git push -o merge_request.create origin feat", ""), Some(GitEv::Mr));
        assert_eq!(from_command("echo 'git push is not run here'", ""), None);
        assert_eq!(from_command("git status", ""), None);
    }
}
