//! A project's own Run tasks, kept with the project in `.tern/tasks.json` (share it in git): added and edited in Run
//! (Add Task…, the pencil), or by hand:
//!
//! ```json
//! { "tasks": [
//!   { "name": "serve", "command": "npm start -- --port 8080",
//!     "folder": "web", "env": { "MODE": "dev" }, "first": ["build"], "keepsRunning": true }
//! ] }
//! ```
//!
//! Only `name` and `command` are needed. `folder` is inside the project, `first` are tasks to run before it (its own,
//! or any other in Run), `keepsRunning` says it does not end by itself (a server, a watcher). `${projectFolder}` is the
//! project's folder; a `${name}` nobody knows stops the task (core/taskvars.rs). Comments are allowed, and an edit in
//! Run leaves them.
//!
//! Tasks a project already has for another editor (`.vscode/tasks.json`) are listed and run too, but that file is only
//! read: editing one of them in Run saves it to `.tern/tasks.json`, which comes first on the same name (`replaces`: the
//! name it had there, when it got another one). While `.tern/tasks.json` does not read, a task it names is not run from
//! anywhere else.
use crate::core::jsonlist;
use crate::core::taskvars::{quote as q, refusal, Vars};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;

pub const FILE: &str = ".tern/tasks.json";
const OTHER: &str = ".vscode/tasks.json";
/// The files Run's tasks are read from, and their folders (what a kept list of them is stamped with).
pub const READ: [&str; 4] = [".tern", FILE, ".vscode", OTHER];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub name: String, pub command: String,
    /// Inside the project ("" the project's own).
    #[serde(default)] pub folder: String,
    #[serde(default)] pub env: Vec<(String, String)>, #[serde(default)] pub first: Vec<String>, #[serde(default)] pub keeps_running: bool,
    /// From `.tern/tasks.json` (else from the other editor's file).
    #[serde(default)] pub own: bool,
    /// The names of the other editor's tasks this one stands for.
    #[serde(default)] pub replaces: Vec<String>,
}

fn text(root: &str, file: &str) -> Option<String> { std::fs::read_to_string(format!("{}/{file}", root.trim_end_matches('/'))).ok() }
fn words(v: &Value) -> Vec<String> { match v { Value::String(s) => vec![s.clone()], Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(), _ => vec![] } }
fn env_of(v: &Value) -> Vec<(String, String)> { v.as_object().into_iter().flatten().filter(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).filter_map(|(k, v)| match v { Value::String(s) => Some((k.clone(), s.clone())), Value::Number(_) | Value::Bool(_) => Some((k.clone(), v.to_string())), _ => None }).collect() }

/// The project's own tasks, and what is wrong with the file, if anything.
fn own(root: &str) -> (Vec<Task>, Option<String>) {
    let Some(t) = text(root, FILE) else { return (vec![], None) };
    let v = match jsonlist::read(&t, FILE) { Ok(v) => v, Err(e) => return (vec![], Some(e)) };
    (v["tasks"].as_array().into_iter().flatten().filter_map(|x| Some(Task {
        name: x["name"].as_str().filter(|n| !n.trim().is_empty())?.to_string(), command: x["command"].as_str().unwrap_or("").to_string(), folder: x["folder"].as_str().unwrap_or("").to_string(),
        env: env_of(&x["env"]), first: words(&x["first"]), keeps_running: x["keepsRunning"] == true, own: true, replaces: words(&x["replaces"]),
    })).collect(), None)
}
/// The tasks of the other editor's file: shell and process tasks (`command` and `args`), npm tasks (`script`),
/// `options.cwd` and `options.env`, `dependsOn` and `isBackground`, as tasks of Tern's own form.
fn others(root: &str) -> Vec<Task> {
    let Some(v) = text(root, OTHER).and_then(|t| jsonlist::read(&t, OTHER).ok()) else { return vec![] };
    let base = root.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string();
    let sub = |s: &str| s.replace("${workspaceFolder}", "${projectFolder}").replace("${workspaceRoot}", "${projectFolder}").replace("${workspaceFolderBasename}", &base);
    v["tasks"].as_array().into_iter().flatten().filter_map(|x| {
        let name = x["label"].as_str().map(str::to_string).or_else(|| x["script"].as_str().map(|s| format!("npm: {s}"))).filter(|n| !n.is_empty())?;
        let command = if x["type"] == "npm" { x["script"].as_str().map(|s| format!("npm run {}", q(s))).unwrap_or_default() } else {
            let args: Vec<String> = x["args"].as_array().into_iter().flatten().filter_map(|a| a.as_str().or_else(|| a["value"].as_str())).map(|a| q(&sub(a))).collect();
            match x["command"].as_str() { Some(c) if args.is_empty() => sub(c), Some(c) => format!("{} {}", sub(c), args.join(" ")), None => String::new() }
        };
        let cwd = sub(x["options"]["cwd"].as_str().unwrap_or(""));
        let folder = match cwd.strip_prefix("${projectFolder}") { Some(r) if r.is_empty() || r.starts_with('/') => r.trim_matches('/').to_string(), _ => cwd };
        let env = env_of(&x["options"]["env"]).into_iter().map(|(k, v)| (k, sub(&v))).collect();
        Some(Task { name, command, folder, env, first: words(&x["dependsOn"]), keeps_running: x["isBackground"] == true, own: false, replaces: vec![] })
    }).collect()
}
impl Task { /// Whether this one is meant by a name (its own, or the one it had in the other editor's file).
    fn is(&self, name: &str) -> bool { self.name == name || self.replaces.iter().any(|r| r == name) } }
