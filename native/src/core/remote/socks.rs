//! Pages of a remote project loaded "through the other Mac": a small proxy on this Mac (127.0.0.1, a free port, one per
//! remote Mac) whose every connection becomes a stream over Tern's encrypted link and comes out on the other Mac. So
//! http://localhost:3000, or an address only that Mac's network (office, VPN) reaches, loads as the other Mac sees it.
//! It speaks HTTP (CONNECT, and plain requests) for Tern's web panel and SOCKS5 for Chrome, on the same port. WebKit never
//! sends `localhost` to a proxy, so the web panel asks for `localhost.tern`, which becomes the other Mac's localhost here.
//! Names are looked up on the other Mac. Only TCP (web pages and WebSockets), nothing else.
use std::collections::HashMap;
use std::sync::Mutex;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

static PROXIES: Mutex<Option<HashMap<String, u16>>> = Mutex::new(None);
/// (0.18.1) Why a machine could not reach an address last, by proxy port and address: a browser is only told "no", so
/// the page's place says it from here.
static WHY: Mutex<Option<HashMap<(u16, String), String>>> = Mutex::new(None);
fn why_not(port: u16, at: String, e: Option<&str>) {
    let mut g = WHY.lock().unwrap(); let m = g.get_or_insert_with(HashMap::new);
    match e { Some(e) => { if m.len() >= 64 { m.clear(); } m.insert((port, at), e.to_string()); } None => { m.remove(&(port, at)); } }
}
/// Why `mac` could not reach this page's address, if that is what happened last.
pub fn why(mac: &str, url: &str) -> Option<String> {
    let port = PROXIES.lock().unwrap().as_ref()?.get(mac).copied()?;
    let (scheme, rest) = url.split_once("://")?; let at = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?;
    let at = if at.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok()) { at.to_string() } else { format!("{at}:{}", if scheme == "https" { 443 } else { 80 }) };
    WHY.lock().unwrap().as_ref()?.get(&(port, at.to_lowercase())).cloned()
}

/// The proxy for a remote Mac (started the first time): its port on 127.0.0.1. `reach`: the machine is needed now; without
/// it the proxy is there for later, also while the machine is away.
pub fn port_for(mac: &str, reach: bool) -> Result<u16, String> {
    if let Some(p) = PROXIES.lock().unwrap().as_ref().and_then(|m| m.get(mac).copied()) { return Ok(p) }
    if reach { super::link(mac)?; }
    // each page connection takes the Mac's link as it is then (after a Disconnect / Connect or a new link, not a dead one)
    let m = mac.to_string();
    let port = super::rt().block_on(start_with(move || super::link(&m).ok()))?;
    PROXIES.lock().unwrap().get_or_insert_with(HashMap::new).insert(mac.to_string(), port);
    Ok(port)
}

/// (0.18.1) A machine's port for a browser of its own (Open in Chrome): the same after each start of Tern, below the
/// ports a system hands out by itself, so a Chrome still open from before reaches this machine's proxy, never another's.
pub fn steady(mac: &str) -> u16 { use sha2::Digest; let h = sha2::Sha256::digest(mac.as_bytes()); 20_000 + u16::from_be_bytes([h[0], h[1]]) % 12_000 }
/// The proxy on that port (a free one when something else has it).
#[cfg(feature = "ui")] pub fn steady_port_for(mac: &str, reach: bool) -> Result<u16, String> {
    let key = format!("steady:{mac}");
    if let Some(p) = PROXIES.lock().unwrap().as_ref().and_then(|m| m.get(&key).copied()) { return Ok(p) }
    if reach { super::link(mac)?; }
    let (m, at) = (mac.to_string(), steady(mac));
    let port = super::rt().block_on(async move { let again = m.clone(); match start_at(at, move || super::link(&m).ok()).await { Ok(p) => Ok(p), Err(_) => start_with(move || super::link(&again).ok()).await } })?;
    PROXIES.lock().unwrap().get_or_insert_with(HashMap::new).insert(key, port);
    Ok(port)
}

