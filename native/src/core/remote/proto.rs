//! What two Terns say to each other: JSON messages, each after its length (4 bytes), on one encrypted stream.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// The largest message (a text in one message is at most 5 MB, JSON escaping can grow it; a larger file goes in pieces).
pub const MAX_MSG: u32 = 32 * 1024 * 1024;
pub const VERSION: u32 = 1;
/// The largest message from a peer not let in yet (its Hello: a name and a password proof).
pub const MAX_PRE: u32 = 16 * 1024;
/// What this Tern's side of the link can do (sent in Hello and Welcome; a peer turns features on from it).
/// Old Terns send none. Add a word when a new request or behaviour appears; never rename one.
/// "auto_answers": the machine answers Claude's database and Docker questions set to Auto itself (devices leave them).
/// "text_files": the machine reads and writes Claude's settings and memory files for a device (text_get / text_put).
/// "server_team": the machine runs its projects' teams itself (tasks, reports, the Inbox, checks); devices show them.
/// "server_auto" (until 0.13.0): the machine ran its projects' automations of steps itself.
/// "now_clear": Clear in a project's Completed (0.16.0): now_clear {root, items, runs}; agents_act seen and clear.
/// "agents2": runs (0.8.1): the machine's queue and fixed path (agents_list, agents_task, agents_act, agents_limits).
/// "typed_start": the machine builds Claude's start arguments itself from a Start's `opts` (any client sends what it
/// wants, not Claude Code's command line). "conversations": the machine serves a session's conversation (Call
/// conversation). "machine_load": the machine says its load, memory and disk (Call machine).
/// "auto2_set_on" (0.10.0): an automation is turned On or Off by itself (only that field: another device's edit stays).
/// "mcp_connectors" (0.13.0): connectors are MCP servers (conn_add takes a pasted entry, conn_try lists its tools,
/// conn_delete), "Tell me while I am away" is a webhook, an automation's "when" can be a session finishing. (0.13.0)
/// "server_auto" is no longer said: the older automations of steps are gone.
/// "asks_installs" (0.18.2): the machine brings the general helpers itself and any other tool only after a person's yes, and answers the call installs.
/// "big_files" (0.18.2): files over 5 MB: `big` answers for the part in view, lines and searches, `big_save` takes a save in pieces.
pub const CAPS: &[&str] = &["tolerant", "caps", "fs_changes", "write_base", "host_exe", "auto_answers", "text_files", "server_team", "typed_start", "conversations", "machine_load", "agents2", "auto2_set_on", "mcp_connectors", "now_clear", "asks_installs", "big_files"];
pub fn caps() -> Vec<String> { CAPS.iter().map(|c| c.to_string()).collect() }

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "t")]
pub enum Msg {
    /// host → guest, first: who it is, a fresh nonce, and the password salt when a password is set
    Challenge { host: String, nonce: String, salt: Option<String>, version: u32 },
    /// guest → host: who it is, and the password proof when it has one
    Hello { name: String, version: u32, proof: Option<String>, #[serde(default, skip_serializing_if = "Vec::is_empty")] caps: Vec<String>, #[serde(default, skip_serializing_if = "String::is_empty")] app: String },
    /// host → guest: its user is being asked
    Waiting,
    /// host → guest: in; the host's home folder (to browse from)
    Welcome { home: String, #[serde(default)] name: String, #[serde(default)] version: String, #[serde(default, skip_serializing_if = "Vec::is_empty")] caps: Vec<String> },
    /// host → guest: not let in, and why
    Denied { why: String },
    Req { id: u64, op: Op },
    Resp { id: u64, ok: Option<Value>, err: Option<String> },
    /// a Claude session's output, numbered so a guest that was away gets what it missed
    Ev { sid: String, seq: u64, ev: SessEv },
    /// guest → host, first on an extra stream: connect it to this address on the host (pages loaded through the other
    /// Mac); then the stream carries the bytes both ways
    Tunnel { host: String, port: u16 },
    TunnelOk,
    TunnelErr { why: String },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "op")]
pub enum Op {
    ListDir { path: String },
    Read { path: String },
    /// `base`: a hash of the text the writer last saw there (`text_hash`); the write is refused with "conflict" when
    /// the file there is different now (changed by someone else meanwhile). None: write as before.
    Write { path: String, text: String, #[serde(default, skip_serializing_if = "Option::is_none")] base: Option<String> },
    /// (0.15.0) `limit`: the most changes the asker shows (its Settings → Editor → "Git status limit"); one more entry
    /// says there were more (core/gitstat.rs). An older asker sends none: this machine's own limit.
    GitStatus { root: String, #[serde(default, skip_serializing_if = "Option::is_none")] limit: Option<usize> },
    GitBranch { root: String },
    GitShowHead { root: String, path: String },
    /// Review's diff: `a` against `b`, or HEAD against the files (new files included)
    Patch { root: String, a: Option<String>, b: Option<String> },
    /// a Review action: "revert" lines a..=b of a file, "reject" or "stage" a file
    Review { root: String, act: String, file: String, a: usize, b: usize, modified: bool },
    /// one of Tern's helpers, run on that Mac (`remote::host::call`): history, slash, shell, index, search_text…
    Call { f: String, args: Value },
    /// a terminal on that Mac: a login shell, or a command; its output comes back as session events (Bytes)
    PtyOpen { tid: String, cwd: String, cmd: Option<String>, rows: u16, cols: u16, task_env: bool, #[serde(default)] java_home: String, #[serde(default)] android_home: String },
    /// a program on that Mac with plain pipes (a language server); its output comes back as Bytes, input with PtyIn
    ProcOpen { tid: String, bin: String, args: Vec<String>, cwd: String },
    PtyIn { tid: String, data: String },
    PtyResize { tid: String, rows: u16, cols: u16 },
    /// start Claude (stream engine) in this folder; if it is still running, attach to it. `opts` (0.7.0, machines with
    /// "typed_start"): what the session wants, and the machine builds Claude's arguments itself (`args` is then only
    /// for machines before 0.7.0)
    Start { sid: String, #[serde(default)] args: Vec<String>, cwd: String, #[serde(default)] model: String, #[serde(default, skip_serializing_if = "Option::is_none")] opts: Option<StartSpec> },
    /// a stream-json line to the session
    Send { sid: String, line: String },
    Stop { sid: String },
    /// after a reconnect: the session's output after `after`. `epoch`: the Claude process the device last saw (its
    /// output numbers begin again with each process); another one answers {"restarted": true} and sends nothing
    Attach { sid: String, after: u64, #[serde(default, skip_serializing_if = "Option::is_none")] epoch: Option<u32> },
    Ping,
}

/// What a session wants from its Claude, as any client says it (the machine turns it into Claude Code's arguments).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct StartSpec {
    /// permission mode: manual (ask), acceptEdits, plan, auto, bypassPermissions
    #[serde(default)] pub mode: String,
    #[serde(default)] pub model: String,
    #[serde(default)] pub effort: String,
    /// Claude Code's own session id to go on with
    #[serde(default)] pub resume: String,
    /// with `resume`: a copy of it, the original left as it is
    #[serde(default)] pub fork: bool,
    /// more folders Claude may work in (this machine's paths)
    #[serde(default)] pub add_dirs: Vec<String>,
    /// Tern's database tools (the project has connections)
    #[serde(default)] pub db_tools: bool,
    /// Claude in Chrome
    #[serde(default)] pub chrome: bool,
    /// (0.9.10) this project's own Claude account here: a key or token of the person (for this session only, never kept
    /// on the machine) with its name, or `acct_own`: the machine's own sign-in; neither: the machine's choice for the device
    #[serde(default, skip_serializing_if = "String::is_empty")] pub acct: String,
    #[serde(default, skip_serializing_if = "String::is_empty")] pub acct_label: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub acct_own: bool,
    /// Claude Code's own suggestions for the next message
    #[serde(default)] pub suggest: bool,
    /// the project it belongs to (this machine's path), its title and its role in the team: kept with it from the start
    #[serde(default, skip_serializing_if = "String::is_empty")] pub project: String,
    #[serde(default, skip_serializing_if = "String::is_empty")] pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")] pub role: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "k", content = "v")]
pub enum SessEv { Line(String), Stderr(String), Exited(i32), /** terminal output, base64 */ Bytes(String) }

pub async fn write_msg<W: AsyncWrite + Unpin>(w: &mut W, m: &Msg) -> std::io::Result<()> {
    let b = serde_json::to_vec(m).map_err(std::io::Error::other)?;
    if b.len() as u64 > MAX_MSG as u64 { return Err(std::io::Error::other("message too large")) }
    w.write_u32(b.len() as u32).await?; w.write_all(&b).await?; w.flush().await
}
pub async fn read_msg<R: AsyncRead + Unpin>(r: &mut R) -> std::io::Result<Msg> { read_msg_max(r, MAX_MSG).await }
pub async fn read_msg_max<R: AsyncRead + Unpin>(r: &mut R, max: u32) -> std::io::Result<Msg> {
    match read_any(r, max).await? { Got::Msg(m) => Ok(m), Got::Unknown { kind, .. } => Err(std::io::Error::other(format!("unknown message {kind}"))) }
}
/// A message, or one this Tern does not know (from a newer Tern): the link stays up and a request gets an answer.
#[derive(Debug, PartialEq)]
pub enum Got { Msg(Msg), Unknown { kind: String, id: Option<u64> } }
pub async fn read_any<R: AsyncRead + Unpin>(r: &mut R, max: u32) -> std::io::Result<Got> {
    let n = r.read_u32().await?;
    if n > max { return Err(std::io::Error::other("message too large")) }
    let mut b = vec![0u8; n as usize]; r.read_exact(&mut b).await?;
    match serde_json::from_slice::<Msg>(&b) {
        Ok(m) => Ok(Got::Msg(m)),
        Err(_) => {
            let v: Value = serde_json::from_slice(&b).map_err(std::io::Error::other)?;
            let kind = v["t"].as_str().unwrap_or("?").to_string();
            let op = v["op"]["op"].as_str().or(v["op"].as_object().and_then(|o| o.keys().next().map(|k| k.as_str()))).unwrap_or("");
            // a request is named by what it asks for; any other message by its kind
            Ok(Got::Unknown { kind: if kind == "Req" && !op.is_empty() { op.to_string() } else { kind.clone() }, id: if kind == "Req" { v["id"].as_u64() } else { None } })
        }
    }
}
/// A short fingerprint of a file's text (to tell whether it changed since it was read).
/// SHA-256 of the bytes with a version prefix: the same in every build (the guest computes it, the host compares).
/// A host that gets a base without a prefix it knows writes without checking.
/// Attach with this `after`: join a session as it is now (a device that has its history from Claude's transcript):
/// the message being written and any question waiting for an answer come again, nothing older.
pub const JOIN: u64 = u64::MAX;
/// One of Claude's whole messages (assistant, user, result), as its transcript has them: counted the same way on the
/// server and on every device, so a device knows when something happened in a session while it was away.
pub fn turn_line(l: &str) -> bool {
    if l.contains("\"stream_event\"") || !l.starts_with('{') { return false }
    serde_json::from_str::<serde_json::Value>(l).ok().is_some_and(|j| matches!(j["type"].as_str(), Some("assistant" | "user" | "result")))
}
/// A line a device wrote into a session (a message, an answer to a question), as every other device sees it.
pub fn echo_line(by: &str, line: &str) -> Option<String> {
    let j: serde_json::Value = serde_json::from_str(line).ok()?;
    if !matches!(j["type"].as_str(), Some("user" | "control_response")) { return None }
    Some(serde_json::json!({"type": "tern_echo", "by": by, "line": j}).to_string())
}
pub fn text_hash(t: &str) -> String { hash_of(t.as_bytes()) }
pub fn hash_of(b: &[u8]) -> String { use sha2::Digest; let d = sha2::Sha256::digest(b); format!("s1:{}", d.iter().map(|b| format!("{b:02x}")).collect::<String>()) }

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn messages_go_through_as_they_were_sent() {
        let (mut a, mut b) = tokio::io::duplex(1 << 20);
        let ms = vec![Msg::Hello { name: "Mac".into(), version: VERSION, proof: None, caps: caps(), app: "0.6.0".into() }, Msg::Req { id: 7, op: Op::Write { path: "/x".into(), text: "é\n".repeat(1000), base: Some("x".into()) } }, Msg::Ev { sid: "s".into(), seq: 3, ev: SessEv::Exited(0) }];
        for m in &ms { write_msg(&mut a, m).await.unwrap(); }
        for m in &ms { assert_eq!(&read_msg(&mut b).await.unwrap(), m); }
    }

    #[tokio::test]
    async fn unknown_messages_are_told_apart_not_fatal() {
        let (mut a, mut b) = tokio::io::duplex(1 << 16);
        let raw = |v: serde_json::Value| { let b = serde_json::to_vec(&v).unwrap(); let mut f = (b.len() as u32).to_be_bytes().to_vec(); f.extend(b); f };
        use tokio::io::AsyncWriteExt;
        a.write_all(&raw(serde_json::json!({"t": "Req", "id": 9, "op": {"op": "Teleport"}}))).await.unwrap();
        a.write_all(&raw(serde_json::json!({"t": "Hologram"}))).await.unwrap();
        // an old peer's Hello (no caps, no app) still reads
        a.write_all(&raw(serde_json::json!({"t": "Hello", "name": "Old Mac", "version": 1, "proof": null}))).await.unwrap();
        assert_eq!(read_any(&mut b, MAX_MSG).await.unwrap(), Got::Unknown { kind: "Teleport".into(), id: Some(9) });
        assert_eq!(read_any(&mut b, MAX_MSG).await.unwrap(), Got::Unknown { kind: "Hologram".into(), id: None });
        assert!(matches!(read_any(&mut b, MAX_MSG).await.unwrap(), Got::Msg(Msg::Hello { caps, .. }) if caps.is_empty()));
        a.write_all(&raw(serde_json::json!({"t": "Hello", "name": "x".repeat(MAX_PRE as usize), "version": 1, "proof": null}))).await.unwrap();
        assert!(read_msg_max(&mut b, MAX_PRE).await.is_err(), "too big before trust");
        assert_ne!(text_hash("a"), text_hash("b")); assert_eq!(text_hash("a"), text_hash("a"));
    }
    // ------------------------------------------------------------------ 0.6.0 review: Terns before 0.6.0 on the other side
    /// The messages as Tern 0.5.13 declares them (copied from its proto.rs): what an old Mac can read and what it sends.
    mod v0513 {
        use serde::{Deserialize, Serialize};
        use serde_json::Value;
        #[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
        #[serde(tag = "t")]
        pub enum Msg {
            Challenge { host: String, nonce: String, salt: Option<String>, version: u32 },
            Hello { name: String, version: u32, proof: Option<String> },
            Waiting,
            Welcome { home: String, #[serde(default)] name: String, #[serde(default)] version: String },
            Denied { why: String },
            Req { id: u64, op: Op },
            Resp { id: u64, ok: Option<Value>, err: Option<String> },
            Ev { sid: String, seq: u64, ev: super::SessEv },
            Tunnel { host: String, port: u16 },
            TunnelOk,
            TunnelErr { why: String },
        }
        #[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
        #[serde(tag = "op")]
        pub enum Op {
            ListDir { path: String },
            Read { path: String },
            Write { path: String, text: String },
            GitStatus { root: String },
            GitBranch { root: String },
            GitShowHead { root: String, path: String },
            Patch { root: String, a: Option<String>, b: Option<String> },
            Review { root: String, act: String, file: String, a: usize, b: usize, modified: bool },
            Call { f: String, args: Value },
            PtyOpen { tid: String, cwd: String, cmd: Option<String>, rows: u16, cols: u16, task_env: bool, #[serde(default)] java_home: String, #[serde(default)] android_home: String },
            ProcOpen { tid: String, bin: String, args: Vec<String>, cwd: String },
            PtyIn { tid: String, data: String },
            PtyResize { tid: String, rows: u16, cols: u16 },
            Start { sid: String, args: Vec<String>, cwd: String, model: String },
            Send { sid: String, line: String },
            Stop { sid: String },
            Attach { sid: String, after: u64 },
            Ping,
        }
    }

    /// Both directions with a Tern 0.5.13 on the other side: every frame it sends reads here as the same message, and
    /// every frame this Tern sends reads there (the new fields are ignored, nothing else changed). The old frames are
    /// the bytes 0.5.13's own code writes (made with its proto.rs).
    #[test]
    fn tern_0_5_13_and_this_one_read_each_other() {
        let old_frames = [
            r#"{"t":"Hello","name":"Old Mac","version":1,"proof":null}"#,
            r#"{"t":"Hello","name":"Old Mac","version":1,"proof":"ab12"}"#,
            r#"{"t":"Challenge","host":"Home","nonce":"n","salt":"s","version":1}"#,
            r#"{"t":"Waiting"}"#,
            r#"{"t":"Welcome","home":"/Users/me","name":"Home","version":"0.5.13"}"#,
            r#"{"t":"Denied","why":"no"}"#,
            r#"{"t":"Req","id":7,"op":{"op":"Write","path":"/x","text":"t\r\n"}}"#,
            r#"{"t":"Req","id":8,"op":{"op":"Read","path":"/x"}}"#,
            r#"{"t":"Req","id":9,"op":{"op":"Call","f":"fs_changes","args":{"after":0,"root":"/p"}}}"#,
            r#"{"t":"Req","id":10,"op":{"op":"PtyOpen","tid":"t","cwd":"/","cmd":null,"rows":24,"cols":80,"task_env":false,"java_home":"","android_home":""}}"#,
            r#"{"t":"Req","id":11,"op":{"op":"Start","sid":"s","args":["-p"],"cwd":"/","model":"m"}}"#,
            r#"{"t":"Req","id":12,"op":{"op":"Attach","sid":"s","after":3}}"#,
            r#"{"t":"Req","id":13,"op":{"op":"Ping"}}"#,
            r#"{"t":"Resp","id":7,"ok":true,"err":null}"#,
            r#"{"t":"Resp","id":8,"ok":null,"err":"gone"}"#,
            r#"{"t":"Ev","sid":"s","seq":3,"ev":{"k":"Line","v":"{}"}}"#,
            r#"{"t":"Ev","sid":"s","seq":4,"ev":{"k":"Exited","v":0}}"#,
            r#"{"t":"Tunnel","host":"localhost","port":5173}"#,
            r#"{"t":"TunnelOk"}"#,
            r#"{"t":"TunnelErr","why":"x"}"#,
        ];
        for f in old_frames {
            let old: v0513::Msg = serde_json::from_str(f).unwrap();
            assert_eq!(serde_json::to_string(&old).unwrap(), f, "the frame is what 0.5.13 writes");
            let new: Msg = serde_json::from_str(f).unwrap_or_else(|e| panic!("an old Mac's {f} does not read here: {e}"));
            // sent back by this Tern, the old one reads the same message (nothing renamed, no field it needs gone)
            let back = serde_json::to_string(&new).unwrap();
            assert_eq!(serde_json::from_str::<v0513::Msg>(&back).unwrap(), old, "{back}");
        }
        // an old Mac's Hello and Welcome carry no caps and no app version; its save carries no base
        assert!(matches!(serde_json::from_str::<Msg>(old_frames[0]).unwrap(), Msg::Hello { caps, app, .. } if caps.is_empty() && app.is_empty()));
        assert!(matches!(serde_json::from_str::<Msg>(old_frames[4]).unwrap(), Msg::Welcome { caps, .. } if caps.is_empty()));
        assert!(matches!(serde_json::from_str::<Msg>(old_frames[6]).unwrap(), Msg::Req { op: Op::Write { base: None, .. }, .. }));
        // what this Tern sends that is new: an old Mac reads all of it
        let ours = [
            Msg::Hello { name: "New Mac".into(), version: VERSION, proof: Some("ab".into()), caps: caps(), app: "0.6.0".into() },
            Msg::Welcome { home: "/home/me".into(), name: "Server".into(), version: "0.6.0".into(), caps: caps() },
            Msg::Req { id: 1, op: Op::Write { path: "/x".into(), text: "t".into(), base: Some(text_hash("old")) } },
            Msg::Req { id: 2, op: Op::Write { path: "/x".into(), text: "t".into(), base: None } },
            Msg::Resp { id: 1, ok: None, err: Some("conflict 0-0".into()) },
            Msg::Denied { why: "Busy with other connections. Try again in a moment.".into() },
        ];
        for m in &ours { let f = serde_json::to_string(m).unwrap(); serde_json::from_str::<v0513::Msg>(&f).unwrap_or_else(|e| panic!("0.5.13 cannot read {f}: {e}")); }
        assert_eq!(serde_json::to_string(&ours[3]).unwrap(), r#"{"t":"Req","id":2,"op":{"op":"Write","path":"/x","text":"t"}}"#, "a save without a base is the old frame, byte for byte");
        assert_eq!(serde_json::from_str::<v0513::Msg>(&serde_json::to_string(&ours[2]).unwrap()).unwrap(), v0513::Msg::Req { id: 1, op: v0513::Op::Write { path: "/x".into(), text: "t".into() } }, "an old host writes it (it does not check the base)");
    }

    /// The fingerprint is made on one machine and compared on the other, by two programs that may be built years apart
    /// and for different systems: it must never change. (std's DefaultHasher, which makes it today, promises no such
    /// thing: if this fails after a Rust update, every save to a Tern built before it is refused as a conflict.)
    #[test]
    fn the_fingerprint_of_a_text_is_the_same_everywhere() {
        assert_eq!(text_hash(""), "s1:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(text_hash("a"), "s1:ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb");
        assert_eq!(text_hash("mine\n"), "s1:fcbc800db3f1867000b852f1ce0044b8f1584f76ade1ed6e65189824f95c3cda");
        assert_eq!(text_hash("é\r\n"), "s1:64da669b12bbeda0ca8f2840891bd8834e5b8206f24c7703e20ac1d472612b0e");
        assert_ne!(text_hash("a\n"), text_hash("a\r\n"), "line ends count: the file is compared as it is");
    }

    /// From a newer Tern: an event of a kind this one does not know is skipped (told apart, no request to answer), a
    /// known message with fields this one does not know reads as before, and a known request that lacks a field gets
    /// its number back so it can be answered.
    #[tokio::test]
    async fn newer_events_and_fields_do_not_break_the_stream() {
        let (mut a, mut b) = tokio::io::duplex(1 << 16);
        let raw = |v: serde_json::Value| { let b = serde_json::to_vec(&v).unwrap(); let mut f = (b.len() as u32).to_be_bytes().to_vec(); f.extend(b); f };
        use tokio::io::AsyncWriteExt;
        a.write_all(&raw(serde_json::json!({"t": "Ev", "sid": "s", "seq": 5, "ev": {"k": "Usage", "v": {"in": 1}}}))).await.unwrap();
        a.write_all(&raw(serde_json::json!({"t": "Ev", "sid": "s", "seq": 6, "ev": {"k": "Line", "v": "x", "ts": 12}}))).await.unwrap();
        a.write_all(&raw(serde_json::json!({"t": "Welcome", "home": "/h", "name": "S", "version": "0.7.0", "caps": ["x"], "health": {"claude": "ok"}}))).await.unwrap();
        a.write_all(&raw(serde_json::json!({"t": "Req", "id": 3, "op": {"op": "Write", "path": "/x", "text": "t", "base": "h", "mode": 420}}))).await.unwrap();
        a.write_all(&raw(serde_json::json!({"t": "Req", "id": 4, "op": {"op": "Write", "path": "/x"}}))).await.unwrap();
        a.write_all(&raw(serde_json::json!({"t": "Resp", "id": 3, "ok": true, "err": null, "took": 3}))).await.unwrap();
        a.write_all(&raw(serde_json::json!(["not", "an", "object"]))).await.unwrap();
        assert_eq!(read_any(&mut b, MAX_MSG).await.unwrap(), Got::Unknown { kind: "Ev".into(), id: None });
        assert_eq!(read_any(&mut b, MAX_MSG).await.unwrap(), Got::Msg(Msg::Ev { sid: "s".into(), seq: 6, ev: SessEv::Line("x".into()) }));
        assert!(matches!(read_any(&mut b, MAX_MSG).await.unwrap(), Got::Msg(Msg::Welcome { caps, .. }) if caps == ["x"]));
        assert!(matches!(read_any(&mut b, MAX_MSG).await.unwrap(), Got::Msg(Msg::Req { id: 3, op: Op::Write { base: Some(_), .. } })));
        assert_eq!(read_any(&mut b, MAX_MSG).await.unwrap(), Got::Unknown { kind: "Write".into(), id: Some(4) });
        assert!(matches!(read_any(&mut b, MAX_MSG).await.unwrap(), Got::Msg(Msg::Resp { id: 3, .. })));
        assert_eq!(read_any(&mut b, MAX_MSG).await.unwrap(), Got::Unknown { kind: "?".into(), id: None });
        // what is not JSON at all still ends the stream (the two sides no longer agree where a message starts)
        a.write_all(&[0, 0, 0, 3, b'{', b'{', b'{']).await.unwrap();
        assert!(read_any(&mut b, MAX_MSG).await.is_err());
    }
}
