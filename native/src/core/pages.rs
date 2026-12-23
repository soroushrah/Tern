//! (0.18.0) "Open in Tern" for an HTML file: the machine that has the file serves it on its own loopback address, so its
//! styles, scripts and pictures load as from a web server, and a page on another machine loads through Tern's link like
//! any of its localhost pages (core/remote/socks.rs). One small server per Tern, started at the first page. Every folder
//! served has a random name in the address; only files under it are given, never hidden ones (`.env`, `.git`).
use serde_json::json;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

struct Served { port: u16, /** the random name → the folder */ dirs: HashMap<String, PathBuf> }
static SERVED: Mutex<Option<Served>> = Mutex::new(None);
/// Connections answered at once; more are closed (a page asks for a few at a time).
const MAX: usize = 64;

/// The address of a file here: under its project when it is in it (so `../css/x.css` loads), else under its own folder.
pub fn address_here(path: &str, root: &str) -> Result<String, String> {
    let file = std::fs::canonicalize(path).map_err(|_| "The file is not there any more".to_string())?;
    if !file.is_file() { return Err("Not a file".into()) }
    let dir = std::fs::canonicalize(root).ok().filter(|r| !root.is_empty() && r.parent().is_some() && file.starts_with(r)).or_else(|| file.parent().map(Path::to_path_buf)).ok_or("Not a file")?;
    let rel = file.strip_prefix(&dir).map_err(|e| e.to_string())?.to_string_lossy().to_string();
    // (a page in a hidden folder: that folder is served, its own hidden files are not)
    let (dir, rel) = if hidden(&rel) { (file.parent().map(Path::to_path_buf).ok_or("Not a file")?, file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()) } else { (dir, rel) };
    let mut g = SERVED.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() { let l = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?; let port = l.local_addr().map_err(|e| e.to_string())?.port(); std::thread::spawn(move || accept(l)); *g = Some(Served { port, dirs: HashMap::new() }); }
    let s = g.as_mut().ok_or("no server")?;
    let name = match s.dirs.iter().find(|(_, d)| **d == dir) { Some((n, _)) => n.clone(), None => { let n = hex::encode(rand::random::<[u8; 16]>()); s.dirs.insert(n.clone(), dir); n } };
    Ok(format!("http://localhost:{}/{name}/{}", s.port, super::opener::percent_encode(&rel)))
}
pub fn host_call(a: &serde_json::Value) -> Result<serde_json::Value, String> { Ok(json!(address_here(a["path"].as_str().unwrap_or(""), a["root"].as_str().unwrap_or(""))?)) }
/// The same for a file here or on another machine (its own loopback address). Waits: not for the window's thread.
pub fn address(path: &str, root: &str) -> Result<String, String> {
    if super::remote::is_remote(path) { return super::remote::call_as(path, "page_address", json!({ "path": path, "root": root })) }
    address_here(path, root)
}
fn hidden(rel: &str) -> bool { rel.split('/').any(|c| c.starts_with('.') && c != ".well-known") }

