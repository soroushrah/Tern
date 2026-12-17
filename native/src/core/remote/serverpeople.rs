//! (0.11.0) People on a Tern Server: devices belong to a person; the owner names them, sets roles, suspends, removes
//! (undone within 20 days, their work given to someone or turned off) and ends access on a date. Plus the activity
//! log: who did what, when; never what was written.
use super::auth::{now_ms, HostCfg};
use super::host::{self, Inner};
use serde_json::{json, Value};
use std::sync::Arc;

/// `team` (anyone: the people and their roles; the owner also sees devices, settings and removals) and `team_set`
/// (the owner only).
pub fn call(inner: &Arc<Inner>, guest: &str, f: &str, args: &Value) -> Result<Value, String> {
    let owner = host::is_owner(inner, guest);
    if f == "team" {
        if args["op"] == "activity" { if !owner { return Err("Only the server's owner reads the activity".into()) } return Ok(json!(activity(inner, args["person"].as_str().unwrap_or(""), args["limit"].as_u64().unwrap_or(300) as usize))) }
        return Ok(state(inner, guest, owner))
    }
    if !owner { return Err("Only the server's owner changes people and the team's settings".into()) }
    let s = |k: &str| args[k].as_str().unwrap_or("").to_string();
    let op = s("op");
    let what = match op.as_str() {
        "person" => { let (d, n) = (s("device"), s("name")); let mut r = Ok(()); host::edit_cfg(inner, |c| r = c.set_person(&d, &n)); r?; format!("named device {} as {n}", short(&d)) }
        "role" => { let (p, ro) = (s("person"), s("role")); let mut r = Ok(()); host::edit_cfg(inner, |c| r = c.set_role(&p, &ro)); r?; format!("made {p} {ro}") }
        "suspend" => { let (p, on) = (s("person"), args["on"].as_bool().unwrap_or(true)); suspend(inner, &p, on)?; format!("{} {p}", if on { "suspended" } else { "resumed" }) }
        "ends" => { let (d, at) = (s("device"), args["at_ms"].as_u64().unwrap_or(0)); let mut r = Ok(()); host::edit_cfg(inner, |c| r = c.set_ends(&d, at)); r?; if at == 0 { format!("access of {} ends never", short(&d)) } else { format!("access of {} ends {}", short(&d), crate::core::codespaces::clock(at)) } }
        "preview" => return Ok(preview(inner, &s("person"))),
        // a pairing string for a new person's device (valid 10 minutes, one device): shown once to the owner
        "pair" => { let p = s("person"); if p.trim().is_empty() { return Err("A name is needed".into()) } let ps = crate::core::server::pairing_for(host::dir_of(inner), &host::my_id(inner), &p); log(inner, guest, "team", &format!("made a pairing code for {}", p.trim())); return Ok(json!({ "pairing": ps })) }
        "remove" => { let (p, to) = (s("person"), s("give_to")); remove(inner, &p, &to)?; if to.is_empty() { format!("removed {p}") } else { format!("removed {p}, their work given to {to}") } }
        "undo" => { let p = s("person"); let mut r = Err(String::new()); host::edit_cfg(inner, |c| r = c.undo_remove(&p, now_ms()).map(|_| ())); r?; format!("brought {p} back") }
        "settings" => { let t: super::auth::TeamCfg = serde_json::from_value(args["team"].clone()).map_err(|e| format!("Not the team's settings: {e}"))?; host::edit_cfg(inner, |c| c.team = t); "changed the team's settings".into() }
        o => return Err(host::unknown_text(o)),
    };
    log(inner, guest, "team", &what);
    Ok(state(inner, guest, true))
}
fn short(id: &str) -> String { id.chars().take(8).collect() }

