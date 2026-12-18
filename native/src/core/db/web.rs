//! (0.14.0) The HTTP side of the databases reached by an address (InfluxDB, Qdrant, Chroma, Weaviate, Milvus,
//! Pinecone): one client per open connection, certificates checked by the system's trust store (as core::http does),
//! JSON in and out, the API key sent as each database wants it, and the connection's way (SSH or a Tern machine)
//! honoured: service::connect gives the local end of the tunnel as `host`/`port`; the address keeps its own name (TLS
//! still checks the real certificate) and is sent to that local end.
use serde_json::Value;
use std::time::Duration;

/// (0.14.0) rustls has two crypto providers in the build now (ring for Tern, aws-lc for MongoDB's driver): drivers that
/// ask for "the default" (SQL Server's, Redis') get ring, once per process.
pub fn tls_default() { static ONCE: std::sync::Once = std::sync::Once::new(); ONCE.call_once(|| { let _ = rustls::crypto::ring::default_provider().install_default(); }); }

/// An open HTTP connection to one database.
#[derive(Clone)]
pub struct Web { pub client: reqwest::Client, /** the address with no trailing slash, e.g. https://x.cloud:6333 */ pub base: String, /** headers sent with every request */ pub headers: Vec<(String, String)>, pub limit: Duration }

/// The parts of an address: scheme, host, port (the scheme's own when not written), path ("" or "/api…").
pub fn parse(addr: &str, default_port: u16) -> Result<(String, String, u16, String), String> {
    let a = addr.trim();
    if a.is_empty() { return Err("The address is empty (for example http://localhost:6333)".into()) }
    let (scheme, rest) = match a.split_once("://") { Some((s, r)) => (s.to_lowercase(), r), None => ("http".to_string(), a) };
    if scheme != "http" && scheme != "https" { return Err(format!("The address should start with http:// or https:// ({a})")) }
    let (hostport, path) = match rest.find('/') { Some(i) => (&rest[..i], rest[i..].trim_end_matches('/').to_string()), None => (rest, String::new()) };
    let (host, port) = if let Some(h) = hostport.strip_prefix('[') { let (h, p) = h.split_once(']').unwrap_or((h, "")); (h.to_string(), p.trim_start_matches(':').to_string()) }
        else { match hostport.rsplit_once(':') { Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => (h.to_string(), p.to_string()), _ => (hostport.to_string(), String::new()) } };
    let port = if port.is_empty() { if default_port != 0 && scheme == "http" { default_port } else if scheme == "https" { 443 } else { 80 } } else { port.parse().map_err(|_| format!("Not a port: {port}"))? };
    if host.is_empty() { return Err(format!("No host in the address ({a})")) }
    Ok((scheme, host, port, path))
}

impl Web {
    /// `addr` is the connection's address; `to` = (host, port) where it is really reached (the tunnel's local end, or the
    /// address itself); `headers` e.g. ("api-key", key) or ("Authorization", "Bearer …").
    pub fn new(addr: &str, default_port: u16, to: (&str, u16), headers: Vec<(String, String)>, limit_s: u64) -> Result<Web, String> {
        use rustls_platform_verifier::BuilderVerifierExt;
        let (scheme, host, port, path) = parse(addr, default_port)?;
        let tls = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(rustls::crypto::ring::default_provider())).with_safe_default_protocol_versions().map_err(|e| e.to_string())?
            .with_platform_verifier().map_err(|e| e.to_string())?.with_no_client_auth();
        let mut b = reqwest::Client::builder().tls_backend_preconfigured(tls).connect_timeout(Duration::from_secs(15)).user_agent("Tern");
        // through a tunnel: the address's name, sent to the local end (its port written in the address, the name kept for TLS)
        let via = to.0 != host || to.1 != port;
        let base = if via {
            let ip: std::net::IpAddr = to.0.parse().map_err(|_| format!("Not an address: {}", to.0))?;
            b = b.resolve(&host, std::net::SocketAddr::new(ip, 0));
            format!("{scheme}://{}:{}{path}", if host.contains(':') { format!("[{host}]") } else { host.clone() }, to.1)
        } else { format!("{scheme}://{}:{port}{path}", if host.contains(':') { format!("[{host}]") } else { host.clone() }) };
        Ok(Web { client: b.build().map_err(|e| e.to_string())?, base, headers, limit: Duration::from_secs(limit_s.max(5)) })
    }
    /// A request to `path` (starting with /); the answer's JSON (an empty body: null). A status of 400 or more is an
    /// error with the database's own message.
    pub async fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let (st, text) = self.raw(method, path, body.map(|b| b.to_string()), "application/json").await?;
        if st >= 400 { return Err(message(st, &text)) }
        if text.trim().is_empty() { return Ok(Value::Null) }
        serde_json::from_str(&text).map_err(|e| format!("The database answered something that is not JSON ({e}): {}", text.chars().take(200).collect::<String>()))
    }
    pub async fn get(&self, path: &str) -> Result<Value, String> { self.call("GET", path, None).await }
    pub async fn post(&self, path: &str, body: &Value) -> Result<Value, String> { self.call("POST", path, Some(body)).await }
    /// The status and the body as text (CSV answers, plain-text errors).
    pub async fn raw(&self, method: &str, path: &str, body: Option<String>, content_type: &str) -> Result<(u16, String), String> {
        let m = reqwest::Method::from_bytes(method.as_bytes()).map_err(|e| e.to_string())?;
        let mut r = self.client.request(m, format!("{}{path}", self.base)).timeout(self.limit);
        for (k, v) in &self.headers { r = r.header(k.as_str(), v.as_str()); }
        if let Some(b) = body { r = r.header("Content-Type", content_type).body(b); }
        let resp = r.send().await.map_err(|e| plain(&e))?;
        let st = resp.status().as_u16();
        let text = resp.text().await.map_err(|e| plain(&e))?;
        Ok((st, text))
    }
}

