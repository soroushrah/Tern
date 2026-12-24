//! (0.9.8) HTTPS requests made by Tern itself, without the curl program (a minimal Linux server has none): GitHub's API,
//! Claude's `tern_http`, automations' HTTP steps, downloads. Certificates are checked against the system's own trust
//! store (rustls-platform-verifier: the Keychain on macOS, the system's CA files on Linux), so a company's certificate
//! the system trusts works as it did with curl. Each request runs on a thread of its own with its own small runtime, so
//! it can be called from anywhere (a plain thread or inside an async task).
use std::time::Duration;

/// An answer: its status, headers (names in lower case) and body.
#[derive(Clone, Debug, Default)]
pub struct Reply { pub status: u16, pub headers: Vec<(String, String)>, pub body: Vec<u8> }
impl Reply {
    pub fn text(&self) -> String { String::from_utf8_lossy(&self.body).to_string() }
    pub fn header(&self, name: &str) -> Option<&str> { self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str()) }
}
/// A request: method, URL, headers ("Name: value"), body, and the most it may take (connecting: at most 15 s of it).
#[derive(Clone, Debug, Default)]
pub struct Req { pub method: String, pub url: String, pub headers: Vec<String>, pub body: Option<Vec<u8>>, pub limit_s: u64,
    /// follow redirects (a download); off: a 3xx is the answer
    pub follow: bool }

/// Tests answer requests themselves (no network, no program started): the stand-in answers the URLs it knows (None:
/// not one of its own, so a test running meanwhile with its own local server still reaches it).
#[cfg(test)]
pub static TEST: std::sync::Mutex<Option<Box<dyn Fn(&Req) -> Option<Result<Reply, String>> + Send>>> = std::sync::Mutex::new(None);

