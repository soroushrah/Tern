//! Port of src/lib/session.ts: apply Claude events to a session's conversation (the chat's state).

use super::claude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use regex::Regex;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Status { #[default] Idle, Working, Waiting, Done, Error }

/// A message sent while Claude was working, not taken in yet; `uuid` is the id it was sent with (to find its echo,
/// and to withdraw it).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Queued { pub text: String, pub images: Vec<String>, pub uuid: String }
/// A new random id (UUID v4) for a message sent to Claude (its echo and a withdrawal find it by this id).
pub fn new_uuid() -> String {
    use std::io::Read;
    let mut b = [0u8; 16];
    if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).is_err() {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0).to_le_bytes(); b.copy_from_slice(&n[..16]);
    }
    b[6] = (b[6] & 0x0f) | 0x40; b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

/// The part of a session that Claude's event stream drives.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Convo {
    pub msgs: Msgs,
    pub status: Status,
    #[serde(rename = "cliId", skip_serializing_if = "Option::is_none")] pub cli_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] pub model: Option<String>,
    #[serde(skip)] pub info: Option<SessionInfo>,
    #[serde(skip_serializing_if = "Option::is_none")] pub ctx: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")] pub window: Option<u64>,
    pub usage: Usage,
    pub cost: f64,
    /// (0.11.1) kept: a session that runs on (on another machine, or after a reconnect) is never charged its running total again
    #[serde(rename = "lastTotal", default, skip_serializing_if = "is_zero_f")] pub last_total: f64,
    #[serde(skip_serializing_if = "Option::is_none")] pub todos: Option<Vec<Todo>>,
    #[serde(skip)] pub tasks: Vec<BgTask>,
    #[serde(skip)] pub suggestion: Option<String>,
    #[serde(skip)] pub thinking_tokens: Option<u64>,
    #[serde(skip)] pub compacting: bool,
    /// when the compaction started (it can take a minute: the chat shows a timer)
    #[serde(skip)] pub compact_t0: Option<u64>,
    /// a failed request being retried, and since when
    #[serde(skip)] pub retry: Option<(crate::core::claude::Retry, u64)>,
    pub turns: u64,
    /// when the turn Claude is working on started (the status line's timer); None when idle
    #[serde(skip)] pub turn_t0: Option<u64>,
    /// Messages you sent while Claude was working (text, pictures): Claude reads them at its next step; until then they
    /// are shown as queued above the message box, then in the conversation where Claude took them in.
    #[serde(skip)] pub queued: Vec<Queued>,
    /// Messages Claude Code said it holds and has not begun (by id): a turn interrupted now goes on with them.
    #[serde(skip)] pub waits: Vec<String>,
}

const RESULT_MAX: usize = 20000;

fn map_tool(list: &mut Msgs, id: &str, f: &mut dyn FnMut(&mut Tool)) -> bool {
    // (looked for first: only the message that holds it is changed, every other one stays shared)
    fn holds(m: &Msg, id: &str) -> bool { matches!(m, Msg::Tool(t) if t.id == id || t.kids.iter().any(|k| holds(k, id))) }
    let Some(i) = list.iter().position(|m| holds(m, id)) else { return false };
    let Msg::Tool(t) = &mut list[i] else { return false };
    if t.id == id { f(t); return true }
    map_tool(&mut t.kids, id, f)
}

/// A tool call's name and input (inside agents too), by its id.
pub fn tool_named(list: &Msgs, id: &str) -> Option<(String, serde_json::Value)> {
    for m in list {
        if let Msg::Tool(t) = m {
            if t.id == id { return Some((t.name.clone(), t.input.clone().unwrap_or_default())) }
            if let Some(c) = tool_named(&t.kids, id) { return Some(c) }
        }
    }
    None
}

/// The tool whose background task has this id.
fn find_task(list: &Msgs, tid: &str) -> Option<String> {
    for m in list { if let Msg::Tool(t) = m { if t.agent.as_ref().and_then(|a| a.task_id.as_deref()) == Some(tid) { return Some(t.id.clone()) } if let Some(x) = find_task(&t.kids, tid) { return Some(x) } } }
    None
}

fn merge_agent(base: Option<AgentInfo>, over: &Option<AgentInfo>) -> Option<AgentInfo> {
    // { ...b.agent, ...clean(o.agent) }: what the card already knew wins over the fresh block
    match (base, over) {
        (Some(_b), Some(o)) => Some(o.clone()),
        (b, None) => b,
        (None, Some(o)) => Some(o.clone()),
    }
}