/// The task a name means: the one called so, else the one that had the name before.
fn named<'a>(all: impl Iterator<Item = &'a Task> + Clone, name: &str) -> Option<&'a Task> { all.clone().find(|t| t.name == name).or_else(|| { let mut all = all; all.find(|t| t.is(name)) }) }
/// The tasks of the project: its own, then the other editor's it has none for.
pub fn list(root: &str) -> Vec<Task> {
    let mut v = own(root).0;
    for t in others(root) { if !v.iter().any(|x| x.is(&t.name)) { v.push(t); } }
    v
}
/// What is wrong with `.tern/tasks.json`, if anything.
pub fn trouble(root: &str) -> Option<String> { own(root).1 }
/// Why a task found elsewhere under this name is not run: `.tern/tasks.json`, which comes first, does not read and
/// names it (or may: written with `\u…`).
fn hidden(root: &str, name: &str) -> Option<String> {
    let bad = trouble(root)?; let t = text(root, FILE).unwrap_or_default();
    (t.contains(&json!(name).to_string()) || t.contains("\\u")).then_some(bad)
}
/// A task by a name (`first`, a debug configuration's preLaunchTask), when the project's files decide it: its command,
/// or a refusal. None: they have no such task, and nothing against one from elsewhere.
pub fn by_name(root: &str, name: &str, found: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    if let Some(bad) = hidden(root, name) { return Some(refusal(&bad)) }
    let v = lines(root, found); let t = named(v.iter().map(|x| &x.0), name)?;
    v.iter().find(|x| std::ptr::eq(&x.0, t)).map(|x| x.1.clone())
}

