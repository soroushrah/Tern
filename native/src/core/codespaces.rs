//! GitHub Codespaces as a destination: what a codespace is to Tern. Talking to GitHub (sign-in, the API, setting a
//! repository up so Tern Server starts in its codespaces) is in `github.rs` (0.7.3; before, the device's own `gh`).
//! Tern Server keeps its state (its ID, the devices let in) in /workspaces, which a stop and a start keep. A codespace
//! stops by itself after its idle time (GitHub's setting): what runs there stops with it, and the UI says so.

use serde::{Deserialize, Serialize};

/// Codespaces are shown once Tern has its GitHub sign-in (an OAuth App client ID in the build: github::CLIENT_ID);
/// before that they are there for testing (TERN_CODESPACES=1).
pub fn enabled() -> bool { cfg!(test) || std::env::var("TERN_CODESPACES").is_ok_and(|v| v == "1") || super::github::client_id().is_some() }
/// Where Tern Server keeps everything inside a codespace: /workspaces survives a stop and a start (not a delete).
pub const STATE_DIR: &str = "/workspaces/.tern-server";

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Codespace {
    pub name: String,
    #[serde(default)] pub display: String,
    /// owner/repo
    #[serde(default)] pub repo: String,
    #[serde(default)] pub branch: String,
    /// Available, Shutdown, Starting, …
    #[serde(default)] pub state: String,
    #[serde(default)] pub machine: String,
    /// minutes with nobody connected before GitHub stops it
    #[serde(default)] pub idle_min: u32,
    #[serde(default)] pub last_used: String,
    /// the dev container configuration it was made from (Tern's: github::DEVCONTAINER)
    #[serde(default)] pub config: String,
    /// when it was made (GitHub's time)
    #[serde(default)] pub created: String,
    /// it has work not pushed to GitHub (changes not committed, or commits not pushed)
    #[serde(default)] pub unpushed: bool,
}

/// When GitHub stops it, in words: its idle time counts from the last use GitHub sees, and work through Tern is not
/// seen (tested live: a Tern terminal printing every minute, stopped at its idle time), so it counts from its start.
pub fn stop_words(idle_min: u32) -> String {
    let m = if idle_min == 0 { 30 } else { idle_min };
    let t = if m >= 60 && m % 60 == 0 { format!("{} hour{}", m / 60, if m == 60 { "" } else { "s" }) } else { format!("{m} min") };
    format!("{t} after it starts (work through Tern is not counted as use)")
}
/// The same, short (the globe's menu): "stops 4 h after it starts".
pub fn stop_short(idle_min: u32) -> String {
    let m = if idle_min == 0 { 30 } else { idle_min };
    if m >= 60 && m % 60 == 0 { format!("stops {} h after it starts", m / 60) } else { format!("stops {m} min after it starts") }
}
/// When GitHub stops it (ms since the epoch): its last use as GitHub sees it (work through Tern is not seen) plus its
/// idle time; 0 when GitHub did not say.
pub fn stop_at_ms(c: &Codespace) -> u64 {
    let Ok(t) = c.last_used.parse::<jiff::Timestamp>() else { return 0 };
    (t.as_millisecond().max(0) as u64) + (if c.idle_min == 0 { 30 } else { c.idle_min } as u64) * 60_000
}
/// A time of day on this device's clock ("14:05").
pub fn clock(ms: u64) -> String { jiff::Timestamp::from_millisecond(ms as i64).map(|t| t.to_zoned(jiff::tz::TimeZone::system()).strftime("%H:%M").to_string()).unwrap_or_default() }
/// Tests that stand in for GitHub (its API through a stand-in curl): one at a time.
#[cfg(test)] pub static GH_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod review_067 {
    /// B10. Claude's `tern_remote` waits 45 seconds for the window's answer, whatever the op. Starting a stopped
    /// codespace "takes a minute" (the dialog's own words), creating one takes longer, and an install over SSH
    /// downloads and starts a server. After 45 s Claude is told "Tern's window did not answer (is it open?)" while the
    /// work goes on: asked again, codespace_create makes a second codespace (billed).
    #[test]
    fn review_067_claudes_slow_remote_ops_are_waited_for() {
        let w = |op: &str| crate::core::db::mcp::wait_secs("tern_remote", &serde_json::json!({ "op": op }));
        assert!(w("codespace") >= 180, "starting a stopped codespace and Tern Server in it: waited {} s", w("codespace"));
        assert!(w("codespace_create") >= 300, "creating a codespace: waited {} s", w("codespace_create"));
        assert!(w("install") >= 180, "an install over SSH (download, start, pair): waited {} s", w("install"));
    }
}
