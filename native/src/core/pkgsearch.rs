//! (0.9.1) The Add Package dialog's search: package names looked up in the manager's registry, where the project is
//! (this Mac, or the machine that has it, as the host op `pkg_search`): npm's registry search, Packagist's search,
//! crates.io's search; PyPI and the Go module proxy have no search, so the name typed is looked up as it is. Each
//! lookup is one HTTPS request through curl (as the updater's), at most 8 seconds; no network is an error said plainly,
//! and typing a name works as before.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// A package found: its name, latest version ("" when the registry does not say), and what it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Found { pub name: String, #[serde(default)] pub version: String, #[serde(default)] pub description: String }

/// The registry of a package manager (its id in core/packages.rs): None for one without a lookup here (Maven,
/// Gradle, Bundler).
pub fn registry_of(manager: &str) -> Option<&'static str> {
    Some(match manager {
        "npm" | "pnpm" | "yarn" | "bun" => "npm",
        "composer" => "packagist",
        "pip" | "poetry" | "uv" | "pipenv" => "pypi",
        "cargo" => "crates",
        "go" => "go",
        _ => return None,
    })
}
/// As the dialog names it ("Search results from npm").
pub fn registry_name(reg: &str) -> &'static str { match reg { "npm" => "npm", "packagist" => "Packagist", "pypi" => "PyPI", "crates" => "crates.io", "go" => "the Go module proxy", _ => "" } }
/// Registries that look a name up as it is (no search): the dialog says so.
pub fn exact_only(reg: &str) -> bool { matches!(reg, "pypi" | "go") }

fn enc(s: &str) -> String { s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect() }
/// A Go module path for the proxy: capitals as `!` and the small letter (golang.org/ref/mod#goproxy-protocol).
fn go_escape(m: &str) -> String { m.chars().map(|c| if c.is_ascii_uppercase() { format!("!{}", c.to_ascii_lowercase()) } else { c.to_string() }).collect() }

/// The request for a query (None: nothing to ask, e.g. not a name the registry could have).
pub fn url_of(reg: &str, q: &str) -> Option<String> {
    let q = q.trim();
    if q.is_empty() || q.len() > 214 { return None }
    match reg {
        "npm" => Some(format!("https://registry.npmjs.org/-/v1/search?text={}&size=10", enc(q))),
        "packagist" => Some(format!("https://packagist.org/search.json?q={}&per_page=10", enc(q))),
        "crates" => Some(format!("https://crates.io/api/v1/crates?q={}&per_page=10", enc(q))),
        // exact names only: letters, digits, . _ - (PyPI), and a module path's / for Go
        "pypi" => q.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)).then(|| format!("https://pypi.org/pypi/{q}/json")),
        "go" => (q.contains('.') && !q.contains("..") && !q.starts_with('/') && q.chars().all(|c| c.is_ascii_alphanumeric() || "._-~/".contains(c))).then(|| format!("https://proxy.golang.org/{}/@latest", go_escape(q))),
        _ => None,
    }
}

/// A registry's answer read into packages (the fixtures in the tests are their real shapes).
pub fn parse(reg: &str, q: &str, v: &Value) -> Vec<Found> {
    let s = |x: &Value| x.as_str().unwrap_or("").to_string();
    let list = |x: &Value| x.as_array().cloned().unwrap_or_default();
    let mut out: Vec<Found> = match reg {
        "npm" => list(&v["objects"]).iter().map(|o| Found { name: s(&o["package"]["name"]), version: s(&o["package"]["version"]), description: s(&o["package"]["description"]) }).collect(),
        "packagist" => list(&v["results"]).iter().filter(|o| o["virtual"] != true).map(|o| Found { name: s(&o["name"]), version: String::new(), description: s(&o["description"]) }).collect(),
        "crates" => list(&v["crates"]).iter().map(|o| Found { name: s(&o["name"]), version: o["max_stable_version"].as_str().or(o["newest_version"].as_str()).or(o["max_version"].as_str()).unwrap_or("").to_string(), description: s(&o["description"]).trim().to_string() }).collect(),
        "pypi" => if v["info"]["name"].is_string() { vec![Found { name: s(&v["info"]["name"]), version: s(&v["info"]["version"]), description: s(&v["info"]["summary"]) }] } else { vec![] },
        "go" => if v["Version"].is_string() { vec![Found { name: q.trim().to_string(), version: s(&v["Version"]), description: String::new() }] } else { vec![] },
        _ => vec![],
    };
    out.retain(|f| !f.name.is_empty());
    for f in &mut out { if f.description.chars().count() > 200 { f.description = f.description.chars().take(200).collect::<String>() + "…"; } }
    out.truncate(10);
    out
}

/// Tests stand in for the registries here (no network in tests): (registry, query) → the answer.
#[cfg(test)] pub static STUB: std::sync::Mutex<Option<fn(&str, &str) -> Result<Vec<Found>, String>>> = std::sync::Mutex::new(None);

