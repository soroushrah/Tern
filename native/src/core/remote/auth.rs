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
    /// "owner" (changes the machine: its Claude login, keys, devices) or "member"; "" from before 0.6.5 counts as owner
    #[serde(default, skip_serializing_if = "String::is_empty")] pub role: String }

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
}

/// A one-time pairing code of a Tern Server (`tern-server pair`), kept in remote/pair.json while it is valid: its
/// salt and Argon2 hash (never the code), when it ends, and wrong tries (5 end it). The running server reads it at
/// each knock, so the command that makes it needs no way to talk to the server.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct PairCode { pub salt: String, pub hash: String, pub until_ms: u64, #[serde(default)] pub tries: u32 }
pub const PAIR_MS: u64 = 10 * 60 * 1000;
/// Letters easy to read and type (no 0/O, 1/I/L): 31 of them, 12 in a code (60 bits; 5 tries).
const PAIR_ABC: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
pub fn new_pair_code(dir: &Path, now: u64) -> String {
    use rand::Rng;
    let mut r = rand::thread_rng();
    let raw: String = (0..12).map(|_| PAIR_ABC[r.gen_range(0..PAIR_ABC.len())] as char).collect();
    let code = format!("{}-{}-{}", &raw[0..4], &raw[4..8], &raw[8..12]);
    let salt = random_hex(16);
    let p = PairCode { hash: hex::encode(hash(&code, salt.as_bytes())), salt, until_ms: now + PAIR_MS, tries: 0 };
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
    pub fn is_trusted(&self, id: &str) -> bool { self.trusted.iter().any(|t| t.id == id) }
    /// May change the machine itself (its Claude login is theirs to use; keys, devices).
    pub fn is_owner(&self, id: &str) -> bool { self.trusted.iter().find(|t| t.id == id).is_some_and(|t| t.role != "member") }
    pub fn trust(&mut self, id: &str, name: &str, now: u64) {
        // let in again by hand (pairing): GitHub may let it in again too
        self.gh_removed.retain(|x| x != id);
        if let Some(t) = self.trusted.iter_mut().find(|t| t.id == id) { t.name = name.into(); t.last_ms = now; } else {
            // the first device is the owner; later ones are members (the owner makes another one owner if wanted)
            let role = if self.trusted.is_empty() { "owner" } else { "member" };
            for t in self.trusted.iter_mut() { if t.role.is_empty() { t.role = "owner".into(); } }
            self.trusted.push(Trusted { id: id.into(), name: name.into(), added_ms: now, last_ms: now, role: role.into() });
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
