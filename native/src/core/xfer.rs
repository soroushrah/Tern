//! Copying files and folders between Finder, this Mac's projects and a remote project's Mac. Here: a plain copy (or a
//! move). To / from the other Mac: in pieces over Tern's link (1 MiB each, base64), folders included, with progress. A
//! name that is taken is either replaced, kept beside it ("name copy.ext", like Finder) or skipped.
use base64::Engine;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const CHUNK: usize = 1 << 20;

/// What to do when a name is taken where things are copied.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Clash { Replace, KeepBoth, Skip }

/// "report.pdf" → "report copy.pdf", then "report copy 2.pdf" … (as Finder names them).
pub fn free_name(taken: impl Fn(&str) -> bool, name: &str) -> String {
    if !taken(name) { return name.to_string() }
    let (stem, ext) = match name.rfind('.') { Some(i) if i > 0 => (&name[..i], &name[i..]), _ => (name, "") };
    for n in 1.. { let c = if n == 1 { format!("{stem} copy{ext}") } else { format!("{stem} copy {n}{ext}") }; if !taken(&c) { return c } }
    unreachable!()
}
pub fn base(p: &str) -> String { p.trim_end_matches('/').rsplit('/').next().unwrap_or(p).to_string() }

// ---------------------------------------------------------------- on one Mac

/// Copy (or move) `srcs` into `dir`, each under the name chosen for it (None: skipped). Folders whole.
pub fn local_put(srcs: &[(String, Option<String>)], dir: &str, mv: bool) -> Result<usize, String> {
    let mut n = 0;
    for (src, name) in srcs {
        let Some(name) = name else { continue };
        let dst = Path::new(dir).join(name);
        if Path::new(src) == dst { continue }
        if dst.starts_with(src) { return Err(format!("{} cannot go inside itself", base(src))) }
        if dst.exists() { remove(&dst)?; }
        if mv && std::fs::rename(src, &dst).is_ok() { n += 1; continue }
        copy_tree(Path::new(src), &dst)?;
        if mv { remove(Path::new(src))?; }
        n += 1;
    }
    Ok(n)
}
fn remove(p: &Path) -> Result<(), String> { if p.is_dir() && !p.is_symlink() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) }.map_err(|e| e.to_string()) }
fn copy_tree(src: &Path, dst: &Path) -> Result<(), String> {
    let m = std::fs::symlink_metadata(src).map_err(|e| format!("{}: {e}", src.display()))?;
    if m.is_symlink() { let t = std::fs::read_link(src).map_err(|e| e.to_string())?; return std::os::unix::fs::symlink(t, dst).map_err(|e| e.to_string()) }
    if m.is_dir() {
        std::fs::create_dir_all(dst).map_err(|e| e.to_string())?;
        for e in std::fs::read_dir(src).map_err(|e| e.to_string())?.flatten() { copy_tree(&e.path(), &dst.join(e.file_name()))?; }
        Ok(())
    } else { std::fs::copy(src, dst).map(|_| ()).map_err(|e| format!("{}: {e}", src.display())) }
}
/// Which of these names are taken in `dir`.
pub fn local_taken(dir: &str, names: &[String]) -> Vec<String> { names.iter().filter(|n| Path::new(dir).join(n).exists()).cloned().collect() }

/// Every file and folder under `srcs`: (path, relative path from the source's parent, is folder, size).
/// A source that is a link itself is what it points to, under its own name; links inside a folder are not followed (`links_in`).
pub fn walk(srcs: &[String]) -> Vec<(String, String, bool, u64)> {
    let mut out = vec![];
    fn go(p: &Path, rel: String, out: &mut Vec<(String, String, bool, u64)>) {
        let Ok(m) = std::fs::symlink_metadata(p) else { return };
        if m.is_dir() { out.push((p.to_string_lossy().to_string(), rel.clone(), true, 0)); if let Ok(rd) = std::fs::read_dir(p) { let mut v: Vec<_> = rd.flatten().collect(); v.sort_by_key(|e| e.file_name()); for e in v { go(&e.path(), format!("{rel}/{}", e.file_name().to_string_lossy()), out); } } }
        else if m.is_file() { out.push((p.to_string_lossy().to_string(), rel, false, m.len())); }
    }
    for s in srcs {
        let real = if Path::new(s).is_symlink() { std::fs::canonicalize(s).ok() } else { None }; let at = out.len(); go(real.as_deref().unwrap_or(Path::new(s)), base(s), &mut out);
        if let Some(r) = real { let r = r.to_string_lossy().to_string(); for x in &mut out[at..] { if let Some(rest) = x.0.strip_prefix(&r) { x.0 = format!("{s}{rest}"); } } }
    }
    out
}
/// How many links are inside the folders of `srcs`: what a transfer to another machine leaves out (they name places of this one).
pub fn links_in(srcs: &[String]) -> usize {
    fn go(p: &Path) -> usize { std::fs::read_dir(p).map(|d| d.flatten().map(|e| match e.file_type() { Ok(t) if t.is_symlink() => 1, Ok(t) if t.is_dir() => go(&e.path()), _ => 0 }).sum()).unwrap_or(0) }
    srcs.iter().filter(|s| Path::new(s).is_dir()).map(|s| go(Path::new(s))).sum()
}
/// … in words, "" for none.
pub fn links_said(n: usize) -> String { match n { 0 => String::new(), 1 => "1 link inside was left out".into(), n => format!("{n} links inside were left out") } }

// ---------------------------------------------------------------- new, rename, trash (here; `op` below does the other Mac)