/// A task as one command line, for the project's folder: the tasks it wants first, then its folder, environment and
/// command. `found`: any other task of Run by its name. A task that waits for itself is left out where it comes round.
/// Err: why it cannot be run.
fn line(root: &str, t: &Task, all: &[Task], found: &dyn Fn(&str) -> Option<String>, on: &mut Vec<String>) -> Result<Option<String>, String> {
    let root = root.trim_end_matches('/');
    if on.contains(&t.name) || on.len() > 8 { return Ok(None) }
    on.push(t.name.clone());
    let mut parts: Vec<String> = vec![];
    for n in &t.first {
        if let Some(bad) = hidden(root, n) { return Err(bad) }
        match named(all.iter(), n) {
            // (one that goes to a folder of its own does so in a shell of its own: the next starts where it should)
            Some(x) => if let Some(l) = line(root, x, all, found, on)? { parts.push(if l.contains("cd ") && !l.starts_with('(') { format!("({l})") } else { l }) },
            None => parts.extend(found(n)),
        }
    }
    on.pop();
    if !t.command.trim().is_empty() {
        let vars = Vars { root, set: t.env.iter().map(|x| x.0.as_str()).collect() };
        let say = |e: String| format!("\"{}\": {e}", t.name);
        let cmd = vars.command(&t.command).map_err(say)?;
        // (a value may use the ones before it)
        let (mut env, mut had): (Vec<String>, HashSet<String>) = (vec![], HashSet::new());
        for (k, v) in &t.env { env.push(format!("{k}={}", Vars { root, set: HashSet::new() }.one(v, "", &had).map_err(say)?)); had.insert(k.clone()); }
        let folder = if t.folder.is_empty() || t.folder == "." { String::new() } else { vars.one(&t.folder, &format!("{root}/"), &HashSet::new()).map_err(say)? };
        let folder = if folder == root { String::new() } else { folder };
        // one program, with its environment before it; or a script, which gets a shell of its own (what is before or behind it
        // counts for all of it, whatever it ends with: a note, a here-document)
        let script = cmd.replace("&&", "").contains(['&', '|', ';', '\n', '`', '#']);
        let uses = !env.is_empty() && (script || cmd.contains("&&") || format!("{cmd}{}{folder}", env.join("")).contains(['$', '(']));
        if uses || script && (!folder.is_empty() || !parts.is_empty() || !on.is_empty()) {
            let sets = if env.iter().any(|e| e.contains('$')) { env.iter().map(|e| format!("export {e}; ")).collect() } else if env.is_empty() { String::new() } else { format!("export {}; ", env.join(" ")) };
            parts.push(format!("({sets}{}{cmd}\n)", if folder.is_empty() { String::new() } else { format!("cd {folder} || exit 1; ") }));
        } else {
            if !folder.is_empty() { parts.push(format!("cd {folder}")); }
            parts.push(if env.is_empty() { cmd } else { format!("{} {cmd}", env.join(" ")) });
        }
    }
    Ok((!parts.is_empty()).then(|| parts.join(" && ")))
}
/// The tasks as Run lists them: (the task, its command line). One that cannot be run has a refusal, which says why.
pub fn lines(root: &str, found: &dyn Fn(&str) -> Option<String>) -> Vec<(Task, String)> {
    let all = list(root);
    all.iter().filter_map(|t| {
        let l = match hidden(root, &t.name) { Some(bad) => Err(bad), None => line(root, t, &all, found, &mut vec![]) };
        match l { Ok(l) => l.map(|l| (t.clone(), l)), Err(why) => Some((t.clone(), refusal(&why))) }
    }).collect()
}
/// Whether a task is one that keeps running (a server, a watcher).
pub fn keeps_running(root: &str, name: &str) -> bool { named(list(root).iter(), name).is_some_and(|t| t.keeps_running) }

/// Add Task… and the pencil: a task saved to `.tern/tasks.json`. `was`: the name of the task edited (None: a new one).
/// One of the other editor's file becomes the project's own, with everything it had; that file stays as it is.
pub fn save(root: &str, was: Option<&str>, name: &str, command: &str) -> Result<(), String> {
    let (name, command) = (name.trim(), command.trim());
    if name.is_empty() { return Err("A task needs a name".into()) }
    let path = format!("{}/{FILE}", root.trim_end_matches('/'));
    let old = match std::fs::read_to_string(&path) { Ok(t) => Some(t), Err(e) if e.kind() == std::io::ErrorKind::NotFound => None, Err(e) => return Err(format!("{FILE}: {e}")) };
    if let Some(e) = trouble(root) { return Err(e) }
    let own = own(root).0; let mine = was.and_then(|w| own.iter().find(|t| t.name == w));
    if own.iter().any(|t| t.name == name) && mine.is_none_or(|t| t.name != name) { return Err(format!("There is already a task called \"{name}\"")) }
    let from = mine.cloned().or_else(|| was.and_then(|w| others(root).into_iter().find(|t| t.name == w)));
    if was.is_some() && from.is_none() { return Err(format!("There is no task called \"{}\" any more", was.unwrap_or(""))) }
    // one that had the name of the other editor's task goes on standing for it under its new name
    let replaces = match was { Some(w) if w != name && others(root).iter().any(|t| t.name == w) => { let mut r = from.as_ref().map(|t| t.replaces.clone()).unwrap_or_default(); if !r.iter().any(|x| x == w) { r.push(w.to_string()); } Some(r) } _ => None };
    if command.is_empty() && from.as_ref().is_none_or(|t| t.first.is_empty()) { return Err("A task needs a command".into()) }
    let new = match (mine, &old) {
        (Some(t), Some(text)) => {
            let mut f = vec![("name", json!(name))]; if t.command != command { f.push(("command", json!(command))); } if let Some(r) = &replaces { f.push(("replaces", json!(r))); }
            jsonlist::set(text, FILE, "tasks", &t.name, &f)?
        }
        _ => {
            let mut item = json!({"name": name, "command": command});
            if let Some(t) = from {
                if !t.folder.is_empty() { item["folder"] = json!(t.folder); }
                if !t.env.is_empty() { item["env"] = Value::Object(t.env.into_iter().map(|(k, v)| (k, json!(v))).collect()); }
                if !t.first.is_empty() { item["first"] = json!(t.first); }
                if t.keeps_running { item["keepsRunning"] = json!(true); }
                if let Some(r) = &replaces { item["replaces"] = json!(r); }
            }
            jsonlist::add(old.as_deref(), FILE, "tasks", &item)?
        }
    };
    crate::core::fsx::write_own(root, FILE, &new)
}
/// A task of the project's own taken out of `.tern/tasks.json`.
pub fn remove(root: &str, name: &str) -> Result<(), String> {
    let path = format!("{}/{FILE}", root.trim_end_matches('/'));
    let old = std::fs::read_to_string(&path).map_err(|e| format!("{FILE}: {e}"))?;
    let new = jsonlist::take(&old, FILE, "tasks", name)?;
    if new == old { return Ok(()) }
    crate::core::fsx::write_own(root, FILE, &new)
}

