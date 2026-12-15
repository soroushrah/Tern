//! Live streaming for the CLI engine: a local HTTPS proxy (Claude Code's own `HTTPS_PROXY` support) that the CLI's
//! traffic passes through unchanged, while Tern reads the answer stream of the main conversation on the side.
//!
//! - Only `api.anthropic.com` is opened (TLS with a certificate that only this CLI process trusts, through
//!   `NODE_EXTRA_CA_CERTS`); every other host is tunnelled blind. Request and response bytes are forwarded as they are.
//! - Claude Code marks each request (`x-claude-code-request-class`: main / subagent / auxiliary); only `main`
//!   `/v1/messages` streams are read, so sub-agents, titles and summaries never show up as the conversation.
//! - Login data passes through in memory only: nothing is stored, logged or changed.
//! - With the address unchanged, Claude Code keeps every direct-connection default (checked: the same betas,
//!   cache settings and options as without the proxy). If anything here fails, the session runs without it.

use serde_json::Value;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Duration;

const API: &str = "api.anthropic.com";
const P12_PASS: &str = "tern-local";

/// The certificate files in `~/.tern/tap` (made once with the system's `openssl`, kept for a year).
pub struct Certs { pub ca_pem: PathBuf, pub identity: native_tls::Identity }

pub fn certs(home: &str) -> Result<Certs, String> {
    let d = Path::new(home).join(".tern/tap");
    let (ca, p12) = (d.join("ca.pem"), d.join("api.p12"));
    let fresh = |p: &Path| p.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|e| e < Duration::from_secs(300 * 86400));
    if !(fresh(&ca) && fresh(&p12)) { make_certs(&d)?; }
    let der = std::fs::read(&p12).map_err(|e| e.to_string())?;
    let identity = native_tls::Identity::from_pkcs12(&der, P12_PASS).map_err(|e| format!("certificate: {e}"))?;
    Ok(Certs { ca_pem: ca, identity })
}