pub fn new_file(p: &str) -> Result<(), String> {
    let p = Path::new(p);
    if p.exists() { return Err(format!("{} exists already", base(&p.to_string_lossy()))) }
    if let Some(d) = p.parent() { std::fs::create_dir_all(d).map_err(|e| e.to_string())?; }
    std::fs::OpenOptions::new().write(true).create_new(true).open(p).map(|_| ()).map_err(|e| e.to_string())
}
pub fn new_dir(p: &str) -> Result<(), String> {
    if Path::new(p).exists() { return Err(format!("{} exists already", base(p))) }
    std::fs::create_dir_all(p).map_err(|e| e.to_string())
}
/// Rename or move (a name that is taken is refused; only a change of upper / lower case may keep the "same" name).
pub fn rename(from: &str, to: &str) -> Result<(), String> {
    if from == to { return Ok(()) }
    let case_only = from.to_lowercase() == to.to_lowercase();
    if Path::new(to).exists() && !case_only { return Err(format!("{} exists already", base(to))) }
    if Path::new(to).starts_with(from) { return Err(format!("{} cannot go inside itself", base(from))) }
    if let Some(d) = Path::new(to).parent() { std::fs::create_dir_all(d).map_err(|e| e.to_string())?; }
    std::fs::rename(from, to).map_err(|e| e.to_string())
}
/// Into the Trash (macOS's own, so Finder's Put Back works too): (where it was, where it is now) for each, to undo.
pub fn trash(paths: &[String]) -> Result<Vec<(String, String)>, String> {
    // tests: a trash of their own (never yours)
    if let Ok(t) = std::env::var("TERN_TRASH_DIR") {
        std::fs::create_dir_all(&t).map_err(|e| e.to_string())?;
        return paths.iter().map(|p| { let to = Path::new(&t).join(format!("{}-{}", crate::core::store::uid(), base(p))); std::fs::rename(p, &to).map_err(|e| e.to_string())?; Ok((p.clone(), to.to_string_lossy().to_string())) }).collect()
    }
    trash_os(paths)
}
#[cfg(target_os = "macos")]
fn trash_os(paths: &[String]) -> Result<Vec<(String, String)>, String> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let fm = NSFileManager::defaultManager();
    let mut out = vec![];
    for p in paths {
        let url = NSURL::fileURLWithPath(&NSString::from_str(p));
        let mut res: Option<objc2::rc::Retained<NSURL>> = None;
        fm.trashItemAtURL_resultingItemURL_error(&url, Some(&mut res)).map_err(|e| format!("{}: {}", base(p), e.localizedDescription()))?;
        let now = res.and_then(|u| u.path()).map(|s| s.to_string()).unwrap_or_default();
        out.push((p.clone(), now));
    }
    Ok(out)
}
/// Linux: the freedesktop.org Trash, as GNOME's and KDE's file managers use it (so their Restore works too): the home
/// Trash (~/.local/share/Trash: files/ and info/*.trashinfo) for files on the home folder's disk, and on another disk
/// that disk's own ($topdir/.Trash/$uid when an admin made a shared one, else $topdir/.Trash-$uid), never a copy
/// across disks. Put back (⌘Z) renames the item back.
#[cfg(not(target_os = "macos"))]
fn trash_os(paths: &[String]) -> Result<Vec<(String, String)>, String> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let home_data = std::env::var("XDG_DATA_HOME").map(std::path::PathBuf::from).unwrap_or_else(|_| Path::new(&std::env::var("HOME").unwrap_or_default()).join(".local/share"));
    let uid = std::fs::metadata(std::env::var("HOME").unwrap_or("/".into())).map(|m| m.uid()).unwrap_or(0);
    let dev_of = |p: &Path| std::fs::symlink_metadata(p).map(|m| m.dev()).ok();
    let mut out = vec![];
    for p in paths {
        let path = Path::new(p);
        // its own place (a link is trashed as itself: its folder's real path plus its own name)
        let parent = path.parent().and_then(|d| std::fs::canonicalize(if d.as_os_str().is_empty() { Path::new(".") } else { d }).ok());
        let abs = match (&parent, path.file_name()) { (Some(d), Some(n)) => d.join(n), _ => path.to_path_buf() };
        let dev = dev_of(&abs).ok_or_else(|| format!("{}: not found", base(p)))?;
        let home_dev = { let _ = std::fs::create_dir_all(&home_data); dev_of(&home_data) };
        // which Trash: the home one on the same disk; else the top folder of the item's disk
        let (trash, rel_to) = if home_dev == Some(dev) { (home_data.join("Trash"), None) } else {
            let mut top = abs.parent().map(|x| x.to_path_buf()).unwrap_or_else(|| "/".into());
            while let Some(up) = top.parent() { if dev_of(up) != Some(dev) { break } top = up.to_path_buf(); }
            let shared = top.join(".Trash");
            let sticky = std::fs::symlink_metadata(&shared).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink() && m.permissions().mode() & 0o1000 != 0);
            let t = if sticky { shared.join(uid.to_string()) } else { top.join(format!(".Trash-{uid}")) };
            if !t.exists() { std::fs::create_dir_all(&t).map_err(|e| format!("{}: there is no Trash on this disk and Tern cannot make one ({e})", base(p)))?; let _ = std::fs::set_permissions(&t, std::fs::Permissions::from_mode(0o700)); }
            (t, Some(top))
        };
        let (files, info) = (trash.join("files"), trash.join("info"));
        std::fs::create_dir_all(&files).map_err(|e| e.to_string())?; std::fs::create_dir_all(&info).map_err(|e| e.to_string())?;
        let name = free_name(|n| files.join(n).exists() || info.join(format!("{n}.trashinfo")).exists(), &base(p));
        // Path: absolute in the home Trash, relative to the disk's top folder in that disk's own
        let shown = match &rel_to { Some(top) => abs.strip_prefix(top).map(|x| x.to_path_buf()).unwrap_or(abs.clone()), None => abs.clone() };
        let enc: String = shown.to_string_lossy().bytes().map(|b| if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
        let when = std::process::Command::new("date").arg("+%Y-%m-%dT%H:%M:%S").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
        std::fs::write(info.join(format!("{name}.trashinfo")), format!("[Trash Info]\nPath={enc}\nDeletionDate={when}\n")).map_err(|e| e.to_string())?;
        let to = files.join(&name);
        if let Err(e) = std::fs::rename(&abs, &to) { let _ = std::fs::remove_file(info.join(format!("{name}.trashinfo"))); return Err(format!("{}: {e}", base(p))) }
        out.push((p.clone(), to.to_string_lossy().to_string()));
    }
    Ok(out)
}
/// Put trashed items back where they were.
pub fn untrash(items: &[(String, String)]) -> Result<(), String> {
    for (orig, now) in items {
        if now.is_empty() { continue }
        rename(now, orig)?;
        // Linux: its .trashinfo goes too
        #[cfg(not(target_os = "macos"))] { let p = Path::new(now); if let (Some(dir), Some(n)) = (p.parent().and_then(|d| d.parent()), p.file_name()) { let _ = std::fs::remove_file(dir.join("info").join(format!("{}.trashinfo", n.to_string_lossy()))); } }
    }
    Ok(())
}
/// The project's folders (for "Move to…"), without the ones nobody moves things into (.git, node_modules, build output).
pub fn dirs(root: &str) -> Vec<String> {
    let skip = [".git", "node_modules", "target", "vendor", ".next", "dist", "build", ".gradle", ".idea", "__pycache__", ".venv", "Pods", "DerivedData"];
    let mut out = vec![root.trim_end_matches('/').to_string()]; let mut stack = vec![root.trim_end_matches('/').to_string()];
    while let Some(d) = stack.pop() {
        if out.len() > 5000 { break }
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        let mut v: Vec<_> = rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && !skip.contains(&e.file_name().to_string_lossy().as_ref())).map(|e| e.path().to_string_lossy().to_string()).collect();
        v.sort(); for x in v.iter().rev() { stack.push(x.clone()); } out.extend(v);
    }
    out.sort(); out
}
/// Which files of the project mention these files' names (their name without extension, as a whole word): before a
/// delete, so code that still uses them is not broken by surprise. `git grep`, so only a git project's files.
pub fn mentions(root: &str, paths: &[String]) -> Vec<(String, Vec<String>)> {
    let mut out = vec![];
    if !Path::new(root).join(".git").exists() { return out }
    for p in paths {
        let name = base(p); let stem = name.split('.').next().unwrap_or(&name).to_string();
        if stem.len() < 3 { continue }
        let o = std::process::Command::new("/usr/bin/git").args(["grep", "-l", "-I", "-w", "-F", "--", &stem]).current_dir(root).output();
        let mut files: Vec<String> = o.map(|o| String::from_utf8_lossy(&o.stdout).lines().map(str::to_string).collect()).unwrap_or_default();
        let rel = p.strip_prefix(&format!("{root}/")).unwrap_or(p).to_string();
        files.retain(|f| f != &rel && !f.starts_with(&format!("{rel}/")));
        if !files.is_empty() { out.push((p.clone(), files)); }
    }
    out
}