/// A proxy for this link on a free port of 127.0.0.1.
pub async fn start(link: super::client::Link) -> Result<u16, String> { start_with(move || Some(link.clone())).await }
async fn start_with(link: impl Fn() -> Option<super::client::Link> + Send + 'static) -> Result<u16, String> { start_at(0, link).await }
async fn start_at(port: u16, link: impl Fn() -> Option<super::client::Link> + Send + 'static) -> Result<u16, String> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    tokio::spawn(async move { while let Ok((s, _)) = listener.accept().await { let Some(l) = link() else { drop(s); continue }; tokio::spawn(async move { let _ = serve(s, l, port).await; }); } });
    Ok(port)
}

/// The stand-in name for the other Mac's localhost (WebKit sends no `localhost` to a proxy).
pub const LOCAL_ALIAS: &str = "localhost.tern";
/// The stand-in name, or a name under it (`api.localhost.tern` for `api.localhost`).
pub fn is_alias(h: &str) -> bool { let h = h.to_ascii_lowercase(); h.strip_suffix(LOCAL_ALIAS).is_some_and(|sub| sub.is_empty() || sub.ends_with('.')) }
/// The name it stands for: `localhost`, `api.localhost`.
pub fn unaliased(h: &str) -> String { h[..h.len() - ".tern".len()].to_ascii_lowercase() }
fn real_host(h: &str) -> String { if is_alias(h) { "localhost".into() } else { h.to_string() } }

/// A plain request for `localhost.tern:<port>`, as the dev server expects one from its own machine: the path alone in
/// the request line, `Host: localhost:<port>`, Origin and Referer on localhost; the connection ends after it (each
/// request of the page comes this way), unless it is an Upgrade (a live-reload socket).
pub fn as_local(head: &[u8], port: u16) -> Vec<u8> {
    let end = head.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4).unwrap_or(head.len());
    let (h, body) = head.split_at(end);
    let text = String::from_utf8_lossy(h);
    let (alias, local) = (format!("{LOCAL_ALIAS}:{port}"), format!("localhost:{port}"));
    let upgrade = text.lines().any(|l| l.to_ascii_lowercase().starts_with("upgrade:"));
    let mut out = String::new();
    for (i, l) in text.split("\r\n").enumerate() {
        if l.is_empty() { continue }
        if i == 0 {
            let mut p = l.splitn(3, ' ');
            let (m, t, v) = (p.next().unwrap_or(""), p.next().unwrap_or(""), p.next().unwrap_or("HTTP/1.1"));
            let path = match t.strip_prefix("http://").or_else(|| t.strip_prefix("https://")) { Some(r) => r.find('/').map(|i| &r[i..]).unwrap_or("/"), None => t };
            out.push_str(&format!("{m} {path} {v}\r\n"));
            continue
        }
        let low = l.to_ascii_lowercase();
        if low.starts_with("host:") { let h = l[5..].trim(); let h = h.rsplit_once(':').map_or(h, |x| x.0); out.push_str(&format!("Host: {}:{port}\r\n", if is_alias(h) { unaliased(h) } else { "localhost".into() })); }
        else if low.starts_with("origin:") || low.starts_with("referer:") { out.push_str(&l.replace(&alias, &local)); out.push_str("\r\n"); }
        else if (low.starts_with("connection:") || low.starts_with("proxy-connection:")) && !upgrade { }
        else { out.push_str(l); out.push_str("\r\n"); }
    }
    if !upgrade { out.push_str("Connection: close\r\n"); }
    out.push_str("\r\n");
    let mut v = out.into_bytes(); v.extend_from_slice(body); v
}

