//! A project's Claude sessions working as a team: one can hand another a task (a brief), the other's answer comes back
//! as its report when it finishes; finished work lands in the project's Inbox to review. Only the sessions of the same
//! project see each other (never another project, never another Mac's sessions unless it is that project).
use serde::{Deserialize, Serialize};

fn is_zero(n: &u32) -> bool { *n == 0 }

/// A task one session handed another.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct TeamTask {
    pub id: String,
    /// the session that sent it (the one the report goes back to); empty: the user or an automation
    pub from: String,
    pub to: String,
    pub title: String,
    pub brief: String,
    /// "sent" (waiting its turn), "working", "done", "failed"
    pub status: String,
    pub created: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub done_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub report: Option<String>,
    /// an automation run waiting for this report
    #[serde(default, skip_serializing_if = "Option::is_none")] pub run: Option<String>,
    /// the files its turn changed (from its checkpoint, also by shell commands)
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub files: Vec<String>,
    /// a tern_send is waiting for this report itself (the "📬 Report" message is not sent too)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub waiter: bool,
    /// how many times Tern sent it back because its checks failed (fix until the checks pass)
    #[serde(default, skip_serializing_if = "is_zero")] pub fix_round: u32,
    /// the task this one follows up (a send back, a fix round): its Inbox item carries on that one's
    #[serde(default, skip_serializing_if = "Option::is_none")] pub parent: Option<String>,
    /// the pull request whose failing CI this task fixes
    #[serde(default, skip_serializing_if = "Option::is_none")] pub ci: Option<String>,
}

/// Something finished, to look at: a task's report, an automation run, a review.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct InboxItem {
    pub id: String,
    /// "task", "run", "review"
    pub kind: String,
    pub title: String,
    pub summary: String,
    /// the session that did it
    #[serde(default, skip_serializing_if = "Option::is_none")] pub sid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub task: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub automation: Option<String>,
    /// files it changed
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub files: Vec<String>,
    /// checks Tern ran itself: (command, passed, last lines)
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub checks: Vec<(String, bool, String)>,
    /// "new", "seen", "approved", "sent back", "dismissed"
    pub state: String,
    pub created: u64,
    #[serde(default)] pub failed: bool,
    /// what was asked (the task's brief), to compare with what was done
    #[serde(default, skip_serializing_if = "String::is_empty")] pub asked: String,
    /// the pull request opened for it
    #[serde(default, skip_serializing_if = "Option::is_none")] pub pr: Option<String>,
    /// the report to send to whoever handed the task out, once Tern has checked the work (with the checks' result)
    #[serde(default, skip_serializing_if = "Option::is_none")] pub hold: Option<(String, String)>,
    /// its pull request's CI as Tern last saw it: "running", "passing", "failing", "no checks", "merged", "closed" ("" not looked yet)
    #[serde(default, rename = "prCi", skip_serializing_if = "String::is_empty")] pub pr_ci: String,
    /// the failing checks' names (when "failing")
    #[serde(default, rename = "prNote", skip_serializing_if = "String::is_empty")] pub pr_note: String,
}

/// A pull request's state from `gh pr view --json state,statusCheckRollup`: (state, failing check names).
pub fn pr_ci_of(v: &serde_json::Value) -> (String, String) {
    match v["state"].as_str().unwrap_or("") { "MERGED" => return ("merged".into(), String::new()), "CLOSED" => return ("closed".into(), String::new()), _ => {} }
    let checks = v["statusCheckRollup"].as_array().cloned().unwrap_or_default();
    let (mut bad, mut wait) = (vec![], false);
    for c in &checks {
        let name = c["name"].as_str().or(c["context"].as_str()).unwrap_or("check").to_string();
        // a check run: status, then conclusion; a commit status: state
        let st = c["conclusion"].as_str().filter(|x| !x.is_empty()).or(c["state"].as_str()).unwrap_or("");
        let done = c["status"].as_str().map_or(true, |x| x == "COMPLETED");
        if !done || st == "PENDING" || st == "EXPECTED" || st.is_empty() { wait = true; continue }
        if matches!(st, "FAILURE" | "ERROR" | "TIMED_OUT" | "CANCELLED" | "ACTION_REQUIRED" | "STARTUP_FAILURE") && !bad.contains(&name) { bad.push(name); }
    }
    if !bad.is_empty() { ("failing".into(), bad.join(", ")) } else if wait { ("running".into(), String::new()) } else if checks.is_empty() { ("no checks".into(), String::new()) } else { ("passing".into(), String::new()) }
}

