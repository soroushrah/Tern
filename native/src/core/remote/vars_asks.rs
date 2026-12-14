//! What Claude asks a person for (0.8.1), kept on the destination so every device let in shows it and the first
//! answer counts: a **form** for variables (names, kinds, descriptions, where to get them; the values go from the
//! device straight to `vars_set`, never through Claude or the chat), and a **sign-in** (a tool that signs in through
//! a browser: its link, its code, a field to paste back into; see `signin`).
//! File: `agents/asks.json` (no values in it). An ask nobody answered goes after an hour.
use super::host::Inner;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Field { pub name: String, #[serde(default)] pub secret: bool, #[serde(default)] pub desc: String, #[serde(default)] pub help: String, #[serde(default)] pub set: bool }
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Ask {
    pub id: String,
    /// "vars" (a form) or "signin"
    pub kind: String,
    #[serde(default)] pub fields: Vec<Field>,
    /// why Claude asks, in its words (shown as such)
    #[serde(default)] pub why: String,
    /// the project it is for (a project's variables), and who asked through which device
    #[serde(default)] pub root: String,
    #[serde(default)] pub by: String,
    #[serde(default)] pub created: u64,
    /// "open", "done", "dropped"
    pub state: String,
    /// a sign-in: what signs in, its link, its code, its state in words, and whether it waits for a pasted line
    #[serde(default, skip_serializing_if = "String::is_empty")] pub tool: String,
    #[serde(default, skip_serializing_if = "String::is_empty")] pub url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")] pub code: String,
    #[serde(default, skip_serializing_if = "String::is_empty")] pub note: String,
    #[serde(default)] pub paste: bool,
}
const TTL: u64 = 60 * 60 * 1000;
fn now() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0) }
fn path(inner: &Inner) -> std::path::PathBuf { super::serverauto2::agents_dir(inner).join("asks.json") }
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn load(inner: &Inner) -> Vec<Ask> { std::fs::read(path(inner)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
fn save(inner: &Inner, v: &[Ask]) { let p = path(inner); if let Some(d) = p.parent() { let _ = std::fs::create_dir_all(d); } super::auth::write_private(&p, &serde_json::to_string(v).unwrap_or_default()); }
pub fn edit<T>(inner: &Inner, f: impl FnOnce(&mut Vec<Ask>) -> T) -> T {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut v = load(inner); let t = now();
    v.retain(|a| t.saturating_sub(a.created) < TTL && (a.state == "open" || t.saturating_sub(a.created) < 10 * 60 * 1000));
    let r = f(&mut v); save(inner, &v); r
}
/// The open asks (every device shows them).
pub fn list(inner: &Inner) -> Vec<Ask> { edit(inner, |v| v.iter().filter(|a| a.state == "open").cloned().collect()) }
pub fn get(inner: &Inner, id: &str) -> Option<Ask> { edit(inner, |v| v.iter().find(|a| a.id == id).cloned()) }

/// A form for variables: {fields: [{name, secret?, desc, help}], why, root}. Names already set are left out; a name
/// already asked for is not asked twice (that ask is returned).
pub fn ask(inner: &Inner, args: &Value, by: &str) -> Result<Value, String> {
    let agents = super::serverauto2::agents_dir(inner);
    let have = super::vars::all(&agents);
    let root = args["root"].as_str().unwrap_or("").to_string();
    let mut fields: Vec<Field> = vec![];
    for f in args["fields"].as_array().into_iter().flatten().take(12) {
        let name = f["name"].as_str().unwrap_or("").trim().to_uppercase();
        super::vars::name_ok(&name)?;
        if super::vars::find(&have, &root, &name).is_some_and(|v| !v.value.is_empty()) || fields.iter().any(|x| x.name == name) { continue }
        fields.push(Field { secret: f["secret"].as_bool().unwrap_or_else(|| super::vars::looks_secret(&name)), desc: f["desc"].as_str().unwrap_or("").chars().take(200).collect(), help: f["help"].as_str().filter(|h| h.starts_with("https://")).unwrap_or("").chars().take(300).collect(), name, set: false });
    }
    if fields.is_empty() { return Ok(json!({ "state": "done", "note": "Every one of them is set already" })) }
    let why: String = args["why"].as_str().unwrap_or("").chars().take(300).collect();
    Ok(edit(inner, |v| {
        if let Some(a) = v.iter().find(|a| a.state == "open" && a.kind == "vars" && a.fields.iter().map(|f| &f.name).eq(fields.iter().map(|f| &f.name))) { return json!({ "id": a.id, "state": "open" }) }
        let id = format!("ask-{}", crate::core::store::uid());
        v.push(Ask { id: id.clone(), kind: "vars".into(), fields, why, root, by: by.into(), created: now(), state: "open".into(), ..Default::default() });
        json!({ "id": id, "state": "open" })
    }))
}
/// A variable was set: the forms that asked for it know; one with all its fields set is done.
pub fn answered(inner: &Inner, name: &str) {
    edit(inner, |v| for a in v.iter_mut().filter(|a| a.state == "open" && a.kind == "vars") {
        for f in a.fields.iter_mut().filter(|f| f.name == name) { f.set = true; }
        if a.fields.iter().all(|f| f.set) { a.state = "done".into(); }
    });
}
pub fn drop(inner: &Inner, id: &str) { edit(inner, |v| for a in v.iter_mut().filter(|a| a.id == id && a.state == "open") { a.state = "dropped".into(); }); }
/// For Claude: done, dropped (the person said Not now), or still open — with which names are set.
pub fn state(inner: &Inner, id: &str) -> Value {
    match get(inner, id) {
        Some(a) => json!({ "state": a.state, "set": a.fields.iter().filter(|f| f.set).map(|f| f.name.clone()).collect::<Vec<_>>(), "missing": a.fields.iter().filter(|f| !f.set).map(|f| f.name.clone()).collect::<Vec<_>>(), "note": a.note, "url": a.url, "code": a.code }),
        None => json!({ "state": "gone" }),
    }
}
