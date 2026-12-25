//! Live tests of the stream engine against the real Claude Code: Claude started exactly as Tern starts it
//! (`engine::Engines::start`), its lines through Tern's own `claude::parse` and `session::reduce`, and cards answered
//! with the answers Tern's buttons send (`card_response`). They use Haiku (a few cents in all) and are off by default:
//!
//!   TERN_LIVE=1 cargo test live_stream -- --ignored --nocapture --test-threads=1
//!
//! Every message kind Claude Code sends that Tern ignores is printed at the end of each test ("not handled"), so a new
//! Claude Code feature shows up here first.
#![cfg(test)]

use crate::core::claude::{self, AgentStatus, AskState, Ev, Msg, Msgs, PermState, PlanState, ToolState};
use crate::core::engine::{EngineEv, Engines, StartOpts};
use crate::core::session::{self, Convo, Status};
use crate::ui::chat::logic::card_response;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Live {
    eng: Arc<Engines>,
    rx: futures::channel::mpsc::UnboundedReceiver<(String, EngineEv)>,
    id: String,
    cwd: String,
    c: Convo,
    exited: Option<i32>,
    stderr: String,
    ignored: BTreeSet<String>,
}

fn on() -> bool { std::env::var("TERN_LIVE").is_ok() }

impl Live {
    /// A project folder of its own (a git repo with one file) and Claude in it.
    fn start(name: &str, mode: &str) -> Live {
        let cwd = std::env::temp_dir().join(format!("tern-live-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&cwd); std::fs::create_dir_all(&cwd).unwrap();
        std::fs::write(cwd.join("notes.txt"), "alpha\nbeta\ngamma\n").unwrap();
        let _ = std::process::Command::new("git").arg("init").arg("-q").current_dir(&cwd).status();
        let cwd = cwd.to_string_lossy().to_string();
        let (tx, rx) = futures::channel::mpsc::unbounded();
        let eng = Arc::new(Engines::default());
        let o = StartOpts { cwd: cwd.clone(), mode: mode.into(), model: Some("haiku".into()), ..Default::default() };
        eng.start(name, o, tx).expect("claude starts");
        Live { eng, rx, id: name.into(), cwd, c: Convo::default(), exited: None, stderr: String::new(), ignored: BTreeSet::new() }
    }
    /// A message, as Tern sends it.
    fn send(&mut self, text: &str) {
        self.c.msgs.push(Msg::User { text: text.into(), images: vec![] }); self.c.status = Status::Working; self.c.turn_t0 = Some(claude::now_ms());
        let line = json!({ "type": "user", "message": { "role": "user", "content": [{ "type": "text", "text": text }] } });
        self.eng.write(&self.id, &line.to_string()).expect("written");
    }
    /// A message while Claude works, as Tern sends it (logic::send): written at once, shown as queued.
    fn send_queued(&mut self, text: &str) {
        let uuid = crate::core::session::new_uuid();
        let line = json!({ "type": "user", "uuid": uuid, "message": { "role": "user", "content": [{ "type": "text", "text": text }] } });
        self.eng.write(&self.id, &line.to_string()).expect("written");
        self.c.queued.push(session::Queued { text: text.into(), images: vec![], uuid });
    }
    /// Send now, as Tern does (logic::send_now).
    fn send_now(&mut self) { let _ = self.eng.write(&self.id, &json!({ "type": "control_request", "request_id": format!("t{}", claude::now_ms()), "request": { "subtype": "interrupt", "send_now": true } }).to_string()); }
    fn control(&mut self, subtype: &str) { let _ = self.eng.write(&self.id, &json!({ "type": "control_request", "request_id": format!("t{}", claude::now_ms()), "request": { "subtype": subtype } }).to_string()); }
    /// Take what Claude sent so far, as Tern does.
    fn pump(&mut self) {
        while let Ok((_, ev)) = self.rx.try_recv() {
            match ev {
                EngineEv::Line(l) => {
                    if std::env::var("TERN_LIVE_RAW").is_ok() && !l.contains("\"stream_event\"") { eprintln!("RAW {}", l.chars().take(900).collect::<String>()); }
                    let evs = claude::parse(&l, &self.cwd);
                    if evs.is_empty() { if let Ok(v) = serde_json::from_str::<Value>(&l) { let k = format!("{}{}", v["type"].as_str().unwrap_or("?"), v["subtype"].as_str().map(|s| format!("/{s}")).unwrap_or_default()); if !["control_response", "stream_event", "keep_alive"].contains(&v["type"].as_str().unwrap_or("")) { self.ignored.insert(k); } } }
                    for e in evs { session::reduce(&mut self.c, e, claude::now_ms()); }
                }
                EngineEv::Stderr(e) => self.stderr.push_str(&e),
                EngineEv::Exited(c) => self.exited = Some(c),
            }
        }
    }
    /// Wait until `f` holds (or fail after `secs`), taking events meanwhile.
    fn until(&mut self, secs: u64, what: &str, f: impl Fn(&Convo) -> bool) {
        let end = Instant::now() + Duration::from_secs(secs);
        loop {
            self.pump();
            if f(&self.c) { return }
            if let Some(c) = self.exited { panic!("Claude exited ({c}) while waiting for {what}; stderr: {}", self.stderr) }
            if Instant::now() > end { self.dump(); panic!("timed out waiting for {what}") }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    /// Like idle, allowing every permission Claude asks for on the way.
    fn idle_allowing(&mut self, secs: u64) {
        let end = Instant::now() + Duration::from_secs(secs);
        loop {
            self.until(end.saturating_duration_since(Instant::now()).as_secs().max(1), "the turn to end", |c| matches!(c.status, Status::Done | Status::Idle | Status::Error) || c.msgs.iter().any(|m| matches!(m, Msg::Perm { state: PermState::Pending, .. })));
            if self.c.msgs.iter().any(|m| matches!(m, Msg::Perm { state: PermState::Pending, .. })) { self.answer(Some("allow"), None); continue }
            return
        }
    }
    fn idle(&mut self, secs: u64) { self.until(secs, "the turn to end", |c| matches!(c.status, Status::Done | Status::Idle | Status::Error)); }
    /// Answer the open card as Tern's buttons do.
    fn answer(&mut self, decision: Option<&str>, answers: Option<std::collections::HashMap<String, String>>) {
        let card = self.c.msgs.iter().find(|m| matches!(m, Msg::Perm { state: PermState::Pending, .. } | Msg::Ask { state: AskState::Pending, .. } | Msg::Plan { state: PlanState::Pending, .. })).cloned().expect("a card is open");
        let id = match &card { Msg::Perm { id, .. } | Msg::Ask { id, .. } | Msg::Plan { id, .. } => id.clone(), _ => unreachable!() };
        let (resp, _) = card_response(&card, decision, None, answers.clone()).unwrap();
        self.eng.write(&self.id, &json!({ "type": "control_response", "response": { "subtype": "success", "request_id": id, "response": resp } }).to_string()).unwrap();
        let ok = decision != Some("deny");
        self.c.msgs.each_mut(|m| m.is_card(&id), |m| match m {
            Msg::Ask { state, answers: a, .. } => { *state = AskState::Answered; *a = answers.clone(); }
            Msg::Plan { state, .. } => { *state = if ok { PlanState::Approved } else { PlanState::Rejected }; }
            Msg::Perm { state, .. } => { *state = if ok { PermState::Allowed } else { PermState::Denied }; }
            _ => {}
        });
        self.c.status = Status::Working;
    }
    fn text(&self) -> String { self.c.msgs.iter().filter_map(|m| if let Msg::Text { text, .. } = m { Some(text.as_str()) } else { None }).collect::<Vec<_>>().join("\n") }
    fn tools(&self) -> Vec<&claude::Tool> { fn walk<'a>(l: &'a Msgs, out: &mut Vec<&'a claude::Tool>) { for m in l { if let Msg::Tool(t) = m { out.push(t); walk(&t.kids, out); } } } let mut v = vec![]; walk(&self.c.msgs, &mut v); v }
    fn dump(&self) {
        eprintln!("--- status {:?}, {} messages", self.c.status, self.c.msgs.len());
        for m in &self.c.msgs { eprintln!("  {}", serde_json::to_string(m).unwrap_or_default().chars().take(220).collect::<String>()); }
    }
    fn report(&self) { eprintln!("[{}] not handled by Tern: {:?}", self.id, self.ignored); }
}
impl Drop for Live { fn drop(&mut self) { self.eng.stop(&self.id); let _ = std::fs::remove_dir_all(&self.cwd); } }

fn needs_mcp_time() { std::thread::sleep(Duration::from_secs(8)); }

/// A plain turn: text, the end of the turn with its cost, nothing left working.
#[test]
#[ignore]
fn live_stream_plain_turn() {
    if !on() { return }
    let mut l = Live::start("plain", "acceptEdits"); needs_mcp_time();
    l.send("Reply with exactly: pong");
    l.idle(90);
    assert_eq!(l.c.status, Status::Done, "the turn ended well");
    assert!(l.text().to_lowercase().contains("pong"), "the answer: {}", l.text());
    assert!(l.c.msgs.iter().any(|m| matches!(m, Msg::Turn { .. })), "the turn's cost and time are shown");
    assert!(l.c.turn_t0.is_none(), "the status line's timer stopped");
    assert!(!l.c.msgs.iter().any(|m| matches!(m, Msg::Text { streaming: true, .. } | Msg::Thinking { streaming: true, .. })), "nothing still streaming");
    l.report();
}

/// A question card: Claude waits, the answer goes back, Claude uses it.
#[test]
#[ignore]
fn live_stream_question() {
    if !on() { return }
    let mut l = Live::start("question", "acceptEdits"); needs_mcp_time();
    l.send("Use the AskUserQuestion tool to ask me one question: 'Which color?' with the options 'Red' and 'Blue'. After my answer, reply with only the color I picked.");
    l.until(90, "the question card", |c| c.msgs.iter().any(|m| matches!(m, Msg::Ask { state: AskState::Pending, .. })));
    assert_eq!(l.c.status, Status::Waiting, "waiting for you");
    let q = l.c.msgs.iter().find_map(|m| if let Msg::Ask { questions, .. } = m { Some(questions[0].question.clone()) } else { None }).unwrap();
    l.answer(None, Some([(q, "Blue".to_string())].into_iter().collect()));
    l.idle(90);
    assert!(l.text().contains("Blue"), "Claude got the answer: {}", l.text());
    l.report();
}

/// Permissions: asked in "ask every time" mode; allowed runs, denied does not.
#[test]
#[ignore]
fn live_stream_permissions() {
    if !on() { return }
    let mut l = Live::start("perm", "default"); needs_mcp_time();
    l.send("Use the Write tool to create the file a.txt containing exactly: hello. Do nothing else.");
    l.until(90, "the permission card", |c| c.msgs.iter().any(|m| matches!(m, Msg::Perm { state: PermState::Pending, .. })));
    assert_eq!(l.c.status, Status::Waiting);
    l.answer(Some("allow"), None);
    l.idle(90);
    assert_eq!(std::fs::read_to_string(format!("{}/a.txt", l.cwd)).unwrap_or_default().trim(), "hello", "allowed: the file was written");
    l.send("Now use the Write tool to create b.txt containing: no. Do nothing else; if it is denied, reply with: denied");
    l.until(90, "the second permission card", |c| c.msgs.iter().any(|m| matches!(m, Msg::Perm { state: PermState::Pending, .. })));
    l.answer(Some("deny"), None);
    l.idle(90);
    assert!(!std::path::Path::new(&format!("{}/b.txt", l.cwd)).exists(), "denied: nothing written");
    l.report();
}

/// Plan mode: the plan card, approved with auto-edit; Claude goes on and edits.
#[test]
#[ignore]
fn live_stream_plan() {
    if !on() { return }
    let mut l = Live::start("plan", "plan"); needs_mcp_time();
    l.send("Plan how to add the line 'delta' to the end of notes.txt, then present the plan with ExitPlanMode. After approval, do it with the Edit tool.");
    l.until(150, "the plan card", |c| c.msgs.iter().any(|m| matches!(m, Msg::Plan { state: PlanState::Pending, .. })));
    l.answer(Some("allowAlways"), None);
    l.idle(150);
    assert!(std::fs::read_to_string(format!("{}/notes.txt", l.cwd)).unwrap().contains("delta"), "approved: Claude did it");
    l.report();
}

/// A shell in the background: its card stays a shell and shows it running, its end is said in the chat, and the
/// turn Claude starts by itself to answer it shows and ends like any other.
#[test]
#[ignore]
fn live_stream_background_shell() {
    if !on() { return }
    let mut l = Live::start("bgshell", "acceptEdits"); needs_mcp_time();
    l.send("Run this with the Bash tool and run_in_background set to true: sleep 12 && echo BGDONE. Then end your turn right away, saying only: started.");
    l.idle(90);
    let t = l.tools().into_iter().find(|t| t.name == "Bash").cloned().expect("a Bash call");
    assert!(!t.is_agent(), "a shell, not an agent card");
    assert_eq!(t.bg_task().map(|a| a.status), Some(AgentStatus::Running), "shown running in the background");
    assert_eq!(l.c.tasks.len(), 1, "listed as a running task");
    l.until(60, "the shell's end in the chat", |c| c.msgs.iter().any(|m| matches!(m, Msg::Notice { text } if text.contains("completed"))));
    l.idle(90);
    let t = l.tools().into_iter().find(|t| t.name == "Bash").cloned().unwrap();
    assert_eq!(t.bg_task().map(|a| a.status), Some(AgentStatus::Done), "shown finished");
    assert!(l.c.tasks.is_empty());
    let turns = l.c.msgs.iter().filter(|m| matches!(m, Msg::Turn { .. })).count();
    eprintln!("turns: {turns}; text: {}", l.text());
    assert_eq!(l.c.status, Status::Done, "nothing left working");
    l.report();
}

/// A watcher Claude creates (the Monitor tool on a background command): its card shows it watching, and it ends.
#[test]
#[ignore]
fn live_stream_monitor() {
    if !on() { return }
    let mut l = Live::start("monitor", "acceptEdits"); needs_mcp_time();
    l.send("Start this with the Bash tool and run_in_background true: for i in 1 2 3; do echo tick$i; sleep 3; done. Then use the Monitor tool to watch its output until it ends, and finally reply with: watched. If you have no Monitor tool, reply with: no-monitor.");
    l.idle_allowing(150);
    if l.text().contains("no-monitor") { eprintln!("this Claude Code has no Monitor tool"); return }
    for _ in 0..6 { l.pump(); if l.c.tasks.is_empty() { break } l.idle_allowing(30); std::thread::sleep(Duration::from_secs(3)); }
    l.until(90, "everything to end", |c| c.tasks.is_empty() && matches!(c.status, Status::Done | Status::Idle));
    for t in l.tools() { eprintln!("tool {} agent={:?} bg={:?} state={:?}", t.name, t.is_agent(), t.bg_task().map(|a| (a.kind.clone(), a.status)), t.state); }
    assert!(!l.tools().iter().any(|t| t.name != "Agent" && t.name != "Task" && t.is_agent()), "no tool shown as an agent by mistake");
    assert!(!l.tools().iter().any(|t| t.bg_task().is_some_and(|a| a.status == AgentStatus::Running)), "nothing shown running after it ended");
    l.report();
}

/// A sub-agent: its card shows it working with its steps, then done.
#[test]
#[ignore]
fn live_stream_agent() {
    if !on() { return }
    let mut l = Live::start("agent", "acceptEdits"); needs_mcp_time();
    l.send("Use the Agent tool with subagent_type general-purpose and the prompt: 'Read notes.txt and report how many lines it has.' Then tell me the number.");
    l.until(120, "the agent to start", |c| { fn any(l: &Msgs) -> bool { l.iter().any(|m| matches!(m, Msg::Tool(t) if t.agent.is_some())) } any(&c.msgs) });
    // Claude Code may move the agent to the background and end the turn: its end comes later, then Claude answers
    l.until(180, "the agent to finish", |c| { fn done(l: &Msgs) -> bool { l.iter().any(|m| matches!(m, Msg::Tool(t) if t.is_agent() && t.agent.as_ref().is_some_and(|a| a.status != AgentStatus::Running))) } done(&c.msgs) });
    l.idle(180);
    l.until(60, "Claude's answer", |c| c.msgs.iter().any(|m| matches!(m, Msg::Text { text, streaming: false, .. } if text.contains('3'))));
    let a = l.tools().into_iter().find(|t| t.agent.is_some()).cloned().unwrap();
    let info = a.agent.clone().unwrap();
    assert_eq!(info.status, AgentStatus::Done, "the agent finished: {info:?}");
    assert!(!a.kids.is_empty(), "its steps are in its card");
    assert!(l.text().contains('3'), "the answer: {}", l.text());
    l.report();
}

/// A background agent: it works while the turn is over, and shows done when it ends.
#[test]
#[ignore]
fn live_stream_background_agent() {
    if !on() { return }
    let mut l = Live::start("bgagent", "acceptEdits"); needs_mcp_time();
    l.send("Use the Agent tool with run_in_background set to true, subagent_type general-purpose, prompt: 'Run the Bash command sleep 10, then reply: finished.' End your turn right after starting it, saying only: launched.");
    l.until(120, "the background agent", |c| { fn any(l: &Msgs) -> bool { l.iter().any(|m| matches!(m, Msg::Tool(t) if t.agent.as_ref().is_some_and(|a| a.background))) } any(&c.msgs) });
    l.until(180, "the background agent to finish", |c| { fn done(l: &Msgs) -> bool { l.iter().any(|m| matches!(m, Msg::Tool(t) if t.agent.as_ref().is_some_and(|a| a.background && a.status == AgentStatus::Done))) } done(&c.msgs) });
    l.idle(120);
    l.report();
}

/// Stop: Claude stops at once and stays running (a later message goes on in the same process).
#[test]
#[ignore]
fn live_stream_stop() {
    if !on() { return }
    let mut l = Live::start("stop", "acceptEdits"); needs_mcp_time();
    l.send("Run the Bash command: sleep 60. Then say done.");
    l.until(90, "the command to run", |c| { fn run(l: &Msgs) -> bool { l.iter().any(|m| matches!(m, Msg::Tool(t) if t.name == "Bash" && t.state == ToolState::Run)) } run(&c.msgs) });
    let t0 = Instant::now();
    l.control("interrupt");
    l.idle(15);
    eprintln!("stopped in {:?}", t0.elapsed());
    assert!(t0.elapsed() < Duration::from_secs(10), "stopped quickly");
    assert!(l.exited.is_none() && l.eng.alive(&l.id), "the process is still there");
    // a Stop during a tool call ("aborted_tools") is a Stop, not an error
    assert!(l.c.status != Status::Error && !l.c.msgs.iter().any(|m| matches!(m, Msg::Error { .. })), "a stop is not shown as an error: {:?}", l.c.status);
    l.send("Reply with exactly: again");
    l.idle(90);
    assert!(l.text().contains("again"));
    l.report();
}

/// A / command typed as a message runs in Claude Code (no model turn for /context).
#[test]
#[ignore]
fn live_stream_command() {
    if !on() { return }
    let mut l = Live::start("cmd", "acceptEdits"); needs_mcp_time();
    l.send("/context");
    l.idle(60);
    eprintln!("after /context: {} messages; last: {:?}", l.c.msgs.len(), l.c.msgs.last().map(|m| serde_json::to_string(m).unwrap_or_default().chars().take(300).collect::<String>()));
    assert!(l.c.msgs.len() > 1, "the command's output is shown");
    l.report();
}

/// A message sent while Claude works, as Tern sends it: queued, taken in at Claude's next step (after the command
/// that runs), not after the whole turn; it goes into the conversation where Claude took it in.
#[test]
#[ignore]
fn live_stream_message_while_working() {
    if !on() { return }
    let mut l = Live::start("midturn", "acceptEdits"); needs_mcp_time();
    l.send("Run the Bash command: sleep 10. Then reply with: first done.");
    l.until(90, "the command to run", |c| { fn run(l: &Msgs) -> bool { l.iter().any(|m| matches!(m, Msg::Tool(t) if t.name == "Bash" && t.state == ToolState::Run)) } run(&c.msgs) });
    l.send_queued("Also: end your reply with the word BANANA.");
    assert_eq!(l.c.queued.len(), 1, "shown as queued");
    l.idle(120);
    assert!(l.c.queued.is_empty(), "taken in");
    let turns = l.c.msgs.iter().filter(|m| matches!(m, Msg::Turn { .. })).count();
    assert_eq!(turns, 1, "in the same turn, not after it");
    let pos = |f: &dyn Fn(&Msg) -> bool| l.c.msgs.iter().position(|m| f(m)).unwrap();
    let (bash, queued, answer) = (pos(&|m| matches!(m, Msg::Tool(t) if t.name == "Bash")), pos(&|m| matches!(m, Msg::User { text, .. } if text.contains("BANANA"))), pos(&|m| matches!(m, Msg::Text { text, .. } if text.contains("BANANA"))));
    assert!(bash < queued && queued < answer, "where Claude took it in: after the command, before the answer ({bash} {queued} {answer})");
    assert!(!l.c.msgs.iter().any(|m| matches!(m, Msg::Notice { .. })), "no note for an ordinary command");
    assert!(!l.tools().iter().any(|t| t.bg_task().is_some()), "an ordinary command is not shown as a background one");
    l.report();
}

/// Send now (⌃Enter): a message waiting behind a command is read at once. The command goes on in the background and the
/// turn goes on with the message; while Claude only writes, the turn ends and the message is next. Never lost.
#[test]
#[ignore]
fn live_stream_send_now() {
    if !on() { return }
    let mut l = Live::start("sendnow", "acceptEdits"); needs_mcp_time();
    l.send("Run this Bash command in the foreground: python3 -c \"import time; time.sleep(40); print(40)\"  Then reply with: first done.");
    l.until(90, "its question", |c| c.msgs.iter().any(|m| matches!(m, Msg::Perm { state: PermState::Pending, .. })));
    l.answer(Some("allow"), None);
    l.send_queued("Reply now with exactly: BANANA");
    let t0 = Instant::now();
    // the command first goes to the background, asked again until Claude Code can (as logic::read_now does)
    let id = l.c.msgs.iter().find_map(|m| if let Msg::Tool(t) = m { Some(t.id.clone()) } else { None }).unwrap();
    for n in 0..12 {
        if l.c.queued.is_empty() || !l.c.tasks.is_empty() { break }
        l.eng.write(&l.id, &json!({ "type": "control_request", "request_id": format!("bg{n}"), "request": { "subtype": "background_tasks", "tool_use_id": id } }).to_string()).unwrap();
        std::thread::sleep(Duration::from_millis(500)); l.pump();
    }
    l.until(40, "the answer", |c| c.msgs.iter().any(|m| matches!(m, Msg::Text { text, .. } if text.contains("BANANA"))));
    eprintln!("answered after {:?}, status {:?}", t0.elapsed(), l.c.status);
    assert!(l.c.queued.is_empty(), "taken in");
    let stopped = l.c.msgs.iter().any(|m| matches!(m, Msg::Notice { text } if text == "Interrupted"));
    // seen once, where Claude took it in: after the command, before its answer
    let at = |f: &dyn Fn(&Msg) -> bool| l.c.msgs.iter().enumerate().filter(|(_, m)| f(m)).map(|x| x.0).collect::<Vec<_>>();
    let (mine, tool, said) = (at(&|m| matches!(m, Msg::User { text, .. } if text.contains("BANANA"))), at(&|m| matches!(m, Msg::Tool(_))), at(&|m| matches!(m, Msg::Text { text, .. } if text.contains("BANANA"))));
    assert!(mine.len() == 1 && tool[0] < mine[0] && mine[0] < said[0], "{mine:?} {tool:?} {said:?}");
    assert!(!stopped, "the turn goes on"); assert!(!l.c.tasks.is_empty(), "and so does the command, in the background");
    l.until(90, "the turn to end", |c| matches!(c.status, Status::Done | Status::Idle | Status::Error)); l.dump();
    // while Claude only writes
    l.send("Write the numbers from 1 to 400 in words, one per line. No tools.");
    l.until(60, "it to write", |c| matches!(c.msgs.last(), Some(Msg::Text { text, .. }) if text.contains("five")));
    l.send_queued("Stop that. Reply with exactly: CHERRY");
    let t0 = Instant::now();
    l.send_now();
    l.until(40, "the second answer", |c| c.msgs.iter().any(|m| matches!(m, Msg::Text { text, .. } if text.contains("CHERRY"))));
    eprintln!("answered after {:?}", t0.elapsed());
    assert!(l.c.queued.is_empty());
    l.idle(60); l.dump(); l.report();
}

/// Send now by the interrupt alone, just after a command began and later (printed): the messages are read at once, but the command is
/// ended ("stopped", Claude Code 2.1.358) and not moved to the background. So `Workspace::read_now` asks for the background first.
#[test]
#[ignore]
fn live_stream_send_now_alone() {
    if !on() { return }
    for wait in [0, 4000] {
        let mut l = Live::start(&format!("sendnow1-{wait}"), "bypassPermissions"); needs_mcp_time();
        l.send("Run this Bash command in the foreground: python3 -c \"import time; time.sleep(40); print(40)\"  Then reply with: first done.");
        l.until(90, "the command", |c| c.msgs.iter().any(|m| matches!(m, Msg::Tool(t) if t.name == "Bash" && t.state == ToolState::Run && t.input.is_some())));
        std::thread::sleep(Duration::from_millis(wait)); l.send_queued("Reply now with exactly: BANANA"); let t0 = Instant::now(); l.send_now();
        l.until(60, "the answer", |c| c.msgs.iter().any(|m| matches!(m, Msg::Text { text, .. } if text.contains("BANANA"))));
        eprintln!("ALONE wait {wait}: answered after {:?}, status {:?}, tasks {}, interrupted {}", t0.elapsed(), l.c.status, l.c.tasks.len(), l.c.msgs.iter().any(|m| matches!(m, Msg::Notice { text } if text == "Interrupted")));
        l.until(90, "the turn to end", |c| matches!(c.status, Status::Done | Status::Idle | Status::Error)); l.dump(); l.report();
    }
}

/// Stop with a message still queued: what Claude Code does with it (printed).
#[test]
#[ignore]
fn live_stream_stop_with_a_queued_message() {
    if !on() { return }
    let mut l = Live::start("stopq", "acceptEdits"); needs_mcp_time();
    l.send("Run the Bash command: sleep 30. Then reply with: done.");
    l.until(90, "the command to run", |c| { fn run(l: &Msgs) -> bool { l.iter().any(|m| matches!(m, Msg::Tool(t) if t.name == "Bash" && t.state == ToolState::Run)) } run(&c.msgs) });
    l.send_queued("Reply with exactly: QUEUED-RAN");
    std::thread::sleep(Duration::from_secs(1));
    l.control("interrupt");
    std::thread::sleep(Duration::from_secs(15)); l.pump();
    eprintln!("after Stop: status {:?}, queued {:?}", l.c.status, l.c.queued);
    l.dump();
    l.report();
}

/// Taking back a queued message before Claude reads it (↑ in the message box): Claude Code withdraws it and it never runs.
#[test]
#[ignore]
fn live_stream_take_back_a_queued_message() {
    if !on() { return }
    let mut l = Live::start("takeback", "acceptEdits"); needs_mcp_time();
    l.send("Run the Bash command: sleep 8. Then reply with: first done.");
    l.until(90, "the command to run", |c| { fn run(l: &Msgs) -> bool { l.iter().any(|m| matches!(m, Msg::Tool(t) if t.name == "Bash" && t.state == ToolState::Run)) } run(&c.msgs) });
    let uuid = "11111111-2222-4333-8444-555555555555";
    let line = json!({ "type": "user", "uuid": uuid, "message": { "role": "user", "content": [{ "type": "text", "text": "Reply with exactly: SHOULD-NOT-RUN" }] } });
    l.eng.write(&l.id, &line.to_string()).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    l.eng.write(&l.id, &json!({ "type": "control_request", "request_id": "cq1", "request": { "subtype": "cancel_async_message", "message_uuid": uuid } }).to_string()).unwrap();
    // the answer to the control request
    let end = Instant::now() + Duration::from_secs(10); let mut answer = None;
    while answer.is_none() && Instant::now() < end {
        while let Ok((_, ev)) = l.rx.try_recv() { if let EngineEv::Line(x) = ev { if x.contains("\"cq1\"") { answer = serde_json::from_str::<Value>(&x).ok(); } else { for e in claude::parse(&x, &l.cwd) { session::reduce(&mut l.c, e, claude::now_ms()); } } } }
        std::thread::sleep(Duration::from_millis(100));
    }
    eprintln!("cancel answer: {answer:?}");
    l.idle(90);
    std::thread::sleep(Duration::from_secs(6)); l.pump();
    eprintln!("text: {}", l.text().replace('\n', " | "));
    assert_eq!(answer.as_ref().map(|a| a["response"]["response"]["cancelled"].clone()), Some(json!(true)), "withdrawn");
    assert!(!l.text().contains("SHOULD-NOT-RUN"), "it never ran");
    l.report();
}

/// Claude's database tools (TERN_LIVE and TERN_DB_TEST, with the test MariaDB): Claude reads with db_query (no
/// question), and a change on prod asks first and then waits for Commit.
#[test]
#[ignore]
fn live_stream_database_tools() {
    if !on() || std::env::var("TERN_DB_TEST").is_err() { return }
    let _g = crate::core::store::STATE_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("tern-live-dbstate-{}", std::process::id())); std::fs::create_dir_all(&dir).unwrap();
    let state = dir.join("state.json");
    let bin = std::env::current_dir().unwrap().join("target/debug/tern-native");
    assert!(bin.exists(), "cargo build first (the tools run as tern-native --db-mcp)");
    unsafe { std::env::set_var("TERN_NATIVE_STATE", &state); std::env::set_var("TERN_DB_MCP_BIN", &bin); std::env::remove_var("TERN_DB_SOCKET"); }
    let cwd = std::env::temp_dir().join(format!("tern-live-dbtools-{}", std::process::id())); let _ = std::fs::remove_dir_all(&cwd); std::fs::create_dir_all(&cwd).unwrap();
    let _ = std::process::Command::new("git").arg("init").arg("-q").current_dir(&cwd).status();
    let conn = |id: &str, env: &str| json!({"id": id, "name": format!("shop {env}"), "engine": "mariadb", "host": "127.0.0.1", "port": 33099, "user": "root", "database": "shop", "env": env, "allow": {"schema": true, "read": true, "write": true, "ddl": false}});
    std::fs::write(dir.join("databases.json"), json!({"folders": {cwd.to_string_lossy(): {"dbs": [conn("live-db-local", "local"), conn("live-db-prod", "prod")]}}}).to_string()).unwrap();
    std::fs::write(&state, json!({"projects": [{"id": "p", "name": "shop", "root": cwd.to_string_lossy(), "color": "#7aa2ff"}], "activeId": "p", "settings": {"theme": "dark", "fontSize": 14, "claudeMode": "acceptEdits"}, "layout": {"tree": 264, "claude": 400, "term": 240, "claudeDock": "side", "claudeH": 320}}).to_string()).unwrap();
    for id in ["live-db-local", "live-db-prod"] { crate::core::db::keychain::set(id, "tern-test-pw").unwrap(); }
    crate::core::db::mcp::listen();
    // Claude in that project, with the tools
    let (tx, rx) = futures::channel::mpsc::unbounded();
    let eng = Arc::new(Engines::default());
    let o = StartOpts { cwd: cwd.to_string_lossy().into(), mode: "acceptEdits".into(), model: Some("haiku".into()), db_tools: true, ..Default::default() };
    eng.start("dbtools", o, tx).expect("claude starts");
    let mut l = Live { eng, rx, id: "dbtools".into(), cwd: cwd.to_string_lossy().into(), c: Convo::default(), exited: None, stderr: String::new(), ignored: BTreeSet::new() };
    needs_mcp_time();
    l.send("Using the shop local database tools, how many orders have status 'paid'? Answer with just the number.");
    l.idle(150);
    let names: Vec<String> = l.tools().iter().map(|t| t.name.clone()).collect();
    assert!(names.iter().any(|n| n == "mcp__tern-db__db_query"), "Claude used db_query: {names:?}");
    assert!(!l.c.msgs.iter().any(|m| matches!(m, Msg::Perm { .. })), "a read asks nothing");
    assert!(l.text().contains("12500") || l.text().contains("12,500"), "the answer: {}", l.text());
    // a change on prod: asked first, then it waits for Commit
    l.send("Using db_execute on the shop prod connection, set banned = 1 for the customer with id 7. Then say done.");
    l.idle_allowing(150);
    let exec = l.tools().iter().find(|t| t.name == "mcp__tern-db__db_execute").map(|t| t.result.clone().unwrap_or_default()).expect("Claude used db_execute");
    assert!(exec.contains("waits for the user's Commit"), "held for Commit on prod: {exec}");
    let held = crate::core::db::service::get("live-db-prod").expect("open");
    assert_eq!(held.tx.lock().unwrap().1, 1, "one change waiting");
    crate::core::remote::rt().block_on(crate::core::db::service::commit(&held, false)).unwrap();
    l.report();
    for id in ["live-db-local", "live-db-prod"] { crate::core::db::keychain::remove(id); }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Claude's database tools on PostgreSQL and Oracle (TERN_LIVE, TERN_PG_TEST, TERN_ORA_TEST + TERN_ORACLE_CLIENT_DIR).
#[test]
#[ignore]
fn live_stream_database_tools_postgres_and_oracle() {
    if !on() || std::env::var("TERN_PG_TEST").is_err() || std::env::var("TERN_ORA_TEST").is_err() { return }
    let _g = crate::core::store::STATE_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("tern-live-dbstate2-{}", std::process::id())); std::fs::create_dir_all(&dir).unwrap();
    let state = dir.join("state.json");
    let bin = std::env::current_dir().unwrap().join("target/debug/tern-native");
    unsafe { std::env::set_var("TERN_NATIVE_STATE", &state); std::env::set_var("TERN_DB_MCP_BIN", &bin); std::env::remove_var("TERN_DB_SOCKET"); }
    let cwd = std::env::temp_dir().join(format!("tern-live-dbtools2-{}", std::process::id())); let _ = std::fs::remove_dir_all(&cwd); std::fs::create_dir_all(&cwd).unwrap();
    let _ = std::process::Command::new("git").arg("init").arg("-q").current_dir(&cwd).status();
    let allow = json!({"schema": true, "read": true, "write": false, "ddl": false});
    std::fs::write(dir.join("databases.json"), json!({"folders": {cwd.to_string_lossy(): {"dbs": [
        {"id": "live-pg", "name": "shop pg", "engine": "postgres", "host": "127.0.0.1", "port": 35432, "user": "postgres", "database": "shop", "env": "local", "allow": allow},
        {"id": "live-ora", "name": "shop oracle", "engine": "oracle", "host": "127.0.0.1", "port": 31521, "user": "shop", "database": "FREEPDB1", "env": "local", "allow": allow}]}}}).to_string()).unwrap();
    std::fs::write(&state, json!({"projects": [{"id": "p", "name": "shop", "root": cwd.to_string_lossy(), "color": "#7aa2ff"}],
        "activeId": "p", "settings": {"theme": "dark", "fontSize": 14, "claudeMode": "acceptEdits"}, "layout": {"tree": 264, "claude": 400, "term": 240, "claudeDock": "side", "claudeH": 320}}).to_string()).unwrap();
    for id in ["live-pg", "live-ora"] { crate::core::db::keychain::set(id, "tern-test-pw").unwrap(); }
    crate::core::db::mcp::listen();
    let (tx, rx) = futures::channel::mpsc::unbounded();
    let eng = Arc::new(Engines::default());
    let o = StartOpts { cwd: cwd.to_string_lossy().into(), mode: "acceptEdits".into(), model: Some("haiku".into()), db_tools: true, ..Default::default() };
    eng.start("dbtools2", o, tx).expect("claude starts");
    let mut l = Live { eng, rx, id: "dbtools2".into(), cwd: cwd.to_string_lossy().into(), c: Convo::default(), exited: None, stderr: String::new(), ignored: BTreeSet::new() };
    needs_mcp_time();
    l.send("With Tern's database tools: how many rows of the orders table have status 'paid' in the shop pg connection, and how many in the shop oracle connection? Answer like: pg=N oracle=M");
    l.idle(200);
    let queries: Vec<String> = l.tools().iter().filter(|t| t.name == "mcp__tern-db__db_query").map(|t| t.result.clone().unwrap_or_default()).collect();
    assert!(queries.len() >= 2, "Claude queried both: {:?}", l.tools().iter().map(|t| t.name.clone()).collect::<Vec<_>>());
    let text = l.text().replace(',', "");
    assert!(text.contains("pg=12500") && text.contains("oracle=12500"), "the answer: {text}");
    l.report();
    for id in ["live-pg", "live-ora"] { crate::core::db::keychain::remove(id); }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Claude's Docker tools (TERN_LIVE and TERN_DOCKER_TEST, this Mac's Docker with the test containers): it lists
/// containers and reads logs without asking.
#[test]
#[ignore]
fn live_stream_docker_tools() {
    if !on() || std::env::var("TERN_DOCKER_TEST").is_err() { return }
    let _g = crate::core::store::STATE_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("tern-live-dkstate-{}", std::process::id())); std::fs::create_dir_all(&dir).unwrap();
    let state = dir.join("state.json");
    let bin = std::env::current_dir().unwrap().join("target/debug/tern-native");
    unsafe { std::env::set_var("TERN_NATIVE_STATE", &state); std::env::set_var("TERN_DB_MCP_BIN", &bin); std::env::remove_var("TERN_DB_SOCKET"); std::env::remove_var("TERN_DOCKER_BIN"); }
    let cwd = std::env::temp_dir().join(format!("tern-live-dk-{}", std::process::id())); let _ = std::fs::remove_dir_all(&cwd); std::fs::create_dir_all(&cwd).unwrap();
    let _ = std::process::Command::new("git").arg("init").arg("-q").current_dir(&cwd).status();
    std::fs::write(&state, json!({"projects": [{"id": "p", "name": "dk", "root": cwd.to_string_lossy(), "color": "#7aa2ff"}], "activeId": "p", "settings": {"theme": "dark", "fontSize": 14, "claudeMode": "acceptEdits"}, "layout": {"tree": 264, "claude": 400, "term": 240, "claudeDock": "side", "claudeH": 320}}).to_string()).unwrap();
    crate::core::db::mcp::listen();
    let (tx, rx) = futures::channel::mpsc::unbounded();
    let eng = Arc::new(Engines::default());
    let o = StartOpts { cwd: cwd.to_string_lossy().into(), mode: "acceptEdits".into(), model: Some("haiku".into()), db_tools: true, ..Default::default() };
    eng.start("dktools", o, tx).expect("claude starts");
    let mut l = Live { eng, rx, id: "dktools".into(), cwd: cwd.to_string_lossy().into(), c: Convo::default(), exited: None, stderr: String::new(), ignored: BTreeSet::new() };
    needs_mcp_time();
    l.send("With Tern's Docker tools (not Bash): which host port does the container tern-pgtest publish? Answer with just the number.");
    l.idle(150);
    let names: Vec<String> = l.tools().iter().map(|t| t.name.clone()).collect();
    assert!(names.iter().any(|n| n == "mcp__tern-db__docker_containers" || n == "mcp__tern-db__docker_inspect"), "Claude used Tern's Docker tools: {names:?}");
    assert!(!l.c.msgs.iter().any(|m| matches!(m, Msg::Perm { .. })), "reading asks nothing");
    assert!(l.text().contains("35432"), "the answer: {}", l.text());
    l.report();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Claude knows Tern: asked about Tern itself, it reads Tern's manual (tern_help) and answers from it (TERN_LIVE).
#[test]
#[ignore]
fn live_stream_claude_reads_terns_manual() {
    if !on() { return }
    let _g = crate::core::store::STATE_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("tern-live-manual-{}", std::process::id())); std::fs::create_dir_all(&dir).unwrap();
    let state = dir.join("state.json");
    let bin = std::env::current_dir().unwrap().join("target/debug/tern-native");
    assert!(bin.exists(), "cargo build first (the tools run as tern-native --db-mcp)");
    unsafe { std::env::set_var("TERN_NATIVE_STATE", &state); std::env::set_var("TERN_DB_MCP_BIN", &bin); std::env::remove_var("TERN_DB_SOCKET"); }
    let cwd = std::env::temp_dir().join(format!("tern-live-manual-proj-{}", std::process::id())); let _ = std::fs::remove_dir_all(&cwd); std::fs::create_dir_all(&cwd).unwrap();
    let _ = std::process::Command::new("git").arg("init").arg("-q").current_dir(&cwd).status();
    std::fs::write(&state, json!({"projects": [{"id": "p", "name": "app", "root": cwd.to_string_lossy(), "color": "#7aa2ff"}], "activeId": "p", "settings": {"theme": "dark", "fontSize": 14, "claudeMode": "acceptEdits"}, "layout": {"tree": 264, "claude": 400, "term": 240, "claudeDock": "side", "claudeH": 320}}).to_string()).unwrap();
    crate::core::db::mcp::listen();
    let (tx, rx) = futures::channel::mpsc::unbounded();
    let eng = Arc::new(Engines::default());
    let o = StartOpts { cwd: cwd.to_string_lossy().into(), mode: "acceptEdits".into(), model: Some("haiku".into()), db_tools: true, ..Default::default() };
    eng.start("manual", o, tx).expect("claude starts");
    let mut l = Live { eng, rx, id: "manual".into(), cwd: cwd.to_string_lossy().into(), c: Convo::default(), exited: None, stderr: String::new(), ignored: BTreeSet::new() };
    needs_mcp_time();
    l.send("In this IDE, how do I move a file to the Trash from the file tree, and how do I get it back? Answer in one short sentence.");
    l.idle(150);
    let names: Vec<String> = l.tools().iter().map(|t| t.name.clone()).collect();
    assert!(names.iter().any(|n| n == "mcp__tern-db__tern_help"), "Claude read Tern's manual: {names:?}");
    assert!(!l.c.msgs.iter().any(|m| matches!(m, Msg::Perm { .. })), "reading the manual asks nothing");
    let t = l.text();
    assert!(t.contains("⌘Z") || t.to_lowercase().contains("cmd+z") || t.to_lowercase().contains("cmd-z") || t.to_lowercase().contains("command"), "the answer comes from the manual: {t}");
    l.report();
    let _ = std::fs::remove_dir_all(&dir);
}
