//! What two Terns say to each other: JSON messages, each after its length (4 bytes), on one encrypted stream.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// The largest message (a file is at most 5 MB; JSON escaping can grow it).
pub const MAX_MSG: u32 = 32 * 1024 * 1024;
pub const VERSION: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "t")]
pub enum Msg {
    /// host → guest, first: who it is, a fresh nonce, and the password salt when a password is set
    Challenge { host: String, nonce: String, salt: Option<String>, version: u32 },
    /// guest → host: who it is, and the password proof when it has one
    Hello { name: String, version: u32, proof: Option<String> },
    /// host → guest: its user is being asked
    Waiting,
    /// host → guest: in; the host's home folder (to browse from)
    Welcome { home: String, #[serde(default)] name: String, #[serde(default)] version: String },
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
    Write { path: String, text: String },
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
pub async fn read_msg<R: AsyncRead + Unpin>(r: &mut R) -> std::io::Result<Msg> {
    let n = r.read_u32().await?;
    if n > MAX_MSG { return Err(std::io::Error::other("message too large")) }
    let mut b = vec![0u8; n as usize]; r.read_exact(&mut b).await?;
    serde_json::from_slice(&b).map_err(std::io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn messages_go_through_as_they_were_sent() {
        let (mut a, mut b) = tokio::io::duplex(1 << 20);
        let ms = vec![Msg::Hello { name: "Mac".into(), version: VERSION, proof: None }, Msg::Req { id: 7, op: Op::Write { path: "/x".into(), text: "é\n".repeat(1000) } }, Msg::Ev { sid: "s".into(), seq: 3, ev: SessEv::Exited(0) }];
        for m in &ms { write_msg(&mut a, m).await.unwrap(); }
        for m in &ms { assert_eq!(&read_msg(&mut b).await.unwrap(), m); }
    }
}