pub fn now() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0) }

/// The first line of a task message, so the receiving chat shows where it came from.
pub const TASK_MARK: &str = "📨 Task from ";
pub const REPORT_MARK: &str = "📬 Report from ";

/// What the receiving session sees: who sent it, the brief, and that its last answer goes back as the report.
pub fn task_message(from_title: &str, task_id: &str, title: &str, brief: &str) -> String {
    format!("{TASK_MARK}{from_title} · {title} (task {task_id})\n\n{brief}\n\n— When you are done, end with a short report: what you did, the files you changed, the checks you ran and their result, and anything still open. That last answer is sent back to {from_title} automatically.")
}
/// What the sender gets back.
pub fn report_message(worker: &str, task_id: &str, title: &str, ok: bool, report: &str) -> String {
    format!("{REPORT_MARK}{worker} · {title} (task {task_id}{})\n\n{}", if ok { "" } else { ", stopped with an error" }, if report.trim().is_empty() { "(no answer text)".to_string() } else { report.trim().to_string() })
}

/// The answer of the turn that just ended: the text Claude wrote after the last message it was sent.
pub fn last_answer(msgs: &[crate::core::claude::Msg]) -> String {
    use crate::core::claude::Msg;
    let start = msgs.iter().rposition(|m| matches!(m, Msg::User { .. })).map(|i| i + 1).unwrap_or(0);
    let parts: Vec<&str> = msgs[start..].iter().filter_map(|m| if let Msg::Text { text, .. } = m { Some(text.as_str()) } else { None }).collect();
    // the final text block is the answer; earlier ones were said along the way
    let s = parts.last().copied().unwrap_or("");
    let s: String = s.chars().take(12_000).collect();
    s
}

/// Sessions that changed the same file without their own worktrees: (file, the sessions) — Tern tells the user.
pub fn overlaps(touched: &[(String, Vec<String>)]) -> Vec<(String, Vec<String>)> {
    let mut by_file: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    for (sid, files) in touched { for f in files { let v = by_file.entry(f.clone()).or_default(); if !v.contains(sid) { v.push(sid.clone()); } } }
    by_file.into_iter().filter(|(_, v)| v.len() > 1).collect()
}