/// The file's text now, and put back (Undo of a delete): only while it still is what the delete left.
fn put_back(root: &str, left: &str, old: &str) -> Result<(), String> {
    if text(root, FILE).as_deref() != Some(left) { return Err(format!("{FILE} changed since: not put back")) }
    crate::core::fsx::write_own(root, FILE, old)
}

pub const HOST_CALLS: &[&str] = &["project_tasks"];
/// One action on a project's tasks, on the machine that has the project.
pub fn host_call(a: &Value) -> Result<Value, String> {
    let s = |k: &str| a[k].as_str().unwrap_or(""); let root = s("root");
    match s("op") {
        "get" => list(root).into_iter().find(|t| t.name == s("name")).map(|t| json!(t)).ok_or_else(|| trouble(root).unwrap_or_else(|| format!("There is no task called \"{}\" any more", s("name")))),
        "save" => save(root, a["was"].as_str(), s("name"), s("command")).map(|_| Value::Null),
        // (the text before and after it, for Undo)
        "remove" => { let old = text(root, FILE).unwrap_or_default(); remove(root, s("name")).map(|_| json!([old, text(root, FILE).unwrap_or_default()])) }
        "put_back" => put_back(root, s("left"), s("old")).map(|_| Value::Null),
        "trouble" => Ok(json!(trouble(root))),
        o => Err(format!("Tern on the other machine does not know \"project_tasks {o}\" (update both to the same version)")),
    }
}
/// The same where the project is (waits: not on the window's thread).
pub fn call(root: &str, op: &str, mut args: Value) -> Result<Value, String> {
    args["op"] = json!(op); args["root"] = json!(root);
    if crate::core::remote::is_remote(root) { return crate::core::remote::call(root, "project_tasks", args) }
    host_call(&args)
}

