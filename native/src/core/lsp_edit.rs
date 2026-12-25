//! (0.18.2) What an engine changes in the project (a rename, a quick fix, `workspace/applyEdit`, a moved file's imports): texts of
//! files, and files made, renamed or deleted. All of it or nothing, where the project is, with one undo that puts all of it back.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A file made, renamed or deleted by an edit. `skip`: nothing happens when it cannot (it is there already, it is gone).
/// `edits`: what the engine writes into one it makes "unless it is there" (then they are changes of the file that is there).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FileOp { Create { path: String, text: String, over: bool, skip: bool, #[serde(default, skip_serializing_if = "Vec::is_empty")] edits: Vec<lsp_types::TextEdit> }, Rename { from: String, to: String, over: bool, skip: bool }, Delete { path: String, all: bool, skip: bool } }
/// A workspace edit, sorted: the texts first (each file under the name it has now), then the files in the engine's order.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Plan { pub texts: Vec<(String, Vec<lsp_types::TextEdit>)>, pub files: Vec<FileOp> }
/// What was done: places changed, the files made, moved and gone; `undo` puts it back (None: too large to keep).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Applied { pub places: usize, pub made: Vec<String>, pub moved: Vec<(String, String)>, pub gone: Vec<String>, pub undo: Option<u64> }

/// A path as it was before these renames.
fn before(p: &str, moves: &[(String, String)]) -> String {
    let mut p = p.to_string();
    for (f, t) in moves.iter().rev() { if p == *t { p = f.clone(); } else if let Some(r) = p.strip_prefix(&format!("{t}/")) { p = format!("{f}/{r}"); } }
    p
}
pub fn plan(edit: &Value) -> Plan {
    let mut out = Plan::default(); let mut moves: Vec<(String, String)> = vec![];
    let add = |texts: &mut Vec<(String, Vec<lsp_types::TextEdit>)>, p: String, e: Vec<lsp_types::TextEdit>| if !e.is_empty() { match texts.iter_mut().find(|x| x.0 == p) { Some(x) => x.1.extend(e), None => texts.push((p, e)) } };
    // (a file's edits both ways, sorted by name: the same edit is always done in the same order)
    if let Some(ch) = edit["changes"].as_object() { for (u, e) in ch { add(&mut out.texts, super::lsp::path_of(u), serde_json::from_value(e.clone()).unwrap_or_default()); } }
    for d in edit["documentChanges"].as_array().into_iter().flatten() {
        let path = |k: &str| d[k].as_str().map(super::lsp::path_of); let o = |k: &str| d["options"][k] == true;
        match d["kind"].as_str() {
            Some("create") => { if let Some(p) = path("uri") { out.files.push(FileOp::Create { path: p, text: String::new(), over: o("overwrite"), skip: o("ignoreIfExists"), edits: vec![] }); } }
            Some("rename") => { if let (Some(f), Some(t)) = (path("oldUri"), path("newUri")) { moves.push((f.clone(), t.clone())); out.files.push(FileOp::Rename { from: f, to: t, over: o("overwrite"), skip: o("ignoreIfExists") }); } }
            Some("delete") => { if let Some(p) = path("uri") { out.files.push(FileOp::Delete { path: p, all: o("recursive"), skip: o("ignoreIfNotExists") }); } }
            _ => {
                let Some(p) = d["textDocument"]["uri"].as_str().map(super::lsp::path_of) else { continue };
                // (an annotated edit is a text edit with a label; a snippet's place for the cursor is not kept)
                let e: Vec<lsp_types::TextEdit> = d["edits"].as_array().into_iter().flatten().filter_map(|e| serde_json::from_value(json!({"range": e["range"], "newText": e["newText"]})).ok()).collect();
                // a file this edit makes: its text; else the file under its present name
                match out.files.iter_mut().rev().find_map(|f| match f { FileOp::Create { path, text, edits, .. } if *path == p => Some((text, edits)), _ => None }) { Some((t, kept)) => { *t = super::lsp_files::apply_edits(t, &e).0; kept.extend(e); } None => { let p = before(&p, &moves); add(&mut out.texts, p, e) } }
            }
        }
    }
    out
}
impl Plan {
    pub fn is_empty(&self) -> bool { self.texts.is_empty() && self.files.is_empty() }
    /// Files to make "unless they are there" (TypeScript says so of every file it changes): those that are there are only changed.
    pub fn there(mut self, is: &dyn Fn(&str) -> bool) -> Plan {
        let (old, new): (Vec<_>, Vec<_>) = self.files.into_iter().partition(|f| matches!(f, FileOp::Create { path, over: false, skip: true, .. } if is(path)));
        self.files = new; for f in old { if let FileOp::Create { path, edits, .. } = f { if !edits.is_empty() { match self.texts.iter_mut().find(|x| x.0 == path) { Some(x) => x.1.extend(edits), None => self.texts.push((path, edits)) } } } }
        self
    }
    pub fn paths(&self) -> Vec<&String> { self.files.iter().flat_map(|f| match f { FileOp::Create { path, .. } | FileOp::Delete { path, .. } => vec![path], FileOp::Rename { from, to, .. } => vec![from, to] }).collect() }
    /// The same with every path changed.
    fn map(&self, f: &dyn Fn(&str) -> String) -> Plan {
        Plan { texts: self.texts.iter().map(|(p, e)| (f(p), e.clone())).collect(), files: self.files.iter().map(|x| match x { FileOp::Create { path, text, over, skip, edits } => FileOp::Create { path: f(path), text: text.clone(), over: *over, skip: *skip, edits: edits.clone() }, FileOp::Rename { from, to, over, skip } => FileOp::Rename { from: f(from), to: f(to), over: *over, skip: *skip }, FileOp::Delete { path, all, skip } => FileOp::Delete { path: f(path), all: *all, skip: *skip } }).collect() }
    }
}

