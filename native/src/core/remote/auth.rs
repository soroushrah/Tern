//! Who may come in: this Mac's key (its ID), the password check, the lock after wrong passwords, and trusted Macs.
use serde::{Deserialize, Serialize};
use std::path::Path;

/// This Mac's secret key, made the first time (only this Mac has it; the ID is its public half).
pub fn secret_key() -> iroh::SecretKey { secret_key_in(&super::dir()) }
pub fn secret_key_in(dir: &Path) -> iroh::SecretKey {
    let f = dir.join("key");
    if let Ok(b) = std::fs::read(&f) { if let Ok(a) = <[u8; 32]>::try_from(b.as_slice()) { return iroh::SecretKey::from_bytes(&a) } }
    let k = iroh::SecretKey::generate(); save_key(dir, &k); k
}
fn save_key(dir: &Path, k: &iroh::SecretKey) {
    let _ = std::fs::create_dir_all(dir);
    let f = dir.join("key"); let tmp = dir.join("key.tmp");
    if std::fs::write(&tmp, k.to_bytes()).is_ok() {
        use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        let _ = std::fs::rename(tmp, f);
    }
}
/// A new ID: the old one stops working at once, and every Mac must be let in again.
pub fn new_key_in(dir: &Path) -> iroh::SecretKey { let k = iroh::SecretKey::generate(); save_key(dir, &k); k }

/// The password is never kept or sent: the host keeps a slow hash of it (Argon2id), and a guest proves it knows the
/// password by answering a fresh nonce with that hash (HMAC-SHA256), bound to both Macs' IDs.
pub fn hash(password: &str, salt: &[u8]) -> [u8; 32] {
    use argon2::{Algorithm, Argon2, Params, Version};
    let a = Argon2::new(Algorithm::Argon2id, Version::V0x13, Params::new(19 * 1024, 2, 1, Some(32)).unwrap());
    let mut out = [0u8; 32]; a.hash_password_into(password.as_bytes(), salt, &mut out).expect("argon2"); out
}
pub fn proof(hash: &[u8; 32], nonce: &str, guest: &str, host: &str) -> String {
    use hmac::{Hmac, Mac};
    let mut m = <Hmac<sha2::Sha256> as Mac>::new_from_slice(hash).unwrap();
    m.update(nonce.as_bytes()); m.update(b"|"); m.update(guest.as_bytes()); m.update(b"|"); m.update(host.as_bytes());
    hex::encode(m.finalize().into_bytes())
}
pub fn check(hash: &[u8; 32], nonce: &str, guest: &str, host: &str, given: &str) -> bool {
    use hmac::{Hmac, Mac};
    let Ok(given) = hex::decode(given) else { return false };
    let mut m = <Hmac<sha2::Sha256> as Mac>::new_from_slice(hash).unwrap();
    m.update(nonce.as_bytes()); m.update(b"|"); m.update(guest.as_bytes()); m.update(b"|"); m.update(host.as_bytes());
    m.verify_slice(&given).is_ok() // constant time
}
pub fn random_hex(n: usize) -> String { use rand::RngCore; let mut b = vec![0u8; n]; rand::thread_rng().fill_bytes(&mut b); hex::encode(b) }

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Trusted { pub id: String, pub name: String, pub added_ms: u64, #[serde(default)] pub last_ms: u64,
    /// "owner" (changes the machine: its Claude login, keys, devices), "member", or (0.11.0) "viewer" (opens and
    /// watches, changes nothing); "" from before 0.6.5 counts as owner
    #[serde(default, skip_serializing_if = "String::is_empty")] pub role: String,
    /// (0.11.0) the person this device belongs to ("" = the device's own name): a person's devices share role, usage,
    /// limits and sessions
    #[serde(default, skip_serializing_if = "String::is_empty")] pub person: String,
    /// (0.11.0) suspended by the owner: not let in, nothing deleted (undone by Resume)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub suspended: bool,
    /// (0.11.0) access ends then (ms; 0 never): from that time it is suspended
    #[serde(default, skip_serializing_if = "is_zero")] pub ends_ms: u64 }
fn is_zero(n: &u64) -> bool { *n == 0 }
impl Trusted {
    /// The person's name: their own, or the device's.
    pub fn who(&self) -> &str { if self.person.is_empty() { &self.name } else { &self.person } }
    /// Let in now: not suspended and its access has not ended.
    pub fn active(&self, now: u64) -> bool { !self.suspended && (self.ends_ms == 0 || now < self.ends_ms) }
}
/// (0.11.0) A person taken out by the owner, kept 20 days so it can be undone (their devices as they were).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Removed { pub person: String, pub devices: Vec<Trusted>, pub at_ms: u64,
    /// who their sessions and automations were given to ("" = turned off)
    #[serde(default, skip_serializing_if = "String::is_empty")] pub gave_to: String,
    /// (0.11.0) its work was stopped or given (once: what the owner turns on again afterwards stays on)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub done: bool }
pub const UNDO_MS: u64 = 20 * 24 * 3600 * 1000;
pub fn now_ms() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0) }