fn client(r: &Req) -> Result<reqwest::Client, String> {
    use rustls_platform_verifier::BuilderVerifierExt;
    let tls = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(rustls::crypto::ring::default_provider())).with_safe_default_protocol_versions().map_err(|e| e.to_string())?
        .with_platform_verifier().map_err(|e| e.to_string())?.with_no_client_auth();
    reqwest::Client::builder().tls_backend_preconfigured(tls).connect_timeout(Duration::from_secs(15)).timeout(Duration::from_secs(r.limit_s.max(5)))
        .redirect(if r.follow { reqwest::redirect::Policy::limited(10) } else { reqwest::redirect::Policy::none() })
        .user_agent("Tern").build().map_err(|e| e.to_string())
}
/// Send it; `progress` hears (bytes so far, size when known) while the body arrives.
pub fn send_with(r: Req, mut progress: impl FnMut(u64, Option<u64>) + Send + 'static) -> Result<Reply, String> {
    if let Some(p) = r.url.strip_prefix("file://") { return std::fs::read(p).map(|body| Reply { status: 200, body, ..Default::default() }).map_err(|e| format!("{p}: {e}")) }
    #[cfg(test)] { if let Some(a) = TEST.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|f| f(&r)) { return a } }
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
        rt.block_on(async move {
            let c = client(&r)?;
            let m = reqwest::Method::from_bytes(r.method.as_bytes()).map_err(|_| format!("\"{}\" is not an HTTP method", r.method))?;
            let mut b = c.request(m, &r.url);
            for h in &r.headers { if let Some((k, v)) = h.split_once(':') { b = b.header(k.trim(), v.trim()); } }
            if let Some(body) = r.body { b = b.body(body); }
            let mut resp = b.send().await.map_err(|e| plain(&e))?;
            let status = resp.status().as_u16();
            let headers: Vec<(String, String)> = resp.headers().iter().map(|(k, v)| (k.as_str().to_lowercase(), v.to_str().unwrap_or("").to_string())).collect();
            let size = resp.content_length();
            let mut body = Vec::new();
            // read to the end: an answer cut off on its way is an error, never a short "200"
            while let Some(chunk) = resp.chunk().await.map_err(|e| format!("The answer did not arrive whole: {}", plain(&e)))? { body.extend_from_slice(&chunk); progress(body.len() as u64, size); }
            Ok(Reply { status, headers, body })
        })
    }).join().map_err(|_| "The request stopped unexpectedly".to_string())?
}
pub fn send(r: Req) -> Result<Reply, String> { send_with(r, |_, _| {}) }
/// Download `url` (redirects followed) into `dest`, piece by piece (never whole in memory: a language helper can be
/// hundreds of MB). It gives up only when nothing arrives for a minute, or when `cancel` is set; a failed or cancelled
/// download leaves no file.
/// (0.18.2) Whatever Tern puts on a machine comes through here, with the person's yes to it (core/installs.rs).
pub fn download(permit: &super::installs::Permit, url: &str, dest: &std::path::Path, cancel: Option<&std::sync::atomic::AtomicBool>) -> Result<(), String> { download_with(permit, url, dest, cancel, &|_, _| {}) }
/// (0.15.0) The same, telling `progress` (bytes so far, size when known) about every quarter second, on the caller's
/// own thread.
pub fn download_with(_permit: &super::installs::Permit, url: &str, dest: &std::path::Path, cancel: Option<&std::sync::atomic::AtomicBool>, progress: &dyn Fn(u64, Option<u64>)) -> Result<(), String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    // a local file (as curl took them: a mirror on disk, tests)
    if let Some(p) = url.strip_prefix("file://") { return std::fs::copy(p, dest).map(|_| ()).map_err(|e| format!("{p}: {e}")) }
    #[cfg(test)] { if let Some(r) = TEST.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|f| f(&Req { method: "GET".into(), url: url.into(), follow: true, ..Default::default() })) { let r = r?; if !(200..300).contains(&r.status) { return Err(format!("the server answered {}", r.status)) } return std::fs::write(dest, &r.body).map_err(|e| e.to_string()) } }
    let (u, d) = (url.to_string(), dest.to_path_buf());
    // bytes so far and the size (u64::MAX: not said), read by the caller's thread while the download runs
    let (got, size) = (AtomicU64::new(0), AtomicU64::new(u64::MAX));
    // on a thread of its own (with its own runtime), borrowing `cancel`
    let res = std::thread::scope(|sc| {
        let h = sc.spawn(|| -> Result<(), String> {
            use std::io::Write;
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
            rt.block_on(async {
                let c = client(&Req { limit_s: 6 * 3600, follow: true, ..Default::default() })?;
                let mut resp = c.get(&u).send().await.map_err(|e| plain(&e))?;
                if !resp.status().is_success() { return Err(format!("the server answered {}", resp.status().as_u16())) }
                if let Some(n) = resp.content_length() { size.store(n, Ordering::Relaxed); }
                let mut f = std::fs::File::create(&d).map_err(|e| e.to_string())?;
                loop {
                    if cancel.is_some_and(|c| c.load(Ordering::SeqCst)) { return Err("cancelled".into()) }
                    match tokio::time::timeout(Duration::from_secs(60), resp.chunk()).await {
                        Err(_) => return Err("nothing arrived for a minute".into()),
                        Ok(Err(e)) => return Err(format!("the download stopped: {}", plain(&e))),
                        Ok(Ok(None)) => break,
                        Ok(Ok(Some(b))) => { f.write_all(&b).map_err(|e| e.to_string())?; got.fetch_add(b.len() as u64, Ordering::Relaxed); }
                    }
                }
                f.flush().map_err(|e| e.to_string())
            })
        });
        while !h.is_finished() {
            let n = size.load(Ordering::Relaxed);
            progress(got.load(Ordering::Relaxed), (n != u64::MAX).then_some(n));
            std::thread::sleep(Duration::from_millis(250));
        }
        h.join()
    }).map_err(|_| "The download stopped unexpectedly".to_string())?;
    if res.is_err() { let _ = std::fs::remove_file(dest); }
    res
}
/// (0.15.0) A file's SHA-256 as hex, read in pieces (a download can be hundreds of MB); stops when cancelled.
pub fn sha256_file(f: &std::path::Path, cancel: &std::sync::atomic::AtomicBool) -> Result<String, String> {
    use sha2::Digest;
    let mut file = std::fs::File::open(f).map_err(|e| e.to_string())?;
    let mut h = sha2::Sha256::new(); let mut buf = vec![0u8; 1 << 20];
    loop {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) { return Err("Cancelled".into()) }
        let n = std::io::Read::read(&mut file, &mut buf).map_err(|e| e.to_string())?;
        if n == 0 { break }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}