/// An HTTP error in plain words, with the database's own message.
pub fn message(status: u16, body: &str) -> String {
    let inner = serde_json::from_str::<Value>(body).ok().and_then(|v| {
        for p in ["/error", "/message", "/detail", "/status/error", "/error/message", "/errors/0/message", "/msg"] { if let Some(s) = v.pointer(p).and_then(|x| x.as_str()) { return Some(s.to_string()) } }
        None
    }).unwrap_or_else(|| body.chars().take(300).collect());
    match status {
        401 | 403 => format!("The database refused the API key or token ({status}). {inner}"),
        404 => format!("Not found ({status}): {inner}"),
        _ => format!("The database said {status}: {inner}"),
    }
}
fn plain(e: &reqwest::Error) -> String {
    let s = format!("{e:?}");
    if e.is_timeout() { return "No answer in time (is the address right? is it running?)".into() }
    if e.is_connect() { if s.contains("Connection refused") || s.contains("os error 61") || s.contains("os error 111") { return "Nothing answered at that address (is the database running? is the port right?)".into() } return format!("Could not connect: {e}") }
    e.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn addresses_are_read_with_their_default_ports() {
        assert_eq!(parse("localhost:6333", 6333).unwrap(), ("http".into(), "localhost".into(), 6333, "".into()));
        assert_eq!(parse("https://xyz.cloud.qdrant.io", 6333).unwrap(), ("https".into(), "xyz.cloud.qdrant.io".into(), 443, "".into()));
        assert_eq!(parse("http://10.0.0.5:8086/", 8086).unwrap().2, 8086);
        assert_eq!(parse("http://h:9000/base/", 0).unwrap().3, "/base");
        assert_eq!(parse("http://[::1]:8080", 0).unwrap().1, "::1");
        assert!(parse("ftp://x", 0).is_err() && parse("", 0).is_err());
    }
    #[test]
    fn errors_keep_the_databases_words() {
        assert!(message(401, r#"{"error":"bad key"}"#).contains("refused") && message(401, r#"{"error":"bad key"}"#).contains("bad key"));
        assert!(message(400, r#"{"status":{"error":"Wrong input"}}"#).contains("Wrong input"));
    }
}

/// (0.14.0) Tests: a tiny HTTP/1.1 server on 127.0.0.1 (a fresh port) that answers canned bodies by method and path
/// (and, when given, a check of the request), and records every request, so the HTTP drivers are tested with no
/// database installed.
#[cfg(test)]
pub(crate) mod fake {
    use serde_json::Value;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A request as the server read it.
    #[derive(Clone, Debug)]
    pub struct Req { pub method: String, /** the path with its query */ pub path: String, pub headers: Vec<(String, String)>, pub body: String }
    impl Req {
        /// The path without its query.
        pub fn route(&self) -> &str { self.path.split('?').next().unwrap_or("") }
        pub fn header(&self, name: &str) -> Option<&str> { self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str()) }
        /// Every value of a query parameter, decoded.
        pub fn queries(&self, name: &str) -> Vec<String> {
            let q = self.path.split_once('?').map(|x| x.1).unwrap_or("");
            q.split('&').filter_map(|kv| { let (k, v) = kv.split_once('=').unwrap_or((kv, "")); (decode(k) == name).then(|| decode(v)) }).collect()
        }
        pub fn query(&self, name: &str) -> Option<String> { self.queries(name).into_iter().next() }
        pub fn json(&self) -> Value { serde_json::from_str(&self.body).unwrap_or(Value::Null) }
    }
    /// %XX and + decoded.
    pub fn decode(s: &str) -> String {
        let b = s.as_bytes(); let mut out = vec![]; let mut i = 0;
        while i < b.len() { match b[i] { b'+' => out.push(b' '), b'%' if i + 2 < b.len() => { if let Ok(x) = u8::from_str_radix(&s[i + 1..i + 3], 16) { out.push(x); i += 2; } else { out.push(b'%'); } } c => out.push(c) } i += 1; }
        String::from_utf8_lossy(&out).to_string()
    }
    type Check = Box<dyn Fn(&Req) -> bool + Send + Sync>;
    struct Route { method: String, path: String, when: Option<Check>, status: u16, ctype: String, headers: Vec<(String, String)>, body: String }
    /// The server; dropped with the test's runtime.
    #[derive(Clone)]
    pub struct Fake { pub port: u16, pub addr: String, reqs: Arc<Mutex<Vec<Req>>>, routes: Arc<Mutex<Vec<Route>>> }
    impl Fake {
        pub async fn start() -> Fake {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = l.local_addr().unwrap().port();
            let f = Fake { port, addr: format!("http://127.0.0.1:{port}"), reqs: Default::default(), routes: Default::default() };
            let f2 = f.clone();
            tokio::spawn(async move { loop { let Ok((s, _)) = l.accept().await else { break }; let f3 = f2.clone(); tokio::spawn(async move { let _ = f3.serve(s).await; }); } });
            f
        }
        /// Answer `method path` (no query) with `status` and a JSON (or any) body. Later routes win.
        pub fn on(&self, method: &str, path: &str, status: u16, body: &str) -> &Self { self.add(method, path, None, status, "application/json", vec![], body) }
        /// The same, only for requests `when` accepts (a body, a query, a header).
        pub fn on_if(&self, method: &str, path: &str, when: impl Fn(&Req) -> bool + Send + Sync + 'static, status: u16, body: &str) -> &Self { self.add(method, path, Some(Box::new(when)), status, "application/json", vec![], body) }
        /// Full control: content type and extra headers.
        pub fn add(&self, method: &str, path: &str, when: Option<Check>, status: u16, ctype: &str, headers: Vec<(&str, &str)>, body: &str) -> &Self {
            self.routes.lock().unwrap().push(Route { method: method.into(), path: path.into(), when, status, ctype: ctype.into(), headers: headers.into_iter().map(|(a, b)| (a.into(), b.into())).collect(), body: body.into() });
            self
        }
        pub fn requests(&self) -> Vec<Req> { self.reqs.lock().unwrap().clone() }
        /// The last request to `method path` (no query).
        pub fn last(&self, method: &str, path: &str) -> Option<Req> { self.requests().into_iter().rev().find(|r| r.method == method && r.route() == path) }
        async fn serve(&self, mut s: tokio::net::TcpStream) -> std::io::Result<()> {
            {
                let mut buf: Vec<u8> = vec![]; let mut tmp = [0u8; 8192];
                let head_end = loop {
                    if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") { break i }
                    let n = s.read(&mut tmp).await?; if n == 0 { return Ok(()) } buf.extend_from_slice(&tmp[..n]);
                };
                let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
                let mut lines = head.split("\r\n");
                let first: Vec<&str> = lines.next().unwrap_or("").split(' ').collect();
                let headers: Vec<(String, String)> = lines.filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))).collect();
                let len: usize = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-length")).and_then(|(_, v)| v.parse().ok()).unwrap_or(0);
                let mut body = buf[head_end + 4..].to_vec();
                while body.len() < len { let n = s.read(&mut tmp).await?; if n == 0 { break } body.extend_from_slice(&tmp[..n]); }
                let req = Req { method: first.first().unwrap_or(&"").to_string(), path: first.get(1).unwrap_or(&"").to_string(), headers, body: String::from_utf8_lossy(&body).to_string() };
                self.reqs.lock().unwrap().push(req.clone());
                let (status, ctype, extra, text) = {
                    let routes = self.routes.lock().unwrap();
                    match routes.iter().rev().find(|r| r.method == req.method && r.path == req.route() && r.when.as_ref().is_none_or(|w| w(&req))) {
                        Some(r) => (r.status, r.ctype.clone(), r.headers.clone(), r.body.clone()),
                        None => (404, "application/json".to_string(), vec![], format!(r#"{{"error":"no fake route for {} {}"}}"#, req.method, req.route())),
                    }
                };
                let mut out = format!("HTTP/1.1 {status} X\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n", text.len());
                for (k, v) in extra { out.push_str(&format!("{k}: {v}\r\n")); }
                out.push_str("\r\n"); out.push_str(&text);
                s.write_all(out.as_bytes()).await?; s.flush().await?;
                return Ok(())
            }
        }
    }
}