/// Fold one complete assistant message (its blocks) into a message list, replacing the streamed versions of the same blocks.
fn apply_blocks(list: &mut Msgs, blocks: Vec<Msg>, now: u64) {
    for b in blocks {
        match b {
            Msg::Text { text, .. } => {
                if let Some(i) = list.iter().position(|x| matches!(x, Msg::Text { open: true, .. })) { list[i] = Msg::Text { text, streaming: false, open: false }; }
                else { list.push(Msg::Text { text, streaming: false, open: false }); }
            }
            Msg::Thinking { text, .. } => {
                if let Some(i) = list.iter().position(|x| matches!(x, Msg::Thinking { open: true, .. })) {
                    if let Msg::Thinking { text: ot, t0, ms, .. } = &list[i] {
                        let nt = if text.is_empty() { ot.clone() } else { text };
                        let nms = t0.map(|t| now.saturating_sub(t)).or(*ms);
                        list[i] = Msg::Thinking { text: nt, streaming: false, open: false, ms: nms, t0: None };
                    }
                } else if !text.trim().is_empty() { list.push(Msg::Thinking { text, streaming: false, open: false, ms: None, t0: None }); }
            }
            Msg::Tool(bt) => {
                if let Some(i) = list.iter().position(|x| matches!(x, Msg::Tool(t) if t.id == bt.id)) {
                    if let Msg::Tool(o) = &mut list[i] {
                        o.input = bt.input; o.summary = bt.summary; o.diff = bt.diff; o.open = false;
                        o.t0 = o.t0.or(bt.t0);
                        o.agent = if bt.agent.is_some() { merge_agent(bt.agent, &o.agent) } else { o.agent.clone() };
                    }
                } else { list.push(Msg::Tool(bt)); }
            }
            other => list.push(other),
        }
    }
}

