//! (0.18.1) Tern in its own words: a test that no other product's name describes Tern, in any file of the repository
//! (the rule is in CLAUDE.md). Where a name stays, it is the real thing: the editor whose keys a person picks or brings
//! along, the app a connection is found in, a font, a package, a type a file has. A name passes only inside such words
//! themselves (`Check::phrases`), or at one of the places listed (`PLACES`): a key elsewhere on the line lets nothing pass.
use regex::Regex;
use std::path::{Path, PathBuf};

/// Editors and database apps, however written.
const NAME: &str = r"(?:php ?storm|web ?storm|py ?charm|intelli ?j|jet ?brains|data ?grip|clion|ruby ?mine|goland|rust ?rover|dbeaver|table ?plus|sequel (?:ace|pro)|navicat|studio ?3t|redis ?insight|robo ?3t|(?:mysql|mongodb) (?:workbench|compass)|pg ?admin|heidi ?sql|beekeeper|grafana|vs(?:_| {0,9})codes?|visual studio(?: code)?|zed|sublime(?: +text)?|text ?mate|iterm2?|postman|gitlens|gitkraken|sourcetree|github desktop|windsurf|cursor (?:editor|ide|app|preset|keymap))";
/// Any product Tern would be compared with, browsers too.
const LIKE: &str = r"(?i)(?:as|like|unlike|than|the way)\s+(?:in\s+|from\s+)?(?:php ?storm|py ?charm|intelli ?j|jet ?brains|data ?grip|goland|rust ?rover|dbeaver|table ?plus|vs *code|zed\b|sublime|safari|chrome|firefox|xcode|gitlens|notion|figma|(?-i:Cursor)\b)";
/// Between two names of a list; a key; names of presets beside each other (Tern's own is one of them).
const SEP: &str = r"(?:\s*(?:,|/)\s*(?:and\s+|or\s+)?|\s+(?:and|or)\s+)(?:in\s+)?";
const KEY: &str = r"[`*“]{0,3}(?:[⌘⌃⌥⇧]+\S{1,12}|F\d{1,2}\b)";
/// The files that are about these keys themselves: the presets' tables and reading an editor's own keys; and this one.
const FILES: &[&str] = &["src/core/keymap.rs", "src/core/keyimport.rs", "src/core/ownwords.rs", "Cargo.lock"];
/// Real things by their names, wherever they stand.
const REAL: &[&str] = &[
    // folders and files a project or a person has from another program (read or skipped, never written)
    ".vscode", ".dbeaver", ".config/zed",
    // a font, a Java that comes with a language server
    "JetBrains Mono", "JetBrainsMono", "JetBrains Runtime",
    // packages, programs, addresses and commands of the language servers and debuggers Tern sets up
    "vscode-langservers-extracted", "vscode-css-language-server", "vscode-html-language-server", "vscode-json-language-server", "vscode-js-debug", "vscode-php-debug", "vscode-uri", "lldb-vscode", "vscode.java.", "intellij-server", "download.jetbrains.com",
];
/// The exact places where a name stays outside such words: the file, and its words there. One that is not there any more
/// fails the test too.
const PLACES: &[(&str, &str)] = &[
    // connections found in another app: where they are read from
    ("src/core/db/found.rs", "DataGrip's `.idea/dataSources.xml` and DBeaver's `"), ("src/core/db/found.rs", "DataGrip (and every JetBrains IDE): one data source per"), ("src/core/db/found.rs", "DBeaver: \"connections\""),
    ("src/core/db/found.rs", "DataGrip's data sources and DBeaver's connections"), ("src/ui/db.rs", "(.env, DataGrip, DBeaver)"), ("src/ui/db.rs", "From .env, DataGrip or DBeaver"), ("manual/databases.md", "DataGrip's `.idea/dataSources.xml`, DBeaver's `"),
    // Settings → Shortcuts, the card of the first start and the import: the editor a person comes from
    ("manual/settings.md", "\"Keys of\": VS Code / JetBrains / Sublime Text / Zed / Tern classic."), ("manual/settings.md", "A new install starts with VS Code (and asks"), ("manual/settings.md", "JetBrains (IntelliJ / PhpStorm macOS keymap)"),
    ("manual/settings.md", "Zed: VS Code's keys with Zed's own ⇧F12"), ("manual/settings.md", "In VS Code, JetBrains, Sublime Text and Zed, Toggle Claude Panel is ⌘Esc"), ("manual/settings.md", "(default; VS Code, JetBrains and Zed do so)"),
    ("manual/settings.md", "\"Add a cursor (Sublime Text)\""), ("manual/settings.md", "It lists VS Code, JetBrains, Sublime Text, Zed and Tern classic with three of each one's keys"),
    ("manual/settings.md", "(VS Code or Cursor: ~/Library/Application Support/Code or Cursor; JetBrains: ~/Library/Application Support/JetBrains/<product>; Sublime Text: ~/Library/Application Support/Sublime Text; Zed: ~/"),
    ("manual/settings.md", "\"Not now (keep VS Code)\""), ("manual/settings.md", "VS Code / Cursor `User/keybindings.json`"), ("manual/settings.md", "the JetBrains product used last"), ("manual/settings.md", "Sublime Text's `Packages/User/Default (OSX).sublime-keymap`"), ("manual/settings.md", "Zed's `keymap.json`"),
    ("manual/settings.md", "\"Imported N shortcuts from VS Code.\""), ("manual/settings.md", "gitlens.showCommitSearch"), ("manual/settings.md", "A JetBrains product on the standard macOS keymap"), ("manual/settings.md", "\"Open Folder…\" in Tern classic and JetBrains"),
    ("manual/search.md", "a keymap imported from JetBrains"), ("manual/search.md", "JetBrains: as above (File Structure ⌘F12). Sublime Text: Go to File ⌘P"),
    ("src/core/manual.rs", "the keymap preset they picked (VS Code, JetBrains, Sublime Text, Zed or Tern classic)"), ("src/core/store.rs", "a new install gets VS Code and the question"), ("src/core/store.rs", "adds a cursor (Sublime Text's way)"),
    ("src/ui/keys.rs", "adding a cursor for Sublime Text people"), ("src/ui/keys.rs", "a JetBrains IDE's bundled keymaps"), ("src/ui/keys.rs", "\"Add a cursor (Sublime Text)\""),
    // tests of these
    ("src/uitests.rs", "fn jetbrains_editor_shortcuts_edit_the_code"), ("src/uitests.rs", "gitlens.showCommitSearch"), ("src/uitests.rs", "again from Settings → Shortcuts: VS Code, with their own keys"), ("src/uitests.rs", "JetBrains: double-tap ⌥"), ("src/uitests.rs", "fn double_option_and_arrows_add_cursors_in_jetbrains"),
    // bugs people reported about the keys they brought along
    ("REGRESSIONS.md", "only a new install gets VS Code"), ("REGRESSIONS.md", "`vs_code_keys_open_go_to_file_and_find_in_files`"), ("REGRESSIONS.md", "A VS Code person's keys do what VS Code does"), ("REGRESSIONS.md", "PhpStorm keymap import is back, for VS Code, JetBrains, Sublime Text and Zed"),
    ("REGRESSIONS.md", "`jetbrains_keymaps_resolve_child_first_as_the_web_app_did`"), ("REGRESSIONS.md", "`vs_code_keybindings_with_comments_become_your_changes`"), ("REGRESSIONS.md", "importing read files (and JetBrains' jars)"), ("REGRESSIONS.md", "in Tern classic, IntelliJ's where Tern had none"),
];

