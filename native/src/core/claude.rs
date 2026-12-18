//! Port of src/lib/claude.ts: Claude Code stream-json lines → events, and saved transcripts → chat messages.
//! The same lines come from `claude -p` (Stream engine) and from the CLI engine (clieng.rs), so one parser serves both.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage { pub input: u64, pub output: u64, #[serde(rename = "cacheRead")] pub cache_read: u64, #[serde(rename = "cacheWrite")] pub cache_write: u64, pub thinking: u64 }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentStatus { Running, Done, Failed, Stopped }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentInfo {
    #[serde(rename = "taskId", skip_serializing_if = "Option::is_none")] pub task_id: Option<String>,
    pub description: String, #[serde(rename = "type")] pub kind: String, pub status: AgentStatus,
    pub tokens: u64, pub tools: u64, pub ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")] pub last: Option<String>,
    #[serde(default)] pub background: bool,
    /// How many messages the conversation had when it finished (an agent shown as just finished until your next message)
    #[serde(skip)] pub done_at: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgentPatch { pub summary: Option<String>, pub task_id: Option<String>, pub description: Option<String>, pub kind: Option<String>, pub status: Option<AgentStatus>, pub tokens: Option<u64>, pub tools: Option<u64>, pub ms: Option<u64>, pub last: Option<String>, pub background: Option<bool> }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QOption { pub label: String, #[serde(skip_serializing_if = "Option::is_none")] pub description: Option<String>, #[serde(skip_serializing_if = "Option::is_none")] pub preview: Option<String> }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Question { pub question: String, pub header: String, pub options: Vec<QOption>, #[serde(rename = "multiSelect")] pub multi_select: bool }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Todo { pub content: String, pub status: String, #[serde(rename = "activeForm", skip_serializing_if = "Option::is_none")] pub active_form: Option<String> }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct McpServer { pub name: String, pub status: String }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct SessionInfo {
    pub version: Option<String>, pub model: Option<String>, #[serde(rename = "permissionMode")] pub permission_mode: Option<String>,
    pub tools: usize, pub mcp: Vec<McpServer>, pub agents: Vec<String>, pub skills: Vec<String>, pub plugins: Vec<String>, pub slash: Vec<String>,
    #[serde(rename = "outputStyle")] pub output_style: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BgTask { pub id: String, pub description: String, pub kind: String,
    /// (0.9.3) when Tern first saw it running (unix seconds), for "running for 12 min"
    #[serde(default)] pub since: u64 }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Denial { pub tool: String, pub input: Value }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Diff { pub del: String, pub add: String }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolState { Run, Done, Err, Stopped }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CheckpointFile { pub path: String, pub code: String }

