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
use crate::core::claude::Window5;
use serde_json::Value;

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

/// The last plan windows Claude Code sent for an account (its stream's `rate_limit_event`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen { pub five: Option<Window5>, pub week: Option<Window5> }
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
        for e in evs { if let crate::core::claude::Ev::Rate { five, week } = e { seen = Seen { five, week }; } }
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