fn make_certs(d: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::remove_dir_all(d);
    std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700));
    let run = |args: &[&str]| -> Result<(), String> {
        let o = Command::new("/usr/bin/openssl").args(args).current_dir(d).output().map_err(|e| format!("openssl: {e}"))?;
        if o.status.success() { Ok(()) } else { Err(format!("openssl {}: {}", args[0], String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or(""))) }
    };
    std::fs::write(d.join("ca.cnf"), "[req]\ndistinguished_name=dn\n[dn]\n[ca]\nbasicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign,cRLSign\n").map_err(|e| e.to_string())?;
    std::fs::write(d.join("leaf.cnf"), format!("subjectAltName=DNS:{API}\nextendedKeyUsage=serverAuth\nkeyUsage=critical,digitalSignature,keyEncipherment\nbasicConstraints=critical,CA:FALSE\n")).map_err(|e| e.to_string())?;
    run(&["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "ca.key", "-out", "ca.pem", "-days", "365", "-subj", "/CN=Tern local CLI stream (this Mac only)", "-config", "ca.cnf", "-extensions", "ca"])?;
    run(&["req", "-newkey", "rsa:2048", "-nodes", "-keyout", "api.key", "-out", "api.csr", "-subj", &format!("/CN={API}")])?;
    run(&["x509", "-req", "-in", "api.csr", "-CA", "ca.pem", "-CAkey", "ca.key", "-CAcreateserial", "-out", "api.pem", "-days", "365", "-extfile", "leaf.cnf"])?;
    run(&["pkcs12", "-export", "-in", "api.pem", "-inkey", "api.key", "-out", "api.p12", "-passout", &format!("pass:{P12_PASS}")])?;
    // the CA key is only needed to sign once: remove it so the certificate can't be used for anything else
    for f in ["ca.key", "api.csr", "ca.srl", "ca.cnf", "leaf.cnf"] { let _ = std::fs::remove_file(d.join(f)); }
    for f in ["api.key", "api.p12", "api.pem", "ca.pem"] { let _ = std::fs::set_permissions(d.join(f), std::fs::Permissions::from_mode(0o600)); }
    Ok(())
}

/// A running proxy for one CLI session. Dropping `stop` ends it.
pub struct Tap { pub port: u16, pub stop: Arc<AtomicBool> }

/// Start the proxy; parsed `data:` events of the main conversation's answer streams go to `out`.
pub fn start(certs: Certs, out: Sender<Value>) -> Result<Tap, String> { start_via(certs, out, None) }
/// The same, with every connection out going through another proxy on this machine (its port; HTTP CONNECT): Tern's
/// "network through a machine", whose proxy carries it over the encrypted link to that machine.
pub fn start_via(certs: Certs, out: Sender<Value>, upstream: Option<u16>) -> Result<Tap, String> {
    let l = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = l.local_addr().map_err(|e| e.to_string())?.port();
    let acceptor = Arc::new(native_tls::TlsAcceptor::new(certs.identity).map_err(|e| e.to_string())?);
    let connector = Arc::new(native_tls::TlsConnector::new().map_err(|e| e.to_string())?);
    let stop = Arc::new(AtomicBool::new(false));
    let st = stop.clone();
    l.set_nonblocking(true).map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        while !st.load(Ordering::SeqCst) {
            match l.accept() {
                Ok((c, _)) => {
                    let (a, k, o) = (acceptor.clone(), connector.clone(), out.clone());
                    let _ = c.set_nonblocking(false);
                    std::thread::spawn(move || { let _ = client(c, &a, &k, &o, upstream); });
                }
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    });
    Ok(Tap { port, stop })
}

/// Bytes read so far on a connection, so heads, lines and bodies can be taken off exactly.
struct Buf<S> { s: S, b: Vec<u8> }
impl<S: Read + Write> Buf<S> {
    fn fill(&mut self) -> std::io::Result<bool> { let mut t = [0u8; 32768]; let n = self.s.read(&mut t)?; self.b.extend_from_slice(&t[..n]); Ok(n > 0) }
    fn until(&mut self, pat: &[u8]) -> std::io::Result<Option<Vec<u8>>> {
        loop {
            if let Some(i) = self.b.windows(pat.len()).position(|w| w == pat) { let v: Vec<u8> = self.b.drain(..i + pat.len()).collect(); return Ok(Some(v)) }
            if !self.fill()? { return Ok(None) }
        }
    }
    fn take(&mut self, n: usize) -> std::io::Result<Vec<u8>> {
        while self.b.len() < n { if !self.fill()? { return Err(std::io::ErrorKind::UnexpectedEof.into()) } }
        Ok(self.b.drain(..n).collect())
    }
}

struct Head { raw: Vec<u8>, first: String, headers: Vec<(String, String)> }
impl Head {
    fn parse(raw: Vec<u8>) -> Head {
        let t = String::from_utf8_lossy(&raw).to_string();
        let mut lines = t.split("\r\n");
        let first = lines.next().unwrap_or("").to_string();
        let headers = lines.filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))).collect();
        Head { raw, first, headers }
    }
    fn get(&self, k: &str) -> Option<&str> { self.headers.iter().find(|(x, _)| x == k).map(|(_, v)| v.as_str()) }
    fn chunked(&self) -> bool { self.get("transfer-encoding").is_some_and(|v| v.to_ascii_lowercase().contains("chunked")) }
    fn len(&self) -> Option<usize> { self.get("content-length").and_then(|v| v.parse().ok()) }
}

/// A body exactly as it was sent (chunked or by length); `on_data` sees the decoded bytes.
fn relay_body<S: Read + Write, W: Write>(from: &mut Buf<S>, to: &mut W, h: &Head, until_close: bool, mut on_data: impl FnMut(&[u8])) -> std::io::Result<()> {
    if h.chunked() {
        loop {
            let line = from.until(b"\r\n")?.ok_or(std::io::ErrorKind::UnexpectedEof)?;
            to.write_all(&line)?;
            let n = usize::from_str_radix(String::from_utf8_lossy(&line).trim().split(';').next().unwrap_or("0").trim(), 16).unwrap_or(0);
            if n == 0 { // trailers end with an empty line
                loop { let t = from.until(b"\r\n")?.ok_or(std::io::ErrorKind::UnexpectedEof)?; to.write_all(&t)?; if t == b"\r\n" { break } }
                to.flush()?; return Ok(())
            }
            let data = from.take(n)?; to.write_all(&data)?; on_data(&data);
            let crlf = from.take(2)?; to.write_all(&crlf)?; to.flush()?;
        }
    } else if let Some(n) = h.len() {
        let mut left = n;
        if !from.b.is_empty() { let k = left.min(from.b.len()); let d: Vec<u8> = from.b.drain(..k).collect(); to.write_all(&d)?; on_data(&d); left -= k; }
        while left > 0 { let mut t = vec![0u8; left.min(32768)]; let k = from.s.read(&mut t)?; if k == 0 { break } to.write_all(&t[..k])?; on_data(&t[..k]); left -= k; to.flush()?; }
        to.flush()
    } else if until_close {
        if !from.b.is_empty() { let d = std::mem::take(&mut from.b); to.write_all(&d)?; on_data(&d); }
        let mut t = [0u8; 32768];
        loop { let k = from.s.read(&mut t)?; if k == 0 { break } to.write_all(&t[..k])?; to.flush()?; on_data(&t[..k]); }
        Ok(())
    } else { Ok(()) }
}

