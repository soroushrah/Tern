//! (0.15.0) DuckDB's engine, downloaded once the person says yes to it (core/installs.rs) on this machine (bundling it would
//! add about 60 MB per architecture to the app, and building it a C++ compile): DuckDB's official shared library for
//! this OS and architecture, from DuckDB's GitHub release, checked against the SHA-256 written below, kept in
//! `~/.tern/duckdb/<version>/` and loaded at run time through DuckDB's C API (as Tern downloads Oracle's Instant Client). Once there it works offline. A Tern Server downloads its own (Linux).
//! The download is unpacked beside its folder and put in place only when complete; a wrong checksum is never kept.
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use crate::core::installs::{remove_folder, Permit};

/// The DuckDB release Tern uses: one version, pinned with its files' checksums. To move to a newer one, take each
/// file's `digest` from GitHub's API (`gh api repos/duckdb/duckdb/releases/tags/v<version>`), and run the tests with
/// TERN_DUCKDB_LIB pointing at the new library.
pub const VERSION: &str = "2.0.1";
/// One release file: for which system (as lsp_recipes::system names it), where, its SHA-256, the library inside.
#[derive(Clone, Copy, Debug)]
pub struct Asset { pub os: &'static str, pub arch: &'static str, pub url: &'static str, pub sha256: &'static str, pub lib: &'static str }
/// DuckDB 2.0.1's `duckdb-shared-libs-*.tar.gz` (released 2026-11-20). The checksums are the `digest` fields of the
/// release's assets in GitHub's API (api.github.com/repos/duckdb/duckdb/releases/tags/v2.0.1), checked again
/// against the files downloaded on 2026-12-21. The macOS libraries are also signed by DuckDB (Stichting DuckDB
/// Foundation, 7NCTQWA3HA); the checksum is what Tern checks, the same way on Linux.
pub const ASSETS: &[Asset] = &[
    Asset { os: "macos", arch: "aarch64", url: "https://github.com/duckdb/duckdb/releases/download/v2.0.1/duckdb-shared-libs-osx-arm64.tar.gz", sha256: "d71e4800350f1135bc3f80a2e5cbcc01e199ca03759edf5a376db308b514b341", lib: "libduckdb.dylib" },
    Asset { os: "macos", arch: "x86_64", url: "https://github.com/duckdb/duckdb/releases/download/v2.0.1/duckdb-shared-libs-osx-amd64.tar.gz", sha256: "e12f174ef01575590ec6e27a5d475308680a9e15292691623d9848c0fc5a9ba8", lib: "libduckdb.dylib" },
    Asset { os: "linux", arch: "x86_64", url: "https://github.com/duckdb/duckdb/releases/download/v2.0.1/duckdb-shared-libs-linux-amd64.tar.gz", sha256: "e25502612fed533a243b61f23a2a574daad030e7e88906222a5f0ab30d06769e", lib: "libduckdb.so" },
    Asset { os: "linux", arch: "aarch64", url: "https://github.com/duckdb/duckdb/releases/download/v2.0.1/duckdb-shared-libs-linux-arm64.tar.gz", sha256: "811e8b4d0226f5e531f583aadc798070ffb33b350e3823be563a2ebeb2c68593", lib: "libduckdb.so" },
];
/// The file in an install folder that says it is complete (its content: where it came from).
const COMPLETE: &str = ".tern-complete";

/// This system's release file.
fn asset() -> Result<&'static Asset, String> {
    let (os, arch) = crate::core::lsp_recipes::system();
    ASSETS.iter().find(|a| a.os == os && a.arch == arch).ok_or_else(|| format!("DuckDB has no release for this system ({os} {arch})"))
}
/// Where the pinned version lives: `~/.tern/duckdb/<version>/`.
fn home_dir() -> PathBuf { PathBuf::from(crate::core::lsp_recipes::home()).join(".tern/duckdb").join(VERSION) }
/// The library to load: TERN_DUCKDB_LIB when set (a DuckDB library of your own, or the tests'), else Tern's copy.
fn lib_path() -> Result<PathBuf, String> {
    if let Some(p) = std::env::var_os("TERN_DUCKDB_LIB").filter(|p| !p.is_empty()) { return Ok(PathBuf::from(p)) }
    let a = asset()?;
    // (0.18.2) an older version stays in use until the person says yes to the new one
    Ok(if complete_in(&home_dir(), a) { home_dir() } else { older().unwrap_or_else(home_dir) }.join(a.lib))
}
/// DuckDB's engine is here, complete (or loaded already).
pub fn installed() -> bool {
    if LIB.lock().unwrap().is_some() { return true }
    std::env::var_os("TERN_DUCKDB_LIB").is_some_and(|p| Path::new(&p).is_file()) || downloaded()
}
/// Tern's own copy is here: the version it wants, or an older one.
pub fn downloaded() -> bool { asset().is_ok_and(|a| complete_in(&home_dir(), a)) || older().is_some() }
/// The newest older version Tern downloaded that is still here, whole.
fn older() -> Option<PathBuf> { older_in(home_dir().parent()?, asset().ok()?) }
fn older_in(all: &Path, a: &Asset) -> Option<PathBuf> {
    let num = |p: &Path| -> Vec<u32> { p.file_name().unwrap_or_default().to_string_lossy().split('.').filter_map(|x| x.parse().ok()).collect() };
    std::fs::read_dir(all).ok()?.flatten().map(|e| e.path()).filter(|p| num(p).len() == 3 && complete_in(p, a)).max_by_key(|p| num(p))
}
/// The version that is used here.
pub fn version_here() -> Option<String> { let a = asset().ok()?; if complete_in(&home_dir(), a) { return Some(VERSION.into()) } Some(older()?.file_name()?.to_string_lossy().into_owned()) }
/// Tern's copies off this machine (one a connection has loaded goes on until Tern ends).
pub fn remove() -> Result<(), String> { remove_folder(home_dir().parent().ok_or("no folder for DuckDB")?) }
fn complete_in(dir: &Path, a: &Asset) -> bool { dir.join(COMPLETE).is_file() && dir.join(a.lib).is_file() }