/// Look a query up in a registry, here. Waits for the network (at most 8 s): not for the window's thread.
pub fn search(reg: &str, q: &str) -> Result<Vec<Found>, String> {
    #[cfg(test)] { if let Some(f) = *STUB.lock().unwrap() { return f(reg, q) } }
    let Some(url) = url_of(reg, q) else { return Ok(vec![]) };
    let curl = if std::path::Path::new("/usr/bin/curl").exists() { "/usr/bin/curl" } else { "curl" };
    let o = std::process::Command::new(curl).args(["-sS", "-L", "--connect-timeout", "5", "--max-time", "8", "-A", "Tern", "-H", "Accept: application/json", "-w", "\n%{http_code}", &url])
        .stdin(std::process::Stdio::null()).output().map_err(|e| format!("Could not look it up: {e}"))?;
    let out = String::from_utf8_lossy(&o.stdout).to_string();
    let (body, code) = out.rsplit_once('\n').unwrap_or((&out, "0"));
    let code: u16 = code.trim().parse().unwrap_or(0);
    let name = registry_name(reg);
    if code == 0 || !o.status.success() { return Err(format!("Could not reach {name} (no network?): type the name as it is")) }
    // an exact lookup that does not find it: no such package
    if code == 404 { return Ok(vec![]) }
    if !(200..300).contains(&code) { return Err(format!("{name} answered {code}: type the name as it is")) }
    let v: Value = serde_json::from_str(body).map_err(|_| format!("{name}'s answer could not be read: type the name as it is"))?;
    Ok(parse(reg, q, &v))
}

/// Where the project is: here, or asked of the machine that has it (an older Tern there: looked up here instead).
pub fn search_any(root: &str, reg: &str, q: &str) -> Result<Vec<Found>, String> {
    if !crate::core::remote::is_remote(root) { return search(reg, q) }
    match crate::core::remote::call(root, "pkg_search", json!({"registry": reg, "q": q})) {
        Ok(v) => serde_json::from_value(v).map_err(|e| e.to_string()),
        Err(e) if e.contains("does not know") => search(reg, q),
        Err(e) => Err(e),
    }
}
/// The host op: a device's lookup, made here.
pub fn host_call(a: &Value) -> Result<Value, String> { Ok(json!(search(a["registry"].as_str().unwrap_or(""), a["q"].as_str().unwrap_or(""))?)) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_registrys_answer_is_read() {
        let npm = json!({"objects": [{"package": {"name": "lodash", "version": "4.17.21", "description": "Lodash modular utilities."}}, {"package": {"name": "lodash-es", "version": "4.17.21"}}], "total": 2});
        assert_eq!(parse("npm", "lodash", &npm), vec![Found { name: "lodash".into(), version: "4.17.21".into(), description: "Lodash modular utilities.".into() }, Found { name: "lodash-es".into(), version: "4.17.21".into(), description: String::new() }]);
        let pk = json!({"results": [{"name": "guzzlehttp/guzzle", "description": "Guzzle is a PHP HTTP client library", "url": "https://packagist.org/packages/guzzlehttp/guzzle", "downloads": 1, "favers": 2}, {"name": "psr/http-client-implementation", "description": "", "virtual": true}], "total": 2});
        assert_eq!(parse("packagist", "guzzle", &pk).iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), vec!["guzzlehttp/guzzle"], "virtual packages are left out");
        let cr = json!({"crates": [{"name": "serde", "max_version": "1.0.215", "max_stable_version": "1.0.215", "newest_version": "1.0.215", "description": "A generic serialization/deserialization framework\n"}], "meta": {"total": 1}});
        assert_eq!(parse("crates", "serde", &cr)[0], Found { name: "serde".into(), version: "1.0.215".into(), description: "A generic serialization/deserialization framework".into() });
        let py = json!({"info": {"name": "requests", "version": "2.32.3", "summary": "Python HTTP for Humans."}, "releases": {}});
        assert_eq!(parse("pypi", "requests", &py)[0].version, "2.32.3");
        assert!(parse("pypi", "x", &json!({"message": "Not Found"})).is_empty());
        let go = json!({"Version": "v1.10.0", "Time": "2024-05-01T00:00:00Z"});
        assert_eq!(parse("go", "github.com/gin-gonic/gin", &go)[0], Found { name: "github.com/gin-gonic/gin".into(), version: "v1.10.0".into(), description: String::new() });
        assert!(parse("npm", "x", &json!({"error": "nope"})).is_empty(), "an odd answer is no packages, never a crash");
    }
    #[test]
    fn the_requests_are_safe_and_exact_where_there_is_no_search() {
        assert_eq!(url_of("npm", "react dom").unwrap(), "https://registry.npmjs.org/-/v1/search?text=react%20dom&size=10");
        assert_eq!(url_of("packagist", "laravel/pint").unwrap(), "https://packagist.org/search.json?q=laravel%2Fpint&per_page=10");
        assert_eq!(url_of("crates", "tokio&x=1").unwrap(), "https://crates.io/api/v1/crates?q=tokio%26x%3D1&per_page=10");
        assert_eq!(url_of("pypi", "Django").unwrap(), "https://pypi.org/pypi/Django/json");
        assert!(url_of("pypi", "../admin").is_none() && url_of("pypi", "a b").is_none());
        assert_eq!(url_of("go", "github.com/BurntSushi/toml").unwrap(), "https://proxy.golang.org/github.com/!burnt!sushi/toml/@latest");
        assert!(url_of("go", "fmt").is_none() && url_of("go", "github.com/../x").is_none(), "standard library, or not a path");
        assert!(url_of("npm", "  ").is_none() && url_of("maven", "junit").is_none());
        assert_eq!(registry_of("pnpm"), Some("npm")); assert_eq!(registry_of("uv"), Some("pypi")); assert_eq!(registry_of("maven"), None);
    }
}