/// The host's settings, kept in remote/host.json.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HostCfg {
    #[serde(default)] pub enabled: bool,
    /// salt and Argon2 hash (hex) of the password; None: no password, every new Mac is asked about
    #[serde(default)] pub pw: Option<(String, String)>,
    #[serde(default)] pub trusted: Vec<Trusted>,
    #[serde(default)] pub guard: Guard,
    /// a Tern Server (no one at the screen to ask): a new device gets in only with a pairing code (`tern-server pair`)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub server: bool,
    /// (0.9.6) members (not owners) may use this machine's network for any address (a project's "network through a
    /// machine"); off: only this machine's own localhost (their projects' dev servers), as before
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub net_members: bool,
    /// (0.7.4) in a codespace: the devices let in because GitHub named them (TERN_TRUST_ secrets); one GitHub no longer
    /// names (forgotten in Tern) is taken out at the next start
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub via_github: Vec<String>,
    /// ... and kept since a start given GitHub's secrets (before 0.7.4 there was no such list)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub gh_listed: bool,
    /// devices GitHub let in that were taken out here since: not let in again by GitHub, only by pairing by hand
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub gh_removed: Vec<String>,
    /// (0.11.0) people removed in the last 20 days (Undo brings them back)
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub removed: Vec<Removed>,
    /// (0.11.0) the owner's settings for the team (the Team page; `tern-server team`)
    #[serde(default)] pub team: TeamCfg,
}
/// (0.11.0) The owner's settings for people on this server. Defaults keep what was before, except who may update.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TeamCfg {
    /// spending cap per person per month on the company key, in US cents (0 = none)
    #[serde(default, skip_serializing_if = "is_zero")] pub cap_cents: u64,
    /// running sessions per person (0 = no limit)
    #[serde(default, skip_serializing_if = "is_zero32")] pub max_sessions: u32,
    /// stop sessions idle this many minutes (no turn, nobody watching; 0 = never)
    #[serde(default, skip_serializing_if = "is_zero32")] pub idle_min: u32,
    /// members may start or switch a session to "skip permissions"
    #[serde(default = "yes")] pub members_skip: bool,
    /// members may update or restart the server (default: the owner only)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub members_update: bool,
    /// members may change machine-wide switches (Docker Auto, the browser on the server, members' network)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub members_switches: bool,
    /// members may set an automation to "Everything" (skip permissions)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub members_everything: bool,
}
impl Default for TeamCfg { fn default() -> Self { TeamCfg { cap_cents: 0, max_sessions: 0, idle_min: 0, members_skip: true, members_update: false, members_switches: false, members_everything: false } } }
fn yes() -> bool { true }
fn is_zero32(n: &u32) -> bool { *n == 0 }