/// A file operation here, or on the other Mac for its paths (tern://): new_file, new_dir, rename, trash, untrash, mentions.
pub fn op(any_path: &str, a: Value) -> Result<Value, String> {
    if !super::remote::is_remote(any_path) { return host_call(&a) }
    // the other Mac's own paths
    let strip = |v: &Value| -> Value { match v { Value::String(s) => Value::String(super::remote::split(s).map(|x| x.1.to_string()).unwrap_or(s.clone())), Value::Array(x) => Value::Array(x.iter().map(|y| match y { Value::String(s) => Value::String(super::remote::split(s).map(|x| x.1.to_string()).unwrap_or(s.clone())), Value::Array(pair) => Value::Array(pair.iter().map(|z| match z { Value::String(s) => Value::String(super::remote::split(s).map(|x| x.1.to_string()).unwrap_or(s.clone())), o => o.clone() }).collect()), o => o.clone() }).collect()), o => o.clone() } };
    let mut b = a.clone();
    if let Some(o) = b.as_object_mut() { for k in ["path", "from", "to", "root", "paths", "items"] { if let Some(v) = o.get(k).cloned() { o.insert(k.into(), strip(&v)); } } }
    let mac = super::remote::split(any_path).map(|x| x.0.to_string()).unwrap_or_default();
    let v = super::remote::call(any_path, "fs", b)?;
    // answers with paths: back to tern:// paths
    let wrap = |s: &str| if s.is_empty() { String::new() } else { super::remote::join(&mac, s) };
    Ok(match a["op"].as_str() {
        Some("trash") => json!(serde_json::from_value::<Vec<(String, String)>>(v).unwrap_or_default().into_iter().map(|(o, n)| (wrap(&o), wrap(&n))).collect::<Vec<_>>()),
        Some("dirs") => json!(serde_json::from_value::<Vec<String>>(v).unwrap_or_default().into_iter().map(|d| wrap(&d)).collect::<Vec<_>>()),
        Some("mentions") => json!(serde_json::from_value::<Vec<(String, Vec<String>)>>(v).unwrap_or_default().into_iter().map(|(p, f)| (wrap(&p), f)).collect::<Vec<_>>()),
        _ => v,
    })
}

// ---------------------------------------------------------------- the other Mac's side (Op::Call "fs")