/// The permission mode of a session a manager adds: the one asked for, else the manager's own (a worker of a manager
/// in Auto is in Auto). A worker never gets more than its manager in one step: bypassPermissions only from a manager
/// that has it.
pub fn worker_mode(asked: Option<&str>, manager: Option<&str>) -> Option<String> {
    let manager = manager.filter(|m| !m.is_empty());
    match asked.filter(|m| !m.is_empty()) {
        None => manager.map(String::from),
        Some("bypassPermissions") if manager != Some("bypassPermissions") => manager.map(String::from),
        Some(m) => Some(m.to_string()),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn worker_takes_the_managers_mode() {
        use super::worker_mode as w;
        assert_eq!(w(None, Some("auto")).as_deref(), Some("auto"));
        assert_eq!(w(Some(""), Some("plan")).as_deref(), Some("plan"));
        assert_eq!(w(Some("acceptEdits"), Some("auto")).as_deref(), Some("acceptEdits"));
        assert_eq!(w(Some("bypassPermissions"), Some("auto")).as_deref(), Some("auto"));
        assert_eq!(w(Some("bypassPermissions"), Some("bypassPermissions")).as_deref(), Some("bypassPermissions"));
        assert_eq!(w(None, None), None);
    }

    use super::*;
    use crate::core::claude::Msg;
    #[test]
    fn the_answer_is_the_last_text_after_the_task() {
        let msgs = vec![Msg::User { text: "old".into(), images: vec![] }, Msg::Text { text: "old answer".into(), streaming: false, open: false },
            Msg::User { text: "task".into(), images: vec![] }, Msg::Text { text: "looking…".into(), streaming: false, open: false }, Msg::Text { text: "Done: fixed login.".into(), streaming: false, open: false }];
        assert_eq!(last_answer(&msgs), "Done: fixed login.");
        assert!(task_message("Manager", "t1", "Fix login", "Make it work").starts_with(TASK_MARK));
        assert!(report_message("Worker", "t1", "Fix login", true, "ok").contains("ok"));
    }
    #[test]
    fn two_sessions_on_one_file_are_an_overlap() {
        let o = overlaps(&[("a".into(), vec!["x.ts".into(), "y.ts".into()]), ("b".into(), vec!["y.ts".into()])]);
        assert_eq!(o, vec![("y.ts".to_string(), vec!["a".to_string(), "b".to_string()])]);
    }
}

#[cfg(test)]
mod pr_tests {
    use super::pr_ci_of;
    use serde_json::json;
    #[test]
    fn reads_a_pull_requests_ci() {
        assert_eq!(pr_ci_of(&json!({"state": "MERGED", "statusCheckRollup": []})).0, "merged");
        assert_eq!(pr_ci_of(&json!({"state": "CLOSED"})).0, "closed");
        assert_eq!(pr_ci_of(&json!({"state": "OPEN", "statusCheckRollup": []})).0, "no checks");
        let run = |status: &str, concl: &str, name: &str| json!({"__typename": "CheckRun", "name": name, "status": status, "conclusion": concl});
        assert_eq!(pr_ci_of(&json!({"state": "OPEN", "statusCheckRollup": [run("COMPLETED", "SUCCESS", "build"), run("COMPLETED", "SKIPPED", "lint")]})).0, "passing");
        assert_eq!(pr_ci_of(&json!({"state": "OPEN", "statusCheckRollup": [run("COMPLETED", "SUCCESS", "build"), run("IN_PROGRESS", "", "test")]})).0, "running");
        // a failure shows while others still run, each name once
        assert_eq!(pr_ci_of(&json!({"state": "OPEN", "statusCheckRollup": [run("COMPLETED", "FAILURE", "test"), run("COMPLETED", "FAILURE", "test"), run("QUEUED", "", "build"), {"__typename": "StatusContext", "context": "ci/legacy", "state": "ERROR"}]})), ("failing".into(), "test, ci/legacy".into()));
        assert_eq!(pr_ci_of(&json!({"state": "OPEN", "statusCheckRollup": [{"__typename": "StatusContext", "context": "x", "state": "PENDING"}]})).0, "running");
    }
}

/// (0.11.0) A project's checks as a Claude Code hook too (the person's choice: it also acts in the CLI and VS Code for
/// everyone in the repository): a Stop hook in the project's `.claude/settings.json` runs them when Claude finishes; one
/// that fails makes Claude go on once with what failed (exit 2), as Claude Code's own quality gates do. Other settings
/// and hooks there are kept; Tern's own entry is replaced (none when the list is empty).
pub fn write_check_hooks(root: &str, checks: &[String]) -> Result<String, String> {
    const MARK: &str = "# tern-project-checks";
    let p = std::path::Path::new(root).join(".claude").join("settings.json");
    let mut v: serde_json::Value = match std::fs::read_to_string(&p) { Ok(t) => serde_json::from_str(&t).map_err(|e| format!("{}: not JSON ({e}); not changed", p.display()))?, Err(_) => serde_json::json!({}) };
    if !v.is_object() { return Err(format!("{}: not an object; not changed", p.display())) }
    let stop = v["hooks"]["Stop"].as_array().cloned().unwrap_or_default();
    let mut keep: Vec<serde_json::Value> = stop.into_iter().filter(|g| !g["hooks"].as_array().is_some_and(|h| h.iter().any(|x| x["command"].as_str().is_some_and(|c| c.contains(MARK))))).collect();
    if !checks.is_empty() {
        let all = checks.iter().map(|c| format!("{{ {}; }}", c.trim())).collect::<Vec<_>>().join(" && ");
        let cmd = format!("{MARK}\nin=$(cat); case \"$in\" in *'\"stop_hook_active\":true'*) exit 0;; esac; log=$(mktemp) || exit 0; ( {all} ) >\"$log\" 2>&1 || {{ echo 'A project check failed: fix it before you finish.' >&2; tail -n 40 \"$log\" >&2; rm -f \"$log\"; exit 2; }}; rm -f \"$log\"");
        keep.push(serde_json::json!({ "hooks": [{ "type": "command", "command": cmd, "timeout": 600 }] }));
    }
    if !v["hooks"].is_object() { v["hooks"] = serde_json::json!({}); }
    if keep.is_empty() { if let Some(h) = v["hooks"].as_object_mut() { h.remove("Stop"); } } else { v["hooks"]["Stop"] = serde_json::Value::Array(keep); }
    if v["hooks"].as_object().is_some_and(|h| h.is_empty()) { if let Some(o) = v.as_object_mut() { o.remove("hooks"); } }
    if let Some(d) = p.parent() { std::fs::create_dir_all(d).map_err(|e| e.to_string())?; }
    // written whole or not at all (a temporary file, then renamed)
    let tmp = p.with_extension(format!("json.tern-{}", std::process::id()));
    std::fs::write(&tmp, serde_json::to_string_pretty(&v).unwrap_or_default() + "\n").map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &p).map_err(|e| { let _ = std::fs::remove_file(&tmp); e.to_string() })?;
    Ok(if checks.is_empty() { format!("No checks: Tern's hook taken out of {}", p.display()) } else { format!("Also a Claude Code Stop hook in {} (it acts in the CLI and VS Code too)", p.display()) })
}

