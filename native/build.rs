//! Reuse today's backend code (src-tauri) without Tauri: copy the plain functions, dropping the
//! `#[tauri::command]` markers and the few wrappers that need Tauri's runtime.
use std::{env, fs, path::PathBuf};

fn strip(src: &str, skip_fns: &[&str]) -> String {
    let mut out = String::new();
    let mut depth: i32 = -1; // >=0 while skipping a function body
    for line in src.lines() {
        if line.starts_with("#[cfg(test)]") { break; }
        if depth >= 0 {
            depth += line.matches('{').count() as i32 - line.matches('}').count() as i32;
            if depth <= 0 { depth = -1; }
            continue;
        }
        if line.trim() == "#[tauri::command]" || line.starts_with("//!") { continue; }
        if skip_fns.iter().any(|f| line.contains(f)) {
            let d = line.matches('{').count() as i32 - line.matches('}').count() as i32;
            if d > 0 { depth = d; }
            continue;
        }
        out.push_str(line); out.push('\n');
    }
    out
}

fn main() {
    // the web panel may load plain-http pages (dev servers, staging sites): App Transport Security for web views only.
    // In the app bundle this is in Info.plist; a development build carries it in the program itself.
    #[cfg(target_os = "macos")] {
        let plist = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets/embedded-Info.plist");
        println!("cargo:rerun-if-changed={}", plist.display());
        println!("cargo:rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{}", plist.display());
    }
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let agents = fs::read_to_string("../src-tauri/src/agents.rs").unwrap();
    fs::write(out.join("agents.rs"), strip(&agents, &[])).unwrap();
    let extras = fs::read_to_string("../src-tauri/src/extras.rs").unwrap();
    let start = extras.find("// ---------- Claude Code: slash commands").unwrap();
    let body = strip(&extras[start..], &["pub async fn shell_exec", "pub fn read_image"]);
    fs::write(out.join("claude_files.rs"), format!("use serde::{{Serialize, Deserialize}};\nuse crate::backend::extras::{{home, claude_home}};\n{body}")).unwrap();
    let a = extras.find("// ---------------------------------------------------------------- search").unwrap();
    let b = extras[a..].find("fn tools_dir").map(|i| a + i).unwrap();
    let body = strip(&extras[a..b], &["pub async fn search_text"]);
    fs::write(out.join("search.rs"), format!("use serde::Serialize;\nuse std::fs;\n{body}")).unwrap();
    let a = extras.find("// ---------------------------------------------------------------- formatters").unwrap();
    let b = extras.find("// ---------------------------------------------------------------- JetBrains keymap").unwrap();
    let body = strip(&extras[a..b], &[]);
    fs::write(out.join("formatters.rs"), format!("use std::{{fs, path::{{Path, PathBuf}}, process::Command}};\nuse crate::backend::extras::{{home, full_path}};\nfn servers_dir() -> PathBuf {{ PathBuf::from(home()).join(\".tern/servers\") }}\n{body}")).unwrap();
    let run = fs::read_to_string("../src-tauri/src/run.rs").unwrap();
    fs::write(out.join("run.rs"), strip(&run, &["pub fn project_info(root", "pub async fn toolchain(", "pub async fn task_environment(", "pub async fn notify(", "pub async fn sys_memory("])).unwrap();
    println!("cargo:rerun-if-changed=../src-tauri/src/run.rs");
    // Mermaid for diagrams in the chat: gzipped into the app, unpacked only when the first diagram shows
    if let Ok(m) = fs::read("../node_modules/mermaid/dist/mermaid.min.js") {
        use std::io::Write;
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best()); e.write_all(&m).unwrap();
        fs::write(out.join("mermaid.js.gz"), e.finish().unwrap()).unwrap();
    } else { fs::write(out.join("mermaid.js.gz"), b"").unwrap(); }
    println!("cargo:rerun-if-changed=../node_modules/mermaid/dist/mermaid.min.js");
    println!("cargo:rerun-if-changed=../src-tauri/src/agents.rs");
    println!("cargo:rerun-if-changed=../src-tauri/src/extras.rs");
    println!("cargo:rerun-if-changed=build.rs");
}