/// A one-time pairing code of a Tern Server (`tern-server pair`), kept in remote/pair.json while it is valid: its
/// salt and Argon2 hash (never the code), when it ends, and wrong tries (5 end it). The running server reads it at
/// each knock, so the command that makes it needs no way to talk to the server.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct PairCode { pub salt: String, pub hash: String, pub until_ms: u64, #[serde(default)] pub tries: u32,
    /// (0.11.0) `tern-server pair --for Ann`: the device paired with it is Ann's
    #[serde(default, skip_serializing_if = "String::is_empty")] pub person: String }
pub const PAIR_MS: u64 = 10 * 60 * 1000;
/// Letters easy to read and type (no 0/O, 1/I/L): 31 of them, 12 in a code (60 bits; 5 tries).
const PAIR_ABC: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
pub fn new_pair_code(dir: &Path, now: u64) -> String { new_pair_code_for(dir, now, "") }
/// (0.11.0) A pairing code for a named person (their devices share one role and their sessions).
pub fn new_pair_code_for(dir: &Path, now: u64, person: &str) -> String {
    use rand::Rng;
    let mut r = rand::thread_rng();
    let raw: String = (0..12).map(|_| PAIR_ABC[r.gen_range(0..PAIR_ABC.len())] as char).collect();
    let code = format!("{}-{}-{}", &raw[0..4], &raw[4..8], &raw[8..12]);
    let salt = random_hex(16);
    let person: String = person.chars().filter(|c| !c.is_control()).take(60).collect::<String>().trim().to_string();
    let p = PairCode { hash: hex::encode(hash(&code, salt.as_bytes())), salt, until_ms: now + PAIR_MS, tries: 0, person };
    write_private(&dir.join("pair.json"), &serde_json::to_string(&p).unwrap_or_default());
    code
}
/// The code a person types: capitals, dashes put back (typed with spaces or lower case is the same code).
pub fn normal_code(c: &str) -> String { let raw: String = c.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect(); if raw.len() == 12 { format!("{}-{}-{}", &raw[0..4], &raw[4..8], &raw[8..12]) } else { c.trim().to_string() } }
pub fn pair_code(dir: &Path, now: u64) -> Option<PairCode> {
    let p: PairCode = serde_json::from_str(&std::fs::read_to_string(dir.join("pair.json")).ok()?).ok()?;
    if p.until_ms <= now || p.tries >= TRIES { let _ = std::fs::remove_file(dir.join("pair.json")); return None }
    Some(p)
}
/// Take the code for one knock (renamed away: a second device knocking at the same moment finds none); given back
/// with `give_back_pair_code` when the knock did not use it.
pub fn take_pair_code(dir: &Path, now: u64) -> Option<PairCode> {
    let taken = dir.join(format!("pair.taken-{}-{}", std::process::id(), random_hex(4)));
    std::fs::rename(dir.join("pair.json"), &taken).ok()?;
    let p: Option<PairCode> = std::fs::read_to_string(&taken).ok().and_then(|t| serde_json::from_str(&t).ok());
    let _ = std::fs::remove_file(&taken);
    p.filter(|p| p.until_ms > now && p.tries < TRIES)
}
/// Put a taken code back (a wrong try counted), unless a new one was made meanwhile or it is used up.
pub fn give_back_pair_code(dir: &Path, mut p: PairCode, wrong: bool) {
    if wrong { p.tries += 1; }
    if p.tries >= TRIES || dir.join("pair.json").exists() { return }
    write_private(&dir.join("pair.json"), &serde_json::to_string(&p).unwrap_or_default());
}
pub fn pair_used(dir: &Path) { let _ = std::fs::remove_file(dir.join("pair.json")); }
pub fn pair_wrong(dir: &Path, mut p: PairCode) { p.tries += 1; if p.tries >= TRIES { pair_used(dir) } else { write_private(&dir.join("pair.json"), &serde_json::to_string(&p).unwrap_or_default()); } }
pub(crate) fn write_private(f: &Path, text: &str) {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    if let Some(d) = f.parent() { let _ = std::fs::create_dir_all(d); }
    let tmp = f.with_extension(format!("tmp-{}", std::process::id()));
    // the old file is replaced only by a whole new one (a full disk leaves the old one as it was, never an empty one)
    if let Ok(mut fh) = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp) {
        use std::io::Write;
        if fh.write_all(text.as_bytes()).and_then(|_| fh.sync_all()).is_ok() { let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600)); if std::fs::rename(&tmp, f).is_ok() { return } }
        let _ = std::fs::remove_file(&tmp);
    }
}
impl HostCfg {
    /// Change it as it is on disk now, under a lock shared with other processes (`tern-server remove` writes it while
    /// the server runs): a change made elsewhere is never written over. The new settings are returned.
    pub fn edit_in(dir: &Path, f: impl FnOnce(&mut HostCfg)) -> HostCfg {
        use std::os::unix::io::AsRawFd;
        let _ = std::fs::create_dir_all(dir);
        let lock = { use std::os::unix::fs::OpenOptionsExt; std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).mode(0o600).open(dir.join("host.lock")).ok() };
        if let Some(l) = &lock { unsafe { libc::flock(l.as_raw_fd(), libc::LOCK_EX); } }
        let mut c = HostCfg::load_in(dir); f(&mut c); c.save_in(dir);
        if let Some(l) = &lock { unsafe { libc::flock(l.as_raw_fd(), libc::LOCK_UN); } }
        c
    }
    pub fn load_in(dir: &Path) -> HostCfg { std::fs::read_to_string(dir.join("host.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default() }
    pub fn save_in(&self, dir: &Path) {
        let _ = std::fs::create_dir_all(dir);
        if let Ok(t) = serde_json::to_string_pretty(self) { let tmp = dir.join("host.json.tmp"); if std::fs::write(&tmp, t).is_ok() { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600)); let _ = std::fs::rename(tmp, dir.join("host.json")); } }
    }
    pub fn set_password(&mut self, pw: Option<&str>) {
        self.pw = pw.filter(|p| !p.is_empty()).map(|p| { let salt = random_hex(16); let h = hash(p, salt.as_bytes()); (salt, hex::encode(h)) });
        self.guard = Guard::default();
    }
    pub fn pw_hash(&self) -> Option<(String, [u8; 32])> {
        let (salt, h) = self.pw.as_ref()?; let b = hex::decode(h).ok()?; Some((salt.clone(), <[u8; 32]>::try_from(b.as_slice()).ok()?))
    }
    /// Let in now (on the list, not suspended, its access not ended).
    pub fn is_trusted(&self, id: &str) -> bool { let now = now_ms(); self.trusted.iter().any(|t| t.id == id && t.active(now)) }
    /// (0.11.0) On the list, let in or not (suspended or ended): told why when it knocks.
    pub fn is_known(&self, id: &str) -> bool { self.trusted.iter().any(|t| t.id == id) }
    /// May change the machine itself (its Claude login is theirs to use; keys, devices).
    pub fn is_owner(&self, id: &str) -> bool { self.trusted.iter().find(|t| t.id == id).is_some_and(|t| t.role != "member" && t.role != "viewer" && t.active(now_ms())) }
    /// (0.11.0) A viewer: opens and watches, changes nothing.
    pub fn is_viewer(&self, id: &str) -> bool { self.trusted.iter().find(|t| t.id == id).is_some_and(|t| t.role == "viewer") }
    /// (0.11.0) The person a device belongs to ("" not on the list).
    pub fn person_of(&self, id: &str) -> String { self.trusted.iter().find(|t| t.id == id).map(|t| t.who().to_string()).unwrap_or_default() }
    /// (0.11.0) Two devices of one person (a device is its own person when it has no name for one).
    pub fn same_person(&self, a: &str, b: &str) -> bool { a == b || { let (x, y) = (self.person_of(a), self.person_of(b)); !x.is_empty() && x == y } }
    /// (0.11.0) A person's devices.
    pub fn devices_of(&self, person: &str) -> Vec<String> { self.trusted.iter().filter(|t| t.who() == person).map(|t| t.id.clone()).collect() }
    /// (0.11.0) The people here, in the order they came, each with their role.
    pub fn people(&self) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = vec![];
        for t in &self.trusted { if !v.iter().any(|x| x.0 == t.who()) { v.push((t.who().to_string(), if t.role.is_empty() { "owner".into() } else { t.role.clone() })); } }
        v
    }
    /// (0.11.0) A device joins a person (named, or merged into one already here): it takes that person's role.
    pub fn set_person(&mut self, device: &str, person: &str) -> Result<(), String> {
        let person: String = person.chars().filter(|c| !c.is_control()).take(60).collect::<String>().trim().to_string();
        if person.is_empty() { return Err("A name is needed".into()) }
        let role = self.trusted.iter().find(|t| t.who() == person && t.id != device).map(|t| t.role.clone());
        let t = self.trusted.iter_mut().find(|t| t.id == device).ok_or("No such device")?;
        t.person = person; if let Some(r) = role { t.role = r; }
        Ok(())
    }
    /// (0.11.0) A person's role, for all their devices; the last owner cannot stop being one.
    pub fn set_role(&mut self, person: &str, role: &str) -> Result<(), String> {
        if !["owner", "member", "viewer"].contains(&role) { return Err(format!("Not a role: {role} (owner, member, viewer)")) }
        if !self.trusted.iter().any(|t| t.who() == person) { return Err(format!("No such person: {person}")) }
        if role != "owner" && !self.trusted.iter().any(|t| t.who() != person && t.role != "member" && t.role != "viewer") { return Err("The server needs an owner: make someone else owner first".into()) }
        for t in self.trusted.iter_mut().filter(|t| t.who() == person) { t.role = role.into(); }
        Ok(())
    }
    /// (0.11.0) Suspend or resume a person (all their devices): nothing is deleted.
    pub fn set_suspended(&mut self, person: &str, on: bool) -> Result<(), String> {
        if on && !self.trusted.iter().any(|t| t.who() != person && t.role != "member" && t.role != "viewer" && t.active(now_ms())) { return Err("The server needs an owner who can get in: suspend someone else".into()) }
        let mut any = false;
        for t in self.trusted.iter_mut().filter(|t| t.who() == person) { t.suspended = on; if !on && t.ends_ms != 0 && t.ends_ms <= now_ms() { t.ends_ms = 0; } any = true; }
        if any { Ok(()) } else { Err(format!("No such person: {person}")) }
    }
    /// (0.11.0) Access ends on a date (ms; 0 never) for a device.
    pub fn set_ends(&mut self, device: &str, at: u64) -> Result<(), String> { let t = self.trusted.iter_mut().find(|t| t.id == device).ok_or("No such device")?; t.ends_ms = at; Ok(()) }
    /// (0.11.0) Take a person out (kept 20 days for Undo). Returns their devices.
    pub fn remove_person(&mut self, person: &str, gave_to: &str, now: u64) -> Result<Vec<String>, String> {
        if !self.trusted.iter().any(|t| t.who() != person && t.role != "member" && t.role != "viewer") { return Err("The server needs an owner: make someone else owner first".into()) }
        let devs: Vec<Trusted> = self.trusted.iter().filter(|t| t.who() == person).cloned().collect();
        if devs.is_empty() { return Err(format!("No such person: {person}")) }
        self.trusted.retain(|t| t.who() != person);
        self.removed.retain(|r| r.person != person && now < r.at_ms + UNDO_MS);
        self.removed.push(Removed { person: person.into(), devices: devs.clone(), at_ms: now, gave_to: gave_to.into(), done: false });
        Ok(devs.into_iter().map(|t| t.id).collect())
    }
    /// (0.11.0) Undo a removal within 20 days: their devices come back as they were.
    pub fn undo_remove(&mut self, person: &str, now: u64) -> Result<Removed, String> {
        let i = self.removed.iter().position(|r| r.person == person && now < r.at_ms + UNDO_MS).ok_or(format!("Nothing to undo for {person} (removed more than 20 days ago, or not removed)"))?;
        let r = self.removed.remove(i);
        for d in &r.devices { if !self.trusted.iter().any(|t| t.id == d.id) { self.trusted.push(d.clone()); } }
        Ok(r)
    }
    pub fn trust(&mut self, id: &str, name: &str, now: u64) {
        // let in again by hand (pairing): GitHub may let it in again too
        self.gh_removed.retain(|x| x != id);
        self.trust_as(id, name, now, "")
    }
    /// (0.11.0) Let in, as a named person's device (a pairing code made `--for` them).
    pub fn trust_as(&mut self, id: &str, name: &str, now: u64, person: &str) {
        self.gh_removed.retain(|x| x != id);
        if let Some(t) = self.trusted.iter_mut().find(|t| t.id == id) { t.name = name.into(); t.last_ms = now; } else {
            // the first device is the owner; later ones are members (the owner makes another one owner if wanted)
            let role = if self.trusted.is_empty() { "owner" } else { "member" };
            for t in self.trusted.iter_mut() { if t.role.is_empty() { t.role = "owner".into(); } }
            self.trusted.push(Trusted { id: id.into(), name: name.into(), added_ms: now, last_ms: now, role: role.into(), ..Default::default() });
            if !person.is_empty() { let _ = self.set_person(id, person); }
        }
    }
}

