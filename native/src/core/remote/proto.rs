//! What two Terns say to each other: JSON messages, each after its length (4 bytes), on one encrypted stream.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// The largest message (a file is at most 5 MB; JSON escaping can grow it).
pub const MAX_MSG: u32 = 32 * 1024 * 1024;
pub const VERSION: u32 = 1;
/// The largest message from a peer not let in yet (its Hello: a name and a password proof).
pub const MAX_PRE: u32 = 16 * 1024;
/// What this Tern's side of the link can do (sent in Hello and Welcome; a peer turns features on from it).
/// Old Terns send none. Add a word when a new request or behaviour appears; never rename one.
pub const CAPS: &[&str] = &["tolerant", "caps", "fs_changes", "write_base", "host_exe"];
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
    GitStatus { root: String },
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
    /// start Claude (stream engine) with these arguments in this folder; if it is still running, attach to it
    Start { sid: String, args: Vec<String>, cwd: String, model: String },
    /// a stream-json line to the session
    Send { sid: String, line: String },
    Stop { sid: String },
    /// after a reconnect: the session's output after `after`
    Attach { sid: String, after: u64 },
    Ping,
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
            Ok(Got::Unknown { kind: if op.is_empty() { kind.clone() } else { format!("{kind} {op}") }, id: if kind == "Req" { v["id"].as_u64() } else { None } })
        }
    }
}
/// A short fingerprint of a file's text (to tell whether it changed since it was read).
pub fn text_hash(t: &str) -> String { use std::hash::{Hash, Hasher}; let mut h = std::collections::hash_map::DefaultHasher::new(); t.hash(&mut h); format!("{:016x}-{}", h.finish(), t.len()) }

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
        assert_eq!(read_any(&mut b, MAX_MSG).await.unwrap(), Got::Unknown { kind: "Req Teleport".into(), id: Some(9) });
        assert_eq!(read_any(&mut b, MAX_MSG).await.unwrap(), Got::Unknown { kind: "Hologram".into(), id: None });
        assert!(matches!(read_any(&mut b, MAX_MSG).await.unwrap(), Got::Msg(Msg::Hello { caps, .. }) if caps.is_empty()));
        a.write_all(&raw(serde_json::json!({"t": "Hello", "name": "x".repeat(MAX_PRE as usize), "version": 1, "proof": null}))).await.unwrap();
        assert!(read_msg_max(&mut b, MAX_PRE).await.is_err(), "too big before trust");
        assert_ne!(text_hash("a"), text_hash("b")); assert_eq!(text_hash("a"), text_hash("a"));
    }
}