/// (0.15.0) A release file Tern downloads (a language helper, a debugger, DuckDB's engine): fetched into `dest` (tried
/// 3 times), its steps said ("Downloading DuckDB… 12 of 26 MB", "Checking DuckDB…"), and checked against the SHA-256
/// written in Tern's code. A file that does not match is deleted, never kept; a failed or cancelled download leaves
/// nothing.
pub fn download_checked(permit: &super::installs::Permit, label: &str, url: &str, sha256: &str, dest: &std::path::Path, cancel: &std::sync::atomic::AtomicBool, step: &dyn Fn(&str)) -> Result<(), String> {
    let _ = std::fs::remove_file(dest);
    let mb = |n: u64| format!("{}", (n + 500_000) / 1_000_000);
    let said = |got: u64, size: Option<u64>| step(&match size { Some(s) if s > 0 => format!("Downloading {label}… {} of {} MB", mb(got), mb(s)), _ if got > 0 => format!("Downloading {label}… {} MB", mb(got)), _ => format!("Downloading {label}…") });
    let mut got = Err(String::new());
    for i in 0..3 {
        if i > 0 { std::thread::sleep(Duration::from_secs(2)); }
        said(0, None);
        got = download_with(permit, url, dest, Some(cancel), &said).map_err(|e| format!("Could not download {label}: {e}"));
        if got.is_ok() || cancel.load(std::sync::atomic::Ordering::SeqCst) { break }
    }
    if let Err(e) = got { let _ = std::fs::remove_file(dest); return Err(e) }
    step(&format!("Checking {label}…"));
    match sha256_file(dest, cancel) {
        Ok(sum) if sum.eq_ignore_ascii_case(sha256) => Ok(()),
        Ok(_) => { let _ = std::fs::remove_file(dest); Err(format!("The download of {label} did not match its checksum: not installed (try again later)")) }
        Err(e) => { let _ = std::fs::remove_file(dest); Err(e) }
    }
}
/// A GET with the default limit (60 s), following redirects.
pub fn get(url: &str, headers: &[String]) -> Result<Reply, String> { send(Req { method: "GET".into(), url: url.into(), headers: headers.to_vec(), limit_s: 60, follow: true, ..Default::default() }) }
/// An error in plain words, with its cause (a name that does not resolve, a refused connection, a time-out…).
fn plain(e: &reqwest::Error) -> String {
    let mut s = e.to_string(); let mut src = std::error::Error::source(e);
    while let Some(x) = src { let t = x.to_string(); if !s.contains(&t) { s.push_str(": "); s.push_str(&t); } src = x.source(); }
    if e.is_timeout() { format!("no answer in time ({s})") } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    /// A one-request HTTP server on 127.0.0.1: what it got (the head), then its answer.
    fn serve(answer: &'static [u8]) -> (String, std::thread::JoinHandle<String>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); let url = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        let h = std::thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap(); let mut got = Vec::new(); let mut b = [0u8; 4096];
            // the whole request (head and its body) before answering
            loop { let n = c.read(&mut b).unwrap(); got.extend_from_slice(&b[..n]); let t = String::from_utf8_lossy(&got).to_string();
                if let Some(i) = t.find("\r\n\r\n") { let len = t.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0); if got.len() >= i + 4 + len { break } } if n == 0 { break } }
            c.write_all(answer).unwrap(); String::from_utf8_lossy(&got).to_string()
        });
        (url, h)
    }
    #[test]
    fn a_request_goes_out_with_its_headers_and_body_and_the_answer_comes_back() {
        let (url, h) = serve(b"HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}");
        let r = send(Req { method: "POST".into(), url: format!("{url}/repos/o/r/pulls"), headers: vec!["Authorization: Bearer t0k".into(), "Accept: application/json".into()], body: Some(b"{\"title\":\"x\"}".to_vec()), limit_s: 20, follow: false }).unwrap();
        let got = h.join().unwrap();
        assert_eq!((r.status, r.text().as_str(), r.header("content-type")), (201, "{\"ok\":true}", Some("application/json")));
        assert!(got.starts_with("POST /repos/o/r/pulls HTTP/1.1") && got.to_lowercase().contains("authorization: bearer t0k") && got.ends_with("{\"title\":\"x\"}"), "{got}");
    }
    #[test]
    fn an_answer_cut_off_is_an_error_not_a_short_success() {
        let (url, h) = serve(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nonly part");
        let r = get(&url, &[]); let _ = h.join();
        assert!(r.as_ref().is_err_and(|e| e.contains("did not arrive whole")), "{r:?}");
    }
    #[test]
    fn a_redirect_is_followed_only_when_asked() {
        let (url, h) = serve(b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:9/elsewhere\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        let r = send(Req { method: "GET".into(), url, limit_s: 10, ..Default::default() }).unwrap(); let _ = h.join();
        assert_eq!((r.status, r.header("location")), (302, Some("http://127.0.0.1:9/elsewhere")));
    }
    /// A real HTTPS request (network): the system's trust store checks GitHub's certificate. `cargo test -- --ignored live_https`.
    #[test]
    #[ignore]
    fn live_https_with_the_systems_trust_store() {
        let r = get("https://api.github.com/zen", &["Accept: application/vnd.github+json".into()]).unwrap();
        assert_eq!(r.status, 200, "{}", r.text());
        assert!(get("https://self-signed.badssl.com/", &[]).is_err(), "a certificate the system does not trust is refused");
    }
    #[test]
    fn a_name_that_does_not_exist_says_so() {
        let r = get("https://tern-no-such-host.invalid/x", &[]);
        assert!(r.is_err(), "{r:?}");
    }
}