struct Check { name: Regex, cursor: Regex, like: Regex, line: Regex, phrases: Vec<Regex> }
fn blank(m: &str) -> String { m.chars().map(|_| '\u{1}').collect() }
impl Check {
    fn new() -> Check {
        let re = |s: String| Regex::new(&s).unwrap_or_else(|e| panic!("{e}"));
        let own = "(?:'s|’s|'|’)?"; let one = format!("(?:{NAME}|(?-i:Cursor)|tern classic(?: as well)?){own}"); let list = format!("{one}(?:{SEP}{one})*");
        Check {
            name: re(format!("(?i){NAME}")),
            // (a word of its own too: the editor only beside another one, or where something is said to be like it)
            cursor: re(format!(r"(?i)(?:{NAME}{own}{SEP}(?-i:Cursor)\b|(?-i:Cursor){own}{SEP}{NAME}|(?:like|unlike|than|in|from)\s+(?-i:Cursor)\b)")),
            like: re(LIKE.into()),
            // (a sentence goes over its line's end, in comments too)
            line: re(r"\n[ \t]*(?://[/!]?|#+|\*|>)?[ \t]*".into()),
            phrases: [
                // their presets and keys: "the VS Code and Zed presets", "JetBrains keymap"; "every preset (…)"
                format!(r"{list}\s+(?:\w+\s+)?(?:presets?|keys|keymaps?|shortcuts?)\b"), format!(r"\b(?:presets?|keymaps?)[*`]{{0,2}}\s*[:(]\s*{list}"),
                // which key it is there: "⌘P in VS Code", "none in Zed", "JetBrains has no key", "VS Code's ⌘T"
                format!(r"{KEY}[^\n.;]{{0,3}}\s+in\s+{list}"), format!(r"(?:\bnone|\bno key)\s+in\s+{list}"), format!(r"{list}\s+(?:only|(?:have|has)\s+no)\b"), format!(r"{one}[*`]{{0,2}}[:( ]\s*{KEY}"), format!(r"{list}\s+{KEY}"),
                // the presets' ids, in the code and in tests' names
                format!(r#""{NAME}""#), format!(r"\w*{NAME}\w*_(?:preset|keys)\w*"), format!(r"\bpreset_{NAME}\w*"), format!(r"\bk[wp]-(?:pick-|installed-)?{NAME}"),
            ].into_iter().map(|p| re(format!("(?i){p}"))).collect(),
        }
    }
    /// The names in a text that describe Tern by another product: (line number, the words around). `places`: the exact
    /// words that are right in it (`Err`: words that are not there).
    fn found(&self, text: &str, places: &[&str]) -> Result<Vec<(usize, String)>, String> {
        let flat = self.line.replace_all(text, |c: &regex::Captures| format!(" {}", " ".repeat(c[0].chars().count() - 1))).to_string();
        let mut t = flat.clone();
        for r in REAL { t = t.replace(r, &blank(r)); }
        for p in places {
            let r = Regex::new(&p.split_whitespace().map(regex::escape).collect::<Vec<_>>().join(r"\s+")).unwrap();
            if !r.is_match(&t) { return Err(p.to_string()) }
            t = r.replace_all(&t, |c: &regex::Captures| blank(&c[0])).to_string();
        }
        // (where a word begins, asked here: `\b` makes a search through megabytes many times slower)
        let starts = |re: &Regex| -> Vec<usize> { re.find_iter(&t).map(|m| m.start()).filter(|i| !t[..*i].chars().next_back().is_some_and(char::is_alphanumeric)).collect() };
        let mut at = starts(&self.like);
        // is the place inside words `re` finds (looked for around it only)
        let inside = |re: &Regex, i: usize, around: usize| {
            let (mut from, mut to) = (i.saturating_sub(around), (i + around).min(t.len()));
            while !t.is_char_boundary(from) { from -= 1; } while !t.is_char_boundary(to) { to += 1; }
            re.find_iter(&t[from..to]).any(|m| (m.start()..m.end()).contains(&(i - from)))
        };
        let cursors = t.match_indices("Cursor").map(|m| m.0).filter(|i| inside(&self.cursor, *i, 60));
        for i in starts(&self.name).into_iter().chain(cursors) { if !self.phrases.iter().any(|p| inside(p, i, 400)) { at.push(i); } }
        at.sort_unstable();
        // (every step kept the number of characters: a place in one is the same place in the other)
        let mut v: Vec<(usize, String)> = at.into_iter().map(|i| { let c = t[..i].chars().count(); (text.chars().take(c + 1).filter(|x| *x == '\n').count() + 1, flat.chars().skip(c.saturating_sub(50)).take(120).collect::<String>().trim().to_string()) }).collect();
        v.dedup_by_key(|x| x.0); Ok(v)
    }
}

/// Every file of the repository: what git keeps, or (a copy without git) the folders with words of ours.
fn files(repo: &Path) -> Vec<PathBuf> {
    let git = std::process::Command::new("git").arg("-C").arg(repo).args(["ls-files", "-z"]).output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).split('\0').filter(|x| !x.is_empty()).map(|x| repo.join(x)).collect::<Vec<_>>()).unwrap_or_default();
    if git.len() > 100 { return git }
    fn walk(at: &Path, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(at) else { if at.is_file() { out.push(at.to_path_buf()); } return };
        for p in rd.flatten().map(|e| e.path()) { if !p.is_symlink() { walk(&p, out); } }
    }
    let mut v = vec![];
    for d in ["native/src", "native/manual", "native/scripts", "native/snippets", "native/tests", "native/assets", "native/Cargo.toml", "native/claude-commands.toml", "site", "docs", ".github", ".claude/skills"] { walk(&repo.join(d), &mut v); }
    v.extend(std::fs::read_dir(repo).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "md")));
    v
}

