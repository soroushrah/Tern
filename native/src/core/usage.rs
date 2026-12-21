//! (0.14.2) What /usage shows, worked out from what Claude Code says (no UI: one pure function, tested with Claude
//! Code's recorded answers in tests/claude-cli/).
//!
//! What Claude Code really answers (2.1.351, asked over its control channel, recorded in tests/claude-cli/):
//! - signed in with claude.ai (`claude auth login`): `get_usage` has `subscription_type` and `rate_limits` (five_hour,
//!   seven_day…: `utilization` 0–100, `resets_at` an ISO time or null while a window has not started);
//! - a token from `claude setup-token` (CLAUDE_CODE_OAUTH_TOKEN, a subscription's): `subscription_type` null,
//!   `rate_limits` null, `rate_limits_available` false, before and after messages (the token may not read the plan).
//!   The plan's limits come with every answer instead, as the stream's `rate_limit_event` (`unifiedWindows`: five_hour,
//!   seven_day, `utilization` 0–1, `resetsAt` in seconds): that is what Claude Code's own /usage shows. Tern keeps the
//!   last one per account (`Seen`), so /usage shows them once a message was answered;
//! - an API key: the same nulls, and no rate_limit_event (no plan: billed per use).
//!
//! (0.15.0) The machine that runs a session keeps them (`note`, a small file in its folder: they survive a restart),
//! and any device asks that machine for them (`plan_limits`, by session).
use crate::core::claude::Window5;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// How the account Claude runs with is billed, as Tern knows it (Settings → Claude, the project's choice).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Auth {
    /// a token from `claude setup-token`: a subscription's plan
    Token,
    /// an API key: no plan limits, billed per use
    ApiKey,
    /// Claude Code's own sign-in, a machine's, or the project's own Claude Code settings: Claude Code says
    Other,
}

/// The plan's windows, in the order shown: get_usage's key, the stream's key, the label.
pub const WINDOWS: [(&str, Option<&str>, &str); 4] = [
    ("five_hour", Some("five_hour"), "5-hour window"),
    ("seven_day", Some("seven_day"), "Weekly window"),
    ("seven_day_opus", None, "Weekly · Opus"),
    ("seven_day_sonnet", None, "Weekly · Sonnet"),
];

/// The last plan windows Claude Code sent for an account (its stream's `rate_limit_event`), and when (ms).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Seen { #[serde(default)] pub five: Option<Window5>, #[serde(default)] pub week: Option<Window5>, #[serde(default)] pub at: u64 }