fn grab(raw: &str, k: &str) -> Option<String> {
    let re = Regex::new(&format!(r#""{}"\s*:\s*"((?:[^"\\]|\\.)*)"#, regex::escape(k))).ok()?;
    let m = re.captures(raw)?.get(1)?.as_str().to_string();
    serde_json::from_str::<String>(&format!("\"{m}\"")).ok().or_else(|| Some(m.replace("\\n", "\n").replace("\\\"", "\"")))
}

fn launched_re() -> &'static Regex { static R: OnceLock<Regex> = OnceLock::new(); R.get_or_init(|| Regex::new(r"(?i)^(Async agent launched|Spawned successfully)").unwrap()) }

/// Apply one Claude event to a session. `now` is injected so tests are deterministic.
pub fn reduce(s: &mut Convo, ev: Ev, now: u64) {
    reduce_ev(s, ev, now);
    if matches!(s.status, Status::Working | Status::Waiting) { s.turn_t0.get_or_insert(now); } else { s.turn_t0 = None; }
}
fn reduce_ev(s: &mut Convo, ev: Ev, now: u64) {
    match ev {
        Ev::Init { session_id, model, info } => {
            if !session_id.is_empty() { s.cli_id = Some(session_id); }
            if model.is_some() { s.model = model.clone(); }
            s.info = Some(if info.tools > 0 || s.info.is_none() { info } else { let mut i = s.info.take().unwrap(); if info.model.is_some() { i.model = info.model; } i });
        }
        // a pull / merge request Claude opened: said in the conversation, with its link
        Ev::Published { action, url, id, provider } => { if action == "created" && !url.is_empty() { let what = if provider == "gitlab" { format!("merge request !{id}") } else { format!("pull request #{id}") }; s.msgs.push(Msg::Notice { text: format!("Opened {what}: {url}") }); } }
        Ev::Vcs { .. } => {}
        Ev::DropOpen => s.msgs.retain(|m| !matches!(m, Msg::Text { open: true, .. } | Msg::Thinking { open: true, .. })),
        Ev::Start { block, id, name } => {
            s.retry = None; // the answer is coming: whatever failed before got through
            let m = match block {
                Block::Text => Msg::Text { text: String::new(), streaming: true, open: true },
                Block::Thinking => Msg::Thinking { text: String::new(), streaming: true, open: true, ms: None, t0: Some(now) },
                Block::Tool => { let n = name.unwrap_or_default(); Msg::Tool(Box::new(Tool { raw: None, id: id.unwrap_or_default(), agent: is_agent_tool(&n).then(|| AgentInfo { task_id: None, description: String::new(), kind: "agent".into(), status: AgentStatus::Running, tokens: 0, tools: 0, ms: 0, last: None, background: false, done_at: None, ended: None }), name: n, summary: String::new(), input: None, diff: None, state: ToolState::Run, result: None, t0: Some(now), ms: None, open: true, kids: Default::default() })) }
            };
            s.msgs.push(m);
            if s.status != Status::Waiting { s.status = Status::Working; }
        }
        Ev::Delta { block, text } => {
            let pos = s.msgs.iter().rposition(|m| match (block, m) { (Block::Text, Msg::Text { streaming: true, .. }) => true, (Block::Thinking, Msg::Thinking { streaming: true, .. }) => true, _ => false });
            match pos {
                None => s.msgs.push(if block == Block::Text { Msg::Text { text, streaming: true, open: true } } else { Msg::Thinking { text, streaming: true, open: true, ms: None, t0: Some(now) } }),
                Some(i) => match &mut s.msgs[i] { Msg::Text { text: t, .. } | Msg::Thinking { text: t, .. } => t.push_str(&text), _ => {} },
            }
        }
        Ev::Stop => {
            if let Some(i) = s.msgs.iter().rposition(|m| matches!(m, Msg::Text { streaming: true, .. } | Msg::Thinking { streaming: true, .. })) {
                match &mut s.msgs[i] {
                    Msg::Thinking { streaming, ms, t0, .. } => { *streaming = false; if let Some(t) = t0 { *ms = Some(now.saturating_sub(*t)); } }
                    Msg::Text { streaming, .. } => *streaming = false,
                    _ => {}
                }
            }
        }
        Ev::Blocks { blocks, parent, ctx, .. } => {
            if let Some(c) = ctx.filter(|c| *c > 0) { s.ctx = Some(c); }
            if let Some(p) = parent {
                map_tool(&mut s.msgs, &p, &mut |t| apply_blocks(&mut t.kids, blocks.clone(), now));
            } else {
                let todos = blocks.iter().rev().find_map(|b| if let Msg::Tool(t) = b { (t.name == "TodoWrite").then(|| t.input.as_ref().and_then(|i| i["todos"].as_array().cloned())).flatten() } else { None });
                apply_blocks(&mut s.msgs, blocks, now);
                if let Some(td) = todos { s.todos = Some(td.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect()); }
            }
        }
        Ev::Results { items, .. } => {
            for (id, text, err) in items {
                let launched = launched_re().is_match(text.trim()); let n = s.msgs.len();
                map_tool(&mut s.msgs, &id, &mut |t| {
                    t.state = if err { ToolState::Err } else { ToolState::Done };
                    t.result = Some(text.chars().take(RESULT_MAX).collect());
                    t.ms = t.t0.map(|x| now.saturating_sub(x)).or(t.ms);
                    if let Some(a) = t.agent.as_mut() {
                        // started in the background (an agent, or a shell: "Command running in background"): still working
                        if (launched || a.background) && !err { a.background = true; }
                        else if a.status == AgentStatus::Running { a.status = if err { AgentStatus::Failed } else { AgentStatus::Done }; a.done_at = Some(n); a.ended = Some(now); }
                    }
                });
            }
        }
        Ev::Taken { text, uuid } => {
            if let Some(u) = &uuid { s.waits.retain(|w| w != u); }
            let i = uuid.as_deref().and_then(|u| s.queued.iter().position(|q| q.uuid == u)).or_else(|| s.queued.iter().position(|q| q.text.trim() == text.trim()));
            if let Some(i) = i {
                let q = s.queued.remove(i);
                s.msgs.push(Msg::User { text: q.text, images: q.images });
                if !matches!(s.status, Status::Working | Status::Waiting) { s.status = Status::Working; }
            }
        }
        Ev::Lifecycle { uuid, state } => {
            s.waits.retain(|w| *w != uuid); if state == "queued" { s.waits.push(uuid.clone()); if s.waits.len() > 200 { s.waits.remove(0); } }
            if let Some(i) = s.queued.iter().position(|q| q.uuid == uuid) {
                match state.as_str() {
                    "started" => { let q = s.queued.remove(i); s.msgs.push(Msg::User { text: q.text, images: q.images }); if !matches!(s.status, Status::Working | Status::Waiting) { s.status = Status::Working; } }
                    "cancelled" => { let q = s.queued.remove(i); s.msgs.push(Msg::Notice { text: format!("Not sent (Claude stopped first): {}", q.text.lines().next().unwrap_or("")) }); }
                    _ => {}
                }
            }
        },
        Ev::Agent { tool_use_id, patch } => {
            // a task update without a tool id belongs to the tool whose task has that id
            let tool_use_id = if tool_use_id.is_empty() { match patch.task_id.as_deref().and_then(|tid| find_task(&s.msgs, tid)) { Some(x) => x, None => return } } else { tool_use_id };
            let mut shell_done: Option<String> = None;
            let n = s.msgs.len();
            map_tool(&mut s.msgs, &tool_use_id, &mut |t| {
                // Claude Code reports ordinary commands as tasks too: only those that run in the background are shown so
                if !is_agent_tool(&t.name) && t.agent.is_none() && patch.background != Some(true) { return }
                let was = t.agent.as_ref().map(|a| a.status);
                // a shell or watcher that ran in the background: its end is said in the chat (Claude often answers it by itself)
                // (said by the notification, which comes once and carries Claude Code's own summary)
                if !is_agent_tool(&t.name) && t.agent.as_ref().is_some_and(|a| a.background) && patch.status.is_some_and(|st| st != AgentStatus::Running) { if let Some(sum) = &patch.summary { shell_done = Some(sum.clone()); } }
                let a = t.agent.get_or_insert(AgentInfo { task_id: None, description: String::new(), kind: "agent".into(), status: AgentStatus::Running, tokens: 0, tools: 0, ms: 0, last: None, background: false, done_at: None, ended: None });
                if let Some(v) = &patch.task_id { a.task_id = Some(v.clone()); }
                if let Some(v) = &patch.description { a.description = v.clone(); }
                if let Some(v) = &patch.kind { a.kind = v.clone(); }
                if let Some(v) = patch.status { a.status = v; }
                if let Some(v) = patch.tokens { a.tokens = v; }
                if let Some(v) = patch.tools { a.tools = v; }
                if let Some(v) = patch.ms { a.ms = v; }
                if let Some(v) = &patch.last { a.last = Some(v.clone()); }
                if let Some(v) = patch.background { a.background = v; }
                if was == Some(AgentStatus::Running) && a.status != AgentStatus::Running { a.done_at = Some(n); a.ended = Some(now); }
            });
            if let Some(t) = shell_done { s.msgs.push(Msg::Notice { text: t }); }
        }
        Ev::Tasks { mut tasks } => {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            for t in tasks.iter_mut() { if t.since == 0 { t.since = s.tasks.iter().find(|o| o.id == t.id).map(|o| o.since).filter(|x| *x > 0).unwrap_or(now); } }
            s.tasks = tasks
        }
        Ev::ToolInput { partial } => {
            if let Some(i) = s.msgs.iter().rposition(|m| matches!(m, Msg::Tool(t) if t.state == ToolState::Run && t.open)) {
                if let Msg::Tool(t) = &mut s.msgs[i] {
                    let raw = format!("{}{}", t.raw.clone().unwrap_or_default(), partial);
                    let mut input = t.input.clone().unwrap_or_else(|| Value::Object(Default::default()));
                    for k in ["command", "file_path", "path", "pattern", "url", "description", "prompt", "content", "old_string", "new_string"] { if let Some(v) = grab(&raw, k) { input[k] = Value::String(v); } }
                    let pick = |keys: &[&str]| keys.iter().find_map(|k| input[*k].as_str().map(String::from));
                    let summary = if t.name == "Bash" { pick(&["description", "command"]) } else { pick(&["file_path", "path", "pattern", "url", "description"]) }.unwrap_or_else(|| t.summary.clone());
                    t.summary = summary.split('\n').next().unwrap_or("").chars().take(120).collect();
                    t.raw = Some(raw); t.input = Some(input);
                }
            }
        }
        Ev::ThinkingTokens { n } => s.thinking_tokens = Some(n),
        Ev::Status { status } => {
            s.compacting = status.as_deref() == Some("compacting");
            s.compact_t0 = if s.compacting { Some(s.compact_t0.unwrap_or(now)) } else { None };
        }
        Ev::Retry { retry } => s.retry = retry.map(|r| (r, s.retry.as_ref().map(|x| x.1).unwrap_or(now))),
        Ev::Model { model } => { s.model = Some(model); }
        Ev::Compact { before } => {
            s.compacting = false; s.compact_t0 = None;
            s.msgs.push(Msg::Notice { text: match before { Some(b) => format!("Conversation compacted (was {}k tokens)", (b as f64 / 1000.0).round() as u64), None => "Conversation compacted".into() } });
            s.ctx = None;
        }
        Ev::Result { error, interrupted, text, cost, ms, turns, usage, windows, model, .. } => {
            let delta = (cost - s.last_total).max(0.0);
            let model = model.or(s.model.clone());
            let win = match &model { Some(m) => windows.get(m).copied().or_else(|| windows.iter().find(|(k, _)| crate::core::models::same(k, m)).map(|x| *x.1)), None => windows.values().next().copied() };
            settle(&mut s.msgs);
            if interrupted { s.msgs.push(Msg::Notice { text: "Interrupted".into() }); }
            else if error { s.msgs.push(Msg::Error { text: if text.is_empty() { "Claude stopped with an error".into() } else { text } }); }
            s.msgs.push(Msg::Turn { ms, cost: delta, usage, turns, model: model.clone() });
            s.status = if error { Status::Error } else if interrupted { Status::Idle } else { Status::Done };
            s.last_total = cost; s.cost += delta; s.turns += 1;
            s.usage.input += usage.input; s.usage.output += usage.output; s.usage.cache_read += usage.cache_read; s.usage.cache_write += usage.cache_write; s.usage.thinking += usage.thinking;
            if win.is_some() { s.window = win; }
            // (0.14.1: a turn's end never says which model runs: its start and its main replies do)
            s.thinking_tokens = None; s.compacting = false; s.compact_t0 = None; s.retry = None;
        }
        Ev::Perm { request_id, tool, input, tool_use_id, suggestions } => {
            // the same question again (shown again to a device that joins a session on another machine): one card
            let seen = s.msgs.iter().any(|x| matches!(x, Msg::Perm { id, .. } | Msg::Ask { id, .. } | Msg::Plan { id, .. } if *id == request_id));
            let m = if tool == "AskUserQuestion" {
                let questions = input["questions"].as_array().into_iter().flatten().map(|q| Question {
                    question: q["question"].as_str().unwrap_or("").into(), header: q["header"].as_str().unwrap_or("").into(),
                    options: q["options"].as_array().into_iter().flatten().map(|o| QOption { label: o["label"].as_str().unwrap_or("").into(), description: o["description"].as_str().map(String::from), preview: None }).collect(),
                    multi_select: q["multiSelect"] == true,
                }).collect();
                Msg::Ask { id: request_id, tool_use_id, input, questions, state: AskState::Pending, answers: None }
            } else if tool == "ExitPlanMode" {
                Msg::Plan { id: request_id, tool_use_id, plan: input["plan"].as_str().unwrap_or("").into(), state: PlanState::Pending, feedback: None }
            } else { Msg::Perm { id: request_id, tool, input, suggestions, state: PermState::Pending, note: None } };
            if !seen { s.msgs.push(m); s.status = Status::Waiting; }
        }
        Ev::Notice { text } => s.msgs.push(Msg::Notice { text }),
        Ev::Suggest { text } => s.suggestion = Some(text),
        Ev::Commands { names } => { if let Some(i) = s.info.as_mut() { i.slash = names; } }
        Ev::Rate { .. } => {}
    }
}

fn settle(list: &mut Msgs) {
    list.retain(|m| !matches!(m, Msg::Text { open: true, text, .. } if text.is_empty()));
    // (only what is not settled yet is changed: the messages before stay shared)
    fn open_yet(m: &Msg) -> bool {
        match m {
            Msg::Text { streaming, open, .. } => *streaming || *open,
            Msg::Thinking { streaming, open, t0, .. } => *streaming || *open || t0.is_some(),
            Msg::Tool(t) => t.open || t.state == ToolState::Run || t.agent.as_ref().is_some_and(|a| a.status == AgentStatus::Running && !a.background) || t.kids.iter().any(open_yet),
            Msg::Perm { state, .. } => *state == PermState::Pending, Msg::Ask { state, .. } => *state == AskState::Pending, Msg::Plan { state, .. } => *state == PlanState::Pending,
            _ => false,
        }
    }
    list.each_mut(open_yet, |m| {
        match m {
            Msg::Text { streaming, open, .. } => { *streaming = false; *open = false; }
            Msg::Thinking { streaming, open, t0, .. } => { *streaming = false; *open = false; *t0 = None; }
            Msg::Tool(t) => {
                t.open = false; if t.state == ToolState::Run { t.state = ToolState::Stopped; }
                settle(&mut t.kids);
                if let Some(a) = t.agent.as_mut() { if a.status == AgentStatus::Running && !a.background { a.status = AgentStatus::Stopped; } } // background agents go on after the turn
            }
            Msg::Perm { state, note, .. } if *state == PermState::Pending => { *state = PermState::Denied; *note = Some("expired".into()); }
            Msg::Ask { state, .. } if *state == AskState::Pending => *state = AskState::Answered,
            Msg::Plan { state, .. } if *state == PlanState::Pending => *state = PlanState::Rejected,
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    /// (0.11.1) The last running total Claude Code said is kept with the session: after Tern opens again on a session
    /// that ran on (another machine), its next turn is charged only what that turn added.
    #[test]
    fn the_running_total_is_kept_across_a_reopen() {
        let mut c = super::Convo::default();
        super::reduce(&mut c, crate::core::claude::Ev::Result { error: false, interrupted: false, text: String::new(), cost: 40.0, ms: 0, turns: 1, usage: Default::default(), windows: Default::default(), denials: vec![], model: None }, 1);
        let mut back: super::Convo = serde_json::from_value(serde_json::to_value(&c).unwrap()).unwrap();
        super::reduce(&mut back, crate::core::claude::Ev::Result { error: false, interrupted: false, text: String::new(), cost: 41.5, ms: 0, turns: 1, usage: Default::default(), windows: Default::default(), denials: vec![], model: None }, 2);
        assert!((back.cost - 41.5).abs() < 1e-9, "the second turn adds 1.50, not 41.50 again: {}", back.cost);
    }

    use super::*;
    fn feed(s: &mut Convo, lines: &[&str]) { let mut t = 1000; for l in lines { for e in parse(l, "/p") { t += 10; reduce(s, e, t); } } }

    #[test]
    fn compaction_and_retries_are_shown_while_they_happen() {
        let mut s = Convo::default();
        feed(&mut s, &[r#"{"type":"system","subtype":"status","status":"compacting"}"#]);
        assert!(s.compacting); let t0 = s.compact_t0.expect("timer starts");
        feed(&mut s, &[r#"{"type":"system","subtype":"status","status":"compacting"}"#]);
        assert_eq!(s.compact_t0, Some(t0), "a repeated status keeps the timer");
        feed(&mut s, &[r#"{"type":"system","subtype":"compact_boundary","compact_metadata":{"pre_tokens":368844}}"#]);
        assert!(!s.compacting && s.compact_t0.is_none());
        assert!(matches!(s.msgs.last(), Some(Msg::Notice { text }) if text == "Conversation compacted (was 369k tokens)"));
        // Claude Code's own retry message
        feed(&mut s, &[r#"{"type":"system","subtype":"api_retry","attempt":2,"max_retries":10,"retry_delay_ms":4000,"error_status":529,"error":"overloaded"}"#]);
        let (r, since) = s.retry.clone().unwrap(); assert_eq!((r.attempt, r.max, r.status), (2, Some(10), Some(529)));
        feed(&mut s, &[r#"{"type":"system","subtype":"api_retry","attempt":3,"error_status":529}"#]);
        assert_eq!(s.retry.as_ref().map(|x| (x.0.attempt, x.1)), Some((3, since)), "the timer counts from the first failure");
        feed(&mut s, &[r#"{"type":"stream_event","event":{"type":"content_block_start","content_block":{"type":"text"}}}"#]);
        assert!(s.retry.is_none(), "the answer arriving ends the retry line");
        feed(&mut s, &[r#"{"type":"system","subtype":"api_retry","attempt":1,"error_status":500}"#, r#"{"type":"system","subtype":"api_retry_done"}"#]);
        assert!(s.retry.is_none());
    }

    #[test]
    fn a_streamed_reply_then_its_message_and_the_result() {
        let mut s = Convo::default();
        feed(&mut s, &[
            r#"{"type":"stream_event","event":{"type":"content_block_start","content_block":{"type":"text"}}}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hel"}}}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"lo"}}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Hello"},{"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"/p/a.php"}}]}}"#,
            r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"<?php"}]}}"#,
            r#"{"type":"result","total_cost_usd":0.01,"duration_ms":1600,"num_turns":1,"usage":{"input_tokens":3,"output_tokens":412},"modelUsage":{"claude-opus-5-5":{"contextWindow":1000000}}}"#,
        ]);
        assert!(matches!(&s.msgs[0], Msg::Text { text, open: false, .. } if text == "Hello"), "streamed text replaced by the final one");
        assert!(matches!(&s.msgs[1], Msg::Tool(t) if t.summary == "a.php" && t.state == ToolState::Done && t.result.as_deref() == Some("<?php")));
        assert!(matches!(&s.msgs[2], Msg::Turn { usage, .. } if usage.output == 412));
        assert_eq!(s.status, Status::Done); assert_eq!(s.window, Some(1_000_000)); assert!((s.cost - 0.01).abs() < 1e-9);
    }

    #[test]
    fn questions_plans_and_permissions_become_cards_and_expire_at_the_end() {
        let mut s = Convo::default();
        feed(&mut s, &[r#"{"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","input":{"questions":[{"question":"Tabs?","header":"Indent","options":[{"label":"Tabs"},{"label":"Spaces"}]}]}}}"#]);
        assert!(matches!(&s.msgs[0], Msg::Ask { questions, state: AskState::Pending, .. } if questions[0].options.len() == 2));
        assert_eq!(s.status, Status::Waiting);
        feed(&mut s, &[r#"{"type":"result","total_cost_usd":0}"#]);
        assert!(matches!(&s.msgs[0], Msg::Ask { state: AskState::Answered, .. }));
    }

    #[test]
    fn background_agents_keep_running_after_launched_and_after_the_turn() {
        let mut s = Convo::default();
        feed(&mut s, &[
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"A","name":"Agent","input":{"description":"Review"}}]}}"#,
            r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"A","content":"Async agent launched successfully. agentId: a1"}]}}"#,
            r#"{"type":"result","total_cost_usd":0}"#,
        ]);
        assert!(matches!(&s.msgs[0], Msg::Tool(t) if t.agent.as_ref().unwrap().status == AgentStatus::Running && t.agent.as_ref().unwrap().background));
        feed(&mut s, &[r#"{"type":"system","subtype":"task_notification","tool_use_id":"A","status":"completed"}"#]);
        assert!(matches!(&s.msgs[0], Msg::Tool(t) if t.agent.as_ref().unwrap().status == AgentStatus::Done));
    }

    #[test]
    fn a_named_agent_keeps_running_after_it_is_spawned() {
        // Claude Code 2.1.340: an Agent call with a name starts a "teammate"; its result reads differently
        let mut s = Convo::default();
        feed(&mut s, &[
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"A","name":"Agent","input":{"description":"OneCoreEngine FM2 release","name":"onecore-fm2","run_in_background":"true"}}]}}"#,
            r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"A","content":[{"type":"text","text":"Spawned successfully. (internal)\nagent_id: aonecore-fm2-dee0\nname: onecore-fm2\nThe agent is now running and will receive instructions via mailbox."}]}]}}"#,
            r#"{"type":"result","total_cost_usd":0}"#,
        ]);
        assert!(matches!(&s.msgs[0], Msg::Tool(t) if t.agent.as_ref().unwrap().status == AgentStatus::Running && t.agent.as_ref().unwrap().background), "still working after the turn: {:?}", s.msgs[0]);
    }

    #[test]
    fn tool_input_streams_into_the_card() {
        let mut s = Convo::default();
        feed(&mut s, &[r#"{"type":"stream_event","event":{"type":"content_block_start","content_block":{"type":"tool_use","id":"b","name":"Bash"}}}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"input_json_delta","partial_json":"{\"command\": \"git sta"}}}"#]);
        assert!(matches!(&s.msgs[0], Msg::Tool(t) if t.summary == "git sta"));
    }

    /// A shell run in the background (lines as Claude Code 2.1.341 sends them in stream mode): its card stays a Bash
    /// card (not an agent), shows it running in the background, and its end is said once, with Claude Code's summary.
    #[test]
    fn a_background_shell_stays_a_shell_and_its_end_is_said() {
        let mut s = Convo::default();
        feed(&mut s, &[
            r#"{"type":"assistant","message":{"id":"m1","role":"assistant","content":[{"type":"tool_use","id":"tb","name":"Bash","input":{"command":"sleep 12 && echo BGDONE","description":"Sleep 12 seconds","run_in_background":true}}]}}"#,
            r#"{"type":"system","subtype":"task_started","task_id":"bq1","tool_use_id":"tb","description":"Sleep 12 seconds","is_backgrounded":true,"task_type":"local_bash"}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"tool_use_id":"tb","type":"tool_result","content":"Command running in background with ID: bq1."}]}}"#,
            r#"{"type":"system","subtype":"background_tasks_changed","tasks":[{"task_id":"bq1","task_type":"local_bash","description":"Sleep 12 seconds"}]}"#,
        ]);
        let t = match &s.msgs[0] { Msg::Tool(t) => t.clone(), m => panic!("{m:?}") };
        assert!(!t.is_agent(), "not an agent");
        assert_eq!(t.bg_task().map(|a| (a.kind.as_str(), a.status)), Some(("local_bash", AgentStatus::Running)), "running in the background");
        assert_eq!(s.tasks.len(), 1);
        feed(&mut s, &[
            r#"{"type":"system","subtype":"task_updated","task_id":"bq1","patch":{"status":"completed","end_time":1}}"#,
            r#"{"type":"system","subtype":"task_notification","task_id":"bq1","tool_use_id":"tb","status":"completed","summary":"Background command \"Sleep 12 seconds\" completed (exit code 0)"}"#,
            r#"{"type":"system","subtype":"background_tasks_changed","tasks":[]}"#,
        ]);
        let t = match &s.msgs[0] { Msg::Tool(t) => t.clone(), m => panic!("{m:?}") };
        assert_eq!(t.bg_task().map(|a| a.status), Some(AgentStatus::Done));
        let notes: Vec<_> = s.msgs.iter().filter_map(|m| if let Msg::Notice { text } = m { Some(text.clone()) } else { None }).collect();
        assert_eq!(notes, vec!["Background command \"Sleep 12 seconds\" completed (exit code 0)".to_string()], "said once");
        assert!(s.tasks.is_empty());
    }

    /// A queued message (lines as Claude Code 2.1.341 sends them): into the conversation when Claude takes it in, by
    /// its echo or its "started" report (once); out of the queue, with a note, when it is dropped.
    #[test]
    fn a_queued_message_follows_what_claude_code_reports() {
        let mut s = Convo::default(); s.status = Status::Working;
        s.queued.push(Queued { text: "also this".into(), images: vec![], uuid: "q1".into() });
        s.queued.push(Queued { text: "and that".into(), images: vec![], uuid: "q2".into() });
        feed(&mut s, &[
            r#"{"type":"command_lifecycle","command_uuid":"q1","state":"queued"}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"also this"}]},"parent_tool_use_id":null,"uuid":"q1","isReplay":true}"#,
            r#"{"type":"command_lifecycle","command_uuid":"q1","state":"started"}"#,
        ]);
        assert_eq!(s.queued.len(), 1);
        assert_eq!(s.msgs.iter().filter(|m| matches!(m, Msg::User { text, .. } if text == "also this")).count(), 1, "in the conversation once");
        feed(&mut s, &[r#"{"type":"command_lifecycle","command_uuid":"q2","state":"cancelled"}"#]);
        assert!(s.queued.is_empty(), "dropped: not stuck as queued");
        assert!(matches!(s.msgs.last(), Some(Msg::Notice { text }) if text.contains("and that")), "and you are told");
    }

    /// (0.10.0) A message sent while Claude works (recorded from Claude Code 2.1.348 with Tern's own switches: Claude
    /// runs a command, the message comes in, Claude answers it in text and goes on): its answer is in the chat, after it.
    #[test]
    fn a_message_sent_mid_turn_and_its_answer_are_both_in_the_chat() {
        let lines: Vec<&str> = include_str!("../../tests/claude-cli/midturn_reply.jsonl").lines().filter(|l| !l.trim().is_empty()).collect();
        let mut s = Convo::default(); s.status = Status::Working;
        s.msgs.push(Msg::User { text: "Run the bash command `sleep 6 && echo first`. Then run `echo second`. Then say FINISHED.".into(), images: vec![] });
        let u = lines.iter().find(|l| l.contains("BANANA as text") && l.contains("isReplay")).and_then(|l| serde_json::from_str::<serde_json::Value>(l).ok()).and_then(|v| v["uuid"].as_str().map(str::to_string)).expect("the echo");
        s.queued.push(Queued { text: "Before your next command, reply to me with the single word BANANA as text.".into(), images: vec![], uuid: u });
        // the first prompt's own echo is not sent again by Tern's queue (it is already in the chat)
        feed(&mut s, &lines.iter().filter(|l| !(l.contains("isReplay") && l.contains("sleep 6"))).copied().collect::<Vec<_>>());
        let at = s.msgs.iter().position(|m| matches!(m, Msg::User { text, .. } if text.contains("BANANA as text"))).expect("the message is in the chat");
        let answer = s.msgs.iter().skip(at).find_map(|m| if let Msg::Text { text, .. } = m { Some(text.clone()) } else { None });
        assert!(answer.as_deref().is_some_and(|t| t.starts_with("BANANA") && t.contains("FINISHED")), "Claude's answer is shown after it: {answer:?}\n{:#?}", s.msgs);
    }
}

fn is_zero_f(n: &f64) -> bool { *n == 0.0 }