#[test]
fn no_other_products_name_describes_tern() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf(); let v = files(&repo); let c = Check::new();
    for f in ["AGENTS.md", "TRADEMARK.md", "README.md", "native/manual/editor.md", "native/src/app.rs", "site/index.html"] { assert!(v.contains(&repo.join(f)), "{f} is looked at"); }
    let v: Vec<&PathBuf> = v.iter().filter(|f| !FILES.iter().any(|a| f.ends_with(a))).collect();
    let bad: Vec<String> = std::thread::scope(|s| v.chunks(v.len().div_ceil(6)).map(|part| { let c = &c; let repo = &repo; s.spawn(move || part.iter().flat_map(|f| {
        let name = f.strip_prefix(repo).unwrap_or(f).display().to_string();
        let mut bad: Vec<String> = c.found(&name, &[]).unwrap().into_iter().map(|_| format!("{name}: the file's name")).collect();
        let places: Vec<&str> = PLACES.iter().filter(|p| f.ends_with(p.0)).map(|p| p.1).collect();
        if let Ok(t) = std::fs::read_to_string(f) { match c.found(&t, &places) { Ok(l) => bad.extend(l.into_iter().map(|(n, l)| format!("{name}:{n}: {l}"))), Err(p) => bad.push(format!("{name}: no longer says {p:?}: take it off the list of places")) } }
        bad
    }).collect::<Vec<_>>()) }).collect::<Vec<_>>().into_iter().flat_map(|j| j.join().unwrap()).collect());
    assert!(bad.is_empty(), "say what Tern does in its own words (CLAUDE.md, \"Tern's own files and its own words\"):\n{}", bad.join("\n"));
}
#[test]
fn the_check_sees_what_it_should() {
    let c = Check::new(); let n = |t: &str| c.found(t, &[]).unwrap().len();
    for bad in ["/// The tree reloads, as VS Code does", "Tabs come back like in Zed (⌘⇧T)", "Snippets in VS Code's format", "a grid (DBeaver)", "fn like_phpstorm()", "whole records (Studio 3T)", "// as Safari does", "let vscode_tasks = 1;",
        // a key or a preset on the line, or beside it, says nothing about the name
        "⌘P opens files.\nThe tree is VS Code's.\nThe key is ⌘B.", "The VS Code tree (⌘B, in every preset)", "the key ⌘B; a tree from Zed", "Shortcuts are kept. JetBrains made the tree.",
        // over a line's end, in a comment
        "/// the files as VS\n/// Code has them", "//! a panel for\n//! Zed people", "(as VS\n  Code's Remote does)",
        "Like Cursor, it shows", "a panel as in Cursor", "VS Code and Cursor do so", "the Cursor editor", "src/ui/vscode_tree.rs"] { assert_eq!(n(bad), 1, "{bad}"); }
    for ok in ["⌘P in the VS Code preset", "the project's `.vscode/tasks.json` is read", "font: \"JetBrains Mono\"", "npm: vscode-langservers-extracted", "Open in Chrome", "Reveal in Finder", "Xcode builds", "⌘\\ in VS Code and Zed", "(⌘⌥/ in Tern classic, JetBrains and\n  Sublime Text; ⇧⌥A in VS Code)",
        "every preset (VS Code, JetBrains,\n Zed)", "VS Code's ⌘T", "Cursor::new(1)", "\"Add Cursors to Line Ends\"", "the cursor and the selection"] { assert_eq!(n(ok), 0, "{ok}"); }
    // a place is these words in this file, nothing beside them
    assert_eq!(c.found("a (Sublime Text) b", &["(Sublime Text)"]).unwrap().len(), 0); assert_eq!(c.found("a (Sublime Text) for Zed", &["(Sublime Text)"]).unwrap().len(), 1); assert!(c.found("a", &["(Sublime Text)"]).is_err());
}