#[cfg(test)]
mod check_hooks_tests {
    /// (0.11.0) Checks as a Claude Code Stop hook: other settings and hooks stay; a failing check makes Claude go on once
    /// (exit 2, what failed on stderr), never twice in a row (stop_hook_active); passing checks let it stop; an empty
    /// list takes Tern's hook out and leaves the rest.
    #[test]
    fn project_checks_become_a_stop_hook_and_go_again() {
        let d = std::env::temp_dir().join(format!("tern-check-hooks-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(d.join(".claude")).unwrap();
        let other = serde_json::json!({"hooks": [{"type": "command", "command": "echo mine"}]});
        std::fs::write(d.join(".claude/settings.json"), serde_json::json!({"model": "opus", "hooks": {"Stop": [other.clone()], "PreToolUse": [{"matcher": "Bash", "hooks": []}]}}).to_string()).unwrap();
        let root = d.to_string_lossy().to_string();
        super::write_check_hooks(&root, &["test -f ok.txt".into()]).unwrap();
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(d.join(".claude/settings.json")).unwrap()).unwrap();
        let stop = v["hooks"]["Stop"].as_array().unwrap();
        let cmd = stop[1]["hooks"][0]["command"].as_str().unwrap().to_string();
        let run = |input: &str| { use std::io::Write; let mut c = std::process::Command::new("/bin/sh").arg("-c").arg(&cmd).current_dir(&d).stdin(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap(); c.stdin.take().unwrap().write_all(input.as_bytes()).unwrap(); let o = c.wait_with_output().unwrap(); (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stderr).to_string()) };
        let failed = run(r#"{"stop_hook_active":false}"#);
        let again = run(r#"{"stop_hook_active":true}"#);
        std::fs::write(d.join("ok.txt"), "").unwrap();
        let passed = run(r#"{"stop_hook_active":false}"#);
        super::write_check_hooks(&root, &[]).unwrap();
        let after: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(d.join(".claude/settings.json")).unwrap()).unwrap();
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!(v["model"], "opus"); assert_eq!(stop[0], other, "the person's own Stop hook stays"); assert!(v["hooks"]["PreToolUse"].is_array());
        assert_eq!(failed.0, 2, "a failing check makes Claude go on"); assert!(failed.1.contains("A project check failed"), "{}", failed.1);
        assert_eq!(again.0, 0, "never twice in a row");
        assert_eq!(passed.0, 0, "passing: it stops");
        assert_eq!(after["hooks"]["Stop"], serde_json::json!([other]), "only Tern's hook is taken out");
    }
}