fn tunnel(a: TcpStream, b: TcpStream) {
    let (a2, b2) = (a.try_clone(), b.try_clone());
    if let (Ok(mut a2), Ok(mut b2)) = (a2, b2) {
        let t = std::thread::spawn(move || { let mut a = a; let mut b = b; let _ = std::io::copy(&mut a, &mut b); let _ = b.shutdown(Shutdown::Write); });
        let _ = std::io::copy(&mut b2, &mut a2); let _ = a2.shutdown(Shutdown::Write);
        let _ = t.join();
    }
}

/// A connection out: straight, or through the upstream proxy (CONNECT host:port, its 200, then the bytes).
fn dial(host: &str, port: u16, upstream: Option<u16>) -> std::io::Result<TcpStream> {
    let Some(up) = upstream else { return TcpStream::connect((host, port)) };
    let mut t = TcpStream::connect(("127.0.0.1", up))?;
    write!(t, "CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n\r\n")?;
    let mut head = Vec::new(); let mut one = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") { if t.read(&mut one)? == 0 || head.len() > 8192 { return Err(std::io::Error::other("the machine's proxy closed")) } head.push(one[0]); }
    if !head.starts_with(b"HTTP/1.1 200") && !head.starts_with(b"HTTP/1.0 200") { return Err(std::io::Error::other(String::from_utf8_lossy(&head).lines().next().unwrap_or("").to_string())) }
    Ok(t)
}
fn client(c: TcpStream, acc: &native_tls::TlsAcceptor, con: &native_tls::TlsConnector, out: &Sender<Value>, upstream: Option<u16>) -> std::io::Result<()> {
    let mut cb = Buf { s: c, b: vec![] };
    let Some(raw) = cb.until(b"\r\n\r\n")? else { return Ok(()) };
    let h = Head::parse(raw);
    let mut parts = h.first.split_whitespace();
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    if method != "CONNECT" { return plain(cb, h, upstream) }
    let (host, port) = target.rsplit_once(':').map(|(h, p)| (h.trim_matches(|c| c == '[' || c == ']').to_string(), p.parse::<u16>().unwrap_or(443))).unwrap_or((target.to_string(), 443));
    if host != API || port != 443 { // everything else: a blind tunnel
        let up = match dial(&host, port, upstream) { Ok(u) => u, Err(_) => { cb.s.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n")?; return Ok(()) } };
        cb.s.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")?;
        let leftover = std::mem::take(&mut cb.b);
        let mut up2 = up.try_clone()?; if !leftover.is_empty() { up2.write_all(&leftover)?; }
        tunnel(cb.s, up); return Ok(())
    }
    cb.s.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")?;
    let tls = acc.accept(cb.s).map_err(|e| std::io::Error::other(e.to_string()))?;
    let mut cl = Buf { s: tls, b: vec![] };
    let mut up: Option<Buf<native_tls::TlsStream<TcpStream>>> = None;
    loop {
        let Some(raw) = cl.until(b"\r\n\r\n")? else { return Ok(()) };
        let req = Head::parse(raw);
        let main_stream = req.first.split_whitespace().nth(1).is_some_and(|p| p.starts_with("/v1/messages")) && req.get("x-claude-code-request-class") == Some("main");
        // the request body, exactly as sent
        let mut body = Vec::new();
        relay_body(&mut cl, &mut body, &req, false, |_| {})?;
        let close_after = req.get("connection").is_some_and(|v| v.eq_ignore_ascii_case("close"));
        // to Anthropic (one connection kept for the client's connection; a new one if it was closed)
        let mut sent = false;
        for _ in 0..2 {
            if up.is_none() {
                let t = dial(API, 443, upstream)?;
                up = Some(Buf { s: con.connect(API, t).map_err(|e| std::io::Error::other(e.to_string()))?, b: vec![] });
            }
            let u = up.as_mut().unwrap();
            if u.s.write_all(&req.raw).and_then(|_| u.s.write_all(&body)).and_then(|_| u.s.flush()).is_ok() { sent = true; break }
            up = None;
        }
        if !sent { return Ok(()) }
        let u = up.as_mut().unwrap();
        let Some(rraw) = u.until(b"\r\n\r\n")? else { return Ok(()) };
        let resp = Head::parse(rraw);
        cl.s.write_all(&resp.raw)?; cl.s.flush()?;
        // an error the CLI will retry: the chat says so instead of "waiting for the model" (only the code is read)
        if main_stream { if let Some(code) = resp.first.split_whitespace().nth(1).and_then(|c| c.parse::<u16>().ok()) {
            if matches!(code, 408 | 409 | 429) || code >= 500 { let _ = out.send(serde_json::json!({"type": "tern_api_error", "status": code})); }
        } }
        // the CLI gets the bytes exactly as Anthropic sent them (often gzip); Tern reads an unpacked copy on the side
        let enc = resp.get("content-encoding").map(|v| v.trim().to_ascii_lowercase()).unwrap_or_default();
        let sse = main_stream && resp.get("content-type").is_some_and(|v| v.starts_with("text/event-stream")) && matches!(enc.as_str(), "" | "identity" | "gzip");
        let mut gz = (sse && enc == "gzip").then(|| flate2::write::GzDecoder::new(Vec::<u8>::new()));
        let mut events = Vec::<u8>::new(); let mut ended = false;
        let until_close = !resp.chunked() && resp.len().is_none();
        let r = relay_body(u, &mut cl.s, &resp, until_close, |data| {
            if !sse { return }
            match gz.as_mut() {
                Some(d) => { if d.write_all(data).and_then(|_| d.flush()).is_ok() { events.append(d.get_mut()); } }
                None => events.extend_from_slice(data),
            }
            while let Some(i) = find_event_end(&events) {
                let ev: Vec<u8> = events.drain(..i).collect();
                for line in String::from_utf8_lossy(&ev).lines() {
                    if let Some(d) = line.strip_prefix("data:") { if let Ok(v) = serde_json::from_str::<Value>(d.trim()) { if v["type"] == "message_stop" { ended = true; } let _ = out.send(v); } }
                }
            }
        });
        if let Ok(f) = std::env::var("TERN_TAP_DEBUG") { // test aid: one line per request (no headers, no content)
            let _ = std::fs::OpenOptions::new().create(true).append(true).open(f).and_then(|mut f| writeln!(f, "{} class={:?} status={} ct={:?} ce={:?} chunked={} sse={} ended={}", req.first.split_whitespace().nth(1).unwrap_or(""), req.get("x-claude-code-request-class"), resp.first, resp.get("content-type"), resp.get("content-encoding"), resp.chunked(), sse, ended));
        }
        // a stream that broke off (the CLI will retry): what was shown of it must go
        if sse && !ended { let _ = out.send(serde_json::json!({"type": "tern_stream_aborted"})); }
        r?;
        if until_close || close_after || resp.get("connection").is_some_and(|v| v.eq_ignore_ascii_case("close")) { return Ok(()) }
    }
}

/// End of one SSE event (a blank line), including its separator.
fn find_event_end(b: &[u8]) -> Option<usize> {
    b.windows(2).position(|w| w == b"\n\n").map(|i| i + 2).or_else(|| b.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4))
}

/// A plain-HTTP request through the proxy (absolute URL): passed on as it is.
fn plain(mut cb: Buf<TcpStream>, h: Head, upstream: Option<u16>) -> std::io::Result<()> {
    let target = h.first.split_whitespace().nth(1).unwrap_or("");
    let rest = target.strip_prefix("http://").unwrap_or(target);
    let hostport = rest.split('/').next().unwrap_or("");
    let (host, port) = hostport.rsplit_once(':').map(|(h, p)| (h.to_string(), p.parse().unwrap_or(80))).unwrap_or((hostport.to_string(), 80));
    let mut up = match dial(&host, port, upstream) { Ok(u) => u, Err(_) => { cb.s.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n")?; return Ok(()) } };
    up.write_all(&h.raw)?; let left = std::mem::take(&mut cb.b); up.write_all(&left)?;
    tunnel(cb.s, up); Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sse_events_are_split_on_blank_lines() {
        assert_eq!(find_event_end(b"event: a\ndata: {}\n\nnext"), Some(19));
        assert_eq!(find_event_end(b"data: {}\r\n\r\n"), Some(12));
        assert_eq!(find_event_end(b"data: {"), None);
    }
    #[test]
    fn chunked_bodies_pass_through_byte_for_byte_and_are_decoded_on_the_side() {
        let raw = b"5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n".to_vec();
        let h = Head::parse(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec());
        struct Rw(std::io::Cursor<Vec<u8>>);
        impl Read for Rw { fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> { self.0.read(b) } }
        impl Write for Rw { fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { Ok(b.len()) } fn flush(&mut self) -> std::io::Result<()> { Ok(()) } }
        let mut from = Buf { s: Rw(std::io::Cursor::new(raw.clone())), b: vec![] };
        let mut to = Vec::new(); let mut seen = Vec::new();
        relay_body(&mut from, &mut to, &h, false, |d| seen.extend_from_slice(d)).unwrap();
        assert_eq!(to, raw, "forwarded unchanged"); assert_eq!(seen, b"hello world");
    }
    #[test]
    fn a_gzip_stream_is_unpacked_on_the_side_piece_by_piece() {
        use flate2::{write::GzEncoder, Compression};
        let mut e = GzEncoder::new(Vec::new(), Compression::default());
        e.write_all(b"data: {\"type\":\"content_block_delta\"}\n\ndata: {\"type\":\"message_stop\"}\n\n").unwrap();
        let z = e.finish().unwrap();
        let mut d = flate2::write::GzDecoder::new(Vec::<u8>::new()); let mut got = Vec::new();
        for piece in z.chunks(7) { d.write_all(piece).unwrap(); d.flush().unwrap(); got.append(d.get_mut()); }
        assert!(String::from_utf8_lossy(&got).contains("message_stop"));
    }

    #[test]
    fn headers_are_read_case_insensitively() {
        let h = Head::parse(b"POST /v1/messages?beta=true HTTP/1.1\r\nX-Claude-Code-Request-Class: main\r\nContent-Length: 2\r\n\r\n".to_vec());
        assert_eq!(h.get("x-claude-code-request-class"), Some("main")); assert_eq!(h.len(), Some(2));
    }
}

/// (0.9.6) Live streaming's connections can go onward through another proxy (a project's network through a machine).
#[cfg(test)]
mod upstream_tests {
    use std::io::{Read, Write};
    #[test]
    fn a_connection_goes_onward_through_the_upstream_proxy() {
        // a stand-in for the machine's proxy: it checks the CONNECT, says 200, then answers like the far end
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); let port = l.local_addr().unwrap().port();
        let srv = std::thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap(); let mut head = Vec::new(); let mut one = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") { c.read_exact(&mut one).unwrap(); head.push(one[0]); }
            c.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n").unwrap();
            let mut b = [0u8; 5]; c.read_exact(&mut b).unwrap(); c.write_all(b"pong!").unwrap();
            String::from_utf8_lossy(&head).to_string()
        });
        let mut t = super::dial("api.anthropic.com", 443, Some(port)).unwrap();
        t.write_all(b"ping!").unwrap(); let mut b = [0u8; 5]; t.read_exact(&mut b).unwrap();
        assert_eq!(&b, b"pong!");
        assert!(srv.join().unwrap().starts_with("CONNECT api.anthropic.com:443 HTTP/1.1"));
    }
    #[test]
    fn a_refusal_of_the_upstream_proxy_is_an_error() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); let port = l.local_addr().unwrap().port();
        // the whole CONNECT read before the answer, and the connection kept until the client hangs up: closing with
        // unread bytes resets it (Linux), and the client then saw "Connection reset" instead of the 502
        std::thread::spawn(move || { let (mut c, _) = l.accept().unwrap(); let mut head = Vec::new(); let mut one = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") { if c.read(&mut one).unwrap_or(0) == 0 { return } head.push(one[0]); }
            let _ = c.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n"); let mut rest = [0u8; 64]; while c.read(&mut rest).unwrap_or(0) > 0 {} });
        let e = super::dial("db.internal", 5432, Some(port)).err().expect("refused");
        assert!(e.to_string().contains("502"), "{e}");
    }
}