/// Download, check and unpack DuckDB's engine for this system into `~/.tern/duckdb/<version>/`.
pub fn install(permit: &Permit, cancel: &std::sync::atomic::AtomicBool, step: &dyn Fn(&str)) -> Result<(), String> {
    install_into(permit, &home_dir(), asset()?, cancel, step)
}
/// The same into `dir`, from `a`: the archive is fetched and checked beside `dir`, its library unpacked into a new
/// folder beside it, marked complete, and only then put in place of `dir`; anything that fails leaves nothing behind
/// (and an install already there as it was).
pub(crate) fn install_into(permit: &Permit, dir: &Path, a: &Asset, cancel: &std::sync::atomic::AtomicBool, step: &dyn Fn(&str)) -> Result<(), String> {
    let parent = dir.parent().ok_or("no folder for DuckDB")?;
    std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let name = dir.file_name().unwrap_or_default().to_string_lossy().to_string();
    let tmp = parent.join(format!(".{name}-download"));
    crate::core::http::download_checked(permit, "DuckDB", a.url, a.sha256, &tmp, cancel, step)?;
    step("Unpacking DuckDB…");
    let new = parent.join(format!(".{name}-new"));
    let res = unpack(&tmp, a, &new, cancel);
    let _ = std::fs::remove_file(&tmp);
    if let Err(e) = res { let _ = std::fs::remove_dir_all(&new); return Err(e) }
    crate::core::lsp_recipes::put_in_place(&new, dir)
}
/// The library out of the archive (only that file, by its name: nothing else in the archive is written anywhere).
fn unpack(archive: &Path, a: &Asset, new: &Path, cancel: &std::sync::atomic::AtomicBool) -> Result<(), String> {
    let _ = std::fs::remove_dir_all(new);
    std::fs::create_dir_all(new).map_err(|e| format!("{}: {e}", new.display()))?;
    let f = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut t = tar::Archive::new(flate2::read::GzDecoder::new(f));
    let mut found = false;
    for e in t.entries().map_err(|e| format!("The DuckDB download is not a readable archive: {e}"))? {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) { return Err("Cancelled".into()) }
        let mut e = e.map_err(|e| format!("The DuckDB download is not a readable archive: {e}"))?;
        let is_lib = e.header().entry_type().is_file() && e.path().is_ok_and(|p| p.strip_prefix("./").unwrap_or(&p) == Path::new(a.lib));
        if !is_lib { continue }
        let mut out = std::fs::File::create(new.join(a.lib)).map_err(|e| e.to_string())?;
        std::io::copy(&mut e, &mut out).map_err(|e| format!("The DuckDB download is not a readable archive: {e}"))?;
        found = true;
        break
    }
    if !found { return Err(format!("The DuckDB download does not have {} in it: not installed", a.lib)) }
    std::fs::write(new.join(COMPLETE), a.url).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------------------------------- the C API