/// Wrong passwords: after 5 the password stops working for 15 minutes, then 30, 60…; counted for every Mac together
/// (a guess from a new key each time is still counted). A right password clears it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Guard { #[serde(default)] pub fails: u32, #[serde(default)] pub until_ms: u64, #[serde(default)] pub level: u32 }
pub const TRIES: u32 = 5;
pub const LOCK_MS: u64 = 15 * 60 * 1000;
impl Guard {
    pub fn locked(&self, now: u64) -> Option<u64> { (self.until_ms > now).then(|| self.until_ms - now) }
    /// A wrong password; Some(ms) when this one locked it.
    pub fn fail(&mut self, now: u64) -> Option<u64> {
        self.fails += 1;
        if self.fails >= TRIES { self.fails = 0; let ms = LOCK_MS << self.level.min(6); self.level += 1; self.until_ms = now + ms; return Some(ms) }
        None
    }
    pub fn ok(&mut self) { *self = Guard::default(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// (0.11.0) People: a device paired "for" a person is theirs; a device joining a person takes their role; a role is a
    /// person's (all their devices); the server always keeps an owner who can get in; Remove is undone within 20 days.
    #[test]
    fn people_own_devices_and_the_server_keeps_an_owner() {
        let d = std::env::temp_dir().join(format!("tern-people-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        let code = new_pair_code_for(&d, 1_000, "  Ann ");
        let pc = take_pair_code(&d, 2_000).unwrap(); assert_eq!(pc.person, "Ann"); assert!(!code.is_empty());
        let mut c = HostCfg::default();
        c.trust("mac", "Boss's Mac", 1); c.trust_as("laptop", "Laptop", 2, "Ann"); c.trust("tablet", "iPad", 3);
        assert_eq!(c.person_of("laptop"), "Ann"); assert_eq!(c.person_of("tablet"), "iPad", "no person: the device's own name");
        assert!(c.is_owner("mac") && !c.is_owner("laptop"));
        c.set_role("Ann", "viewer").unwrap();
        c.set_person("tablet", "Ann").unwrap();
        assert_eq!(c.trusted[2].role, "viewer", "joining a person takes their role");
        assert!(c.same_person("laptop", "tablet") && !c.same_person("laptop", "mac"));
        assert_eq!(c.people().len(), 2);
        assert!(c.set_role("Boss's Mac", "member").is_err(), "the last owner stays one");
        assert!(c.set_suspended("Boss's Mac", true).is_err(), "the last owner who can get in is not suspended");
        c.set_suspended("Ann", true).unwrap(); assert!(!c.is_trusted("laptop") && c.is_known("laptop"));
        c.set_suspended("Ann", false).unwrap(); assert!(c.is_trusted("tablet"));
        c.set_ends("laptop", now_ms() - 1).unwrap(); assert!(!c.is_trusted("laptop"), "access ended");
        let gone = c.remove_person("Ann", "", 10_000).unwrap(); assert_eq!(gone.len(), 2); assert!(!c.is_known("laptop"));
        assert!(c.undo_remove("Ann", 10_000 + UNDO_MS + 1).is_err(), "not after 20 days");
        c.undo_remove("Ann", 20_000).unwrap(); assert!(c.is_known("laptop") && c.is_known("tablet"));
        assert!(c.remove_person("Boss's Mac", "", 1).is_err(), "the last owner is not removed");
    }
    #[test]
    fn the_password_proves_itself_without_being_sent() {
        let mut cfg = HostCfg::default(); cfg.set_password(Some("correct horse"));
        assert!(!cfg.pw.as_ref().unwrap().1.contains("correct"), "only a hash is kept");
        let (salt, h) = cfg.pw_hash().unwrap();
        let nonce = random_hex(16);
        let p = proof(&hash("correct horse", salt.as_bytes()), &nonce, "guest", "host");
        assert!(check(&h, &nonce, "guest", "host", &p));
        assert!(!check(&h, &random_hex(16), "guest", "host", &p), "an old answer does not work for a new nonce");
        assert!(!check(&h, &nonce, "other", "host", &p), "nor for another Mac");
        let wrong = proof(&hash("wrong", salt.as_bytes()), &nonce, "guest", "host");
        assert!(!check(&h, &nonce, "guest", "host", &wrong));
        assert!(!check(&h, &nonce, "guest", "host", "zz"));
    }
    #[test]
    fn wrong_passwords_lock_it_for_longer_each_time() {
        let mut g = Guard::default(); let t = 1_000_000;
        for _ in 0..TRIES - 1 { assert_eq!(g.fail(t), None); }
        assert_eq!(g.fail(t), Some(LOCK_MS)); assert!(g.locked(t + 1).is_some()); assert!(g.locked(t + LOCK_MS).is_none());
        for _ in 0..TRIES - 1 { g.fail(t); }
        assert_eq!(g.fail(t), Some(LOCK_MS * 2), "the second lock is longer");
        g.ok(); assert_eq!(g, Guard::default());
    }
    #[test]
    fn the_id_stays_until_a_new_one_is_made() {
        let d = std::env::temp_dir().join(format!("tern-remote-key-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        let a = secret_key_in(&d).public(); assert_eq!(secret_key_in(&d).public(), a, "the same ID every time");
        use std::os::unix::fs::PermissionsExt; assert_eq!(std::fs::metadata(d.join("key")).unwrap().permissions().mode() & 0o777, 0o600, "only you can read the key");
        let b = new_key_in(&d).public(); assert_ne!(a, b); assert_eq!(secret_key_in(&d).public(), b);
        let _ = std::fs::remove_dir_all(d);
    }

    // ---- added by the 0.6.2 review ----
    fn tmp(name: &str) -> std::path::PathBuf { let d = std::env::temp_dir().join(format!("tern-pair-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); d }
    /// A pairing code: twelve letters in three groups, kept only as a hash in a file only its owner reads, gone when
    /// its ten minutes are over; typed in lower case or with spaces it is the same code.
    #[test]
    fn a_pairing_code_is_kept_as_a_hash_and_ends_with_time() {
        let d = tmp("time");
        let code = new_pair_code(&d, 1_000);
        let groups: Vec<&str> = code.split('-').collect();
        assert!(groups.len() == 3 && groups.iter().all(|g| g.len() == 4 && g.bytes().all(|b| PAIR_ABC.contains(&b))), "{code}");
        let text = std::fs::read_to_string(d.join("pair.json")).unwrap();
        assert!(!text.contains(&code) && !text.contains(&code.replace('-', "")), "never the code itself");
        use std::os::unix::fs::PermissionsExt; assert_eq!(std::fs::metadata(d.join("pair.json")).unwrap().permissions().mode() & 0o777, 0o600);
        let p = pair_code(&d, 1_000 + PAIR_MS - 1).expect("valid until the last millisecond");
        assert_eq!(hex::encode(hash(&normal_code(&code.to_lowercase().replace('-', " ")), p.salt.as_bytes())), p.hash, "typed in lower case with spaces");
        assert!(pair_code(&d, 1_000 + PAIR_MS).is_none(), "ended");
        assert!(!d.join("pair.json").exists(), "and its file is gone");
        // a new code replaces the one before: the old one no longer works
        let (a, b) = (new_pair_code(&d, 5_000), new_pair_code(&d, 5_000));
        let p = pair_code(&d, 5_001).unwrap();
        assert_ne!(a, b);
        assert_ne!(hex::encode(hash(&a, p.salt.as_bytes())), p.hash);
        assert_eq!(hex::encode(hash(&b, p.salt.as_bytes())), p.hash);
        // wrong tries one after the other: the fifth ends it
        for i in 0..TRIES { let p = pair_code(&d, 5_001).unwrap_or_else(|| panic!("ended after {i} tries")); pair_wrong(&d, p); }
        assert!(pair_code(&d, 5_001).is_none());
        // a file that is not a code is no code
        std::fs::write(d.join("pair.json"), "{").unwrap(); assert!(pair_code(&d, 1).is_none());
        let _ = std::fs::remove_dir_all(d);
    }
    /// REVIEW 0.6.2, risk: the wrong tries are counted from the copy each knock read when it was challenged, so a
    /// knock that waits with its answer (it has 10 s) writes an old count back: the count goes 4 → 1 and the code
    /// never ends. (Eight knocks at once also count as one.) 31^12 codes make guessing hopeless anyway; the limit just
    /// does not hold as the manual says.
    #[test]
    fn five_wrong_tries_end_a_code_even_when_one_of_them_was_slow() {
        let d = tmp("slow");
        let _ = new_pair_code(&d, 1_000);
        // (fixed: a knock takes the code; others knocking meanwhile find none, and each wrong answer counts once)
        let slow = take_pair_code(&d, 1_001).unwrap();
        assert!(take_pair_code(&d, 1_001).is_none(), "a second knock at the same moment finds no code");
        give_back_pair_code(&d, slow, true);
        for _ in 0..TRIES - 1 { let c = take_pair_code(&d, 1_001).unwrap(); give_back_pair_code(&d, c, true); }
        assert!(take_pair_code(&d, 1_001).is_none(), "five wrong tries end the code");
        let _ = std::fs::remove_dir_all(d);
    }
    /// The comment above PAIR_ABC says 32 letters and 60 bits; it has 31 (59.4 bits). Noted in the review; this keeps
    /// the alphabet free of the letters that are misread.
    #[test]
    fn the_pairing_alphabet_has_no_letters_that_are_misread() {
        assert_eq!(PAIR_ABC.len(), 31);
        assert!(!PAIR_ABC.iter().any(|b| b"0O1IL".contains(b)));
        let mut a = PAIR_ABC.to_vec(); a.sort(); a.dedup(); assert_eq!(a.len(), PAIR_ABC.len(), "no letter twice");
    }
}