fn accept(l: TcpListener) {
    static NOW: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    use std::sync::atomic::Ordering::SeqCst;
    for c in l.incoming().flatten() {
        if NOW.fetch_add(1, SeqCst) >= MAX { NOW.fetch_sub(1, SeqCst); continue }
        std::thread::spawn(move || { let _ = answer(c); NOW.fetch_sub(1, SeqCst); });
    }
}
fn say(c: &mut TcpStream, status: &str) -> std::io::Result<()> { write!(c, "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{status}", status.len()) }
/// One request on one connection.
fn answer(mut c: TcpStream) -> std::io::Result<()> {
    c.set_read_timeout(Some(Duration::from_secs(10)))?; c.set_write_timeout(Some(Duration::from_secs(60)))?;
    let mut r = BufReader::new(c.try_clone()?.take(32 << 10));
    let mut first = String::new(); r.read_line(&mut first)?;
    let mut range = None; let mut host = String::new();
    loop { let mut l = String::new(); if r.read_line(&mut l)? == 0 || l.trim().is_empty() { break } if let Some((k, v)) = l.split_once(':') { match k.trim().to_ascii_lowercase().as_str() { "range" => range = Some(v.trim().to_string()), "host" => host = v.trim().to_string(), _ => {} } } }
    let mut w = first.split_whitespace(); let (method, target) = (w.next().unwrap_or(""), w.next().unwrap_or(""));
    if method != "GET" && method != "HEAD" { return say(&mut c, "405 Method Not Allowed") }
    // (only as this machine's own address: never under a name some site points here)
    if !super::opener::is_loopback(&host) { return say(&mut c, "403 Forbidden") }
    let Some(mut file) = file_of(target) else { return say(&mut c, "404 Not Found") };
    if file.is_dir() {
        // a folder's page needs the "/" for its own links
        if !target.split(['?', '#']).next().unwrap_or("").ends_with('/') { return write!(c, "HTTP/1.1 301 Moved Permanently\r\nLocation: {}/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", target.split(['?', '#']).next().unwrap_or("")) }
        file = file.join("index.html");
    }
    let Ok(mut f) = std::fs::File::open(&file) else { return say(&mut c, "404 Not Found") };
    let size = f.metadata()?.len();
    // (a video asks for parts)
    let part = range.as_deref().and_then(|r| part_of(r, size));
    let (from, len) = part.unwrap_or((0, size));
    let status = if part.is_some() { format!("206 Partial Content\r\nContent-Range: bytes {from}-{}/{size}", from + len - 1) } else { "200 OK".into() };
    write!(c, "HTTP/1.1 {status}\r\nContent-Type: {}\r\nContent-Length: {len}\r\nAccept-Ranges: bytes\r\nCache-Control: no-store\r\nReferrer-Policy: same-origin\r\nConnection: close\r\n\r\n", mime(&file))?;
    if method == "HEAD" { return Ok(()) }
    f.seek(SeekFrom::Start(from))?; std::io::copy(&mut f.take(len), &mut c)?; c.flush()
}
fn part_of(r: &str, size: u64) -> Option<(u64, u64)> {
    let (a, b) = r.strip_prefix("bytes=")?.split_once('-')?; if b.contains(',') || size == 0 { return None }
    let (from, to) = if a.is_empty() { (size.saturating_sub(b.parse().ok()?), size - 1) } else { (a.parse().ok()?, if b.is_empty() { size - 1 } else { b.parse::<u64>().ok()?.min(size - 1) }) };
    (from <= to).then(|| (from, to - from + 1))
}
/// The file a request names, if it is really under the folder served (links followed).
fn file_of(target: &str) -> Option<PathBuf> {
    let p = super::opener::percent_decode(target.split(['?', '#']).next()?);
    let (name, rel) = p.strip_prefix('/')?.split_once('/')?;
    let dir = SERVED.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.dirs.get(name)?.clone();
    if rel.contains('\0') || hidden(rel) { return None }
    let f = std::fs::canonicalize(dir.join(rel.trim_start_matches('/'))).ok()?;
    let real = f.strip_prefix(&dir).ok()?; if hidden(&real.to_string_lossy()) { return None }
    Some(f)
}
fn mime(p: &Path) -> &'static str {
    match p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default().as_str() {
        "html" | "htm" => "text/html; charset=utf-8", "css" => "text/css; charset=utf-8", "js" | "mjs" | "cjs" => "text/javascript; charset=utf-8", "json" | "map" => "application/json; charset=utf-8", "xml" => "text/xml; charset=utf-8",
        "txt" | "md" | "csv" | "log" => "text/plain; charset=utf-8", "svg" => "image/svg+xml", "png" => "image/png", "jpg" | "jpeg" => "image/jpeg", "gif" => "image/gif", "webp" => "image/webp", "avif" => "image/avif", "ico" => "image/x-icon", "bmp" => "image/bmp",
        "woff" => "font/woff", "woff2" => "font/woff2", "ttf" => "font/ttf", "otf" => "font/otf", "mp4" | "m4v" => "video/mp4", "webm" => "video/webm", "mov" => "video/quicktime", "mp3" => "audio/mpeg", "m4a" => "audio/mp4", "wav" => "audio/wav", "ogg" => "audio/ogg",
        "wasm" => "application/wasm", "pdf" => "application/pdf", _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn get(url: &str, head: &str) -> (String, String) {
        let rest = url.strip_prefix("http://localhost:").unwrap(); let (port, path) = rest.split_once('/').unwrap();
        let mut s = TcpStream::connect(("127.0.0.1", port.parse::<u16>().unwrap())).unwrap();
        let host = if head.contains("Host:") { String::new() } else { format!("Host: localhost:{port}\r\n") };
        write!(s, "GET /{path} HTTP/1.1\r\n{host}{head}\r\n").unwrap(); let mut b = String::new(); s.read_to_string(&mut b).unwrap();
        let (h, t) = b.split_once("\r\n\r\n").unwrap(); (h.to_string(), t.to_string())
    }
    #[test]
    fn a_page_and_what_it_uses_load_and_nothing_else() {
        let d = std::env::temp_dir().join(format!("tern-pages-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        for (f, t) in [("proj/site/my page.html", "<p>hi"), ("proj/css/a.css", "p{}"), ("proj/.env", "SECRET"), ("proj/.git/config", "SECRET"), ("proj/site/index.html", "index"), ("outside.txt", "SECRET")] { let p = d.join(f); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, t).unwrap(); }
        std::os::unix::fs::symlink(d.join("outside.txt"), d.join("proj/link.txt")).unwrap(); std::os::unix::fs::symlink(d.join("proj/.env"), d.join("proj/env.txt")).unwrap();
        let root = d.join("proj").to_string_lossy().to_string();
        let url = address_here(&format!("{root}/site/my page.html"), &root).unwrap();
        assert!(url.ends_with("/site/my%20page.html"), "{url}");
        let (h, t) = get(&url, ""); assert!(h.starts_with("HTTP/1.1 200") && h.contains("text/html"), "{h}"); assert_eq!(t, "<p>hi");
        let top = url.strip_suffix("site/my%20page.html").unwrap().to_string();
        let (h, t) = get(&format!("{top}css/a.css?v=1"), ""); assert!(h.contains("text/css")); assert_eq!(t, "p{}");
        let (h, t) = get(&format!("{top}css/a.css"), "Range: bytes=1-\r\n"); assert!(h.starts_with("HTTP/1.1 206") && h.contains("bytes 1-2/3"), "{h}"); assert_eq!(t, "{}");
        assert_eq!(get(&format!("{top}site/"), "").1, "index"); assert!(get(&format!("{top}site"), "").0.contains("301"));
        for no in [".env", ".git/config", "../outside.txt", "%2e%2e/outside.txt", "link.txt", "env.txt", "css/%2e%2e/%2eenv", "nope"] { let (h, t) = get(&format!("{top}{no}"), ""); assert!(h.starts_with("HTTP/1.1 404") && !t.contains("SECRET"), "{no}: {h}"); }
        let port = url.split(':').nth(2).unwrap().split('/').next().unwrap();
        assert!(get(&format!("http://localhost:{port}/{}/site/index.html", "0".repeat(32)), "").0.contains("404"), "a folder's random name is needed");
        assert!(get(&url, "Host: evil.example\r\n").0.contains("403"), "only as this machine's own address");
        // the same folder keeps its address; a file outside the project: only its own folder
        assert_eq!(address_here(&format!("{root}/site/my page.html"), &root).unwrap(), url);
        std::fs::write(d.join("lone.html"), "x").unwrap(); let lone = address_here(&d.join("lone.html").to_string_lossy(), &root).unwrap(); assert_eq!(get(&lone, "").1, "x");
        assert!(address_here(&format!("{root}/gone.html"), &root).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