/// Where a folder of another editor is named in the code, to read it or to leave it out of a search: the file, and how
/// often. (Writing one is never right.)
const THEIRS: &[(&str, usize)] = &[
    ("src/core/projtasks.rs", 2), ("src/core/dap_adapters.rs", 1), ("src/core/snippets.rs", 1), ("src/core/db/found.rs", 4),
    ("src/core/findex.rs", 2), ("src/core/localhistory.rs", 1), ("src/core/xfer.rs", 1), ("src/core/files/search.rs", 1),
];
/// A file's code without its tests.
fn code(t: &str) -> &str { let r = Regex::new(r"(?m)^#\[cfg\(test\)\]\s*(?:pub(?:\(crate\))? )?mod \w+ \{").unwrap(); r.find(t).map(|m| &t[..m.start()]).unwrap_or(t) }
/// The calls that write below a project's folder, but for `fsx::write_own`: what they are called with.
fn writes(t: &str) -> Vec<String> {
    let call = Regex::new(r"\b(?:fs::write|write_file|File::create|OpenOptions::new|fs::copy|fs::rename|create_dir(?:_all)?)\(").unwrap(); let at = Regex::new(r#"\broot\b|[&(]\s*(?:project|proj)\b|\{root\}|"[^"]*\.(?:vscode|idea|zed|fleet|dbeaver)\b"#).unwrap();
    call.find_iter(t).filter_map(|m| { let line = t[m.start()..].lines().next().unwrap_or(""); // (the call's own words: to where its bracket closes)
        // (of a write only where to, not what)
        let mut open = 0; let to = !m.as_str().contains("rename") && !m.as_str().contains("copy");
        let end = line.char_indices().find(|(_, c)| { match c { '(' => open += 1, ')' => open -= 1, ',' if to && open == 1 => return true, _ => return false } open == 0 }).map(|x| x.0 + 1).unwrap_or(line.len());
        at.is_match(&line[..end]).then(|| line[..end].to_string()) }).collect()
}
/// Into a project Tern itself writes only through `fsx::write_own`, which takes only `.tern/`: no other way to write
/// names the project's folder or another editor's, and those editors' folders are named only where they are read.
#[test]
fn tern_writes_into_a_project_only_in_its_own_folder() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")); let mut bad = vec![]; let mut seen = 0; let theirs = Regex::new(r#""[^"\n]*\.(?:vscode|idea|zed|fleet|dbeaver)\b[^"\n]*""#).unwrap();
    for f in files(src.parent().unwrap()).iter().filter(|f| f.extension().is_some_and(|x| x == "rs") && f.starts_with(src.join("src"))) {
        let name = f.strip_prefix(src).unwrap().display().to_string();
        // (tests, and the maintainer's screen tour, which makes a project of its own)
        if name.starts_with("src/uitest") || ["src/uitour.rs", "src/core/ownwords.rs", "src/core/live_stream.rs"].contains(&name.as_str()) { continue }
        let Ok(t) = std::fs::read_to_string(f) else { continue }; let t = code(&t); seen += 1;
        for w in writes(t) { if !(name == "src/core/fsx.rs" && w.contains("{rel}")) { bad.push(format!("{name}: {w}")); } }
        let n = t.lines().filter(|l| !l.trim_start().starts_with("//")).map(|l| theirs.find_iter(l).count()).sum::<usize>(); let may = THEIRS.iter().find(|x| x.0 == name).map(|x| x.1).unwrap_or(0);
        if n != may { bad.push(format!("{name}: names another editor's folder {n} times, {may} are known (THEIRS)")); }
    }
    assert!(seen > 150, "{seen} files"); assert!(bad.is_empty(), "Tern writes into a project only with fsx::write_own (CLAUDE.md, \"Tern's own files and its own words\"):\n{}", bad.join("\n"));
    // it sees them
    for w in ["std::fs::write(format!(\"{root}/.x/a.json\"), &t)", "fsx::write_file(&format!(\"{}/tasks.json\", root), &t)?;", "std::fs::create_dir_all(d.join(\".vscode\"))"] { assert_eq!(writes(w).len(), 1, "{w}"); }
    assert!(writes("write_own(root, FILE, &new); std::fs::write(&tmp, &t).map(|_| root.len())").is_empty());
}