/// One browser connection: HTTP (CONNECT host:port, or a plain request with a full URL) or SOCKS5, then a stream
/// through the other Mac.
async fn serve(mut s: tokio::net::TcpStream, link: super::client::Link, mine: u16) -> std::io::Result<()> {
    let mut first = [0u8; 1];
    if s.peek(&mut first).await? == 0 { return Ok(()) }
    if first[0] != 5 { return serve_http(s, link, mine).await }
    let mut h = [0u8; 2]; s.read_exact(&mut h).await?;
    let mut methods = vec![0u8; h[1] as usize]; s.read_exact(&mut methods).await?;
    s.write_all(&[5, 0]).await?;
    let mut r = [0u8; 4]; s.read_exact(&mut r).await?;
    if r[1] != 1 { s.write_all(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]).await?; return Ok(()) }
    let host = match r[3] {
        1 => { let mut a = [0u8; 4]; s.read_exact(&mut a).await?; std::net::Ipv4Addr::from(a).to_string() }
        3 => { let mut n = [0u8; 1]; s.read_exact(&mut n).await?; let mut d = vec![0u8; n[0] as usize]; s.read_exact(&mut d).await?; String::from_utf8_lossy(&d).to_string() }
        4 => { let mut a = [0u8; 16]; s.read_exact(&mut a).await?; std::net::Ipv6Addr::from(a).to_string() }
        _ => return Ok(()),
    };
    let mut p = [0u8; 2]; s.read_exact(&mut p).await?;
    let port = u16::from_be_bytes(p);
    let (mut send, mut recv) = match link.tunnel(&real_host(&host), port).await {
        Ok(x) => x,
        Err(_) => { s.write_all(&[5, 5, 0, 1, 0, 0, 0, 0, 0, 0]).await?; return Ok(()) }
    };
    s.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
    let (mut sr, mut sw) = s.into_split();
    let up = async { let _ = tokio::io::copy(&mut sr, &mut send).await; let _ = send.finish(); };
    let down = async { let _ = tokio::io::copy(&mut recv, &mut sw).await; let _ = sw.shutdown().await; };
    tokio::join!(up, down);
    Ok(())
}

/// HTTP proxy: `CONNECT host:port` tunnels; a plain request (`GET http://host:port/…`) goes to that host as it is.
async fn serve_http(mut s: tokio::net::TcpStream, link: super::client::Link, mine: u16) -> std::io::Result<()> {
    let mut head = Vec::new(); let mut buf = [0u8; 4096];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = s.read(&mut buf).await?; if n == 0 { return Ok(()) }
        head.extend_from_slice(&buf[..n]);
        if head.len() > 64 * 1024 { return Ok(()) }
    }
    let line = String::from_utf8_lossy(head.split(|b| *b == b'\n').next().unwrap_or(&[])).trim().to_string();
    let mut it = line.split_whitespace();
    let (method, target) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
    let connect = method.eq_ignore_ascii_case("CONNECT");
    let hostport = if connect { target.to_string() } else { target.split("://").nth(1).unwrap_or("").split('/').next().unwrap_or("").to_string() };
    let (host, port) = match hostport.rsplit_once(':') { Some((h, p)) if p.parse::<u16>().is_ok() => (h.trim_matches(|c| c == '[' || c == ']').to_string(), p.parse().unwrap()), _ => (hostport.clone(), if connect { 443 } else { 80 }) };
    let (mut send, mut recv) = match link.tunnel(&real_host(&host), port).await {
        Ok(x) => { why_not(mine, format!("{host}:{port}").to_lowercase(), None); x }
        Err(e) => { why_not(mine, format!("{host}:{port}").to_lowercase(), Some(&e)); s.write_all(format!("HTTP/1.1 502 Bad Gateway\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nThe other machine could not reach {host}:{port} ({e})\n").as_bytes()).await?; return Ok(()) }
    };
    if connect && is_alias(&host) {
        // the Web panel tunnels every page (plain http too): the request inside, read here, reaches the dev server as
        // one from its own browser; the tunnel then ends with that answer (the next request comes in a new one)
        s.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n").await?;
        let end = head.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        let mut inner = head[end..].to_vec();
        // the browser speaks first: an HTTP request starts with a capital letter (GET, POST…); TLS (https) does not
        if inner.is_empty() { let n = s.read(&mut buf).await?; inner.extend_from_slice(&buf[..n]); }
        while inner.first().is_some_and(|b| b.is_ascii_uppercase()) && !inner.windows(4).any(|w| w == b"\r\n\r\n") && inner.len() < 64 * 1024 {
            let n = s.read(&mut buf).await?; if n == 0 { break }
            inner.extend_from_slice(&buf[..n]);
        }
        // TLS (https) or anything not HTTP passes as it is
        let http = inner.first().is_some_and(|b| b.is_ascii_uppercase()) && inner.windows(4).any(|w| w == b"\r\n\r\n");
        send.write_all(&if http { as_local(&inner, port) } else { inner }).await.map_err(std::io::Error::other)?;
    } else if connect {
        s.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n").await?;
        let end = head.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        if head.len() > end { send.write_all(&head[end..]).await.map_err(std::io::Error::other)?; }
    } else if is_alias(&host) {
        // the other machine's localhost: the dev server sees "localhost", as in its own browser (Vite, Rails, Django
        // refuse hosts they do not know)
        send.write_all(&as_local(&head, port)).await.map_err(std::io::Error::other)?;
    } else {
        send.write_all(&head).await.map_err(std::io::Error::other)?;
    }
    let (mut sr, mut sw) = s.into_split();
    let up = async { let _ = tokio::io::copy(&mut sr, &mut send).await; let _ = send.finish(); };
    let down = async { let _ = tokio::io::copy(&mut recv, &mut sw).await; let _ = sw.shutdown().await; };
    tokio::join!(up, down);
    Ok(())
}