/// The other Mac asks: walk, read a piece, write a piece, make a folder, copy or move on this Mac, what is taken.
pub fn host_call(a: &Value) -> Result<Value, String> {
    let b64 = base64::engine::general_purpose::STANDARD;
    Ok(match a["op"].as_str().unwrap_or("") {
        "walk" => { let srcs: Vec<String> = serde_json::from_value(a["paths"].clone()).map_err(|e| e.to_string())?; json!(walk(&srcs)) }
        "get" => {
            use std::io::{Read, Seek, SeekFrom};
            let p = a["path"].as_str().unwrap_or(""); let off = a["offset"].as_u64().unwrap_or(0);
            let mut f = std::fs::File::open(p).map_err(|e| format!("{p}: {e}"))?;
            let size = f.metadata().map(|m| m.len()).unwrap_or(0);
            f.seek(SeekFrom::Start(off)).map_err(|e| e.to_string())?;
            let mut buf = vec![0u8; CHUNK]; let n = f.read(&mut buf).map_err(|e| e.to_string())?; buf.truncate(n);
            json!({"data": b64.encode(&buf), "size": size, "eof": off + n as u64 >= size})
        }
        "put" => {
            use std::io::Write;
            let p = PathBuf::from(a["path"].as_str().unwrap_or(""));
            if let Some(d) = p.parent() { std::fs::create_dir_all(d).map_err(|e| e.to_string())?; }
            let data = b64.decode(a["data"].as_str().unwrap_or("")).map_err(|e| e.to_string())?;
            let mut f = std::fs::OpenOptions::new().create(true).write(true).append(a["append"].as_bool().unwrap_or(false)).truncate(!a["append"].as_bool().unwrap_or(false)).open(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            f.write_all(&data).map_err(|e| e.to_string())?; json!(true)
        }
        "mkdir" => { std::fs::create_dir_all(a["path"].as_str().unwrap_or("")).map_err(|e| e.to_string())?; json!(true) }
        "remove" => { let p = PathBuf::from(a["path"].as_str().unwrap_or("")); if p.exists() { remove(&p)?; } json!(true) }
        "taken" => { let names: Vec<String> = serde_json::from_value(a["names"].clone()).unwrap_or_default(); json!(local_taken(a["dir"].as_str().unwrap_or(""), &names)) }
        "put_local" => {
            let srcs: Vec<(String, Option<String>)> = serde_json::from_value(a["srcs"].clone()).map_err(|e| e.to_string())?;
            json!(local_put(&srcs, a["dir"].as_str().unwrap_or(""), a["move"].as_bool().unwrap_or(false))?)
        }
        "links" => { let ps: Vec<String> = serde_json::from_value(a["paths"].clone()).unwrap_or_default(); json!(links_in(&ps)) }
        "dirs" => json!(dirs(a["root"].as_str().unwrap_or(""))),
        "new_file" => { let p = a["path"].as_str().unwrap_or(""); new_file(p)?;
            // (0.9.1) a new Go file starts with its package line (made here, from the files next to it)
            if a["template"].as_bool() == Some(true) { if let Some(t) = super::runnables::template_for(p) { let _ = std::fs::write(p, t); } }
            json!(true) }
        "new_dir" => { new_dir(a["path"].as_str().unwrap_or(""))?; json!(true) }
        "rename" => { rename(a["from"].as_str().unwrap_or(""), a["to"].as_str().unwrap_or(""))?; json!(true) }
        "trash" => { let ps: Vec<String> = serde_json::from_value(a["paths"].clone()).unwrap_or_default(); json!(trash(&ps)?) }
        "untrash" => { let v: Vec<(String, String)> = serde_json::from_value(a["items"].clone()).unwrap_or_default(); untrash(&v)?; json!(true) }
        "mentions" => json!(mentions(a["root"].as_str().unwrap_or(""), &serde_json::from_value::<Vec<String>>(a["paths"].clone()).unwrap_or_default())),
        x => return Err(format!("unknown fs op {x}")),
    })
}

// ---------------------------------------------------------------- between this Mac and the other one

/// Send this Mac's files into a folder of the other Mac (`dir` is a tern:// path), each under its chosen name.
pub fn upload(srcs: &[(String, Option<String>)], dir: &str, progress: &dyn Fn(u64, u64)) -> Result<usize, String> { upload_until(srcs, dir, progress, &|| false) }
/// … until `stop` says so (what is there then stays: the caller takes it away).
pub fn upload_until(srcs: &[(String, Option<String>)], dir: &str, progress: &dyn Fn(u64, u64), stop: &dyn Fn() -> bool) -> Result<usize, String> {
    let b64 = base64::engine::general_purpose::STANDARD;
    let (_, hdir) = super::remote::split(dir).ok_or("not a folder of another machine")?;
    let plan: Vec<(String, String, Option<String>)> = srcs.iter().map(|(s, n)| (s.clone(), base(s), n.clone())).collect();
    let all: Vec<(String, String, bool, u64)> = walk(&plan.iter().filter(|p| p.2.is_some()).map(|p| p.0.clone()).collect::<Vec<_>>());
    let total: u64 = all.iter().map(|x| x.3).sum::<u64>().max(1);
    let mut done = 0u64; let mut n = 0;
    for (src, _, name) in &plan {
        let Some(name) = name else { continue };
        if !all.iter().any(|x| x.0 == *src) { return Err(format!("{}: not found", base(src))) }
        // replace: the old one goes first
        super::remote::call(dir, "fs", json!({"op": "remove", "path": format!("{hdir}/{name}")}))?;
        let top = base(src);
        for (p, rel, is_dir, _) in all.iter().filter(|x| x.0 == *src || x.0.starts_with(&format!("{src}/"))) {
            let rel = rel.strip_prefix(&top).unwrap_or(rel);
            let to = format!("{hdir}/{name}{rel}");
            if *is_dir { super::remote::call(dir, "fs", json!({"op": "mkdir", "path": to}))?; continue }
            let mut f = std::fs::File::open(p).map_err(|e| format!("{p}: {e}"))?;
            let mut first = true; let mut buf = vec![0u8; CHUNK];
            loop {
                use std::io::Read;
                let k = f.read(&mut buf).map_err(|e| e.to_string())?;
                if k == 0 && !first { break }
                if stop() { return Err("Stopped".into()) }
                super::remote::call(dir, "fs", json!({"op": "put", "path": to, "data": b64.encode(&buf[..k]), "append": !first}))?;
                first = false; done += k as u64; progress(done, total);
                if k == 0 { break }
            }
        }
        n += 1;
    }
    Ok(n)
}

/// Bring files of the other Mac (tern:// paths) into a folder of this Mac, each under its chosen name (Paste: a name
/// the user chose to replace replaces what is there).
pub fn download(srcs: &[(String, Option<String>)], dir: &str, progress: &dyn Fn(u64, u64)) -> Result<usize, String> {
    download_into(srcs, dir, false, progress).map(|v| v.iter().filter(|n| n.is_some()).count())
}
/// (0.9.1 review) A path the other machine sent for a file under a folder being downloaded, after the folder's own
/// name: "" (the folder or file itself) or "/a/b" of plain names only. "..", ".", empty parts or a path that is not
/// under the folder are refused: a machine that sent "/../../x" would write outside the folder chosen.
pub fn safe_rel(rel: &str) -> Option<&str> {
    if rel.is_empty() { return Some(rel) }
    let r = rel.strip_prefix('/')?;
    r.split('/').all(|c| !c.is_empty() && c != "." && c != ".." && !c.contains('\0')).then_some(rel)
}
/// Whether `to` (about to be written) is inside `top` once links are followed: no link in the way leads out.
fn stays_inside(top: &Path, to: &Path) -> bool {
    let (Ok(t), Some(Ok(p))) = (std::fs::canonicalize(top), to.parent().map(std::fs::canonicalize)) else { return false };
    p.starts_with(&t) && std::fs::symlink_metadata(to).map(|m| !m.file_type().is_symlink()).unwrap_or(true)
}
/// Open a file to write without following a link at its name (a link put there is refused, never written through).
fn create_nofollow(p: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().write(true).create(true).truncate(true).custom_flags(libc::O_NOFOLLOW).open(p)
}
/// The same as `download`; `reserve`: each name is taken atomically where it goes (downloads::reserve: the next free
/// one, "name (2)"), nothing there is ever deleted (Download to This Mac, a drag to Finder). The name each got.
pub fn download_into(srcs: &[(String, Option<String>)], dir: &str, reserve: bool, progress: &dyn Fn(u64, u64)) -> Result<Vec<Option<String>>, String> {
    let b64 = base64::engine::general_purpose::STANDARD;
    let Some(first) = srcs.first() else { return Ok(vec![]) };
    let (mac, _) = super::remote::split(&first.0).ok_or("not a file of another machine")?;
    let at = super::remote::join(mac, "/");
    let hpaths: Vec<String> = srcs.iter().filter(|s| s.1.is_some()).filter_map(|s| super::remote::split(&s.0).map(|x| x.1.to_string())).collect();
    let all: Vec<(String, String, bool, u64)> = serde_json::from_value(super::remote::call(&at, "fs", json!({"op": "walk", "paths": hpaths}))?).map_err(|e| e.to_string())?;
    let total: u64 = all.iter().map(|x| x.3).sum::<u64>().max(1);
    let mut done = 0u64; let mut got = vec![];
    for (src, name) in srcs {
        let (Some(name), Some((_, h))) = (name, super::remote::split(src)) else { got.push(None); continue };
        let mine: Vec<&(String, String, bool, u64)> = all.iter().filter(|x| x.0 == h || x.0.starts_with(&format!("{h}/"))).collect();
        let top_dir = mine.iter().find(|x| x.0 == h).is_some_and(|x| x.2);
        // (a name with a / in it would be a path)
        if name.contains('/') || name == ".." || name == "." || name.is_empty() { return Err(format!("Not a name: {name}")) }
        let name = if reserve { super::downloads::reserve(dir, name, top_dir)? } else { let d = Path::new(dir).join(name); if d.symlink_metadata().is_ok() { remove(&d)?; } name.clone() };
        let dst_top = Path::new(dir).join(&name);
        let r = (|| -> Result<(), String> {
            let top = base(h);
            for (p, rel, is_dir, _) in &mine {
                let rel = rel.strip_prefix(&top).unwrap_or(rel);
                let Some(rel) = safe_rel(rel) else { return Err(format!("The other machine sent a path outside {name}: {rel}")) };
                let to = PathBuf::from(format!("{}{rel}", dst_top.display()));
                if *is_dir { std::fs::create_dir_all(&to).map_err(|e| e.to_string())?; continue }
                if let Some(d) = to.parent() { std::fs::create_dir_all(d).map_err(|e| e.to_string())?; }
                if !rel.is_empty() && !stays_inside(&dst_top, &to) { return Err(format!("{} leads outside {name}: not written", to.display())) }
                let mut f = create_nofollow(&to).map_err(|e| format!("{}: {e}", to.display()))?;
                let mut off = 0u64;
                loop {
                    use std::io::Write;
                    let v = super::remote::call(&at, "fs", json!({"op": "get", "path": p, "offset": off}))?;
                    let data = b64.decode(v["data"].as_str().unwrap_or("")).map_err(|e| e.to_string())?;
                    f.write_all(&data).map_err(|e| e.to_string())?;
                    off += data.len() as u64; done += data.len() as u64; progress(done, total);
                    if v["eof"].as_bool().unwrap_or(true) || data.is_empty() { break }
                }
            }
            Ok(())
        })();
        // a download that failed: what it reserved goes (its own, never anything that was there)
        if let Err(e) = r { if reserve { let _ = remove_reserved(&dst_top); } return Err(e) }
        got.push(Some(name));
    }
    Ok(got)
}
/// Copy this Mac's file or folder into a place `downloads::reserve` took for it (an empty file or folder).
pub fn copy_into_reserved(src: &Path, dst: &Path) -> Result<(), String> {
    let m = std::fs::symlink_metadata(src).map_err(|e| format!("{}: {e}", src.display()))?;
    // (a link: the reserved empty file makes way for it; it is the download's own)
    if m.is_symlink() { std::fs::remove_file(dst).map_err(|e| e.to_string())?; }
    copy_tree(src, dst)
}
/// Remove what a download reserved and partly wrote.
pub fn remove_reserved(p: &Path) -> Result<(), String> { if p.symlink_metadata().is_ok() { remove(p) } else { Ok(()) } }

/// Which names are taken in a folder (this Mac's, or the other Mac's for a tern:// path).
pub fn taken(dir: &str, names: &[String]) -> Result<Vec<String>, String> {
    if super::remote::is_remote(dir) { let (_, h) = super::remote::split(dir).unwrap(); return serde_json::from_value(super::remote::call(dir, "fs", json!({"op": "taken", "dir": h, "names": names}))?).map_err(|e| e.to_string()) }
    Ok(local_taken(dir, names))
}

/// Copy (or move) anything to anywhere: this Mac, the other Mac, or between them. `srcs` with their chosen names.
fn remove_remote(srcs: &[(String, Option<String>)]) {
    for (s, n) in srcs { if n.is_some() { let _ = super::remote::call(s, "fs", json!({"op": "remove", "path": super::remote::split(s).map(|x| x.1).unwrap_or("")})); } }
}
/// How many links a transfer of these into `dir` leaves out: none on the same machine.
pub fn left_out(srcs: &[(String, Option<String>)], dir: &str) -> usize {
    let on = |p: &str| super::remote::split(p).map(|x| x.0.to_string()); let paths: Vec<String> = srcs.iter().filter(|s| s.1.is_some()).map(|s| s.0.clone()).collect();
    let Some(first) = paths.first() else { return 0 }; if on(first) == on(dir) { return 0 }
    // (a machine with an older Tern does not know)
    if on(first).is_none() { links_in(&paths) } else { op(first, json!({"op": "links", "paths": paths})).ok().and_then(|v| v.as_u64()).unwrap_or(0) as usize }
}
pub fn put(srcs: &[(String, Option<String>)], dir: &str, mv: bool, progress: &dyn Fn(u64, u64)) -> Result<usize, String> {
    let remote_dst = super::remote::is_remote(dir);
    // (what does not arrive is never taken away here)
    if mv && left_out(srcs, dir) > 0 { return Err("Not moved: a link inside cannot go to another machine. Copy it instead".into()) }
    let remote_src = srcs.first().is_some_and(|s| super::remote::is_remote(&s.0));
    match (remote_src, remote_dst) {
        (false, false) => local_put(srcs, dir, mv),
        // a move between Macs: copied whole first, then the originals go (only after everything arrived)
        (false, true) => { let n = upload(srcs, dir, progress)?; if mv { for (s, n2) in srcs { if n2.is_some() { let p = Path::new(s); let _ = if p.is_dir() && !p.is_symlink() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) }; } } } Ok(n) }
        (true, false) => { let n = download(srcs, dir, progress)?; if mv { remove_remote(srcs); } Ok(n) }
        (true, true) => {
            let same = super::remote::split(&srcs[0].0).map(|x| x.0.to_string()) == super::remote::split(dir).map(|x| x.0.to_string());
            if same {
                let h: Vec<(String, Option<String>)> = srcs.iter().map(|(s, n)| (super::remote::split(s).map(|x| x.1.to_string()).unwrap_or_default(), n.clone())).collect();
                let (_, hd) = super::remote::split(dir).unwrap();
                serde_json::from_value(super::remote::call(dir, "fs", json!({"op": "put_local", "srcs": h, "dir": hd, "move": mv}))?).map_err(|e| e.to_string())
            } else {
                // two different Macs: through this one
                let tmp = std::env::temp_dir().join(format!("tern-xfer-{}", crate::core::store::uid()));
                std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
                download(srcs, &tmp.to_string_lossy(), progress)?;
                let here: Vec<(String, Option<String>)> = srcs.iter().filter_map(|(_, n)| n.clone().map(|n| (tmp.join(&n).to_string_lossy().to_string(), Some(n)))).collect();
                let r = upload(&here, dir, progress); let _ = std::fs::remove_dir_all(&tmp);
                if r.is_ok() && mv { remove_remote(srcs); }
                r
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// (0.9.1 review) A folder downloaded from the other machine trusted the paths it sent: "/../../x" or a link in
    /// the way wrote outside the folder chosen. Now only plain names under the folder, and no link leading out.
    #[test]
    fn a_downloaded_folder_never_writes_outside_itself() {
        assert_eq!(safe_rel(""), Some(""));
        assert_eq!(safe_rel("/a/b.txt"), Some("/a/b.txt"));
        for bad in ["/../x", "/a/../../x", "/a//b", "/./a", "a/b", "../x", "/a/..", "/a\0b"] { assert_eq!(safe_rel(bad), None, "{bad}"); }
        let d = std::env::temp_dir().join(format!("tern-xfer-inside-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("top/sub")).unwrap(); std::fs::create_dir_all(d.join("outside")).unwrap();
        std::os::unix::fs::symlink(d.join("outside"), d.join("top/link")).unwrap();
        std::os::unix::fs::symlink(d.join("outside/f"), d.join("top/sub/file-link")).unwrap();
        assert!(stays_inside(&d.join("top"), &d.join("top/sub/a.txt")));
        assert!(!stays_inside(&d.join("top"), &d.join("top/link/a.txt")), "a folder link leading out");
        assert!(!stays_inside(&d.join("top"), &d.join("top/sub/file-link")), "a link at the name itself");
        assert!(create_nofollow(&d.join("top/sub/file-link")).is_err(), "never written through");
        assert!(!d.join("outside/f").exists());
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn names_are_kept_like_finder_and_folders_copy_whole() {
        let taken = ["a.txt", "a copy.txt", "notes"];
        assert_eq!(free_name(|n| taken.contains(&n), "a.txt"), "a copy 2.txt");
        assert_eq!(free_name(|n| taken.contains(&n), "notes"), "notes copy");
        assert_eq!(free_name(|n| taken.contains(&n), "b.txt"), "b.txt");
        let d = std::env::temp_dir().join(format!("tern-xfer-test-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("src/sub")).unwrap(); std::fs::write(d.join("src/sub/x.bin"), [0u8, 159, 255, 7]).unwrap(); std::fs::write(d.join("src/y.txt"), "y").unwrap();
        std::fs::create_dir_all(d.join("dst")).unwrap();
        let src = d.join("src").to_string_lossy().to_string();
        assert_eq!(local_put(&[(src.clone(), Some("src".into()))], &d.join("dst").to_string_lossy(), false).unwrap(), 1);
        assert_eq!(std::fs::read(d.join("dst/src/sub/x.bin")).unwrap(), vec![0u8, 159, 255, 7], "binary, nested");
        assert!(local_put(&[(src.clone(), Some("inside".into()))], &d.join("src").to_string_lossy(), false).is_err(), "not into itself");
        assert_eq!(walk(&[src]).iter().filter(|x| !x.2).count(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn new_rename_trash_and_put_back() {
        let d = std::env::temp_dir().join(format!("tern-fsops-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        let p = |n: &str| d.join(n).to_string_lossy().to_string();
        new_dir(&p("pkg")).unwrap(); new_file(&p("pkg/a.rs")).unwrap();
        assert!(new_file(&p("pkg/a.rs")).is_err(), "taken");
        rename(&p("pkg/a.rs"), &p("pkg/b.rs")).unwrap();
        assert!(Path::new(&p("pkg/b.rs")).exists() && !Path::new(&p("pkg/a.rs")).exists());
        assert!(rename(&p("pkg"), &p("pkg/inner")).is_err(), "not inside itself");
        rename(&p("pkg"), &p("lib")).unwrap();
        let t = trash(&[p("lib")]).unwrap();
        assert!(!Path::new(&p("lib")).exists() && Path::new(&t[0].1).exists(), "in the Trash: {t:?}");
        untrash(&t).unwrap();
        assert!(Path::new(&p("lib/b.rs")).exists(), "put back");
        let _ = std::fs::remove_dir_all(&d);
    }
}

/// To, from and on the other Mac (an in-process "other Mac"): folders with binary files go both ways, copies on that
/// Mac stay there, rename / trash / put back / folders work on its paths.
#[cfg(test)]
mod remote_tests {
    use super::*;
    #[test]
    fn files_go_to_and_from_the_other_mac() {
        let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let home = crate::core::remote::testkit::home("xfer", "/usr/bin/false");
        unsafe { std::env::set_var("TERN_TRASH_DIR", std::env::temp_dir().join(format!("tern-xfer-trash-{}", std::process::id()))); }
        let here = std::env::temp_dir().join(format!("tern-xfer-here-{}", std::process::id())); let _ = std::fs::remove_dir_all(&here);
        std::fs::create_dir_all(here.join("pkg/assets")).unwrap();
        let big: Vec<u8> = (0..(3 * CHUNK + 123)).map(|i| (i % 251) as u8).collect();
        std::fs::write(here.join("pkg/assets/blob.bin"), &big).unwrap(); std::fs::write(here.join("pkg/main.rs"), "fn main() {}\n").unwrap();
        std::fs::create_dir_all(home.dir.join("proj")).unwrap();
        let rdir = crate::core::remote::join(&home.id, &home.dir.join("proj").to_string_lossy());
        let pkg = here.join("pkg").to_string_lossy().to_string();
        // up: a folder with a 3 MiB binary in pieces
        let n = put(&[(pkg.clone(), Some("pkg".into()))], &rdir, false, &|_, _| {}).expect("upload");
        assert_eq!(n, 1);
        assert_eq!(std::fs::read(home.dir.join("proj/pkg/assets/blob.bin")).unwrap(), big, "every byte arrived");
        assert_eq!(taken(&rdir, &["pkg".into(), "nope".into()]).unwrap(), vec!["pkg".to_string()]);
        // on the other Mac: a copy stays there
        let rpkg = format!("{rdir}/pkg");
        put(&[(rpkg.clone(), Some("pkg copy".into()))], &rdir, false, &|_, _| {}).expect("copy there");
        assert!(home.dir.join("proj/pkg copy/main.rs").exists());
        // down: back to this Mac, whole
        let back = here.join("back"); std::fs::create_dir_all(&back).unwrap();
        put(&[(rpkg.clone(), Some("pkg".into()))], &back.to_string_lossy(), false, &|_, _| {}).expect("download");
        assert_eq!(std::fs::read(back.join("pkg/assets/blob.bin")).unwrap(), big);
        // a move up removes the original here; a move down removes it there
        std::fs::write(here.join("mv-up.txt"), "up").unwrap();
        put(&[(here.join("mv-up.txt").to_string_lossy().to_string(), Some("mv-up.txt".into()))], &rdir, true, &|_, _| {}).expect("move up");
        assert!(!here.join("mv-up.txt").exists() && home.dir.join("proj/mv-up.txt").exists(), "moved to the other Mac");
        put(&[(format!("{rdir}/mv-up.txt"), Some("mv-up.txt".into()))], &back.to_string_lossy(), true, &|_, _| {}).expect("move down");
        assert!(back.join("mv-up.txt").exists() && !home.dir.join("proj/mv-up.txt").exists(), "moved back");
        // rename, trash, put back, its folders
        op(&rpkg, json!({"op": "rename", "from": format!("{rpkg}/main.rs"), "to": format!("{rpkg}/app.rs")})).expect("rename there");
        assert!(home.dir.join("proj/pkg/app.rs").exists());
        let t: Vec<(String, String)> = serde_json::from_value(op(&rpkg, json!({"op": "trash", "paths": [format!("{rdir}/pkg copy")]})).unwrap()).unwrap();
        assert!(!home.dir.join("proj/pkg copy").exists() && t[0].0.starts_with("tern://"), "trashed there: {t:?}");
        op(&rpkg, json!({"op": "untrash", "items": t})).expect("put back");
        assert!(home.dir.join("proj/pkg copy/app.rs").exists() || home.dir.join("proj/pkg copy/main.rs").exists());
        let dirs: Vec<String> = serde_json::from_value(op(&rdir, json!({"op": "dirs", "root": rdir})).unwrap()).unwrap();
        assert!(dirs.iter().any(|d| d.ends_with("/pkg/assets") && d.starts_with("tern://")), "{dirs:?}");
        let _ = std::fs::remove_dir_all(&here); let _ = std::fs::remove_dir_all(&home.dir);
    }
}

/// Linux's Trash (freedesktop.org Trash specification 1.0): what file managers read (files/, info/*.trashinfo with
/// Path and DeletionDate), a name that is taken, put back. A Trash of the test's own (XDG_DATA_HOME), never yours.
#[cfg(all(test, not(target_os = "macos")))]
mod linux_trash_tests {
    use super::*;
    /// One at a time: each points XDG_DATA_HOME at its own folder.
    static XDG: std::sync::Mutex<()> = std::sync::Mutex::new(());
    /// `f(project folder, Trash folder)`, both new and on the same file system.
    fn with_trash<T>(name: &str, f: impl FnOnce(&Path, &Path) -> T) -> T {
        let _g = XDG.lock().unwrap_or_else(|e| e.into_inner());
        let d = std::env::temp_dir().join(format!("tern-ltrash-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("data")).unwrap(); std::fs::create_dir_all(d.join("proj")).unwrap();
        let d = d.canonicalize().unwrap();
        let old = std::env::var("XDG_DATA_HOME").ok();
        unsafe { std::env::set_var("XDG_DATA_HOME", d.join("data")); }
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&d.join("proj"), &d.join("data/Trash"))));
        unsafe { match old { Some(v) => std::env::set_var("XDG_DATA_HOME", v), None => std::env::remove_var("XDG_DATA_HOME") } }
        let _ = std::fs::remove_dir_all(&d);
        match r { Ok(v) => v, Err(e) => std::panic::resume_unwind(e) }
    }
    fn s(p: &Path) -> String { p.to_string_lossy().to_string() }
    /// %41 → A (the Path key is written as in a URL).
    fn unescape(t: &str) -> String {
        let b = t.as_bytes(); let mut out = vec![]; let mut i = 0;
        while i < b.len() { if b[i] == b'%' && i + 2 < b.len() { out.push(u8::from_str_radix(&t[i + 1..i + 3], 16).unwrap()); i += 3; } else { out.push(b[i]); i += 1; } }
        String::from_utf8(out).unwrap()
    }
    /// A .trashinfo file's (Path as written, DeletionDate).
    fn info(trash: &Path, name: &str) -> (String, String) {
        let t = std::fs::read_to_string(trash.join("info").join(format!("{name}.trashinfo"))).unwrap_or_else(|e| panic!("{name}.trashinfo: {e}"));
        assert_eq!(t.lines().next(), Some("[Trash Info]"), "the first line: {t:?}");
        let key = |k: &str| t.lines().find_map(|l| l.strip_prefix(k)).unwrap_or_else(|| panic!("no {k} in {t:?}")).to_string();
        (key("Path="), key("DeletionDate="))
    }
    fn names(d: &Path) -> Vec<String> { let mut v: Vec<String> = std::fs::read_dir(d).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect()).unwrap_or_default(); v.sort(); v }

    #[test]
    fn a_trashed_file_is_where_file_managers_look_and_comes_back() {
        with_trash("layout", |proj, trash| {
            let name = "my ünï file #1 100%.txt";
            let f = proj.join(name); std::fs::write(&f, "kept").unwrap();
            std::fs::create_dir_all(proj.join("pkg/inner")).unwrap(); std::fs::write(proj.join("pkg/inner/a.rs"), "fn a() {}").unwrap();
            let t = trash_os(&[s(&f), s(&proj.join("pkg"))]).unwrap();
            assert_eq!(t.len(), 2);
            assert_eq!((t[0].0.as_str(), t[0].1.as_str()), (s(&f).as_str(), s(&trash.join("files").join(name)).as_str()), "where it was, where it is now");
            assert!(!f.exists() && !proj.join("pkg").exists() && trash.join("files").join(name).exists() && trash.join("files/pkg/inner/a.rs").exists(), "moved, a folder whole");
            let (path, date) = info(trash, name);
            assert!(path.starts_with('/') && path.bytes().all(|b| b.is_ascii_alphanumeric() || b"/-_.~%".contains(&b)), "an absolute path, escaped as in a URL: {path}");
            assert_eq!(unescape(&path), s(&f), "the place it was in");
            assert!(regex::Regex::new(r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d$").unwrap().is_match(&date), "YYYY-MM-DDThh:mm:ss, local time: {date:?}");
            assert_eq!(unescape(&info(trash, "pkg").0), s(&proj.join("pkg")));
            assert_eq!(names(&trash.join("info")), vec![format!("{name}.trashinfo"), "pkg.trashinfo".to_string()], "one .trashinfo for each, nothing else");
            // put back (⌘Z): the items and nothing left in the Trash
            untrash(&t).unwrap();
            assert_eq!(std::fs::read_to_string(&f).unwrap(), "kept");
            assert!(proj.join("pkg/inner/a.rs").exists(), "the folder is back");
            assert!(names(&trash.join("files")).is_empty() && names(&trash.join("info")).is_empty(), "the Trash is empty again: {:?} {:?}", names(&trash.join("files")), names(&trash.join("info")));
        });
    }

    #[test]
    fn the_same_name_twice_keeps_both_and_each_goes_back_to_its_own_place() {
        with_trash("clash", |proj, trash| {
            for d in ["a", "b", "c"] { std::fs::create_dir_all(proj.join(d)).unwrap(); std::fs::write(proj.join(d).join("notes.txt"), d).unwrap(); }
            let t = trash_os(&[s(&proj.join("a/notes.txt")), s(&proj.join("b/notes.txt")), s(&proj.join("c/notes.txt"))]).unwrap();
            let in_trash = names(&trash.join("files"));
            assert_eq!(in_trash.len(), 3, "none replaced another: {in_trash:?}");
            for (was, now) in &t {
                let n = base(now);
                assert_eq!(unescape(&info(trash, &n).0), *was, "{n} remembers its own place");
                assert_eq!(std::fs::read_to_string(now).unwrap(), base(&was[..was.len() - "/notes.txt".len()]), "and holds its own text");
            }
            // one more with that name gets one more name
            std::fs::write(proj.join("a/notes.txt"), "second").unwrap();
            let t2 = trash_os(&[s(&proj.join("a/notes.txt"))]).unwrap();
            assert!(!in_trash.contains(&base(&t2[0].1)), "a new name: {}", t2[0].1);
            untrash(&t2).unwrap(); std::fs::remove_file(proj.join("a/notes.txt")).unwrap();
            untrash(&t).unwrap();
            for d in ["a", "b", "c"] { assert_eq!(std::fs::read_to_string(proj.join(d).join("notes.txt")).unwrap(), d, "back in {d}"); }
            assert!(names(&trash.join("files")).is_empty() && names(&trash.join("info")).is_empty());
        });
    }

    #[test]
    fn what_cannot_be_trashed_leaves_nothing_behind_in_the_trash() {
        with_trash("fail", |proj, trash| {
            let e = trash_os(&[s(&proj.join("not there.txt"))]).unwrap_err();
            assert!(e.starts_with("not there.txt: "), "{e}");
            assert!(names(&trash.join("files")).is_empty() && names(&trash.join("info")).is_empty(), "no .trashinfo without its file");
            // put back does not overwrite a file made in the meantime
            let f = proj.join("a.txt"); std::fs::write(&f, "old").unwrap();
            let t = trash_os(&[s(&f)]).unwrap();
            std::fs::write(&f, "new").unwrap();
            assert!(untrash(&t).is_err(), "the name is taken");
            assert_eq!(std::fs::read_to_string(&f).unwrap(), "new");
            assert_eq!(std::fs::read_to_string(&t[0].1).unwrap(), "old", "still in the Trash");
            assert_eq!(names(&trash.join("info")), vec!["a.txt.trashinfo".to_string()], "with its .trashinfo");
        });
    }

    /// Review 0.6.1, finding L1: the home Trash is on one file system, a project is often on another (/srv, /mnt, a
    /// Docker volume, /workspaces in a codespace). A rename cannot cross them, so nothing there can be deleted.
    /// Run it with a folder on another file system: `TERN_TEST_OTHER_FS=/mnt/other cargo test other_file_system -- --ignored`.
    #[test]
    fn a_file_on_another_file_system_can_be_trashed_and_put_back() {
        // needs a folder on another file system (CI has none: skipped there; the Docker run gives one)
        let Ok(other) = std::env::var("TERN_TEST_OTHER_FS") else { eprintln!("TERN_TEST_OTHER_FS not set: skipped"); return };
        with_trash("xdev", |_, trash| {
            let f = Path::new(&other).join(format!("tern-xdev-{}.txt", std::process::id())); std::fs::write(&f, "far").unwrap();
            let t = trash_os(&[s(&f)]);
            let _ = std::fs::remove_file(&f);
            let t = t.expect("trashed");
            assert!(!t[0].1.is_empty() && Path::new(&t[0].1).exists(), "in a Trash: {t:?}");
            untrash(&t).expect("put back");
            assert_eq!(std::fs::read_to_string(&f).unwrap(), "far");
            let _ = std::fs::remove_file(&f); let _ = trash;
        });
    }

    /// Review 0.6.1, finding L4: the Path of a trashed link must be the link's own place, not what it points to
    /// (a file manager's Restore would put the link where the real file is).
    #[test]
    fn a_trashed_link_remembers_its_own_place() {
        with_trash("link", |proj, trash| {
            std::fs::create_dir_all(proj.join("real")).unwrap(); std::fs::write(proj.join("real/config.yml"), "x").unwrap();
            std::os::unix::fs::symlink(proj.join("real/config.yml"), proj.join("current.yml")).unwrap();
            let t = trash_os(&[s(&proj.join("current.yml"))]).unwrap();
            assert!(proj.join("real/config.yml").exists(), "the real file stays");
            assert_eq!(unescape(&info(trash, &base(&t[0].1)).0), s(&proj.join("current.yml")));
        });
    }
}