/// One item of a chat (what the chat draws).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Msg {
    User { text: String, #[serde(default, skip_serializing_if = "Vec::is_empty")] images: Vec<String> },
    Text { text: String, #[serde(default, skip_serializing_if = "is_false")] streaming: bool, #[serde(default, skip_serializing_if = "is_false")] open: bool },
    Thinking { text: String, #[serde(default, skip_serializing_if = "is_false")] streaming: bool, #[serde(default, skip_serializing_if = "is_false")] open: bool, #[serde(skip_serializing_if = "Option::is_none")] ms: Option<u64>, #[serde(skip)] t0: Option<u64> },
    Tool(Box<Tool>),
    Error { text: String },
    Notice { text: String },
    Perm { id: String, tool: String, input: Value, #[serde(default)] suggestions: Vec<Value>, state: PermState, #[serde(skip_serializing_if = "Option::is_none")] note: Option<String> },
    Ask { id: String, #[serde(rename = "toolUseId", skip_serializing_if = "Option::is_none")] tool_use_id: Option<String>, input: Value, questions: Vec<Question>, state: AskState, #[serde(skip_serializing_if = "Option::is_none")] answers: Option<HashMap<String, String>> },
    Plan { id: String, #[serde(rename = "toolUseId", skip_serializing_if = "Option::is_none")] tool_use_id: Option<String>, plan: String, state: PlanState, #[serde(skip_serializing_if = "Option::is_none")] feedback: Option<String> },
    Turn { ms: u64, cost: f64, usage: Usage, turns: u64, #[serde(skip_serializing_if = "Option::is_none")] model: Option<String> },
    Checkpoint { before: String, after: String, files: Vec<CheckpointFile>, #[serde(default, skip_serializing_if = "is_false")] restored: bool, #[serde(skip_serializing_if = "Option::is_none")] safety: Option<String> },
}
fn is_false(b: &bool) -> bool { !*b }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tool {
    #[serde(skip)] pub raw: Option<String>,
    pub id: String, pub name: String, pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")] pub input: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")] pub diff: Option<Diff>,
    pub state: ToolState,
    #[serde(skip_serializing_if = "Option::is_none")] pub result: Option<String>,
    #[serde(skip)] pub t0: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")] pub ms: Option<u64>,
    #[serde(default, skip_serializing_if = "is_false")] pub open: bool,
    #[serde(skip_serializing_if = "Option::is_none")] pub agent: Option<AgentInfo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub kids: Vec<Msg>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PermState { Pending, Allowed, Denied }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AskState { Pending, Answered }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlanState { Pending, Approved, Rejected }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Block { Text, Thinking, Tool }

#[derive(Clone, Debug, PartialEq)]
pub struct Window5 { pub used: f64, pub resets: u64 }

#[derive(Clone, Debug, PartialEq, Default)]
pub struct CtxParts { pub input: u64, pub cache_read: u64, pub cache_write: u64, pub output: u64 }

/// A failed request Claude Code is retrying: shown instead of "Waiting for the model".
#[derive(Clone, Debug, PartialEq)]
pub struct Retry { pub attempt: u64, pub max: Option<u64>, pub status: Option<u64>, pub delay_ms: Option<u64>, pub kind: Option<String> }

/// What a line means for a session (claude.ts `Ev`).
#[derive(Clone, Debug, PartialEq)]
pub enum Ev {
    Init { session_id: String, model: Option<String>, info: SessionInfo },
    Start { block: Block, id: Option<String>, name: Option<String> },
    Delta { block: Block, text: String },
    Stop,
    ToolInput { partial: String },
    Tasks { tasks: Vec<BgTask> },
    Blocks { blocks: Vec<Msg>, parent: Option<String>, ctx: Option<u64>, touched: Vec<String>, streamed: bool },
    Results { items: Vec<(String, String, bool)>, parent: Option<String> },
    /// Claude took in a message you sent (its echo, `--replay-user-messages`): a queued one goes into the conversation here.
    Taken { text: String, uuid: Option<String> },
    /// What happened to a message you sent (by its id): "queued", "started" (Claude took it in), "cancelled" (dropped).
    Lifecycle { uuid: String, state: String },
    Agent { tool_use_id: String, patch: AgentPatch },
    ThinkingTokens { n: u64 },
    Status { status: Option<String> },
    Compact { before: Option<u64> },
    /// Anthropic answered with an error and Claude Code is retrying (None = the retry got through)
    Retry { retry: Option<Retry> },
    Result { error: bool, interrupted: bool, text: String, cost: f64, ms: u64, turns: u64, usage: Usage, windows: HashMap<String, u64>, denials: Vec<Denial>, model: Option<String> },
    /// (0.14.1) The model the session's own replies come from (a main-thread assistant message says it). The result's
    /// modelUsage lists every model the turn used (subagents, Claude Code's own small calls): its last key showed a
    /// session on Opus as Sonnet.
    Model { model: String },
    Rate { five: Option<Window5>, week: Option<Window5> },
    Perm { request_id: String, tool: String, input: Value, tool_use_id: Option<String>, suggestions: Vec<Value> },
    Notice { text: String },
    Suggest { text: String },
    Commands { names: Vec<String> },
    /// CLI engine: busy | prompt | mode | terminal | terminal_done | slash | drop_open | cli_waiting
    Tern { what: String, text: Option<String>, mode: Option<String> },
    Ctx { used: u64, size: u64, parts: Option<CtxParts> },
    /// Claude Code saw a git change by a command (kind "push"; new kinds may come)
    Vcs { kind: String },
    /// Claude Code saw a change published (a pull or merge request): action "created", …
    Published { action: String, url: String, id: String, provider: String },
}

fn rel(p: &str, root: &str) -> String { let pre = format!("{root}/"); p.strip_prefix(&pre).unwrap_or(p).to_string() }
fn first_line(s: &str, n: usize) -> String { s.split('\n').next().unwrap_or("").chars().take(n).collect() }
pub fn is_agent_tool(n: &str) -> bool { n == "Task" || n == "Agent" }
impl Tool {
    /// A sub-agent (the Agent tool), with its own thread.
    pub fn is_agent(&self) -> bool { self.agent.is_some() && is_agent_tool(&self.name) }
    /// Any other tool that went on in the background (a shell, a watcher): its task's state.
    pub fn bg_task(&self) -> Option<&AgentInfo> { self.agent.as_ref().filter(|_| !is_agent_tool(&self.name)) }
}
fn num(v: &Value) -> f64 { v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).unwrap_or(0.0) }
fn u(v: &Value) -> u64 { num(v).max(0.0) as u64 }
fn s(v: &Value) -> String { match v { Value::String(x) => x.clone(), Value::Null => String::new(), x => x.to_string() } }
pub fn now_ms() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0) }

pub struct Summary { pub summary: String, pub diff: Option<Diff>, pub file: Option<String> }

pub fn summarize(name: &str, input: &Value, root: &str) -> Summary {
    let fp = input["file_path"].as_str().or_else(|| input["notebook_path"].as_str()).map(String::from);
    let plain = |t: String| Summary { summary: t, diff: None, file: None };
    match name {
        "Read" => plain(rel(fp.as_deref().unwrap_or(""), root)),
        "Write" => Summary { summary: rel(fp.as_deref().unwrap_or(""), root), diff: None, file: fp },
        "Edit" | "MultiEdit" | "NotebookEdit" => Summary {
            summary: rel(fp.as_deref().unwrap_or(""), root), file: fp.clone(),
            diff: input["old_string"].as_str().map(|d| Diff { del: d.to_string(), add: s(&input["new_string"]) }),
        },
        "Bash" => plain(first_line(&s(if input["description"].is_null() { &input["command"] } else { &input["description"] }), 120)),
        "Grep" | "Glob" => plain(s(&input["pattern"])),
        "WebFetch" => plain(s(&input["url"])),
        "WebSearch" => plain(s(&input["query"])),
        "Task" | "Agent" => plain(s(&input["description"])),
        "TodoWrite" => plain(format!("{} items", input["todos"].as_array().map(|a| a.len()).unwrap_or(0))),
        "Skill" => plain(s(if input["skill"].is_null() { &input["name"] } else { &input["skill"] })),
        _ => {
            // Tern's database tools: what Claude looks at or runs
            if let Some(t) = name.strip_prefix("mcp__tern-db__").filter(|t| t.starts_with("docker_") || t.starts_with("web_")) {
                let s = |k: &str| input[k].as_str().unwrap_or("").to_string();
                let what = match t { "docker_places" => "Docker · places".to_string(), "docker_containers" => "Docker · containers".to_string(), "docker_logs" => format!("Docker · logs of {}", s("container")), "docker_inspect" => format!("Docker · inspect {}", s("container")),
                    "docker_exec" => format!("Docker · run in {}: {}", s("container"), s("command")), "docker_action" => format!("Docker · {} {}", s("action"), s("container")),
                    "web_open" => format!("Web · open {}", s("url")), "web_read" => "Web · read the page".into(), "web_console" => "Web · console errors".into(), "web_screenshot" => "Web · screenshot".into(), "web_reload" => "Web · reload".into(), "web_pages" => "Web · pages".into(), x => x.to_string() };
                return plain(what.chars().take(160).collect());
            }
            if let Some(t) = name.strip_prefix("mcp__tern-db__") {
                let sql = input["sql"].as_str().map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
                let what = match t { "db_connections" => "Database · connections".to_string(), "db_schema" => format!("Database · schema{}", [input["database"].as_str(), input["table"].as_str()].iter().flatten().map(|x| format!(" {x}")).collect::<String>()),
                    "db_query" => format!("Database · query: {sql}"), "db_explain" => format!("Database · explain: {sql}"), "db_execute" => format!("Database · change: {sql}"),
                    "db_show" => format!("Database · show {}", input["table"].as_str().map(str::to_string).unwrap_or(sql)), x => {
                        // Tern's own tools say what they do, in Tern's words (not "Database")
                        let s = |k: &str| input[k].as_str().unwrap_or("").chars().take(80).collect::<String>();
                        match x {
                            "tern_automate" => format!("Tern · automation {}{}", s("op"), { let n = input["automation"]["name"].as_str().map(str::to_string).unwrap_or(s("id")); if n.is_empty() { String::new() } else { format!(" {n}") } }),
                            "tern_send" => format!("Tern · task to {}: {}", s("to"), if s("title").is_empty() { s("task") } else { s("title") }),
                            "tern_inbox" => format!("Tern · Inbox {}{}", if s("op").is_empty() { "list".into() } else { s("op") }, if s("id").is_empty() { String::new() } else { format!(" {}", s("id")) }),
                            "tern_help" => format!("Tern · manual{}", [s("topic"), s("search")].iter().filter(|v| !v.is_empty()).map(|v| format!(" {v}")).collect::<String>()),
                            "tern_open" => format!("Tern · open {}", s("view")), "tern_project_checks" => "Tern · project checks".to_string(),
                            "tern_new_session" => format!("Tern · new session {}", s("title")), "tern_session_update" | "tern_session_peek" | "tern_session_close" | "tern_answer" | "tern_approve_plan" => format!("Tern · {} {}", x.trim_start_matches("tern_").replace('_', " "), s("session")),
                            x if x.starts_with("tern_") => format!("Tern · {}", x.trim_start_matches("tern_").replace('_', " ")),
                            x if x.starts_with("docker_") => format!("Docker · {}", x.trim_start_matches("docker_").replace('_', " ")),
                            x if x.starts_with("web_") => format!("Web · {}", x.trim_start_matches("web_").replace('_', " ")),
                            x => format!("Database · {x}"),
                        }
                    } };
                return plain(what.chars().take(160).collect());
            }
            if let Some(rest) = name.strip_prefix("mcp__") { let mut p = rest.split("__"); let srv = p.next().unwrap_or(""); return plain(format!("{srv} · {}", p.collect::<Vec<_>>().join("__"))); }
            plain(first_line(&input.to_string(), 100))
        }
    }
}

fn usage_of(v: &Value) -> Usage {
    Usage { input: u(&v["input_tokens"]), output: u(&v["output_tokens"]), cache_read: u(&v["cache_read_input_tokens"]), cache_write: u(&v["cache_creation_input_tokens"]), thinking: u(&v["output_tokens_details"]["thinking_tokens"]) }
}

pub fn result_text(c: &Value) -> String {
    match c {
        Value::String(x) => x.clone(),
        Value::Array(a) => a.iter().filter_map(|b| match b["type"].as_str() { Some("text") => b["text"].as_str().map(String::from), Some("image") => Some("[image]".into()), _ => None }).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n"),
        Value::Null => String::new(),
        x => x.to_string(),
    }
}

/// The agent card a tool_use block starts with.
fn agent_for(name: &str, input: &Value) -> Option<AgentInfo> {
    is_agent_tool(name).then(|| AgentInfo { task_id: None, description: s(&input["description"]), kind: input["subagent_type"].as_str().unwrap_or("agent").to_string(), status: AgentStatus::Running, tokens: 0, tools: 0, ms: 0, last: None, background: false, done_at: None })
}

/// A served conversation, message by message: one of a kind this Tern does not know (from a newer machine) is left
/// out and the rest kept.
pub fn msgs_lenient(v: &Value) -> Vec<Msg> { v.as_array().map(|a| a.iter().filter_map(|x| serde_json::from_value(x.clone()).ok()).collect()).unwrap_or_default() }
pub fn parse(line: &str, root: &str) -> Vec<Ev> {
    let Ok(j) = serde_json::from_str::<Value>(line) else { return vec![] };
    parse_value(&j, root)
}

pub fn parse_value(j: &Value, root: &str) -> Vec<Ev> {
    let parent = j["parent_tool_use_id"].as_str().filter(|x| !x.is_empty()).map(String::from);
    match j["type"].as_str().unwrap_or("") {
        "system" => parse_system(j),
        "stream_event" => {
            if parent.is_some() { return vec![] } // a sub-agent's own text arrives as complete messages
            let e = &j["event"];
            match e["type"].as_str().unwrap_or("") {
                "content_block_start" => {
                    let b = &e["content_block"];
                    match b["type"].as_str().unwrap_or("") {
                        "text" => vec![Ev::Start { block: Block::Text, id: None, name: None }],
                        "thinking" => vec![Ev::Start { block: Block::Thinking, id: None, name: None }],
                        "tool_use" => vec![Ev::Start { block: Block::Tool, id: b["id"].as_str().map(String::from), name: b["name"].as_str().map(String::from) }],
                        _ => vec![],
                    }
                }
                "content_block_delta" => {
                    let d = &e["delta"];
                    match d["type"].as_str().unwrap_or("") {
                        "input_json_delta" if d["partial_json"].is_string() => vec![Ev::ToolInput { partial: s(&d["partial_json"]) }],
                        "text_delta" if d["text"].as_str().is_some_and(|t| !t.is_empty()) => vec![Ev::Delta { block: Block::Text, text: s(&d["text"]) }],
                        "thinking_delta" if d["thinking"].as_str().is_some_and(|t| !t.is_empty()) => vec![Ev::Delta { block: Block::Thinking, text: s(&d["thinking"]) }],
                        _ => vec![],
                    }
                }
                "content_block_stop" => vec![Ev::Stop],
                _ => vec![],
            }
        }
        "assistant" => {
            let mut blocks = vec![]; let mut touched = vec![];
            for b in j["message"]["content"].as_array().into_iter().flatten() {
                match b["type"].as_str().unwrap_or("") {
                    "text" if b["text"].as_str().is_some_and(|t| !t.trim().is_empty()) => blocks.push(Msg::Text { text: s(&b["text"]), streaming: false, open: false }),
                    "thinking" => blocks.push(Msg::Thinking { text: s(&b["thinking"]), streaming: false, open: false, ms: None, t0: None }),
                    "tool_use" => {
                        let input = if b["input"].is_object() { b["input"].clone() } else { json!({}) };
                        let name = s(&b["name"]);
                        let sm = summarize(&name, &input, root);
                        if let Some(f) = sm.file.clone() { touched.push(f); }
                        blocks.push(Msg::Tool(Box::new(Tool { raw: None, id: s(&b["id"]), agent: agent_for(&name, &input), name, summary: sm.summary, input: Some(input), diff: sm.diff, state: ToolState::Run, result: None, t0: Some(now_ms()), ms: None, open: false, kids: vec![] })));
                    }
                    _ => {}
                }
            }
            let uu = &j["message"]["usage"];
            let ctx = (uu.is_object() && parent.is_none()).then(|| u(&uu["input_tokens"]) + u(&uu["cache_read_input_tokens"]) + u(&uu["cache_creation_input_tokens"]));
            let model = j["message"]["model"].as_str().filter(|m| parent.is_none() && !m.is_empty() && !m.starts_with('<')).map(|m| Ev::Model { model: m.to_string() });
            let mut out = if blocks.is_empty() && ctx.is_none() { vec![] } else { vec![Ev::Blocks { blocks, parent, ctx, touched, streamed: j["tern_streamed"] == true }] };
            out.extend(model);
            out
        }
        "user" => {
            if j["isReplay"] == true && j["parent_tool_use_id"].is_null() {
                let c = &j["message"]["content"];
                let text = match c.as_str() { Some(t) => t.to_string(), None => c.as_array().into_iter().flatten().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n") };
                return vec![Ev::Taken { text, uuid: j["uuid"].as_str().map(String::from) }]
            }
            let Some(c) = j["message"]["content"].as_array() else { return vec![] };
            let items: Vec<_> = c.iter().filter(|b| b["type"] == "tool_result").map(|b| (s(&b["tool_use_id"]), result_text(&b["content"]), b["is_error"] == true)).collect();
            if items.is_empty() { vec![] } else { vec![Ev::Results { items, parent }] }
        }
        "result" => {
            let mut windows = HashMap::new();
            // (0.14.1) which model answered is never read here: modelUsage lists every model the turn used (subagents,
            // web search, titles…) and its last key flipped the chip to Sonnet at each turn's end. It gives each model's
            // context window only; the session's model is its main replies' (`Ev::Model`) or its start's (`Ev::Init`).
            let model: Option<String> = None;
            if let Some(m) = j["modelUsage"].as_object() { for (k, v) in m { if let Some(w) = v["contextWindow"].as_u64().filter(|w| *w > 0) { windows.insert(k.clone(), w); } } }
            let aborted = j["terminal_reason"].as_str().is_some_and(|r| r.starts_with("aborted")); // aborted_streaming, aborted_tools
            vec![Ev::Result {
                error: j["is_error"] == true && !aborted, interrupted: aborted, text: j["result"].as_str().unwrap_or("").to_string(),
                cost: num(&j["total_cost_usd"]), ms: u(&j["duration_ms"]), turns: u(&j["num_turns"]), usage: usage_of(&j["usage"]), windows, model,
                denials: j["permission_denials"].as_array().into_iter().flatten().map(|d| Denial { tool: s(&d["tool_name"]), input: d["tool_input"].clone() }).collect(),
            }]
        }
        "command_lifecycle" => match (j["command_uuid"].as_str(), j["state"].as_str()) { (Some(u), Some(st)) => vec![Ev::Lifecycle { uuid: u.into(), state: st.into() }], _ => vec![] },
        "rate_limit_event" => {
            let w = &j["rate_limit_info"]["unifiedWindows"];
            let win = |k: &str| w[k].is_object().then(|| Window5 { used: num(&w[k]["utilization"]), resets: u(&w[k]["resetsAt"]) });
            vec![Ev::Rate { five: win("five_hour"), week: win("seven_day") }]
        }
        "control_request" => {
            let r = &j["request"];
            if r["subtype"] != "can_use_tool" { return vec![] }
            vec![Ev::Perm { request_id: s(&j["request_id"]), tool: s(&r["tool_name"]), input: if r["input"].is_null() { json!({}) } else { r["input"].clone() }, tool_use_id: r["tool_use_id"].as_str().map(String::from), suggestions: r["permission_suggestions"].as_array().cloned().unwrap_or_default() }]
        }
        "prompt_suggestion" => j["suggestion"].as_str().filter(|x| !x.is_empty()).map(|t| vec![Ev::Suggest { text: t.to_string() }]).unwrap_or_default(),
        "tern" => {
            let what = j["what"].as_str().unwrap_or("");
            if what == "notice" { if let Some(t) = j["text"].as_str() { return vec![Ev::Notice { text: t.into() }] } }
            if what == "context" {
                let p = &j["parts"];
                return vec![Ev::Ctx { used: u(&j["used"]), size: u(&j["size"]), parts: p.is_object().then(|| CtxParts { input: u(&p["input"]), cache_read: u(&p["cacheRead"]), cache_write: u(&p["cacheWrite"]), output: u(&p["output"]) }) }];
            }
            if ["busy", "prompt", "mode", "terminal", "terminal_done", "slash", "drop_open", "cli_waiting"].contains(&what) {
                let text = j["text"].as_str().or(j["why"].as_str()).map(String::from);
                return vec![Ev::Tern { what: what.into(), text, mode: j["mode"].as_str().map(String::from) }];
            }
            vec![]
        }
        _ => vec![],
    }
}

/// A background task's state, as Claude Code names it.
fn task_status(s: Option<&str>) -> AgentStatus {
    match s { Some("completed") => AgentStatus::Done, Some("stopped" | "killed" | "cancelled") => AgentStatus::Stopped, Some("running" | "pending") => AgentStatus::Running, _ => AgentStatus::Failed }
}

fn parse_system(j: &Value) -> Vec<Ev> {
    let strs = |v: &Value| v.as_array().into_iter().flatten().map(s).collect::<Vec<_>>();
    match j["subtype"].as_str().unwrap_or("") {
        "background_tasks_changed" => vec![Ev::Tasks { tasks: j["tasks"].as_array().into_iter().flatten().map(|t| BgTask { id: s(&t["task_id"]), description: s(&t["description"]), kind: t["task_type"].as_str().unwrap_or("task").into(), since: 0 }).collect() }],
        "init" => vec![Ev::Init {
            session_id: s(&j["session_id"]), model: j["model"].as_str().map(String::from),
            info: SessionInfo {
                version: j["claude_code_version"].as_str().map(String::from), model: j["model"].as_str().map(String::from),
                permission_mode: j["permissionMode"].as_str().map(String::from), tools: j["tools"].as_array().map(|a| a.len()).unwrap_or(0),
                mcp: j["mcp_servers"].as_array().into_iter().flatten().map(|m| McpServer { name: s(&m["name"]), status: s(&m["status"]) }).collect(),
                agents: strs(&j["agents"]), skills: strs(&j["skills"]),
                plugins: j["plugins"].as_array().into_iter().flatten().map(|p| if p["name"].is_string() { s(&p["name"]) } else { s(p) }).collect(),
                slash: strs(&j["slash_commands"]), output_style: j["output_style"].as_str().map(String::from),
            },
        }],
        "status" => vec![Ev::Status { status: j["status"].as_str().map(String::from) }],
        "thinking_tokens" => vec![Ev::ThinkingTokens { n: u(&j["estimated_tokens"]) }],
        "task_started" => vec![Ev::Agent { tool_use_id: s(&j["tool_use_id"]), patch: AgentPatch { task_id: j["task_id"].as_str().map(String::from), description: Some(s(&j["description"])), kind: Some(j["subagent_type"].as_str().or(j["task_type"].as_str().filter(|t| *t != "local_agent")).unwrap_or("agent").into()), background: Some(j["is_backgrounded"] == true), status: Some(AgentStatus::Running), ..Default::default() } }],
        "task_progress" => vec![Ev::Agent { tool_use_id: s(&j["tool_use_id"]), patch: AgentPatch { tokens: Some(u(&j["usage"]["total_tokens"])), tools: Some(u(&j["usage"]["tool_uses"])), ms: Some(u(&j["usage"]["duration_ms"])), last: j["last_tool_name"].as_str().map(String::from), ..Default::default() } }],
        "vcs_state_changed" => vec![Ev::Vcs { kind: s(&j["kind"]) }],
        "code_change_published" => vec![Ev::Published { action: s(&j["action"]), url: s(&j["url"]), id: s(&j["identifier"]), provider: s(&j["provider"]) }],
        "task_notification" => vec![Ev::Agent { tool_use_id: s(&j["tool_use_id"]), patch: AgentPatch { task_id: j["task_id"].as_str().map(String::from), status: Some(task_status(j["status"].as_str())), summary: j["summary"].as_str().map(String::from), ..Default::default() } }],
        // a task's state changed (it has no tool id: found by its task id); the notification that follows says the same
        "task_updated" => match j["patch"]["status"].as_str() {
            Some(st) => vec![Ev::Agent { tool_use_id: String::new(), patch: AgentPatch { task_id: j["task_id"].as_str().map(String::from), status: Some(task_status(Some(st))), ..Default::default() } }],
            None => vec![],
        },
        "api_retry" => vec![Ev::Retry { retry: Some(Retry { attempt: u(&j["attempt"]).max(1), max: j["max_retries"].as_u64(), status: j["error_status"].as_u64(), delay_ms: j["retry_delay_ms"].as_u64(), kind: j["error"].as_str().map(String::from) }) }],
        "api_retry_done" => vec![Ev::Retry { retry: None }],
        "compact_boundary" => vec![Ev::Compact { before: j["compact_metadata"]["pre_tokens"].as_u64().filter(|x| *x > 0) }],
        "permission_denied" => vec![Ev::Notice { text: format!("Denied: {}", j["tool_name"].as_str().unwrap_or("a tool")) }],
        "commands_changed" => vec![Ev::Commands { names: j["commands"].as_array().into_iter().flatten().map(|c| s(&c["name"])).collect() }],
        _ => vec![],
    }
}

/// Rebuild chat messages from a Claude Code transcript (~/.claude/projects/.../<id>.jsonl) so /resume shows history.
pub fn msgs_from_transcript(lines: &[String], root: &str) -> Vec<Msg> {
    let mut results: HashMap<String, (String, bool)> = HashMap::new();
    let parsed: Vec<Value> = lines.iter().filter_map(|l| serde_json::from_str(l).ok()).collect();
    for j in &parsed {
        if j["isSidechain"] == true { continue }
        if j["type"] == "user" { for b in j["message"]["content"].as_array().into_iter().flatten() { if b["type"] == "tool_result" { results.insert(s(&b["tool_use_id"]), (result_text(&b["content"]), b["is_error"] == true)); } } }
    }
    let mut msgs = vec![];
    for j in &parsed {
        if j["isSidechain"] == true { continue }
        if j["type"] == "user" {
            if j["isMeta"] == true { continue }
            let c = &j["message"]["content"];
            let text = match c { Value::String(t) => t.clone(), Value::Array(a) => a.iter().filter(|b| b["type"] == "text").map(|b| s(&b["text"])).collect::<Vec<_>>().join("\n"), _ => String::new() };
            if !text.trim().is_empty() && !text.trim_start().starts_with('<') { msgs.push(Msg::User { text: text.trim().into(), images: vec![] }); }
        } else if j["type"] == "assistant" {
            for e in parse_value(j, root) {
                if let Ev::Blocks { blocks, .. } = e {
                    for b in blocks {
                        match b {
                            Msg::Tool(mut t) => {
                                let r = results.get(&t.id);
                                t.state = if r.is_some_and(|r| r.1) { ToolState::Err } else { ToolState::Done };
                                t.result = r.map(|r| r.0.chars().take(4000).collect());
                                t.t0 = None;
                                if let Some(a) = t.agent.as_mut() { a.status = AgentStatus::Done; }
                                msgs.push(Msg::Tool(t));
                            }
                            Msg::Thinking { ref text, .. } if text.trim().is_empty() => {}
                            other => msgs.push(other),
                        }
                    }
                }
            }
        }
    }
    msgs
}

#[allow(dead_code)]
pub fn obj() -> Map<String, Value> { Map::new() }

#[cfg(test)]
mod vcs_tests {
    use super::*;
    /// Lines Claude Code 2.1.341 sent in a live run (a push, and `gh pr create`).
    #[test]
    fn claude_codes_git_and_published_change_messages_are_read() {
        let push = r#"{"type":"system","subtype":"vcs_state_changed","kind":"push","cwd":"/tmp/x","uuid":"u","session_id":"s","written_at":"2026-12-11T05:09:26.608Z"}"#;
        assert!(matches!(parse(push, "/tmp/x").as_slice(), [Ev::Vcs { kind }] if kind == "push"));
        let pr = r#"{"type":"system","subtype":"code_change_published","provider":"github","url":"https://github.com/acme/shop/pull/7","repo":"acme/shop","identifier":"7","action":"created","branch":"main","uuid":"u","session_id":"s"}"#;
        let evs = parse(pr, "/tmp/x");
        assert!(matches!(evs.as_slice(), [Ev::Published { action, url, id, .. }] if action == "created" && url.ends_with("/pull/7") && id == "7"));
        let mut c = crate::core::session::Convo::default();
        for e in evs { crate::core::session::reduce(&mut c, e, 0); }
        assert!(matches!(c.msgs.last(), Some(Msg::Notice { text }) if text == "Opened pull request #7: https://github.com/acme/shop/pull/7"));
    }
}
#[cfg(test)]
mod label_tests {
    use super::*;
    /// Tern's own tools read as Tern's, not as the database's.
    #[test]
    fn terns_tools_are_labelled_by_what_they_do() {
        let s = |n: &str, v: Value| summarize(&format!("mcp__tern-db__{n}"), &v, "/p").summary;
        assert_eq!(s("tern_help", serde_json::json!({"topic": "agents"})), "Tern · manual agents");
        assert_eq!(s("tern_automate", serde_json::json!({"op": "save", "automation": {"name": "Daily"}})), "Tern · automation save Daily");
        assert_eq!(s("tern_send", serde_json::json!({"to": "Docs", "title": "Write it", "task": "long"})), "Tern · task to Docs: Write it");
        assert!(s("docker_logs", serde_json::json!({})).starts_with("Docker · logs"));
        assert!(s("db_query", serde_json::json!({"sql": "select 1"})).starts_with("Database · query"));
    }
}

#[cfg(test)]
mod stop_tests {
    use super::*;
    /// Claude Code 2.1.346, live: a Stop during a Bash call ends with terminal_reason "aborted_tools" and is_error true.
    #[test]
    fn a_stop_in_the_middle_of_a_tool_is_a_stop_not_an_error() {
        let line = serde_json::json!({"type": "result", "subtype": "error_during_execution", "is_error": true, "terminal_reason": "aborted_tools", "result": ""});
        let evs = parse(&line.to_string(), "/p");
        assert!(evs.iter().any(|e| matches!(e, Ev::Result { error: false, interrupted: true, .. })), "{evs:?}");
    }
}