/// One step back.
enum Back { Text { path: String, text: String, now: u64 }, Remove(String), Rename { from: String, to: String }, Untrash(Vec<(String, String)>) }
struct Kept { token: u64, guest: String, at: Instant, back: Vec<Back> }
static KEPT: Mutex<Vec<Kept>> = Mutex::new(vec![]);
/// What one edit keeps for its undo at most, for how long, and how many are kept.
const MOST: usize = 16 << 20;
const FOR: Duration = Duration::from_secs(600);
const KEEP: usize = 5;
fn hash(t: &str) -> u64 { use std::hash::{Hash, Hasher}; let mut h = std::collections::hash_map::DefaultHasher::new(); t.hash(&mut h); h.finish() }
/// Edits too old to undo are given back.
pub fn sweep() { KEPT.lock().unwrap().retain(|k| k.at.elapsed() < FOR); }
/// Put back, the last step first. The names of what could not be (changed again since, taken).
fn go_back(back: Vec<Back>) -> Vec<String> {
    let mut left = vec![];
    for b in back.into_iter().rev() {
        let (name, r) = match b {
            Back::Text { path, text, now } => { let r = match std::fs::read_to_string(&path) { Ok(t) if hash(&t) == now => super::fsx::write_file(&path, &text).map(|_| ()), Ok(_) => Err("changed since".into()), Err(e) => Err(e.to_string()) }; (path, r) }
            Back::Remove(p) => { let r = super::xfer::trash(&[p.clone()]).map(|_| ()); (p, r) }
            Back::Rename { from, to } => { let r = super::xfer::rename(&to, &from); (to, r) }
            Back::Untrash(v) => (v[0].0.clone(), super::xfer::untrash(&v)),
        };
        if r.is_err() { left.push(super::xfer::base(&name)); }
    }
    left
}
/// Do it on this machine. `root`: the project (files are only made, moved and deleted inside it). An error: nothing was changed.
pub fn apply_here(root: &str, plan: &Plan, guest: &str) -> Result<Applied, String> {
    let base = super::xfer::base; let pre = format!("{}/", root.trim_end_matches('/'));
    for p in plan.paths() { if !p.starts_with(&pre) || p.split('/').any(|x| x == "..") { return Err(format!("{} is outside the project: nothing was changed", base(p))) } }
    let plan = &plan.clone().there(&|p| Path::new(p).is_file()); let mut back: Vec<Back> = vec![]; let mut kept = 0usize; let mut out = Applied::default();
    let r = (|| -> Result<(), String> {
        for (p, e) in &plan.texts {
            let t = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", base(p)))?; let (s, n) = super::lsp_files::apply_edits(&t, e);
            if n == 0 || s == t { continue }
            super::fsx::write_file(p, &s)?; out.places += n; kept += t.len(); back.push(Back::Text { path: p.clone(), text: t, now: hash(&s) });
        }
        // (one in the way that may be replaced goes to the Trash first)
        let clear = |p: &str, over: bool, skip: bool, back: &mut Vec<Back>| -> Result<bool, String> { if !Path::new(p).exists() { return Ok(true) } if over { back.push(Back::Untrash(super::xfer::trash(&[p.to_string()])?)); return Ok(true) } if skip { Ok(false) } else { Err(format!("{} exists already", base(p))) } };
        for f in &plan.files {
            match f {
                FileOp::Create { path, text, over, skip, .. } => { if !clear(path, *over, *skip, &mut back)? { continue } super::xfer::new_file(path)?; back.push(Back::Remove(path.clone())); if !text.is_empty() { super::fsx::write_file(path, text)?; } out.made.push(path.clone()); }
                FileOp::Rename { from, to, over, skip } => { let same = from.to_lowercase() == to.to_lowercase(); if !same && !clear(to, *over, *skip, &mut back)? { continue } super::xfer::rename(from, to).map_err(|e| format!("{}: {e}", base(from)))?; back.push(Back::Rename { from: from.clone(), to: to.clone() }); out.moved.push((from.clone(), to.clone())); }
                FileOp::Delete { path, all, skip } => {
                    let p = Path::new(path); if !p.exists() { if *skip { continue } return Err(format!("{} is not there", base(path))) }
                    if p.is_dir() && !all && std::fs::read_dir(p).is_ok_and(|mut d| d.next().is_some()) { return Err(format!("{} is not empty", base(path))) }
                    back.push(Back::Untrash(super::xfer::trash(&[path.clone()])?)); out.gone.push(path.clone());
                }
            }
        }
        Ok(())
    })();
    if let Err(e) = r { let left = go_back(back); return Err(if left.is_empty() { format!("{e}: nothing was changed") } else { format!("{e}; could not be put back: {}", left.join(", ")) }) }
    if kept <= MOST && !back.is_empty() {
        let token = super::textfind::secret(); out.undo = Some(token);
        let mut k = KEPT.lock().unwrap(); k.retain(|k| k.at.elapsed() < FOR); k.push(Kept { token, guest: guest.to_string(), at: Instant::now(), back }); if k.len() > KEEP { k.remove(0); }
    }
    Ok(out)
}
/// The files put back under their names: (where it was, where it is again), and the names of those left as they are.
pub fn undo_here(token: u64, guest: &str) -> Result<(Vec<(String, String)>, Vec<String>), String> {
    let back = { let mut k = KEPT.lock().unwrap(); match k.iter().position(|k| k.token == token && k.guest == guest && k.at.elapsed() < FOR) { Some(i) => k.remove(i).back, None => return Err("This can no longer be undone".into()) } };
    let moved = back.iter().rev().filter_map(|b| match b { Back::Rename { from, to } => Some((to.clone(), from.clone())), _ => None }).collect();
    Ok((moved, go_back(back)))
}
pub const OLDER: &str = "The other machine runs an older Tern: update Tern there to rename, make or delete files this way";
/// Where the project is. An older Tern on its machine changes texts (without undo), and no files.
pub fn apply(root: &str, plan: &Plan) -> Result<Applied, String> {
    let Some((id, _)) = super::remote::split(root) else { return apply_here(root, plan, "") };
    // (a path of this machine is not one there)
    if let Some(p) = plan.texts.iter().map(|x| &x.0).chain(plan.paths()).find(|p| super::remote::split(p).is_none_or(|x| x.0 != id)) { return Err(format!("{} is not on the project's machine: nothing was changed", super::xfer::base(p))) }
    let there = plan.map(&|p| super::remote::host_path(p));
    match super::remote::call_as::<Applied>(root, "lsp_apply", json!({"root": super::remote::host_path(root), "plan": there})) {
        Ok(a) => { let far = |p: &String| super::remote::join(id, p); Ok(Applied { made: a.made.iter().map(far).collect(), moved: a.moved.iter().map(|(x, y)| (far(x), far(y))).collect(), gone: a.gone.iter().map(far).collect(), ..a }) }
        Err(e) if e.contains("does not know") => { if !plan.files.is_empty() { return Err(OLDER.into()) } let mut a = Applied::default(); for (p, e) in &plan.texts { a.places += super::lsp_files::edit_file(p, e)?; } Ok(a) }
        Err(e) => Err(e),
    }
}
pub fn undo(root: &str, token: u64) -> Result<(Vec<(String, String)>, Vec<String>), String> {
    let Some((id, _)) = super::remote::split(root) else { return undo_here(token, "") };
    let (m, l) = super::remote::call_as::<(Vec<(String, String)>, Vec<String>)>(root, "lsp_undo", json!({"token": token}))?;
    Ok((m.into_iter().map(|(a, b)| (super::remote::join(id, &a), super::remote::join(id, &b))).collect(), l))
}