/// DuckDB's handles (pointers to its own structs).
pub type H = *mut c_void;
/// `duckdb_result` (DuckDB's C API: six words; only DuckDB reads them).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RawResult { _cols: u64, _rows: u64, _changed: u64, _columns: *mut c_void, _error: *mut c_char, _internal: *mut c_void }
impl Default for RawResult { fn default() -> Self { RawResult { _cols: 0, _rows: 0, _changed: 0, _columns: std::ptr::null_mut(), _error: std::ptr::null_mut(), _internal: std::ptr::null_mut() } } }
/// DuckDB's statement types Tern tells apart (`duckdb_statement_type`).
pub const STATEMENT_SELECT: c_int = 1;

/// The functions of DuckDB's C API Tern uses, from the loaded library (kept for the life of the process).
pub struct Api {
    _lib: libloading::Library,
    pub open_ext: unsafe extern "C" fn(*const c_char, *mut H, H, *mut *mut c_char) -> c_int,
    pub create_config: unsafe extern "C" fn(*mut H) -> c_int,
    pub set_config: unsafe extern "C" fn(H, *const c_char, *const c_char) -> c_int,
    pub destroy_config: unsafe extern "C" fn(*mut H),
    pub close: unsafe extern "C" fn(*mut H),
    pub connect: unsafe extern "C" fn(H, *mut H) -> c_int,
    pub disconnect: unsafe extern "C" fn(*mut H),
    pub interrupt: unsafe extern "C" fn(H),
    pub prepare: unsafe extern "C" fn(H, *const c_char, *mut H) -> c_int,
    pub prepare_error: unsafe extern "C" fn(H) -> *const c_char,
    pub statement_type: unsafe extern "C" fn(H) -> c_int,
    pub execute: unsafe extern "C" fn(H, *mut RawResult) -> c_int,
    pub destroy_prepare: unsafe extern "C" fn(*mut H),
    pub column_count: unsafe extern "C" fn(*mut RawResult) -> u64,
    pub column_name: unsafe extern "C" fn(*mut RawResult, u64) -> *const c_char,
    pub column_type: unsafe extern "C" fn(*mut RawResult, u64) -> c_int,
    pub row_count: unsafe extern "C" fn(*mut RawResult) -> u64,
    pub rows_changed: unsafe extern "C" fn(*mut RawResult) -> u64,
    /// what a result is: 3 rows of a query, 1 a count of changed rows, 2 nothing
    pub result_return_type: unsafe extern "C" fn(RawResult) -> c_int,
    // DuckDB's own text of any value (a cast to VARCHAR), on a whole result; marked deprecated since 1.0 and still
    // in 2.0.1: a newer pinned version without it fails here, by name, before anything runs
    pub value_varchar: unsafe extern "C" fn(*mut RawResult, u64, u64) -> *mut c_char,
    pub value_is_null: unsafe extern "C" fn(*mut RawResult, u64, u64) -> bool,
    pub result_error: unsafe extern "C" fn(*mut RawResult) -> *const c_char,
    pub destroy_result: unsafe extern "C" fn(*mut RawResult),
    pub free: unsafe extern "C" fn(*mut c_void),
}
static LIB: Mutex<Option<&'static Api>> = Mutex::new(None);

