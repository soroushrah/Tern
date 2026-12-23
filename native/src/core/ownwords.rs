//! (0.18.1) Tern in its own words: a test that no other product's name describes Tern, in the code, the manual, the
//! site or the repository's documents (the rule is in CLAUDE.md). Where a name stays, it is the real thing: the editor
//! whose keys a person picks or brings along, the app a connection is found in, a font, a package, a type a file has.
use regex::Regex;
use std::path::{Path, PathBuf};

/// Editors and database apps, however written.
const NAMES: &str = r"(?i)(?:\b|_)(?:php ?storm|web ?storm|py ?charm|intelli ?j|jet ?brains|data ?grip|clion|ruby ?mine|goland|rust ?rover|dbeaver|table ?plus|sequel (?:ace|pro)|navicat|studio ?3t|redis ?insight|robo ?3t|(?:mysql|mongodb) (?:workbench|compass)|pg ?admin|heidi ?sql|beekeeper|grafana|vs[ _]?codes?|visual studio|zed|sublime|text ?mate|iterm2?|postman|gitlens|gitkraken|sourcetree|github desktop|windsurf)";
/// Any product Tern would be compared with, browsers too.
const LIKE: &str = r"(?i)\b(?:as|like|unlike|than|just like|the way)\s+(?:in\s+|from\s+)?(?:php ?storm|py ?charm|intelli ?j|jet ?brains|data ?grip|goland|rust ?rover|dbeaver|table ?plus|vs ?code|zed\b|sublime|safari|chrome|firefox|xcode|gitlens|notion|figma)";
/// The keys of the editor a person comes from: their presets and the import; connections found in another app; this file.
const FILES: &[&str] = &["src/core/keymap.rs", "src/core/keyimport.rs", "src/ui/keys.rs", "src/core/db/found.rs", "src/core/ownwords.rs"];
/// Real things by their names, and what people and files call them.
const REAL: &[&str] = &[
    // folders and files a project has from another editor (read or skipped, never written)
    ".vscode", "vs_code_keys_open_go_to_file_and_find_in_files",
    // a font, a Java that comes with a language server
    "JetBrains Mono", "JetBrainsMono", "JetBrains Runtime",
    // packages, programs, addresses and commands of the language servers and debuggers Tern sets up
    "vscode-langservers-extracted", "vscode-css-language-server", "vscode-html-language-server", "vscode-json-language-server", "vscode-js-debug", "vscode-php-debug", "vscode-uri", "lldb-vscode", "vscode.java.", "intellij-server", "download.jetbrains.com",
    // connections found in another app
    "DataGrip's `.idea/dataSources.xml`", "DBeaver's `.dbeaver/data-sources.json`", "DBeaver's\n  `.dbeaver/data-sources.json`", "(.env, DataGrip, DBeaver)", "From .env, DataGrip or DBeaver",
];
/// A line about shortcuts: a key, a preset, keys.
const KEYS: &str = r#"[⌘⌃⌥⇧]|(?i)(?:\b|_)presets?\b|\bkeys?\b|\bkeymap|\bF\d|shortcut|"Tern\.\w|preset_|build_for|ex_open|open_editor_preset|"k[wp]-"#;

fn files(at: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(at) else { if at.is_file() { out.push(at.to_path_buf()); } return };
    for p in rd.flatten().map(|e| e.path()) { if p.is_symlink() { continue } files(&p, out); }
}
/// The names in a text that describe Tern by another product: (line number, the line).
fn found(text: &str) -> Vec<(usize, String)> {
    let (names, like, keys) = (Regex::new(NAMES).unwrap(), Regex::new(LIKE).unwrap(), Regex::new(KEYS).unwrap());
    let mut t = text.to_string(); for r in REAL { t = t.replace(r, &format!("\u{1}{}", "\n".repeat(r.matches('\n').count()))); }
    let lines: Vec<&str> = t.lines().collect();
    (0..lines.len()).filter(|&i| {
        // (a comment's sentence goes over its line's end)
        let near = lines[i.saturating_sub(1)..(i + 2).min(lines.len())].join(" ");
        like.is_match(lines[i]) || (names.is_match(lines[i]) && !keys.is_match(&near))
    }).map(|i| (i + 1, text.lines().nth(i).unwrap_or("").trim().chars().take(160).collect())).collect()
}

#[test]
fn no_other_products_name_describes_tern() {
    let native = PathBuf::from(env!("CARGO_MANIFEST_DIR")); let repo = native.parent().unwrap().to_path_buf();
    let mut v = vec![];
    for d in ["src", "manual", "scripts", "Cargo.toml", "claude-commands.toml"] { files(&native.join(d), &mut v); }
    for d in ["site", "docs", ".github", "README.md", "CLAUDE.md", "REGRESSIONS.md", "RELEASING.md", "CONTRIBUTING.md", "COMMANDS.md"] { files(&repo.join(d), &mut v); }
    assert!(v.len() > 100, "the repository's files are looked at");
    let bad: Vec<String> = v.iter().filter(|f| !FILES.iter().any(|a| f.ends_with(a))).filter_map(|f| Some((f, std::fs::read_to_string(f).ok()?)))
        .flat_map(|(f, t)| found(&t).into_iter().map(|(n, l)| format!("{}:{n}: {l}", f.strip_prefix(&repo).unwrap_or(f).display())).collect::<Vec<_>>()).collect();
    assert!(bad.is_empty(), "say what Tern does in its own words (CLAUDE.md, \"Tern's own files and its own words\"):\n{}", bad.join("\n"));
}
#[test]
fn the_check_sees_what_it_should() {
    for bad in ["/// The tree reloads, as VS Code does", "Tabs come back like in Zed (⌘⇧T)", "Snippets in VS Code's format", "a grid (DBeaver)", "fn like_phpstorm()", "whole records (Studio 3T)", "// as Safari does", "let vscode_tasks = 1;"] { assert_eq!(found(bad).len(), 1, "{bad}"); }
    for ok in ["⌘P in the VS Code preset", "the project's `.vscode/tasks.json` is read", "font: \"JetBrains Mono\"", "npm: vscode-langservers-extracted", "Open in Chrome", "Reveal in Finder", "Xcode builds"] { assert!(found(ok).is_empty(), "{ok}"); }
}