#[cfg(test)]
mod tests {
    use super::*;
    const THEIRS: &str = r#"{
  // ours
  "version": "2.0.0",
  "tasks": [
    { "label": "build", "type": "shell", "command": "cargo", "args": ["build", "--release"], },
    { "label": "serve", "type": "process", "command": "${workspaceFolder}/bin/serve", "args": ["--port", "8080", "two words"], "options": { "cwd": "${workspaceFolder}/web", "env": { "MODE": "dev" } }, "dependsOn": "build", "isBackground": true },
    { "type": "npm", "script": "lint" },
  ]
}"#;
    fn project(name: &str) -> String { let d = std::env::temp_dir().join(format!("tern-projtasks-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(d.join(".vscode")).unwrap(); std::fs::write(d.join(OTHER), THEIRS).unwrap(); d.to_string_lossy().to_string() }
    fn cmd(root: &str, name: &str) -> String { lines(root, &|_| None).into_iter().find(|(t, _)| t.name == name).map(|x| x.1).unwrap_or_default() }

    /// Tasks a project already has for another editor are listed and run: comments, shell and process tasks with args
    /// (quoted), npm tasks, folder and environment, the ones wanted first.
    #[test]
    fn another_editors_tasks_are_listed_and_run() {
        let r = project("theirs"); let v = lines(&r, &|_| None);
        assert_eq!(v.iter().map(|(t, c)| (t.name.as_str(), t.own, c.clone())).collect::<Vec<_>>(), vec![
            ("build", false, "cargo build --release".to_string()),
            ("serve", false, format!("cargo build --release && cd {r}/web && MODE=dev {r}/bin/serve --port 8080 'two words'")),
            ("npm: lint", false, "npm run lint".to_string())]);
        assert!(keeps_running(&r, "serve") && !keeps_running(&r, "build"));
        let _ = std::fs::remove_dir_all(&r);
    }
    /// A project's own tasks: the documented form, `first` with any task of Run, a folder of one task not carried into
    /// the next, and two that wait for each other.
    #[test]
    fn a_projects_own_tasks_are_read() {
        let r = project("own"); std::fs::create_dir_all(format!("{r}/.tern")).unwrap();
        std::fs::write(format!("{r}/{FILE}"), r#"{ "tasks": [ // ours
            {"name": "gen", "command": "make gen", "folder": "api"},
            {"name": "serve", "command": "./serve ${projectFolder}/data", "env": {"A": "x y"}, "first": ["gen", "lint", "nothing"], "keepsRunning": true},
            {"name": "all", "first": ["gen", "build"]},
            {"name": "a", "command": "one", "first": "b"}, {"name": "b", "command": "two", "first": ["a"]},
            {"name": "", "command": "no name"}, {"name": "empty"},
        ] }"#).unwrap();
        let v = lines(&r, &|n| (n == "lint").then(|| "npm run lint".into())); let c = |n: &str| v.iter().find(|x| x.0.name == n).map(|x| x.1.clone());
        assert_eq!(c("serve").unwrap(), format!("(cd {r}/api && make gen) && npm run lint && A='x y' ./serve {r}/data"), "its own serve, not the other file's");
        assert_eq!(c("all").unwrap(), format!("(cd {r}/api && make gen) && cargo build --release"));
        assert_eq!((c("a").unwrap().as_str(), c("b").unwrap().as_str()), ("two && one", "one && two"));
        assert!(c("empty").is_none() && keeps_running(&r, "serve") && v.iter().filter(|x| x.0.name == "serve").count() == 1);
        std::fs::write(format!("{r}/{FILE}"), "{ \"tasks\": [").unwrap();
        assert!(trouble(&r).unwrap().contains(FILE) && save(&r, None, "x", "y").is_err(), "a file that does not read is said and never written");
        assert_eq!(std::fs::read_to_string(format!("{r}/{FILE}")).unwrap(), "{ \"tasks\": [");
        let _ = std::fs::remove_dir_all(&r);
    }
    /// (0.18.1) `${workspaceFolder}` is what the manual taught before: in `.tern/tasks.json` it was empty in the shell.
    #[test]
    fn a_name_in_a_command_is_known_or_the_task_is_not_run() {
        use crate::core::taskvars::refused;
        let r = project("vars"); std::fs::create_dir_all(format!("{r}/.tern")).unwrap();
        std::fs::write(format!("{r}/{FILE}"), r#"{ "tasks": [
            {"name": "clean", "command": "rm -rf ${workspaceFolder}/dist"}, {"name": "typo", "command": "rm -rf ${workspaceFoldr}/dist"},
            {"name": "after", "command": "echo x", "first": ["typo"]}, {"name": "home", "command": "ls ${HOME}"},
            {"name": "env", "command": "echo ${port}", "env": {"port": 8080, "FAST": true, "N": null}},
            {"name": "bad env", "command": "x", "env": {"A": "${nope}"}}, {"name": "bad folder", "command": "x", "folder": "${nope}"},
        ] }"#).unwrap();
        assert_eq!(cmd(&r, "clean"), format!("rm -rf {r}/dist")); assert_eq!(cmd(&r, "home"), "ls ${HOME}");
        for n in ["typo", "after", "bad env", "bad folder"] { let why = refused(&cmd(&r, n)).unwrap_or_else(|| panic!("{n} would run: {}", cmd(&r, n))); assert!(why.contains(if n.starts_with("bad") { "${nope}" } else { "${workspaceFoldr}" }), "{why}"); }
        // numbers and true / false are values too; `env` is there for the command's own `${port}`
        assert_eq!(cmd(&r, "env"), "(export port=8080 FAST=true; echo ${port}\n)");
        assert_eq!(std::process::Command::new("/bin/sh").args(["-c", &cmd(&r, "env")]).output().unwrap().stdout, b"8080\n");
        let _ = std::fs::remove_dir_all(&r);
    }
    /// (0.18.1, review) Whatever a task's command ends with, its environment, folder and the tasks around it hold: run with a
    /// real shell. A default works in a value and a folder as in a command.
    #[test]
    fn a_script_runs_whole_with_its_folder_environment_and_neighbours() {
        let r = project("scripts"); std::fs::create_dir_all(format!("{r}/.tern")).unwrap(); std::fs::create_dir_all(format!("{r}/web")).unwrap();
        std::fs::write(format!("{r}/{FILE}"), r##"{ "tasks": [
            {"name": "doc", "command": "cat <<EOF\nport ${PORT}\nEOF", "env": {"PORT": "${port_of_x:-80}", "URL": "http://x:${PORT}"}},
            {"name": "url", "command": "echo $URL", "env": {"PORT": 81, "URL": "http://x:${PORT}"}}, {"name": "where", "command": "basename $PWD", "folder": "${folder_of_x:-web}"},
            {"name": "note", "command": "echo one # a note", "folder": "web"}, {"name": "both", "command": "echo two; echo three", "first": ["note", "doc"]},
            {"name": "fails", "command": "false"}, {"name": "not after", "command": "echo a; echo b", "first": ["fails"]}, {"name": "nowhere", "command": "echo a; echo b", "folder": "gone"}, {"name": "nested", "command": "x=1; echo ${x}", "first": ["both"], "env": {"A": "b"}},
        ] }"##).unwrap();
        for sh in ["/bin/sh", "/bin/bash", "/bin/zsh"] { if !std::path::Path::new(sh).exists() { continue }
            let run = |n: &str| { let c = cmd(&r, n); let o = std::process::Command::new(sh).args(["-c", &c]).current_dir(&r).output().unwrap(); assert!(!String::from_utf8_lossy(&o.stderr).contains("syntax"), "{sh} {c}"); String::from_utf8_lossy(&o.stdout).replace('\n', " ") };
            assert_eq!([run("doc"), run("url"), run("where"), run("both"), run("nested")], ["port 80 ", "http://x:81 ", "web ", "one port 80 two three ", "one port 80 two three 1 "], "{sh}");
            assert_eq!([run("not after"), run("nowhere")], ["", ""], "{sh}: nothing of it runs when what it needs failed");
        }
        let _ = std::fs::remove_dir_all(&r);
    }
    /// (0.18.1) While `.tern/tasks.json` does not read, the other file's task of the same name is not run instead.
    #[test]
    fn a_broken_file_never_hides_which_task_runs() {
        use crate::core::{taskvars::refused, tasks::resolve_task};
        let r = project("broken"); std::fs::create_dir_all(format!("{r}/.tern")).unwrap(); std::fs::write(format!("{r}/package.json"), r#"{"scripts": {"dev": "x", "e2e": "y"}}"#).unwrap();
        std::fs::write(format!("{r}/{FILE}"), r#"{ "tasks": [ {"name": "serve", "command": "./ours"}, {"name": "dev" "command": "z"} ] }"#).unwrap();
        for c in [cmd(&r, "serve"), resolve_task(&r, "serve").unwrap(), resolve_task(&r, "dev").unwrap(), resolve_task(&r, "gone").unwrap()] { assert!(refused(&c).unwrap().contains(FILE), "{c}"); }
        assert_eq!((cmd(&r, "build").as_str(), resolve_task(&r, "e2e").unwrap().as_str()), ("cargo build --release", "npm run e2e"), "others go on");
        std::fs::remove_file(format!("{r}/{FILE}")).unwrap(); assert!(resolve_task(&r, "gone").is_none() && refused(&resolve_task(&r, "serve").unwrap()).is_none());
        let _ = std::fs::remove_dir_all(&r);
    }
    /// (0.18.1) The other file's task under a new name is listed once, and what names the old one runs the new one.
    #[test]
    fn a_renamed_task_replaces_the_one_it_was() {
        let r = project("rename"); let names = || list(&r).into_iter().map(|t| t.name).collect::<Vec<_>>();
        save(&r, Some("serve"), "web", "./web").unwrap();
        assert_eq!(names(), ["web", "build", "npm: lint"]);
        assert!(crate::core::tasks::resolve_task(&r, "serve").unwrap().ends_with("./web") && keeps_running(&r, "serve"));
        // a new task takes the old name back: it is the one the name means, before one that only had it
        save(&r, None, "serve", "./new").unwrap(); assert_eq!(names(), ["web", "serve", "build", "npm: lint"]);
        assert!(crate::core::tasks::resolve_task(&r, "serve").unwrap().ends_with("./new") && !keeps_running(&r, "serve")); save(&r, None, "then", "x").unwrap(); let f = text(&r, FILE).unwrap(); let v = jsonlist::set(&f, FILE, "tasks", "then", &[("first", json!(["serve"]))]).unwrap(); std::fs::write(format!("{r}/{FILE}"), v).unwrap();
        assert_eq!(cmd(&r, "then"), "./new && x"); remove(&r, "then").unwrap(); remove(&r, "serve").unwrap();
        // edited first, renamed later, and once more
        save(&r, Some("build"), "build", "make").unwrap(); save(&r, Some("build"), "make it", "make").unwrap(); save(&r, Some("make it"), "all", "make").unwrap();
        assert_eq!(names(), ["web", "all", "npm: lint"]); assert_eq!(cmd(&r, "web"), format!("make && cd {r}/web && MODE=dev ./web"), "wanted first by its old name");
        remove(&r, "web").unwrap(); assert_eq!(names(), ["all", "serve", "npm: lint"], "deleted: the other file's one is there again");
        let _ = std::fs::remove_dir_all(&r);
    }
    #[test]
    fn a_deleted_task_comes_back() {
        let r = project("undo"); save(&r, None, "a", "one").unwrap(); save(&r, None, "b", "two").unwrap(); let was = text(&r, FILE);
        let v = host_call(&json!({"op": "remove", "root": r, "name": "a"})).unwrap(); assert_eq!(cmd(&r, "a"), "");
        let back = json!({"op": "put_back", "root": r, "old": v[0], "left": v[1]});
        host_call(&back).unwrap(); assert_eq!(text(&r, FILE), was);
        assert!(host_call(&back).unwrap_err().contains("changed since"), "never over a newer text");
        let _ = std::fs::remove_dir_all(&r);
    }
    /// Add, edit and delete write `.tern/tasks.json` and nothing else; one edited from the other file keeps all it had.
    #[test]
    fn tasks_are_saved_to_terns_own_folder_only() {
        let r = project("save");
        save(&r, None, " hello ", "echo hi").unwrap();
        save(&r, Some("serve"), "serve", "./serve --port 9000").unwrap();
        assert_eq!(cmd(&r, "hello"), "echo hi");
        assert_eq!(cmd(&r, "serve"), format!("cargo build --release && cd {r}/web && MODE=dev ./serve --port 9000"));
        assert!(keeps_running(&r, "serve"));
        assert_eq!(save(&r, None, "hello", "x").unwrap_err(), "There is already a task called \"hello\"");
        assert!(save(&r, Some("serve"), "hello", "x").is_err() && save(&r, None, "", "x").is_err() && save(&r, None, "x", " ").is_err() && save(&r, Some("gone"), "x", "y").is_err());
        save(&r, Some("hello"), "bye", "echo bye").unwrap();
        assert_eq!((cmd(&r, "hello").as_str(), cmd(&r, "bye").as_str()), ("", "echo bye"));
        remove(&r, "serve").unwrap();
        assert!(cmd(&r, "serve").contains("--port 8080"), "the other file's one is listed again");
        assert_eq!(std::fs::read_to_string(format!("{r}/{OTHER}")).unwrap(), THEIRS, "the other editor's file is never changed");
        assert_eq!(std::fs::read_dir(format!("{r}/.vscode")).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&r);
    }
}