/// (0.15.0) Each machine's book of the plan windows its accounts last reported: account → `Seen`, in a file of its
/// folder (the window's: beside its state file; a machine's: in its own folder). Read from memory only (`seen`, safe
/// while drawing); `load` reads the file (at start, off drawing), `note` keeps an answer's windows and writes the file.
static BOOKS: Mutex<Option<HashMap<PathBuf, HashMap<String, Seen>>>> = Mutex::new(None);
/// Read a book's file into memory; what memory has that is newer stays (a report being noted is never dropped).
pub fn load(file: &Path) {
    let disk: HashMap<String, Seen> = std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let mut g = BOOKS.lock().unwrap();
    let m = g.get_or_insert_with(HashMap::new).entry(file.to_path_buf()).or_default();
    for (k, v) in disk { if m.get(&k).is_none_or(|x| x.at < v.at) { m.insert(k, v); } }
}
/// The windows an account last reported on this machine (memory only: nothing read while drawing).
pub fn seen(file: &Path, acct: &str) -> Seen {
    BOOKS.lock().unwrap().as_ref().and_then(|b| b.get(file)).and_then(|m| m.get(acct)).cloned().unwrap_or_default()
}
/// Keep what an account reported (a window an answer did not carry stays as it was; an older report never wins), and
/// write the book (whole, under the lock: two reports at once never mix or land in the wrong order). True when it changed.
pub fn note(file: &Path, acct: &str, new: Seen) -> bool {
    if !BOOKS.lock().unwrap().as_ref().is_some_and(|b| b.contains_key(file)) { load(file); }
    let mut g = BOOKS.lock().unwrap();
    let m = g.get_or_insert_with(HashMap::new).entry(file.to_path_buf()).or_default();
    let old = m.get(acct).cloned().unwrap_or_default();
    if new.at < old.at { return false }
    let merged = Seen { five: new.five.or(old.five.clone()), week: new.week.or(old.week.clone()), at: new.at };
    if merged == old { return false }
    m.insert(acct.to_string(), merged);
    let json = serde_json::to_vec(m).unwrap_or_default();
    let tmp = file.with_extension(format!("json.{}.tmp", std::process::id()));
    if std::fs::write(&tmp, json).is_ok() { let _ = std::fs::rename(&tmp, file); }
    true
}
/// The account a Claude runs with, as one key that names no secret: the fingerprint of the key or token it gets in its
/// environment (the first of `env` that is one), else its sign-in ("login").
pub fn acct_key<'a>(env: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    use sha2::Digest;
    for (k, v) in env {
        if ["ANTHROPIC_API_KEY", "CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_AUTH_TOKEN"].contains(&k) && !v.trim().is_empty() {
            let h = sha2::Sha256::digest(v.trim().as_bytes());
            return format!("k:{}", h.iter().take(8).map(|b| format!("{b:02x}")).collect::<String>())
        }
    }
    "login".into()
}
impl Seen {
    fn get(&self, k: &str) -> Option<&Window5> { match k { "five_hour" => self.five.as_ref(), "seven_day" => self.week.as_ref(), _ => None } }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Limit { pub label: &'static str, /** 0–1 */ pub used: f64, /** unix seconds; None: not started */ pub resets: Option<u64> }

/// The one line said when no limits can be shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    /// an API key has no plan limits
    ApiKey,
    /// a token's limits come with Claude's answers: none yet for this account
    FirstMessage,
    /// Claude Code reports none for this account
    None,
}
impl Note {
    pub fn words(self) -> &'static str {
        match self {
            Note::ApiKey => "API key: no plan limits, billed per use.",
            Note::FirstMessage => "Plan limits show after Claude's first answer.",
            Note::None => "Plan limits are not available for this account.",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shown { pub plan: Option<String>, pub limits: Vec<Limit>, pub note: Option<Note> }

/// What /usage shows: get_usage's own windows when it has them, else the last ones Claude Code sent for this account
/// with its answers, else one line saying why there are none.
pub fn shown(d: &Value, seen: &Seen, auth: Auth) -> Shown {
    let rl = &d["rate_limits"];
    let mut limits: Vec<Limit> = vec![];
    if rl.is_object() {
        for (k, _, label) in WINDOWS { let r = &rl[k]; if r.is_object() { limits.push(Limit { label, used: r["utilization"].as_f64().unwrap_or(0.) / 100., resets: when(&r["resets_at"]) }); } }
    } else {
        for (_, k, label) in WINDOWS { if let Some(w) = k.and_then(|k| seen.get(k)) { limits.push(Limit { label, used: w.used, resets: (w.resets > 0).then_some(w.resets) }); } }
    }
    let plan = d["subscription_type"].as_str().filter(|p| !p.is_empty()).map(capital)
        .or_else(|| (auth == Auth::Token).then(|| "Subscription (token)".to_string()));
    let note = limits.is_empty().then(|| match auth { Auth::ApiKey => Note::ApiKey, Auth::Token => Note::FirstMessage, Auth::Other => Note::None });
    Shown { plan, limits, note }
}

/// A reset time as Claude Code gives it: unix seconds, or an ISO time ("2026-12-08T15:00:00Z"); null: not started.
pub fn when(v: &Value) -> Option<u64> {
    if let Some(n) = v.as_f64() { return (n > 0.).then_some(n as u64) }
    v.as_str().and_then(parse_iso)
}
/// "2026-12-08T15:00:00Z" (or with a fraction and an offset of Z) → unix seconds.
pub fn parse_iso(s: &str) -> Option<u64> {
    let d: Vec<u64> = s.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).take(6).map(|x| x.parse().unwrap_or(0)).collect();
    if d.len() < 6 { return None }
    let (y, m, day) = (d[0] as i64, d[1] as i64, d[2] as i64);
    let (y2, m2) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y2.div_euclid(400); let yoe = y2 - era * 400; let doy = (153 * m2 + 2) / 5 + day - 1; let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(((era * 146097 + doe - 719468) * 86400) as u64 + d[3] * 3600 + d[4] * 60 + d[5])
}
/// How long until a reset, in a few letters: "2d", "3h 12m", "8m", "now".
pub fn until(at: u64, now: u64) -> String {
    let secs = at as i64 - now as i64;
    if secs <= 0 { return "now".into() }
    let h = secs / 3600; if h >= 48 { format!("{}d", (h as f64 / 24.).round()) } else if h >= 1 { format!("{h}h {}m", (secs % 3600) / 60) } else { format!("{}m", (secs / 60).max(1)) }
}
fn capital(s: &str) -> String { let mut c = s.chars(); match c.next() { Some(f) => f.to_uppercase().collect::<String>() + c.as_str(), None => String::new() } }

#[cfg(test)]
mod tests {
    use super::*;
    /// (0.15.0) The book keeps each account's last windows on disk: a restart reads them back; a window an answer did
    /// not carry stays; an older report never wins; two accounts never mix; the key never names the secret.
    #[test]
    fn plan_limits_are_kept_per_account_and_survive_a_restart() {
        let d = std::env::temp_dir().join(format!("tern-plan-book-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        let f = d.join("plan-limits.json");
        let (a, b) = (acct_key([("CLAUDE_CODE_OAUTH_TOKEN", "sk-ant-oat01-secret-A")]), acct_key([("ANTHROPIC_API_KEY", "sk-ant-api03-secret-B")]));
        assert!(a.starts_with("k:") && a != b && !a.contains("secret") && acct_key([("PATH", "/bin")]) == "login");
        assert_eq!(acct_key([("CLAUDE_CODE_OAUTH_TOKEN", "sk-ant-oat01-secret-A")]), a, "one account is one key");
        let w = |used: f64| Some(Window5 { used, resets: 1_900_000_000 });
        assert!(note(&f, &a, Seen { five: w(0.4), week: w(0.2), at: 10 }));
        assert!(note(&f, &a, Seen { five: w(0.5), week: None, at: 20 }), "an answer with the 5-hour window only");
        assert!(!note(&f, &a, Seen { five: w(0.1), week: None, at: 15 }), "an older report never wins");
        assert_eq!(seen(&f, &a), Seen { five: w(0.5), week: w(0.2), at: 20 });
        assert_eq!(seen(&f, &b), Seen::default(), "another account has none");
        // a restart: the memory is gone, the file is read again
        BOOKS.lock().unwrap().as_mut().unwrap().remove(&f);
        assert_eq!(seen(&f, &a), Seen::default(), "memory only until loaded");
        load(&f);
        assert_eq!(seen(&f, &a), Seen { five: w(0.5), week: w(0.2), at: 20 });
        assert!(!std::fs::read_to_string(&f).unwrap().contains("secret"), "no secret on disk");
        let _ = std::fs::remove_dir_all(&d);
    }

    fn rec(name: &str) -> Value { serde_json::from_str(&std::fs::read_to_string(format!("{}/tests/claude-cli/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()).unwrap() }

    /// Signed in with claude.ai: get_usage's plan and windows (a window not started has no reset).
    #[test]
    fn a_claude_ai_sign_in_shows_its_plan_and_windows() {
        let mut d = rec("get_usage.json");
        d["subscription_type"] = "max".into();
        d["rate_limits"]["five_hour"]["resets_at"] = Value::Null;
        d["rate_limits"]["seven_day"]["resets_at"] = "2026-12-20T15:00:00Z".into();
        let s = shown(&d, &Seen::default(), Auth::Other);
        assert_eq!(s.plan.as_deref(), Some("Max"));
        assert_eq!(s.limits, vec![Limit { label: "5-hour window", used: 0.35, resets: None }, Limit { label: "Weekly window", used: 0.5, resets: parse_iso("2026-12-20T15:00:00Z") }]);
        assert_eq!(s.note, None);
    }
    /// A token from `claude setup-token` (the owner's case): get_usage has no limits; the ones Claude Code sent with
    /// its answers show, with their resets; before any answer one line says when they come.
    #[test]
    fn a_token_shows_the_limits_its_answers_brought() {
        let d = rec("get_usage_token.json");
        let ev: Value = serde_json::from_str(&std::fs::read_to_string(format!("{}/tests/claude-cli/rate_limit_event.json", env!("CARGO_MANIFEST_DIR"))).unwrap()).unwrap();
        // the stream's event, read as the chat reads it
        let evs = crate::core::claude::parse(&ev.to_string(), "/");
        let mut seen = Seen::default();
        for e in evs { if let crate::core::claude::Ev::Rate { five, week } = e { seen = Seen { five, week, at: 1 }; } }
        let s = shown(&d, &seen, Auth::Token);
        assert_eq!(s.plan.as_deref(), Some("Subscription (token)"));
        assert_eq!(s.limits, vec![Limit { label: "5-hour window", used: 0.25, resets: Some(1797682800) }, Limit { label: "Weekly window", used: 0.6, resets: Some(1797739200) }]);
        assert_eq!(s.note, None);
        let before = shown(&d, &Seen::default(), Auth::Token);
        assert!(before.limits.is_empty());
        assert_eq!(before.note, Some(Note::FirstMessage));
        assert_eq!(Note::FirstMessage.words(), "Plan limits show after Claude's first answer.");
    }
    /// An API key: no plan limits, said in one line (the screen shows the session's cost under it).
    #[test]
    fn an_api_key_says_it_has_no_plan_limits() {
        let d = rec("get_usage_apikey.json");
        let s = shown(&d, &Seen::default(), Auth::ApiKey);
        assert_eq!((s.plan, s.limits.len(), s.note), (None, 0, Some(Note::ApiKey)));
        assert!(d["session"]["total_cost_usd"].is_number(), "the session's cost is there");
    }
    #[test]
    fn resets_read_both_ways() {
        assert_eq!(when(&Value::Null), None);
        assert_eq!(when(&serde_json::json!(1797739200)), Some(1797739200));
        assert_eq!(when(&serde_json::json!("1970-01-02T00:00:00Z")), Some(86400));
        assert_eq!(until(100, 200), "now");
        assert_eq!(until(200 + 3 * 3600 + 12 * 60, 200), "3h 12m");
        assert_eq!(until(200 + 72 * 3600, 200), "3d");
    }
}
