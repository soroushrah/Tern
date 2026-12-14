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
    /// an approval: what a Yes does ({kind: "hosts", names, host, root} or {kind: "signin", cmd, tool, why}); after
    /// it, `next` names what came of it (the sign-in's own ask)
    #[serde(default, skip_serializing_if = "Value::is_null")] pub action: Value,
    #[serde(default, skip_serializing_if = "String::is_empty")] pub next: String,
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
        // a name that looks like a secret's is asked for as one, whatever Claude said
        fields.push(Field { secret: f["secret"].as_bool().unwrap_or(true) || super::vars::looks_secret(&name), desc: f["desc"].as_str().unwrap_or("").chars().take(200).collect(), help: f["help"].as_str().filter(|h| h.starts_with("https://")).unwrap_or("").chars().take(300).collect(), name, set: false });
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
        // (never the sign-in's code, link or screen: those are the person's)
        Some(a) => json!({ "state": a.state, "kind": a.kind, "set": a.fields.iter().filter(|f| f.set).map(|f| f.name.clone()).collect::<Vec<_>>(), "missing": a.fields.iter().filter(|f| !f.set).map(|f| f.name.clone()).collect::<Vec<_>>(), "next": a.next }),
        None => json!({ "state": "gone" }),
    }
}

/// An approval only the person gives (shown on every owner's device): returns its id.
pub fn approval(inner: &Inner, title: &str, text: &str, action: Value, by: &str) -> String {
    let id = format!("ask-{}", crate::core::store::uid());
    edit(inner, |v| v.push(Ask { id: id.clone(), kind: "approve".into(), tool: title.chars().take(120).collect(), note: text.chars().take(600).collect(), action, by: by.into(), created: now(), state: "open".into(), ..Default::default() }));
    id
}
/// The person's answer to an approval: Yes does what it says (the hosts a secret may go to; the sign-in starts).
pub fn answer(inner: &std::sync::Arc<Inner>, id: &str, yes: bool, by: &str) -> Result<Value, String> {
    let a = get(inner, id).filter(|a| a.kind == "approve" && a.state == "open").ok_or("That question is answered already")?;
    if !yes { edit(inner, |v| for x in v.iter_mut().filter(|x| x.id == id) { x.state = "dropped".into(); }); return Ok(json!({ "state": "dropped" })) }
    let agents = super::serverauto2::agents_dir(inner);
    let mut next = String::new();
    match a.action["kind"].as_str().unwrap_or("") {
        "hosts" => {
            let host = a.action["host"].as_str().unwrap_or("").to_string();
            let root = a.action["root"].as_str().unwrap_or("");
            let all = super::vars::all(&agents);
            for n in a.action["names"].as_array().into_iter().flatten().filter_map(|x| x.as_str()) {
                // the very variable the call uses (a project's own, or the machine's)
                if let Some(v) = super::vars::find(&all, root, n) { let mut hs = v.hosts.clone(); if !hs.contains(&host) { hs.push(host.clone()); } super::vars::describe(&agents, &v.name, &v.scope, None, None, Some(hs), by)?; }
            }
        }
        "signin" => {
            let cmd: Vec<String> = a.action["cmd"].as_array().map(|x| x.iter().filter_map(|y| y.as_str().map(String::from)).collect()).unwrap_or_default();
            next = super::signin::start(inner, cmd, a.action["tool"].as_str().unwrap_or(""), a.action["why"].as_str().unwrap_or(""), by)?;
        }
        k => return Err(format!("Not an approval: {k}")),
    }
    let n2 = next.clone();
    edit(inner, |v| for x in v.iter_mut().filter(|x| x.id == id) { x.state = "done".into(); x.next = n2.clone(); });
    Ok(json!({ "state": "done", "next": next }))
}