/// The other machine asks (host.rs); `guest`: who, an undo is its own.
pub const HOST_CALLS: [&str; 2] = ["lsp_apply", "lsp_undo"];
pub fn host_call(guest: &str, f: &str, a: &Value) -> Result<Value, String> {
    if f == "lsp_undo" { return Ok(json!(undo_here(a["token"].as_u64().unwrap_or(0), guest)?)) }
    let plan: Plan = serde_json::from_value(a["plan"].clone()).map_err(|e| e.to_string())?;
    // (the same locks as a save from a window has, always taken in one order)
    let mut names: Vec<&String> = plan.texts.iter().map(|x| &x.0).collect(); names.sort(); names.dedup();
    let locks: Vec<_> = names.into_iter().map(|p| super::remote::host::file_lock(p)).collect(); let _all: Vec<_> = locks.iter().map(|l| l.lock().unwrap_or_else(|e| e.into_inner())).collect();
    Ok(json!(apply_here(a["root"].as_str().unwrap_or(""), &plan, guest)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(l: u32, a: u32, b: u32, t: &str) -> Value { json!({"range": {"start": {"line": l, "character": a}, "end": {"line": l, "character": b}}, "newText": t}) }
    fn trash_of_tests() { static ONCE: std::sync::Once = std::sync::Once::new(); ONCE.call_once(|| if std::env::var("TERN_TRASH_DIR").is_err() { unsafe { std::env::set_var("TERN_TRASH_DIR", std::env::temp_dir().join(format!("tern-lspedit-trash-{}", std::process::id()))); } }); }
    fn dir(n: &str) -> String { let d = std::env::temp_dir().join(format!("tern-lspedit-{n}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(d.join("p")).unwrap(); d.join("p").to_string_lossy().to_string() }
    /// A class renamed with its file: the texts, then the files, under any order the engine names them; one undo puts all back.
    #[test]
    fn an_edit_changes_texts_and_files_and_is_undone_at_once() {
        trash_of_tests(); let r = dir("all"); let f = |n: &str| format!("{r}/{n}"); let u = |n: &str| super::super::lsp::uri_of(&f(n)); let read = |n: &str| std::fs::read_to_string(f(n)).ok();
        std::fs::write(f("User.php"), "<?php class User {}\n").unwrap(); std::fs::write(f("a.php"), "<?php new User;\n").unwrap(); std::fs::write(f("old.php"), "x").unwrap();
        let e = json!({"documentChanges": [
            {"kind": "rename", "oldUri": u("User.php"), "newUri": u("Models/Person.php")},
            {"textDocument": {"uri": u("Models/Person.php"), "version": null}, "edits": [at(0, 12, 16, "Person")]},
            {"textDocument": {"uri": u("a.php"), "version": null}, "edits": [at(0, 10, 14, "Person")]},
            {"kind": "create", "uri": u("new.php")}, {"textDocument": {"uri": u("new.php"), "version": null}, "edits": [at(0, 0, 0, "<?php\n")]},
            {"kind": "delete", "uri": u("old.php")}]});
        let p = plan(&e); assert_eq!(p.texts.iter().map(|x| x.0.clone()).collect::<Vec<_>>(), [f("User.php"), f("a.php")], "the file under its present name");
        let a = apply_here(&r, &p, "").unwrap();
        assert_eq!((a.places, a.moved.len(), a.made.len(), a.gone.len()), (2, 1, 1, 1)); assert_eq!(read("Models/Person.php").as_deref(), Some("<?php class Person {}\n")); assert_eq!(read("a.php").as_deref(), Some("<?php new Person;\n")); assert_eq!(read("new.php").as_deref(), Some("<?php\n")); assert!(read("old.php").is_none() && read("User.php").is_none());
        let (moved, left) = undo_here(a.undo.unwrap(), "").unwrap(); assert!(left.is_empty(), "{left:?}"); assert_eq!(moved, [(f("Models/Person.php"), f("User.php"))]);
        assert_eq!((read("User.php").as_deref(), read("a.php").as_deref(), read("old.php").as_deref(), read("new.php")), (Some("<?php class User {}\n"), Some("<?php new User;\n"), Some("x"), None)); assert!(undo_here(a.undo.unwrap(), "").is_err(), "once");
        let _ = std::fs::remove_dir_all(Path::new(&r).parent().unwrap());
    }
    /// "Make this file unless it is there, then change it": the changes come into the file that is there.
    #[test]
    fn a_file_made_unless_it_is_there_is_changed_when_it_is() {
        trash_of_tests(); let r = dir("there"); let f = |n: &str| format!("{r}/{n}"); let u = |n: &str| super::super::lsp::uri_of(&f(n)); let read = |n: &str| std::fs::read_to_string(f(n)).unwrap();
        std::fs::write(f("a.ts"), "let a = 1 + 2;\n").unwrap(); let make = |n: &str| json!({"kind": "create", "uri": u(n), "options": {"ignoreIfExists": true}});
        let e = json!({"documentChanges": [make("a.ts"), {"textDocument": {"uri": u("a.ts"), "version": null}, "edits": [at(0, 8, 13, "x")]}, make("b.ts"), {"textDocument": {"uri": u("b.ts"), "version": null}, "edits": [at(0, 0, 0, "new\n")]}]});
        let p = plan(&e); assert_eq!(p.clone().there(&|p| p.ends_with("a.ts")).texts.len(), 1, "an open file: its editor's");
        let a = apply_here(&r, &p, "").unwrap(); assert_eq!((read("a.ts").as_str(), read("b.ts").as_str(), a.places, a.made), ("let a = x;\n", "new\n", 1, vec![f("b.ts")]));
        undo_here(a.undo.unwrap(), "").unwrap(); assert_eq!(read("a.ts"), "let a = 1 + 2;\n"); assert!(!Path::new(&f("b.ts")).exists());
        let _ = std::fs::remove_dir_all(Path::new(&r).parent().unwrap());
    }
    /// One step that cannot be done: nothing is changed, and it is said. Nothing outside the project is made, moved or deleted.
    #[test]
    fn an_edit_that_cannot_be_done_changes_nothing() {
        trash_of_tests(); let r = dir("none"); let f = |n: &str| format!("{r}/{n}"); let u = |n: &str| super::super::lsp::uri_of(&f(n));
        std::fs::write(f("a.php"), "one\n").unwrap(); std::fs::write(f("b.php"), "two\n").unwrap();
        let e = json!({"documentChanges": [{"textDocument": {"uri": u("a.php")}, "edits": [at(0, 0, 3, "ONE")]}, {"kind": "rename", "oldUri": u("a.php"), "newUri": u("b.php")}]});
        let err = apply_here(&r, &plan(&e), "").unwrap_err(); assert!(err.contains("b.php exists already") && err.contains("nothing was changed"), "{err}"); assert_eq!(std::fs::read_to_string(f("a.php")).unwrap(), "one\n");
        let out = format!("{}/x.php", Path::new(&r).parent().unwrap().display()); std::fs::write(&out, "x").unwrap();
        for e in [json!({"documentChanges": [{"kind": "delete", "uri": super::super::lsp::uri_of(&out)}]}), json!({"documentChanges": [{"kind": "delete", "uri": format!("{}/../x.php", super::super::lsp::uri_of(&r))}]})] { assert!(apply_here(&r, &plan(&e), "").unwrap_err().contains("outside")); } assert!(Path::new(&out).exists());
        let _ = std::fs::remove_dir_all(Path::new(&r).parent().unwrap());
    }
}