/// DuckDB's engine, loaded (once per process) from its library; set up first when it is not here.
pub fn api() -> Result<&'static Api, String> {
    if let Some(a) = *LIB.lock().unwrap() { return Ok(a) }
    super::setup::wait(super::config::Engine::Duckdb)?;
    let mut g = LIB.lock().unwrap();
    if let Some(a) = *g { return Ok(a) }
    let a: &'static Api = Box::leak(Box::new(load(&lib_path()?)?));
    *g = Some(a);
    Ok(a)
}
/// Load a DuckDB library and find every function Tern uses.
fn load(p: &Path) -> Result<Api, String> {
    // SAFETY: a DuckDB library (checked against its pinned checksum, or the one TERN_DUCKDB_LIB names); loading it
    // runs only its own initialisers
    let lib = unsafe { libloading::Library::new(p) }.map_err(|e| format!("DuckDB's engine in {} could not be loaded ({e}). Remove that folder to download it again.", p.parent().map(|d| d.display().to_string()).unwrap_or_default()))?;
    macro_rules! f { ($name:literal) => { *unsafe { lib.get(concat!($name, "\0").as_bytes()) }.map_err(|e| format!("DuckDB's engine has no {} ({e})", $name))? } }
    Ok(Api {
        open_ext: f!("duckdb_open_ext"), create_config: f!("duckdb_create_config"), set_config: f!("duckdb_set_config"), destroy_config: f!("duckdb_destroy_config"), close: f!("duckdb_close"), connect: f!("duckdb_connect"), disconnect: f!("duckdb_disconnect"),
        interrupt: f!("duckdb_interrupt"), prepare: f!("duckdb_prepare"),
        prepare_error: f!("duckdb_prepare_error"), statement_type: f!("duckdb_prepared_statement_type"), execute: f!("duckdb_execute_prepared"),
        destroy_prepare: f!("duckdb_destroy_prepare"), column_count: f!("duckdb_column_count"), column_name: f!("duckdb_column_name"),
        column_type: f!("duckdb_column_type"), row_count: f!("duckdb_row_count"), rows_changed: f!("duckdb_rows_changed"), result_return_type: f!("duckdb_result_return_type"),
        value_varchar: f!("duckdb_value_varchar"), value_is_null: f!("duckdb_value_is_null"), result_error: f!("duckdb_result_error"),
        destroy_result: f!("duckdb_destroy_result"), free: f!("duckdb_free"),
        _lib: lib,
    })
}
/// A C string DuckDB owns, as text ("" for none).
pub fn text(p: *const c_char) -> String { if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() } }
/// Text for DuckDB (a NUL inside is refused, not cut).
pub fn c(s: &str) -> Result<CString, String> { CString::new(s).map_err(|_| "The text has a NUL character in it".to_string()) }
/// DuckDB's type ids (`duckdb_type`) as names, lower case.
pub fn type_name(id: c_int) -> &'static str {
    const N: [&str; 37] = ["", "boolean", "tinyint", "smallint", "integer", "bigint", "utinyint", "usmallint", "uinteger", "ubigint", "float", "double", "timestamp", "date",
        "time", "interval", "hugeint", "varchar", "blob", "decimal", "timestamp_s", "timestamp_ms", "timestamp_ns", "enum", "list", "struct", "map", "uuid", "union", "bit",
        "time with time zone", "timestamp with time zone", "uhugeint", "array", "any", "bignum", "null"];
    N.get(id as usize).copied().unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// A local HTTP server answering every request with `body` (cut off after `cut` bytes when set), as many times as
    /// asked.
    fn serve(body: Vec<u8>, cut: Option<usize>, times: usize) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); let url = format!("http://127.0.0.1:{}/duckdb.tar.gz", l.local_addr().unwrap().port());
        std::thread::spawn(move || for _ in 0..times {
            let Ok((mut c, _)) = l.accept() else { return };
            let mut b = [0u8; 4096]; let _ = c.read(&mut b);
            let _ = c.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
            let _ = c.write_all(&body[..cut.unwrap_or(body.len()).min(body.len())]);
        });
        url
    }
    fn targz(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut t = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
        for (n, b) in files { let mut h = tar::Header::new_gnu(); h.set_size(b.len() as u64); h.set_mode(0o644); h.set_cksum(); t.append_data(&mut h, n, *b).unwrap(); }
        t.into_inner().unwrap().finish().unwrap()
    }
    fn sum(b: &[u8]) -> &'static str { use sha2::Digest; Box::leak(hex::encode(sha2::Sha256::digest(b)).into_boxed_str()) }
    fn tmp(tag: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("tern-duckget-{tag}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); d }
    fn leftovers(parent: &Path) -> Vec<String> { std::fs::read_dir(parent).map(|r| r.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.starts_with('.')).collect()).unwrap_or_default() }

    /// Every system Tern runs on has its pinned file, from DuckDB's own GitHub release, with a SHA-256.
    #[test]
    fn duckdb_is_pinned_for_every_system_tern_runs_on() {
        for (os, arch) in [("macos", "aarch64"), ("macos", "x86_64"), ("linux", "x86_64"), ("linux", "aarch64")] {
            let a = ASSETS.iter().find(|a| a.os == os && a.arch == arch).unwrap_or_else(|| panic!("{os} {arch}"));
            assert!(a.url.starts_with(&format!("https://github.com/duckdb/duckdb/releases/download/v{VERSION}/duckdb-shared-libs-")), "{}", a.url);
            assert!(a.sha256.len() == 64 && a.sha256.chars().all(|c| c.is_ascii_hexdigit()), "{}", a.sha256);
            assert_eq!(a.lib, if os == "macos" { "libduckdb.dylib" } else { "libduckdb.so" });
        }
        assert!(asset().is_ok(), "this system has one");
        assert_eq!(type_name(12), "timestamp"); assert_eq!(type_name(17), "varchar"); assert_eq!(type_name(31), "timestamp with time zone"); assert_eq!(type_name(99), "");
    }

    /// A good download is checked and put in place whole; a wrong checksum is refused and nothing is kept; a download
    /// cut off on its way leaves nothing half-installed (and an install already there as it was).
    #[test]
    fn duckdbs_download_is_checked_and_installed_whole() {
        let d = tmp("dl"); let dir = d.join("duckdb").join(VERSION);
        let no = std::sync::atomic::AtomicBool::new(false);
        let good = targz(&[("libduckdb.so", b"\x7fELF not really"), ("duckdb.h", b"/* header */")]);
        let a = Asset { os: "", arch: "", url: Box::leak(serve(good.clone(), None, 1).into_boxed_str()), sha256: sum(&good), lib: "libduckdb.so" };
        let steps = std::sync::Mutex::new(Vec::<String>::new());
        install_into(&Permit::test(), &dir, &a, &no, &|s| steps.lock().unwrap().push(s.to_string())).unwrap();
        assert!(complete_in(&dir, &a), "the library and its completion mark");
        assert_eq!(std::fs::read(dir.join("libduckdb.so")).unwrap(), b"\x7fELF not really");
        assert!(!dir.join("duckdb.h").exists(), "only the library is taken out of the archive");
        assert!(leftovers(&d.join("duckdb")).is_empty(), "nothing left beside it: {:?}", leftovers(&d.join("duckdb")));
        let st = steps.lock().unwrap().clone();
        assert!(st.first().is_some_and(|s| s.starts_with("Downloading DuckDB…")) && st.contains(&"Checking DuckDB…".to_string()) && st.contains(&"Unpacking DuckDB…".to_string()), "{st:?}");
        // a wrong checksum: refused, never kept; the install already there stays as it was
        let other = targz(&[("libduckdb.so", b"something else")]);
        let bad = Asset { url: Box::leak(serve(other.clone(), None, 3).into_boxed_str()), sha256: sum(b"not this"), ..a };
        let e = install_into(&Permit::test(), &dir, &bad, &no, &|_| {}).unwrap_err();
        assert!(e.contains("did not match its checksum"), "{e}");
        assert_eq!(std::fs::read(dir.join("libduckdb.so")).unwrap(), b"\x7fELF not really", "the old one untouched");
        assert!(leftovers(&d.join("duckdb")).is_empty(), "the wrong download is gone: {:?}", leftovers(&d.join("duckdb")));
        // a fresh folder and a download cut off on its way (3 tries): nothing half-installed
        let dir2 = d.join("fresh").join(VERSION);
        let cut = Asset { url: Box::leak(serve(good.clone(), Some(good.len() / 2), 3).into_boxed_str()), ..a };
        let e = install_into(&Permit::test(), &dir2, &cut, &no, &|_| {}).unwrap_err();
        assert!(e.starts_with("Could not download DuckDB"), "{e}");
        assert!(!dir2.exists() && leftovers(&d.join("fresh")).is_empty(), "nothing there: {:?}", leftovers(&d.join("fresh")));
        // an archive without the library: refused, nothing kept
        let empty = targz(&[("README", b"no library")]);
        let none = Asset { url: Box::leak(serve(empty.clone(), None, 1).into_boxed_str()), sha256: sum(&empty), ..a };
        let e = install_into(&Permit::test(), &dir2, &none, &no, &|_| {}).unwrap_err();
        assert!(e.contains("does not have libduckdb.so"), "{e}");
        assert!(!dir2.exists() && leftovers(&d.join("fresh")).is_empty());
        // a folder without its completion mark is not an install
        std::fs::remove_file(dir.join(COMPLETE)).unwrap();
        assert!(!complete_in(&dir, &a));
        let _ = std::fs::remove_dir_all(&d);
    }
}