/// The Team page's data.
fn state(inner: &Inner, guest: &str, owner: bool) -> Value {
    let c = host::cfg_now(inner);
    let now = now_ms();
    let people: Vec<Value> = c.people().into_iter().map(|(p, role)| {
        let devs: Vec<&super::auth::Trusted> = c.trusted.iter().filter(|t| t.who() == p).collect();
        let ids: Vec<String> = devs.iter().map(|t| t.id.clone()).collect();
        let running = host::sessions_by(inner, &ids).iter().filter(|x| x.1).count();
        let mut j = json!({ "person": p, "role": role, "suspended": devs.iter().all(|t| !t.active(now)), "me": ids.iter().any(|d| d == guest), "running": running });
        if owner { j["devices"] = json!(devs.iter().map(|t| json!({ "id": t.id, "name": t.name, "last_ms": t.last_ms, "ends_ms": t.ends_ms, "connected": host::connected(inner, &t.id), "ends_soon": t.ends_ms != 0 && t.ends_ms > now && t.ends_ms - now < 86_400_000 })).collect::<Vec<_>>());
            j["spent_cents"] = host::company_spend_cents(inner, &p).into(); }
        j
    }).collect();
    let mut v = json!({ "people": people, "owner": owner, "me": c.person_of(guest) });
    if owner {
        v["team"] = serde_json::to_value(&c.team).unwrap_or_default();
        v["removed"] = json!(c.removed.iter().filter(|r| now < r.at_ms + super::auth::UNDO_MS).map(|r| json!({ "person": r.person, "at_ms": r.at_ms, "days_left": (r.at_ms + super::auth::UNDO_MS - now) / 86_400_000, "gave_to": r.gave_to })).collect::<Vec<_>>());
    }
    v
}

/// What removing (or suspending) a person stops: "3 sessions, 2 automations, 1 saved key".
pub fn preview(inner: &Inner, person: &str) -> Value {
    let c = host::cfg_now(inner);
    let devs = c.devices_of(person);
    let running = host::sessions_by(inner, &devs).iter().filter(|x| x.1).count();
    let autos = automations_of(inner, &devs).len();
    let (keys, accts) = devs.iter().map(|d| host::device_data(inner, d)).fold((0, 0), |a, (k, n)| (a.0 + k as usize, a.1 + n));
    let mut parts = vec![];
    let n = |k: usize, one: &str, many: &str| format!("{k} {}", if k == 1 { one } else { many });
    if running > 0 { parts.push(n(running, "session", "sessions")); }
    if autos > 0 { parts.push(n(autos, "automation", "automations")); }
    if keys > 0 { parts.push(n(keys, "saved key", "saved keys")); }
    if accts > 0 { parts.push(n(accts, "project account", "project accounts")); }
    json!({ "person": person, "devices": devs.len(), "sessions": running, "automations": autos, "keys": keys, "accounts": accts, "words": if parts.is_empty() { "Nothing running".to_string() } else { parts.join(", ") } })
}