#[cfg(test)]
mod local_tests {
    #[test]
    fn a_dev_server_sees_localhost_as_from_its_own_browser() {
        let req = b"GET http://localhost.tern:5173/src/main.ts?t=1 HTTP/1.1\r\nHost: localhost.tern:5173\r\nOrigin: http://localhost.tern:5173\r\nReferer: http://localhost.tern:5173/\r\nProxy-Connection: keep-alive\r\nAccept: */*\r\n\r\n";
        let out = String::from_utf8(super::as_local(req, 5173)).unwrap();
        assert!(out.starts_with("GET /src/main.ts?t=1 HTTP/1.1\r\n"), "{out}");
        assert!(out.contains("Host: localhost:5173\r\n") && out.contains("Origin: http://localhost:5173\r\n") && out.contains("Referer: http://localhost:5173/\r\n"), "{out}");
        assert!(!out.contains("localhost.tern") && !out.to_lowercase().contains("proxy-connection") && out.contains("Connection: close\r\n") && out.ends_with("\r\n\r\n"), "{out}");
        // a body that came with the head stays; a live-reload socket keeps its Upgrade
        let post = b"POST http://localhost.tern:3000/api HTTP/1.1\r\nHost: localhost.tern:3000\r\nContent-Length: 2\r\n\r\nhi";
        assert!(String::from_utf8(super::as_local(post, 3000)).unwrap().ends_with("\r\n\r\nhi"));
        let ws = b"GET http://localhost.tern:5173/ HTTP/1.1\r\nHost: localhost.tern:5173\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n";
        let w = String::from_utf8(super::as_local(ws, 5173)).unwrap();
        assert!(w.contains("Connection: Upgrade") && !w.contains("Connection: close"), "{w}");
    }

    // ---- added by the 0.6.2 review ----
    /// Headers in any case, a request for the root with no path, and headers that only mention the stand-in name in
    /// passing stay as they are.
    #[test]
    fn headers_in_any_case_and_a_url_without_a_path() {
        let req = b"GET http://LOCALHOST.TERN:8000 HTTP/1.1\r\nhost: LOCALHOST.TERN:8000\r\nCONNECTION: keep-alive\r\nCookie: a=b\r\nX-Note: seen at http://localhost.tern:8000\r\n\r\n";
        let out = String::from_utf8(super::as_local(req, 8000)).unwrap();
        assert!(out.starts_with("GET / HTTP/1.1\r\n"), "{out}");
        assert!(out.contains("Host: localhost:8000\r\n") && out.contains("Cookie: a=b\r\n") && out.contains("X-Note: seen at http://localhost.tern:8000\r\n"), "{out}");
        assert_eq!(out.to_lowercase().matches("connection:").count(), 1, "{out}");
        assert_eq!(out.lines().filter(|l| l.to_lowercase().starts_with("host:")).count(), 1, "{out}");
    }
    /// REVIEW 0.6.2, bug: the path is taken with `split("://").nth(1)`, which stops at the next "://": an address
    /// inside the query (a sign-in redirect, an image proxy: `?next=http://…`) is cut off.
    #[test]
    fn an_address_inside_the_query_stays_whole() {
        let req = b"GET http://localhost.tern:3000/login?next=http://localhost.tern:3000/admin/users HTTP/1.1\r\nHost: localhost.tern:3000\r\n\r\n";
        let out = String::from_utf8(super::as_local(req, 3000)).unwrap();
        assert!(out.starts_with("GET /login?next=http://localhost.tern:3000/admin/users HTTP/1.1\r\n") || out.starts_with("GET /login?next=http://localhost:3000/admin/users HTTP/1.1\r\n"), "{out}");
    }
}
