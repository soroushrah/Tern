//! What a machine's automations (serverauto2.rs) need around them: time in the person's own zone (a schedule is in
//! the user's zone, an IANA name; a time skipped by daylight saving runs at the next valid time and a repeated one runs
//! once), and the web addresses their webhooks call (`/hook/<token>`: answered at once, the run started after). (0.13.0)
//! The older automations of steps that ran here (0.6.6) are gone; their saved files (`auto/`) are left unread.
use super::host::{self, Inner};
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------- time, in the automation's own zone
/// Now in a time zone (IANA; "" or unknown: the machine's): (hour, minute), the day's start (ms), the weekday ("mon"…).
pub fn local_in(tz: &str, now_ms: u64) -> ((u32, u32), u64, String) {
    let z = zone(tz);
    let Ok(ts) = jiff::Timestamp::from_millisecond(now_ms as i64) else { return ((0, 0), 0, String::new()) };
    let zdt = ts.to_zoned(z);
    let day0 = zdt.start_of_day().map(|d| d.timestamp().as_millisecond() as u64).unwrap_or(0);
    let wd = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"][zdt.weekday().to_monday_zero_offset() as usize].to_string();
    ((zdt.hour() as u32, zdt.minute() as u32), day0, wd)
}
fn zone(tz: &str) -> jiff::tz::TimeZone { if tz.is_empty() { jiff::tz::TimeZone::system() } else { jiff::tz::TimeZone::get(tz).unwrap_or_else(|_| jiff::tz::TimeZone::system()) } }
/// Whether "every day at HH:MM" (on these days; empty: every day) is due now, in its zone, when it last ran at `last`.
/// It counts from the first moment that time means that day: a time a daylight-saving change skips runs at the next
/// valid time, a time it repeats runs once. A time that is not one of the day ("09:60") never runs, never panics.
pub fn due_at(at: &str, days: &[String], last: u64, now_ms: u64, tz: &str) -> bool {
    let (hm, _, wd) = local_in(tz, now_ms);
    if !days.is_empty() && !days.iter().any(|d| d.to_lowercase().starts_with(&wd)) { return false }
    if !crate::core::automation::valid_at(at) { return false }
    let (h, m) = at.split_once(':').map(|(h, m)| (h.trim().parse::<i8>().unwrap_or(9), m.trim().parse::<i8>().unwrap_or(0))).unwrap_or((9, 0));
    if hm < (h as u32, m as u32) { return false }
    let z = zone(tz);
    let Ok(ts) = jiff::Timestamp::from_millisecond(now_ms as i64) else { return false };
    let date = ts.to_zoned(z.clone()).date();
    // the earliest instant that wall time means today (in a skipped hour: read with the offset after it, an instant
    // before the change; a repeated hour: the first)
    let a = z.to_ambiguous_zoned(date.at(h, m, 0, 0));
    let Some(target) = [a.clone().earlier(), a.later()].into_iter().flatten().map(|x| x.timestamp().as_millisecond() as u64).min() else { return false };
    last < target
}
/// This machine's zone.
pub fn here_zone() -> String { jiff::tz::TimeZone::system().iana_name().unwrap_or("").to_string() }