/// Automations these devices made: ("old" | "new", root or "", id).
fn automations_of(inner: &Inner, devs: &[String]) -> Vec<(&'static str, String, String)> {
    let mut v = vec![];
    for r in super::serverauto::roots(inner) { for a in super::serverauto::load(inner, &r).automations { if devs.contains(&a.by_id) && a.enabled { v.push(("old", r.clone(), a.id)); } } }
    for a in super::serverauto2::automations(inner) { if devs.contains(&a.by) && a.on { v.push(("new", String::new(), a.id)); } }
    v
}
/// Turn these automations off, or give them to a device (they go on, on that person's account).
fn set_automations(inner: &Inner, list: &[(&'static str, String, String)], to: Option<&str>) {
    for (kind, root, id) in list {
        if *kind == "old" { super::serverauto::edit(inner, root, |st| if let Some(a) = st.automations.iter_mut().find(|a| &a.id == id) { match to { Some(d) => { a.by_id = d.to_string(); a.by_owner = host::is_owner(inner, d); } None => a.enabled = false } }); }
        else { super::serverauto2::set_by_on(inner, id, to); }
    }
}
fn suspended_path(inner: &Inner) -> std::path::PathBuf { host::dir_of(inner).join("agents").join("suspended.json") }
fn suspend(inner: &Arc<Inner>, person: &str, on: bool) -> Result<(), String> {
    let mut r = Ok(()); host::edit_cfg(inner, |c| r = c.set_suspended(person, on)); r?;
    reconcile(inner);
    Ok(())
}
/// Remove a person (Undo within 20 days); the rest is done by `reconcile`.
fn remove(inner: &Arc<Inner>, person: &str, give_to: &str) -> Result<(), String> {
    let c = host::cfg_now(inner);
    if !give_to.is_empty() && !c.trusted.iter().any(|t| t.who() == give_to) { return Err(format!("No such person: {give_to}")) }
    if give_to == person { return Err("Give their work to someone else".into()) }
    let mut r = Ok(vec![]); host::edit_cfg(inner, |c| r = c.remove_person(person, give_to, now_ms())); r?;
    reconcile(inner);
    Ok(())
}
/// Every 20 s (and after each change, from the Team page or `tern-server`): what the list says is made true.
/// - access ended: suspended;
/// - suspended: no running sessions, automations off (remembered: Resume turns them on again);
/// - resumed: those automations on again;
/// - removed: sessions stop and automations go off, or both go to the person given; their saved keys, project accounts
///   and time zone are deleted; usage history stays.
pub fn reconcile(inner: &Arc<Inner>) {
    let c = host::cfg_now(inner);
    if !c.server { return }
    let now = now_ms();
    let ended: Vec<String> = c.trusted.iter().filter(|t| t.ends_ms != 0 && t.ends_ms <= now && !t.suspended).map(|t| t.id.clone()).collect();
    let c = if ended.is_empty() { c } else {
        let fresh = host::edit_cfg(inner, |c| for t in c.trusted.iter_mut().filter(|t| ended.contains(&t.id)) { t.suspended = true; });
        for d in &ended { log(inner, "", "access-ended", &fresh.person_of(d)); }
        fresh
    };
    let p = suspended_path(inner);
    let mut kept: Value = std::fs::read(&p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(json!({}));
    let before = kept.clone();
    for (person, _) in c.people() {
        let devs: Vec<String> = c.trusted.iter().filter(|t| t.who() == person && !t.active(now)).map(|t| t.id.clone()).collect();
        let all_off = !devs.is_empty() && devs.len() == c.devices_of(&person).len();
        if all_off {
            for (sid, running) in host::sessions_by(inner, &devs) { if running { host::stop_session(inner, &sid); } }
            let list = automations_of(inner, &devs);
            if !list.is_empty() {
                set_automations(inner, &list, None);
                let mut l = kept[&person].as_array().cloned().unwrap_or_default();
                for (k, r, i) in &list { l.push(json!([k, r, i])); }
                kept[&person] = json!(l);
            }
        } else if let Some(list) = kept.get(&person).and_then(|l| l.as_array()).cloned() {
            for x in list { let (k, r, i) = (x[0].as_str().unwrap_or(""), x[1].as_str().unwrap_or("").to_string(), x[2].as_str().unwrap_or("").to_string());
                if k == "old" { super::serverauto::edit(inner, &r, |st| if let Some(a) = st.automations.iter_mut().find(|a| a.id == i) { a.enabled = true; }); } else { super::serverauto2::set_on_by_owner(inner, &i, true); } }
            if let Some(o) = kept.as_object_mut() { o.remove(&person); }
        }
    }
    if kept != before { if let Some(d) = p.parent() { let _ = std::fs::create_dir_all(d); } super::auth::write_private(&p, &kept.to_string()); }
    let mut finished: Vec<String> = vec![];
    for r in c.removed.iter().filter(|r| now < r.at_ms + super::auth::UNDO_MS && !r.done) {
        let devs: Vec<String> = r.devices.iter().map(|t| t.id.clone()).filter(|d| !c.is_known(d)).collect();
        if devs.is_empty() { continue }
        let to = (!r.gave_to.is_empty()).then(|| c.trusted.iter().filter(|t| t.who() == r.gave_to).max_by_key(|t| t.last_ms).map(|t| (t.id.clone(), t.who().to_string()))).flatten();
        let list = automations_of(inner, &devs);
        match &to {
            Some((d, name)) => { host::give_sessions(inner, &devs, d, name); set_automations(inner, &list, Some(d)); }
            None => { for (sid, running) in host::sessions_by(inner, &devs) { if running { host::stop_session(inner, &sid); } } set_automations(inner, &list, None); }
        }
        for d in &devs { if host::device_data(inner, d) != (false, 0) { host::forget_device_data(inner, d); } }
        finished.push(r.person.clone());
    }
    if !finished.is_empty() { host::edit_cfg(inner, |c| for r in c.removed.iter_mut().filter(|r| finished.contains(&r.person)) { r.done = true; }); }
}
pub fn tick(inner: &Arc<Inner>) { reconcile(inner); idle_stop(inner); }
/// (0.11.0) The owner's "Stop idle sessions after": a session with no turn and nobody watching that long stops; its
/// conversation stays and goes on at its next message.
fn idle_stop(inner: &Arc<Inner>) {
    static SINCE: std::sync::Mutex<Option<std::collections::HashMap<String, u64>>> = std::sync::Mutex::new(None);
    let c = host::cfg_now(inner);
    let min = c.team.idle_min;
    let mut g = SINCE.lock().unwrap_or_else(|e| e.into_inner());
    let since = g.get_or_insert_with(Default::default);
    if !c.server || min == 0 { since.clear(); return }
    let now = now_ms();
    let live = host::sessions_in_use(inner);
    since.retain(|k, _| live.iter().any(|(s, used)| s == k && !used));
    for (sid, used) in live {
        if used { continue }
        let t = *since.entry(sid.clone()).or_insert(now);
        if now.saturating_sub(t) >= min as u64 * 60_000 { host::stop_session(inner, &sid); since.remove(&sid); log(inner, "", "idle-stopped", &sid); }
    }
}

// ---------------------------------------------------------------- the activity log
const LOG_MAX: u64 = 20 * 1024 * 1024;
const KEEP_MS: u64 = 90 * 86_400_000;
fn log_path(inner: &Inner) -> std::path::PathBuf { host::dir_of(inner).join("activity.jsonl") }
/// One line: when, the person, the device, what happened, and to what (never what was written).
pub fn log(inner: &Inner, device: &str, action: &str, target: &str) {
    if !host::cfg_now(inner).server { return }
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _g = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let c = host::cfg_now(inner);
    let person = if device.is_empty() { "the server".to_string() } else { c.person_of(device) };
    let dev = c.trusted.iter().find(|t| t.id == device).map(|t| t.name.clone()).unwrap_or_default();
    let target: String = target.chars().filter(|c| !c.is_control()).take(300).collect();
    let line = json!({ "at": now_ms(), "person": person, "device": dev, "action": action, "target": target }).to_string();
    let p = log_path(inner);
    trim(&p);
    use std::io::Write;
    let f = { use std::os::unix::fs::OpenOptionsExt; std::fs::OpenOptions::new().create(true).append(true).mode(0o600).open(&p) };
    if let Ok(mut f) = f { let _ = writeln!(f, "{line}"); }
}
/// Kept 90 days; past 20 MB the older half goes.
fn trim(p: &std::path::Path) {
    let Ok(md) = std::fs::metadata(p) else { return };
    // its first line only (the oldest), not the whole file
    let first = std::fs::File::open(p).ok().and_then(|f| { use std::io::BufRead; std::io::BufReader::new(f).lines().next().and_then(Result::ok) });
    let old = first.and_then(|l| serde_json::from_str::<Value>(&l).ok()).and_then(|v| v["at"].as_u64()).is_some_and(|a| a + KEEP_MS < now_ms());
    if md.len() < LOG_MAX && !old { return }
    let Ok(t) = std::fs::read_to_string(p) else { return };
    let lines: Vec<&str> = t.lines().collect();
    let cut = if md.len() >= LOG_MAX { lines.len() / 2 } else { 0 };
    let keep: Vec<&str> = lines[cut..].iter().filter(|l| serde_json::from_str::<Value>(l).ok().and_then(|v| v["at"].as_u64()).is_some_and(|a| a + KEEP_MS >= now_ms())).copied().collect();
    let _ = super::auth::write_private(p, &(keep.join("\n") + if keep.is_empty() { "" } else { "\n" }));
}
/// The newest lines first, of one person or everyone.
pub fn activity(inner: &Inner, person: &str, limit: usize) -> Vec<Value> {
    let t = std::fs::read_to_string(log_path(inner)).unwrap_or_default();
    t.lines().rev().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter(|v| person.is_empty() || v["person"] == person).take(limit.clamp(1, 2000)).collect()
}
#[allow(dead_code)] fn _cfg(_: &HostCfg) {}