// ---------------------------------------------------------------- webhooks
#[cfg(test)] use crate::core::automation::{hmac_sha256, hook_ok};
/// Listen for webhooks of this machine's automations (`/hook/<token>` on every address): answered at once (202), the
/// run started after.
/// The same, on one address only (this Mac's engine: 127.0.0.1).
pub fn listen_hooks_on(inner: Arc<Inner>, at: &'static str, port: u16) {
    super::rt().spawn(async move {
        let Ok(l) = tokio::net::TcpListener::bind((at, port)).await else { host::notify_ui(&inner, "Webhooks", &format!("Port {port} is taken: webhooks of automations cannot come in")); return };
        let seen: Arc<Mutex<Vec<String>>> = Default::default();
        while let Ok((mut s, _)) = l.accept().await {
            let (inner, seen) = (inner.clone(), seen.clone());
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let mut buf = vec![0u8; 1024 * 1024]; let mut n = 0; let mut head_end = None;
                let read = async { loop {
                    let Ok(k) = s.read(&mut buf[n..]).await else { return false }; if k == 0 { return head_end.is_some() } n += k;
                    if head_end.is_none() { head_end = buf[..n].windows(4).position(|w| w == b"\r\n\r\n"); }
                    if let Some(i) = head_end { let head = String::from_utf8_lossy(&buf[..i]).to_lowercase(); let len = head.lines().find_map(|l| l.strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0); if n >= i + 4 + len { return true } }
                    if n == buf.len() { return false }
                } };
                let ok = tokio::time::timeout(std::time::Duration::from_secs(10), read).await.unwrap_or(false);
                let reply = |code: &str| format!("HTTP/1.1 {code}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                let Some(i) = head_end.filter(|_| ok) else { let _ = s.write_all(reply("400 Bad Request").as_bytes()).await; return };
                let head = String::from_utf8_lossy(&buf[..i]).to_string(); let body = buf[i + 4..n].to_vec();
                // only a POST runs it (a link preview, a prefetch or a crawler's GET never does)
                if head.lines().next().and_then(|l| l.split_whitespace().next()) != Some("POST") { let _ = s.write_all(format!("HTTP/1.1 405 Method Not Allowed\r\nAllow: POST\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await; return }
                let path = head.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("").to_string();
                let token = path.strip_prefix("/hook/").map(|t| t.split('?').next().unwrap_or("").to_string()).filter(|t| t.len() >= 16);
                // (0.8.2) an automation of Agents v2: its own checks, and its card goes to the queue
                if let Some(t) = token.as_deref() { let r = { let mut sn = seen.lock().unwrap_or_else(|e| e.into_inner()); super::serverauto2::hook(&inner, t, &head, &body, &mut sn) }; if let Some((code, word)) = r { let _ = s.write_all(format!("HTTP/1.1 {code} {word}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await; return } }
                let _ = s.write_all(reply("404 Not Found").as_bytes()).await;
            });
        }
    });
}


#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_schedule_runs_at_the_users_time_in_their_zone() {
        // 2026-03-29: Berlin moves 02:00 → 03:00 (02:30 never happens); 2026-10-25: back 03:00 → 02:00 (02:30 twice)
        let ms = |s: &str| s.parse::<jiff::Timestamp>().unwrap().as_millisecond() as u64;
        assert_eq!(local_in("Europe/Berlin", ms("2026-07-01T07:00:00Z")).0, (9, 0), "summer: UTC+2");
        assert_eq!(local_in("Asia/Kuala_Lumpur", ms("2026-07-01T01:00:00Z")).0, (9, 0));
        assert_eq!(local_in("Europe/Berlin", ms("2026-07-01T07:00:00Z")).2, "wed");
        let z = "Europe/Berlin";
        // the skipped 02:30: at 01:59 not yet, at 03:00 (the next valid time) it runs, once
        assert!(!due_at("02:30", &[], 0, ms("2026-03-29T00:59:00Z"), z));
        let at3 = ms("2026-03-29T01:00:00Z"); assert_eq!(local_in(z, at3).0, (3, 0)); assert!(due_at("02:30", &[], 0, at3, z), "the skipped 02:30 runs at 03:00");
        assert!(!due_at("02:30", &[], at3, ms("2026-03-29T01:20:00Z"), z), "once");
        // the repeated 02:30 on the fall-back day: once
        let first = ms("2026-10-25T00:30:00Z"); assert_eq!(local_in(z, first).0, (2, 30)); assert!(due_at("02:30", &[], 0, first, z));
        let second = ms("2026-10-25T01:30:00Z"); assert!(!due_at("02:30", &[], first, second, z), "the repeated hour does not run it again");
        // an ordinary day: due from 09:00, once; only on its days
        let wed = vec!["wed".to_string()];
        assert!(due_at("09:00", &wed, 0, ms("2026-07-01T07:05:00Z"), z) && !due_at("09:00", &wed, ms("2026-07-01T07:05:00Z"), ms("2026-07-01T09:00:00Z"), z));
        assert!(!due_at("09:00", &wed, 0, ms("2026-07-02T07:05:00Z"), z), "Thursday is not one of its days");
        // the same wall time in another zone is another instant
        assert!(!due_at("09:00", &[], 0, ms("2026-07-01T07:05:00Z"), "America/New_York"), "09:00 in New York is later");
        // an unknown zone: the machine's own, never a crash; a time that does not exist never runs, never panics
        let _ = local_in("Mars/Olympus", ms("2026-07-01T07:00:00Z"));
        for at in ["09:60", "9:99", "08:-5"] { let r = std::panic::catch_unwind(|| due_at(at, &[], 0, ms("2026-07-01T10:05:00Z"), "UTC")); assert_eq!(r.ok(), Some(false), "{at}"); }
    }
    #[test]
    fn a_webhook_needs_its_signature_and_runs_once_per_delivery() {
        // GitHub's own example (docs.github.com, "Validating webhook deliveries")
        let (secret, body) = ("It's a Secret to Everybody", b"Hello, World!".as_slice());
        let good = "x-hub-signature-256: sha256=757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17\r\nx-github-delivery: d1";
        let mut seen = vec![];
        assert_eq!(hook_ok(secret, good, body, &mut seen), Ok(()));
        assert_eq!(hook_ok(secret, good, body, &mut seen), Err("delivered already"));
        assert_eq!(hook_ok(secret, "x-hub-signature-256: sha256=00\r\nx-github-delivery: d2", body, &mut seen), Err("wrong signature"));
        assert_eq!(hook_ok(secret, "x-github-delivery: d3", body, &mut seen), Err("no signature"));
    }
    /// The HMAC is right for the RFC 4231 cases, with a key longer than a block too.
    #[test]
    fn review_066_hmac_matches_rfc_4231() {
        let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        assert_eq!(hex(&hmac_sha256(&[0x0b; 20], b"Hi There")), "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7");
        assert_eq!(hex(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
        assert_eq!(hex(&hmac_sha256(&[0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First")), "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54");
        let mut seen = vec![];
        for sig in ["", "sha256=", "sha1=757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17"] { assert!(hook_ok("k", &format!("x-hub-signature-256: {sig}"), b"x", &mut seen).is_err()); }
    }
}
