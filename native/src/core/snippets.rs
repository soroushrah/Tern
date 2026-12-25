//! Snippets (JSON with `prefix`, `body`, `description`, `scope`; bodies with `$1`, `${1:placeholder}`,
//! `${1|one,two|}`, `$0` and variables such as `$TM_FILENAME`, `$CLIPBOARD`, `$CURRENT_YEAR`): small built-in sets for
//! common languages, the project's `.tern/snippets/*.json` (read where the project is) and your own (Settings →
//! Snippets, kept with Tern's settings). The editor offers them in completion, expands one with Tab after its prefix,
//! lists them in Insert Live Template (⌘J) and wraps a selection with the ones that use `$TM_SELECTED_TEXT` (Surround
//! With). No window here: parsing and expansion are tested on their own.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// A snippet ready to use.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snippet {
    pub name: String,
    pub prefix: Vec<String>,
    pub body: String,
    #[serde(default)] pub description: String,
    /// language ids it is for (empty: every file)
    #[serde(default)] pub scope: Vec<String>,
    /// "Built-in", "Project" or "Yours"
    #[serde(default)] pub source: String,
}

/// A snippet of your own (Settings → Snippets), saved with Tern's settings.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UserSnippet {
    /// a language id ("php", "typescript"…), or "" for every file
    #[serde(default)] pub lang: String,
    pub name: String,
    pub prefix: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "String::is_empty")] pub description: String,
}
impl UserSnippet {
    pub fn to_snippet(&self) -> Snippet {
        Snippet { name: self.name.clone(), prefix: self.prefix.split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect(), body: self.body.clone(), description: self.description.clone(),
            scope: if self.lang.trim().is_empty() { vec![] } else { vec![self.lang.trim().to_string()] }, source: "Yours".into() }
    }
}

/// The built-in sets: (languages, snippet file).
const BUILTIN: &[(&str, &str)] = &[
    ("php", include_str!("../../snippets/php.json")), ("php", include_str!("../../snippets/laravel.json")), ("blade", include_str!("../../snippets/blade.json")),
    ("javascript,javascriptreact,typescript,typescriptreact,vue,svelte", include_str!("../../snippets/javascript.json")),
    ("typescript,typescriptreact", include_str!("../../snippets/typescript.json")), ("javascriptreact,typescriptreact", include_str!("../../snippets/react.json")),
    ("python", include_str!("../../snippets/python.json")), ("go", include_str!("../../snippets/go.json")), ("rust", include_str!("../../snippets/rust.json")),
    ("java", include_str!("../../snippets/java.json")), ("kotlin", include_str!("../../snippets/kotlin.json")),
    // (0.9.1 review) not in plain PHP files: "!" and the tags only where the file is a template
    ("html,blade,vue,svelte", include_str!("../../snippets/html.json")), ("css,scss,less", include_str!("../../snippets/css.json")), ("markdown", include_str!("../../snippets/markdown.json")),
];
/// The language sets this release ships (Settings → Snippets lists them).
pub const LANGS: &[(&str, &str)] = &[("", "Every file"), ("php", "PHP"), ("blade", "Blade"), ("javascript", "JavaScript"), ("javascriptreact", "JavaScript React"), ("typescript", "TypeScript"), ("typescriptreact", "TypeScript React"),
    ("python", "Python"), ("go", "Go"), ("rust", "Rust"), ("java", "Java"), ("kotlin", "Kotlin"), ("html", "HTML"), ("css", "CSS"), ("scss", "SCSS"), ("markdown", "Markdown"), ("vue", "Vue"), ("svelte", "Svelte"),
    ("json", "JSON"), ("yaml", "YAML"), ("shellscript", "Shell"), ("ruby", "Ruby"), ("csharp", "C#"), ("cpp", "C++"), ("c", "C"), ("swift", "Swift"), ("sql", "SQL")];

pub fn builtin() -> &'static [Snippet] {
    static B: std::sync::OnceLock<Vec<Snippet>> = std::sync::OnceLock::new();
    B.get_or_init(|| BUILTIN.iter().flat_map(|(langs, json)| {
        let l: Vec<&str> = langs.split(',').collect();
        parse_file(json, &l, "Built-in").unwrap_or_else(|e| panic!("a built-in snippet set does not read: {e}"))
    }).collect())
}

/// The language ids of a file (a TSX file gets the TypeScript, React and JavaScript sets).
pub fn langs_of(path: &str) -> Vec<&'static str> {
    let n = path.rsplit('/').next().unwrap_or("").to_lowercase();
    if n.ends_with(".blade.php") { return vec!["blade", "html"] }
    let ext = n.rsplit_once('.').map(|x| x.1).unwrap_or("");
    match ext {
        "php" | "phtml" => vec!["php"], "js" | "mjs" | "cjs" => vec!["javascript"], "jsx" => vec!["javascriptreact", "javascript"], "ts" | "mts" | "cts" => vec!["typescript"], "tsx" => vec!["typescriptreact"],
        "py" | "pyw" => vec!["python"], "go" => vec!["go"], "rs" => vec!["rust"], "java" => vec!["java"], "kt" | "kts" => vec!["kotlin"],
        "html" | "htm" => vec!["html"], "css" => vec!["css"], "scss" => vec!["scss"], "less" => vec!["less"], "md" | "markdown" => vec!["markdown"], "vue" => vec!["vue"], "svelte" => vec!["svelte"],
        "json" | "jsonc" => vec!["json"], "yml" | "yaml" => vec!["yaml"], "sh" | "bash" | "zsh" => vec!["shellscript"], "rb" => vec!["ruby"], "cs" => vec!["csharp"], "cpp" | "cc" | "hpp" | "cxx" => vec!["cpp"], "c" | "h" => vec!["c"], "swift" => vec!["swift"], "sql" => vec!["sql"],
        _ => vec![],
    }
}

/// A snippet file: its snippets for these languages (unless one says its own `scope`).
pub fn parse_file(json: &str, langs: &[&str], source: &str) -> Result<Vec<Snippet>, String> {
    let v: serde_json::Value = serde_json::from_str(&crate::core::jsonlist::strip_comments(json)).map_err(|e| e.to_string())?;
    let o = v.as_object().ok_or("A snippet file is a JSON object")?;
    let strs = |x: &serde_json::Value| -> Vec<String> { match x { serde_json::Value::String(s) => vec![s.clone()], serde_json::Value::Array(a) => a.iter().filter_map(|y| y.as_str().map(str::to_string)).collect(), _ => vec![] } };
    Ok(o.iter().filter_map(|(name, s)| {
        let prefix = strs(&s["prefix"]); let body = strs(&s["body"]);
        if prefix.is_empty() || body.is_empty() { return None }
        let scope = s["scope"].as_str().map(|x| x.split(',').map(|y| y.trim().to_string()).filter(|y| !y.is_empty()).collect()).unwrap_or_else(|| langs.iter().map(|l| l.to_string()).collect());
        Some(Snippet { name: name.clone(), prefix, body: body.join("\n"), description: s["description"].as_str().unwrap_or("").to_string(), scope, source: source.to_string() })
    }).collect())
}

/// The project's snippets, read here: its own (`.tern/snippets/*.json`), then those it already has for another editor
/// (`.vscode/*.code-snippets`: read, never written). One of the same name and languages in both: its own.
pub fn project_here(root: &str) -> Vec<Snippet> {
    let of = |dir: &str, ext: &str| -> Vec<Snippet> {
        let Ok(rd) = std::fs::read_dir(std::path::Path::new(root).join(dir)) else { return vec![] };
        let mut files: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == ext)).collect();
        files.sort();
        files.into_iter().take(50).filter(|f| std::fs::metadata(f).is_ok_and(|m| m.len() < 1 << 20)).flat_map(|f| std::fs::read_to_string(&f).ok().and_then(|t| parse_file(&t, &[], "Project").ok()).unwrap_or_default()).collect()
    };
    let mut v = of(".tern/snippets", "json"); let own = v.len();
    for s in of(".vscode", "code-snippets") { if !v[..own].iter().any(|x| x.name == s.name && x.scope == s.scope) { v.push(s); } }
    v
}
pub const HOST_CALLS: &[&str] = &["snippets"];
pub fn host_call(a: &serde_json::Value) -> Result<serde_json::Value, String> {
    match a["op"].as_str().unwrap_or("") {
        "project" => Ok(serde_json::to_value(project_here(a["root"].as_str().unwrap_or(""))).unwrap_or_default()),
        o => Err(format!("Tern on the other machine does not know \"snippets {o}\" (update both to the same version)")),
    }
}
/// The project's snippets, where the project is (waits: not on the window's thread).
pub fn project(root: &str) -> Vec<Snippet> {
    if crate::core::remote::is_remote(root) { return crate::core::remote::call(root, "snippets", serde_json::json!({"op": "project", "root": root})).ok().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default() }
    project_here(root)
}

/// The snippets a file can use: yours first, then the project's, then the built-in ones.
pub fn for_file<'a>(path: &str, project: &'a [Snippet], user: &'a [Snippet]) -> Vec<&'a Snippet> {
    let langs = langs_of(path);
    let fits = |s: &&Snippet| s.scope.is_empty() || s.scope.iter().any(|x| langs.contains(&x.as_str()));
    user.iter().filter(fits).chain(project.iter().filter(fits)).chain(builtin().iter().filter(fits)).collect()
}

/// Whether a character belongs to a word (a prefix after one is not a prefix: "elif" does not end with "if").
fn wordy(c: char) -> bool { c.is_alphanumeric() || c == '_' }
/// Whether what comes next is a member's name: after `x.`, `->`, `::` (not after `0..`, nor PHP's `'a'.`).
fn member(rest: &str) -> bool { rest.ends_with("->") || rest.ends_with("::") || rest.strip_suffix('.').is_some_and(|r| r.ends_with(|c: char| wordy(c) || matches!(c, ')' | ']' | '}' | '?'))) }
/// The snippet whose prefix the text before the cursor ends with (the longest), and that prefix's length in bytes.
pub fn at_prefix<'a>(snips: &[&'a Snippet], before: &str) -> Option<(&'a Snippet, usize)> {
    let mut best: Option<(&Snippet, usize)> = None;
    for s in snips { for p in &s.prefix {
        if p.is_empty() || p.contains(char::is_whitespace) || !before.ends_with(p.as_str()) { continue }
        let rest = &before[..before.len() - p.len()];
        if p.starts_with(wordy) && (rest.chars().last().is_some_and(wordy) || member(rest)) { continue }
        // (0.9.1 review) a prefix that starts with a sign ("!", "@if", ".") only at the start of a word: "a!" or
        // "foo.bar" never expands
        if !p.starts_with(wordy) && rest.chars().last().is_some_and(|c| !c.is_whitespace() && !"([{<>,;=".contains(c)) { continue }
        if best.is_none_or(|b| p.len() > b.1) { best = Some((s, p.len())); }
    } }
    best
}
/// The word being typed before the cursor, for completion (letters, digits, `_ - : . @ !`).
pub fn typed_word(before: &str) -> &str {
    let start = before.char_indices().rev().take_while(|(_, c)| c.is_alphanumeric() || "_-:.@!".contains(*c)).last().map(|(i, _)| i).unwrap_or(before.len());
    &before[start..]
}

// --------------------------------------------------------------------------------------------------- the body

#[derive(Clone, Debug, PartialEq)]
enum Node { Text(String), Tab { idx: u32, kids: Vec<Node>, choices: Vec<String>, primary: bool }, Var { name: String, kids: Vec<Node>, default: bool } }

/// (0.9.1 review) How deep placeholders may nest (deeper ones are text) and how long an expansion may get: a body
/// from a project can never hang or crash the editor.
const MAX_DEPTH: usize = 32;
const MAX_OUT: usize = 256 * 1024;
struct P { cs: Vec<char>, i: usize, depth: usize }
impl P {
    fn seq(&mut self, in_brace: bool) -> Vec<Node> {
        let mut out: Vec<Node> = vec![];
        let push = |out: &mut Vec<Node>, c: char| { if let Some(Node::Text(t)) = out.last_mut() { t.push(c) } else { out.push(Node::Text(c.to_string())) } };
        while self.i < self.cs.len() {
            let c = self.cs[self.i];
            if c == '\\' && self.i + 1 < self.cs.len() && matches!(self.cs[self.i + 1], '$' | '}' | '\\') { push(&mut out, self.cs[self.i + 1]); self.i += 2; continue }
            if c == '}' && in_brace { break }
            if c == '$' { let save = self.i; if let Some(n) = self.dollar() { out.push(n); continue } self.i = save; }
            push(&mut out, c); self.i += 1;
        }
        out
    }
    fn int(&mut self) -> Option<u32> { let s = self.i; while self.i < self.cs.len() && self.cs[self.i].is_ascii_digit() { self.i += 1; } if self.i == s { None } else { self.cs[s..self.i].iter().collect::<String>().parse().ok() } }
    fn name(&mut self) -> Option<String> { let s = self.i; if self.i < self.cs.len() && (self.cs[self.i].is_ascii_alphabetic() || self.cs[self.i] == '_') { while self.i < self.cs.len() && (self.cs[self.i].is_ascii_alphanumeric() || self.cs[self.i] == '_') { self.i += 1; } Some(self.cs[s..self.i].iter().collect()) } else { None } }
    fn peek(&self) -> Option<char> { self.cs.get(self.i).copied() }
    /// `/regex/format/options}`: skipped (the value is used as it is)
    fn transform(&mut self) -> bool { let mut slashes = 0; while self.i < self.cs.len() { let c = self.cs[self.i]; if c == '\\' { self.i += 2; continue } if c == '/' { slashes += 1; } else if c == '}' && slashes >= 3 { self.i += 1; return true } self.i += 1; } false }
    fn dollar(&mut self) -> Option<Node> {
        if self.depth >= MAX_DEPTH { return None }
        self.depth += 1;
        let r = self.dollar_in();
        self.depth -= 1;
        r
    }
    fn dollar_in(&mut self) -> Option<Node> {
        self.i += 1;
        if let Some(n) = self.int() { return Some(Node::Tab { idx: n, kids: vec![], choices: vec![], primary: false }) }
        if let Some(name) = self.name() { return Some(Node::Var { name, kids: vec![], default: false }) }
        if self.peek() != Some('{') { return None }
        self.i += 1;
        if let Some(n) = self.int() {
            match self.peek()? {
                '}' => { self.i += 1; Some(Node::Tab { idx: n, kids: vec![], choices: vec![], primary: false }) }
                ':' => { self.i += 1; let kids = self.seq(true); if self.peek() != Some('}') { return None } self.i += 1; Some(Node::Tab { idx: n, kids, choices: vec![], primary: false }) }
                '|' => {
                    self.i += 1; let mut choices = vec![String::new()];
                    loop { let c = self.peek()?; self.i += 1;
                        if c == '\\' { if let Some(x) = self.peek() { choices.last_mut().unwrap().push(x); self.i += 1; } continue }
                        if c == ',' { choices.push(String::new()); continue }
                        if c == '|' { if self.peek() == Some('}') { self.i += 1; break } return None }
                        choices.last_mut().unwrap().push(c);
                    }
                    Some(Node::Tab { idx: n, kids: vec![], choices, primary: false })
                }
                '/' => { if !self.transform() { return None } Some(Node::Tab { idx: n, kids: vec![], choices: vec![], primary: false }) }
                _ => None,
            }
        } else if let Some(name) = self.name() {
            match self.peek()? {
                '}' => { self.i += 1; Some(Node::Var { name, kids: vec![], default: false }) }
                ':' => { self.i += 1; let kids = self.seq(true); if self.peek() != Some('}') { return None } self.i += 1; Some(Node::Var { name, kids, default: true }) }
                '/' => { if !self.transform() { return None } Some(Node::Var { name, kids: vec![], default: false }) }
                _ => None,
            }
        } else { None }
    }
}
fn parse(body: &str) -> Vec<Node> { let mut p = P { cs: body.chars().collect(), i: 0, depth: 0 }; p.seq(false) }

/// One place the cursor stops at (Tab / ⇧Tab move between them): every range of the same number is edited together.
#[derive(Clone, Debug, PartialEq)]
pub struct Stop { pub idx: u32, pub ranges: Vec<std::ops::Range<usize>>, pub choices: Vec<String> }
/// A snippet's text as inserted and its stops (byte offsets in `text`), in the order Tab visits them ($0 last).
#[derive(Clone, Debug, PartialEq)]
pub struct Expansion { pub text: String, pub stops: Vec<Stop> }

/// Where and how a snippet goes in: the indentation of the line (every new line of the snippet starts with it), one
/// indent step for the snippet's tabs, and the values of its variables.
#[derive(Clone, Debug, Default)]
pub struct Ctx { pub indent: String, pub unit: String, pub vars: HashMap<String, String> }

impl Ctx {
    /// The variables a snippet can use, for a file (`selected`: the selection; `line` / `word`: the current line and word).
    #[allow(clippy::too_many_arguments)]
    pub fn new(path: &str, root: &str, selected: &str, line: &str, word: &str, line_index: usize, clipboard: &str, indent: &str, unit: &str) -> Ctx {
        let mut v: HashMap<String, String> = HashMap::new();
        let host = crate::core::remote::host_path(path);
        let name = host.rsplit('/').next().unwrap_or("").to_string();
        let dir = host.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default();
        let hroot = crate::core::remote::host_path(root);
        for (k, x) in [("TM_SELECTED_TEXT", selected.to_string()), ("TM_CURRENT_LINE", line.to_string()), ("TM_CURRENT_WORD", word.to_string()), ("TM_LINE_INDEX", line_index.to_string()), ("TM_LINE_NUMBER", (line_index + 1).to_string()),
            ("TM_FILENAME", name.clone()), ("TM_FILENAME_BASE", name.split('.').next().unwrap_or("").to_string()), ("TM_DIRECTORY", dir.clone()), ("TM_DIRECTORY_BASE", dir.rsplit('/').next().unwrap_or("").to_string()), ("TM_FILEPATH", host.clone()),
            ("RELATIVE_FILEPATH", host.strip_prefix(&format!("{}/", hroot.trim_end_matches('/'))).unwrap_or(&host).to_string()), ("CLIPBOARD", clipboard.to_string()),
            ("WORKSPACE_NAME", hroot.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string()), ("WORKSPACE_FOLDER", hroot.clone()),
            // (0.18.1) the project's folder by the names a task and a debug configuration know it by
            ("projectFolder", hroot.clone()), ("workspaceFolder", hroot.clone()), ("workspaceRoot", hroot.clone())] { v.insert(k.into(), x); }
        let now = jiff::Zoned::now();
        for (k, f) in [("CURRENT_YEAR", "%Y"), ("CURRENT_YEAR_SHORT", "%y"), ("CURRENT_MONTH", "%m"), ("CURRENT_MONTH_NAME", "%B"), ("CURRENT_MONTH_NAME_SHORT", "%b"), ("CURRENT_DATE", "%d"), ("CURRENT_DAY_NAME", "%A"), ("CURRENT_DAY_NAME_SHORT", "%a"), ("CURRENT_HOUR", "%H"), ("CURRENT_MINUTE", "%M"), ("CURRENT_SECOND", "%S"), ("CURRENT_TIMEZONE_OFFSET", "%:z")] { v.insert(k.into(), now.strftime(f).to_string()); }
        v.insert("CURRENT_SECONDS_UNIX".into(), now.timestamp().as_second().to_string());
        v.insert("RANDOM".into(), format!("{:06}", rand::random::<u32>() % 1_000_000)); v.insert("RANDOM_HEX".into(), format!("{:06x}", rand::random::<u32>() & 0xffffff));
        let r: [u8; 16] = rand::random(); let mut r = r; r[6] = (r[6] & 0x0f) | 0x40; r[8] = (r[8] & 0x3f) | 0x80; let h = hex::encode(r);
        v.insert("UUID".into(), format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]));
        let (lc, bs, be) = comments_of(path);
        v.insert("LINE_COMMENT".into(), lc.into()); v.insert("BLOCK_COMMENT_START".into(), bs.into()); v.insert("BLOCK_COMMENT_END".into(), be.into());
        Ctx { indent: indent.into(), unit: unit.into(), vars: v }
    }
}
/// A file's comments: (line comment, block start, block end).
pub fn comments_of(path: &str) -> (&'static str, &'static str, &'static str) {
    let l = langs_of(path);
    match l.first().copied().unwrap_or("") {
        "python" | "shellscript" | "yaml" | "ruby" => ("#", "\"\"\"", "\"\"\""), "html" | "markdown" | "vue" | "svelte" | "blade" => ("<!--", "<!--", "-->"), "css" | "scss" | "less" => ("/*", "/*", "*/"), "sql" => ("--", "/*", "*/"),
        _ => ("//", "/*", "*/"),
    }
}

struct R<'a> { out: String, stops: BTreeMap<u32, Vec<std::ops::Range<usize>>>, choices: HashMap<u32, Vec<String>>, places: HashMap<u32, Vec<Node>>, ctx: &'a Ctx, unknown: u32,
    /// (0.9.1 review) the placeholders being written: one inside itself (`${1:x$1}`, `${1:${2:$1}}`) is left out
    active: Vec<u32> }
impl R<'_> {
    fn text(&mut self, t: &str) { for c in t.chars() { match c { '\n' => { self.out.push('\n'); let i = self.ctx.indent.clone(); self.out.push_str(&i); } '\t' => { let u = self.ctx.unit.clone(); self.out.push_str(&u) } c => self.out.push(c) } } }
    /// the indentation of the line being written (a value of several lines keeps it on each)
    fn line_ws(&self) -> String { match self.out.rfind('\n') { Some(p) => self.out[p + 1..].chars().take_while(|c| *c == ' ' || *c == '\t').collect(), None => self.ctx.indent.clone() } }
    fn value(&mut self, v: &str) { let ws = self.line_ws(); let mut first = true; for l in v.split('\n') { if !first { self.out.push('\n'); self.out.push_str(&ws); } self.out.push_str(l); first = false; } }
    fn nodes(&mut self, ns: &[Node], record: bool) {
        for n in ns { if self.out.len() > MAX_OUT { return } match n {
            Node::Text(t) => self.text(t),
            Node::Tab { idx, kids, choices, primary } => {
                if self.active.contains(idx) { continue }
                let start = self.out.len();
                self.active.push(*idx);
                if !choices.is_empty() { let c = choices[0].clone(); self.text(&c); if record { self.choices.insert(*idx, choices.clone()); } }
                else if *primary { self.nodes(kids, record) }
                else if let Some(p) = self.places.get(idx).cloned() { self.nodes(&p, false) }
                self.active.pop();
                if record { self.stops.entry(*idx).or_default().push(start..self.out.len()); }
            }
            Node::Var { name, kids, default } => match self.ctx.vars.get(name).cloned() {
                Some(v) if !v.is_empty() || !*default => self.value(&v),
                _ if *default => self.nodes(kids, record),
                // a variable Tern does not know: its name, as a place to type over
                _ => { let start = self.out.len(); self.out.push_str(name); if record { self.unknown += 1; self.stops.entry(10_000 + self.unknown).or_default().push(start..self.out.len()); } }
            },
        } }
    }
}
/// Mark the first placeholder of each number (the others show its text) and collect them.
fn mark(ns: &mut [Node], places: &mut HashMap<u32, Vec<Node>>) {
    for n in ns.iter_mut() { match n {
        Node::Tab { idx, kids, choices, primary } => { if (!kids.is_empty() || !choices.is_empty()) && !places.contains_key(idx) { *primary = true; places.insert(*idx, kids.clone()); mark(kids, places); } }
        Node::Var { kids, .. } => mark(kids, places),
        Node::Text(_) => {}
    } }
}

/// A snippet body as text with its stops. Without `$0` the last stop is the end.
pub fn expand(body: &str, ctx: &Ctx) -> Expansion {
    let mut ns = parse(body);
    let mut places = HashMap::new(); mark(&mut ns, &mut places);
    let mut r = R { out: String::new(), stops: BTreeMap::new(), choices: HashMap::new(), places, ctx, unknown: 0, active: vec![] };
    r.nodes(&ns, true);
    let end = r.out.len();
    let mut stops: Vec<Stop> = r.stops.iter().filter(|(i, _)| **i != 0).map(|(i, rs)| Stop { idx: *i, ranges: rs.clone(), choices: r.choices.get(i).cloned().unwrap_or_default() }).collect();
    stops.push(Stop { idx: 0, ranges: r.stops.get(&0).cloned().unwrap_or_else(|| vec![end..end]), choices: r.choices.get(&0).cloned().unwrap_or_default() });
    Expansion { text: r.out, stops }
}
/// Whether a body uses the clipboard (it is read only then: reading it is not free, and private).
pub fn uses_clipboard(body: &str) -> bool { body.contains("$CLIPBOARD") || body.contains("${CLIPBOARD") }
/// The body as plain text (completion's detail, the lists' preview): placeholders filled, no variables resolved.
pub fn preview(body: &str) -> String { expand(body, &Ctx { indent: String::new(), unit: "    ".into(), vars: HashMap::new() }).text }

/// Surround With: the snippets that wrap the selection ($TM_SELECTED_TEXT), and a region and (for markup) a tag.
pub fn surround_for(path: &str, project: &[Snippet], user: &[Snippet]) -> Vec<Snippet> {
    let mut v: Vec<Snippet> = for_file(path, project, user).into_iter().filter(|s| s.body.contains("TM_SELECTED_TEXT")).cloned().collect();
    let langs = langs_of(path);
    let markup = langs.iter().any(|l| ["html", "blade", "vue", "svelte", "javascriptreact", "typescriptreact", "markdown", "php"].contains(l));
    if markup { v.push(Snippet { name: "Tag".into(), prefix: vec!["tag".into()], body: "<${1:div}>$TM_SELECTED_TEXT</${1:div}>$0".into(), description: "<tag>…</tag>".into(), scope: vec![], source: "Built-in".into() }); }
    let region = match langs.first().copied().unwrap_or("") {
        "html" | "blade" | "vue" | "svelte" | "markdown" => "<!-- #region ${1:name} -->\n$TM_SELECTED_TEXT\n<!-- #endregion -->$0",
        "python" => "# region ${1:name}\n$TM_SELECTED_TEXT\n# endregion$0",
        "php" | "csharp" => "#region ${1:name}\n$TM_SELECTED_TEXT\n#endregion$0",
        "css" | "scss" | "less" => "/* #region ${1:name} */\n$TM_SELECTED_TEXT\n/* #endregion */$0",
        "shellscript" | "yaml" | "ruby" => "# region ${1:name}\n$TM_SELECTED_TEXT\n# endregion$0",
        // folding markers for C-like languages
        _ => "// #region ${1:name}\n$TM_SELECTED_TEXT\n// #endregion$0",
    };
    v.push(Snippet { name: "Region".into(), prefix: vec!["region".into()], body: region.into(), description: "A foldable region".into(), scope: vec![], source: "Built-in".into() });
    v
}

/// Surround's text for the selected lines: the lines' common indentation taken off (the snippet puts its own back) and
/// that indentation, to insert the snippet with.
pub fn dedent(sel: &str) -> (String, String) {
    let ws = |l: &str| l.chars().take_while(|c| *c == ' ' || *c == '\t').count();
    let common = sel.lines().filter(|l| !l.trim().is_empty()).map(ws).min().unwrap_or(0);
    let first = sel.lines().next().unwrap_or("");
    let indent: String = first.chars().take(common).collect();
    let body = sel.split('\n').map(|l| if l.trim().is_empty() { "" } else { l.get(common..).unwrap_or(l.trim_start()) }).collect::<Vec<_>>().join("\n");
    (body.trim_end_matches('\n').to_string(), indent)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ctx() -> Ctx { let mut c = Ctx { indent: String::new(), unit: "    ".into(), vars: HashMap::new() }; c.vars.insert("TM_FILENAME".into(), "user.php".into()); c.vars.insert("TM_SELECTED_TEXT".into(), String::new()); c }
    fn texts(e: &Expansion) -> Vec<(u32, Vec<&str>)> { e.stops.iter().map(|s| (s.idx, s.ranges.iter().map(|r| &e.text[r.clone()]).collect())).collect() }

    #[test]
    fn tab_stops_placeholders_and_the_end() {
        let e = expand("for (${1:i} = 0; $1 < ${2:n}; $1++) {\n\t$0\n}", &ctx());
        assert_eq!(e.text, "for (i = 0; i < n; i++) {\n    \n}");
        assert_eq!(texts(&e), vec![(1, vec!["i", "i", "i"]), (2, vec!["n"]), (0, vec![""])]);
        assert_eq!(e.stops.last().unwrap().ranges[0].start, "for (i = 0; i < n; i++) {\n    ".len());
        // no $0: the end; nested placeholders; escapes
        let e = expand("a ${1:b ${2:c}} \\$x \\} $3", &ctx());
        assert_eq!(e.text, "a b c $x } ");
        assert_eq!(texts(&e), vec![(1, vec!["b c"]), (2, vec!["c"]), (3, vec![""]), (0, vec![""])]);
        // a placeholder written later than its first plain use is still shown everywhere
        let e = expand("$1 = ${1:x}", &ctx()); assert_eq!(e.text, "x = x");
        // choices: the first is written, all are offered
        let e = expand("${1|one,two,thr\\,ee|}", &ctx());
        assert_eq!(e.text, "one"); assert_eq!(e.stops[0].choices, vec!["one", "two", "thr,ee"]);
        // what does not parse stays as it is
        assert_eq!(expand("cost: $ 5 and ${oops", &ctx()).text, "cost: $ 5 and ${oops");
    }

    /// (0.9.1 review) A placeholder inside itself (`${1:x$1}` crashed the app: endless recursion), cycles, deep nesting,
    /// growth and malformed bodies: never a hang or a panic.
    #[test]
    fn no_snippet_body_can_hang_or_crash() {
        let e = expand("${1:x$1}", &ctx());
        assert_eq!(e.text, "x", "the self-reference is left out");
        assert_eq!(texts(&e)[0], (1, vec!["x"]));
        assert_eq!(expand("${1:a${2:b$1}}", &ctx()).text, "ab");
        assert_eq!(expand("${1:a${2:b$2}} $2", &ctx()).text, "ab b");
        let deep = "${1:".repeat(5000) + &"}".repeat(5000);
        let _ = expand(&deep, &ctx());
        let deep_vars = "${TM_SELECTED_TEXT:".repeat(5000) + "x" + &"}".repeat(5000);
        let _ = expand(&deep_vars, &ctx());
        // each level four times the one before: stopped long before it gets big
        let mut b = String::from("${1:aaaaaaaaaaaaaaaa}");
        for i in 2..30 { b.push_str(&format!("${{{i}:{}}}", format!("${}", i - 1).repeat(4))); }
        assert!(expand(&b, &ctx()).text.len() <= MAX_OUT + 64 * 1024);
        for body in ["${", "${1", "${1:", "${1|a,b", "${1|a,b|", "$99999999999999999999", "${99999999999999999999:x}", "${4294967295:x}", "${1/(a/b/", "${X/(a", "\\", "$", "${:}", "${1:${2:${3}", "}}}}", "${1|\\", "€${1:ü}€"] {
            let e = expand(body, &ctx());
            assert!(e.stops.iter().all(|st| st.ranges.iter().all(|r| r.end <= e.text.len() && e.text.is_char_boundary(r.start) && e.text.is_char_boundary(r.end))), "{body:?}");
            let _ = preview(body);
        }
        assert!(uses_clipboard("x ${CLIPBOARD} y") && uses_clipboard("$CLIPBOARD") && !uses_clipboard("$1 clip"));
    }

    #[test]
    fn variables_are_filled_and_lines_indented() {
        let mut c = ctx(); c.indent = "  ".into();
        let e = expand("class ${1:$TM_FILENAME_BASE} {\n\t$0\n}", &Ctx { vars: Ctx::new("/p/src/User.php", "/p", "", "", "", 0, "clip", "  ", "    ").vars, ..c.clone() });
        assert_eq!(e.text, "class User {\n      \n  }");
        assert_eq!(texts(&e)[0], (1, vec!["User"]));
        let v = Ctx::new("/p/src/User.php", "/p", "sel", "line", "w", 4, "clip", "", "\t").vars;
        assert_eq!(v["TM_FILENAME"], "User.php"); assert_eq!(v["RELATIVE_FILEPATH"], "src/User.php"); assert_eq!(v["CLIPBOARD"], "clip"); assert_eq!(v["TM_LINE_NUMBER"], "5");
        assert_eq!(v["CURRENT_YEAR"].len(), 4); assert_eq!(v["UUID"].len(), 36); assert_eq!(v["WORKSPACE_NAME"], "p"); assert_eq!(v["LINE_COMMENT"], "//"); assert!(["projectFolder", "workspaceFolder", "workspaceRoot"].iter().all(|n| v[*n] == v["WORKSPACE_FOLDER"]));
        // an empty variable with a default uses the default; an unknown one is a place to type its name over
        let e = expand("${TM_SELECTED_TEXT:pass} $NOPE", &ctx());
        assert_eq!(e.text, "pass NOPE"); assert_eq!(e.stops[0].ranges, vec![5..9]);
        // a value of several lines keeps the line's indentation
        let mut c = ctx(); c.vars.insert("TM_SELECTED_TEXT".into(), "a();\nb();".into());
        assert_eq!(expand("if (x) {\n\t$TM_SELECTED_TEXT\n}", &c).text, "if (x) {\n    a();\n    b();\n}");
    }

    #[test]
    fn snippet_files_are_read() {
        let f = r#"{
            // a comment
            "Print": { "scope": "javascript,typescript", "prefix": ["log", "clg"], "body": ["console.log('$1');", "$2"], "description": "Log output", },
            /* block */ "No prefix": { "body": "x" },
            "Every file": { "prefix": "hdr", "body": "// $CURRENT_YEAR" },
        }"#;
        let s = parse_file(f, &[], "Project").unwrap();
        assert_eq!(s.len(), 2);
        let p = s.iter().find(|x| x.name == "Print").unwrap();
        assert_eq!(p.prefix, vec!["log", "clg"]); assert_eq!(p.body, "console.log('$1');\n$2"); assert_eq!(p.scope, vec!["javascript", "typescript"]);
        assert!(s.iter().find(|x| x.name == "Every file").unwrap().scope.is_empty());
        // a project that has some for another editor
        let d = std::env::temp_dir().join(format!("tern-snip-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(d.join(".vscode")).unwrap();
        std::fs::write(d.join(".vscode/team.code-snippets"), f).unwrap(); std::fs::write(d.join(".vscode/settings.json"), "{}").unwrap();
        let ps = project_here(&d.to_string_lossy());
        assert_eq!(ps.len(), 2); assert!(ps.iter().all(|x| x.source == "Project"));
        // its own come first, and win on the same name
        std::fs::create_dir_all(d.join(".tern/snippets")).unwrap(); std::fs::write(d.join(".tern/snippets/web.json"), r#"{"Print": {"prefix": "own", "body": "x", "scope": "javascript,typescript"}, "Mine": {"prefix": "m", "body": "y"}}"#).unwrap();
        assert_eq!(project_here(&d.to_string_lossy()).iter().map(|s| (s.name.clone(), s.prefix[0].clone())).collect::<Vec<_>>(), [("Print", "own"), ("Mine", "m"), ("Every file", "hdr")].map(|(a, b)| (a.to_string(), b.to_string())));
        let ts = for_file("/x/a.ts", &ps, &[]);
        assert_eq!(ts.first().map(|x| x.name.as_str()), Some("Print"), "the project's before the built-in ones");
        assert!(for_file("/x/a.py", &ps, &[]).iter().all(|x| x.name != "Print"), "not for Python");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn every_built_in_set_reads_and_expands() {
        let b = builtin();
        for lang in ["php", "blade", "javascript", "typescript", "typescriptreact", "python", "go", "rust", "java", "kotlin", "html", "css", "markdown"] {
            assert!(b.iter().any(|s| s.scope.iter().any(|x| x == lang)), "a set for {lang}");
        }
        for s in b { let e = expand(&s.body, &ctx()); assert!(!e.text.contains("${"), "{}: {}", s.name, e.text); assert!(e.stops.iter().all(|st| st.ranges.iter().all(|r| r.end <= e.text.len()))); }
        // Laravel's route keeps its braces
        let r = b.iter().find(|s| s.prefix.contains(&"Route::get".to_string())).unwrap();
        assert_eq!(expand(&r.body, &ctx()).text, "Route::get('/', function () {\n    \n});");
    }

    #[test]
    fn a_prefix_before_the_cursor_is_found_as_a_word() {
        let own = vec![UserSnippet { lang: "php".into(), name: "mine".into(), prefix: "iff".into(), body: "if".into(), description: String::new() }.to_snippet()];
        let all = for_file("/p/a.php", &[], &own);
        assert_eq!(at_prefix(&all, "    foreach").map(|x| (x.0.name.as_str(), x.1)), Some(("foreach", 7)));
        assert_eq!(at_prefix(&all, "x = iff").map(|x| x.0.name.as_str()), Some("mine"));
        assert!(at_prefix(&all, "elif").is_none(), "inside a word: no");
        assert!(at_prefix(&all, "if ").is_none());
        // (0.18.2) a member's name is no prefix
        for l in ["$x->if", "$x?->if", "A::if", "a.if", "a?.if"] { assert!(at_prefix(&all, l).is_none(), "{l}"); } for l in ["'a'.if", "'a' . if", "0..if", "x ? a :if"] { assert!(at_prefix(&all, l).is_some(), "{l}"); }
        assert_eq!(at_prefix(&for_file("/p/a.blade.php", &[], &[]), "  b:if").map(|x| x.1), Some(4));
        assert_eq!(typed_word("  $x = Route::g"), "Route::g"); assert_eq!(typed_word("foo "), "");
        // (0.9.1 review) "!" only as a word of its own, and the HTML set not in plain PHP files
        let html = for_file("/p/index.html", &[], &[]);
        assert_eq!(at_prefix(&html, "!").map(|x| x.1), Some(1));
        assert_eq!(at_prefix(&html, "  !").map(|x| x.1), Some(1));
        assert!(at_prefix(&html, "Hello!").is_none(), "after a word: no");
        assert!(for_file("/p/a.php", &[], &[]).iter().all(|s| !s.prefix.contains(&"!".to_string())), "no HTML boilerplate in a PHP file");
        assert!(for_file("/p/a.blade.php", &[], &[]).iter().any(|s| s.prefix.contains(&"!".to_string())), "a Blade template has it");
    }

    #[test]
    fn surround_wraps_the_selected_lines() {
        let items = surround_for("/p/a.ts", &[], &[]);
        for n in ["if", "for…of", "try / catch", "Region"] { assert!(items.iter().any(|s| s.name == n), "{n}"); }
        assert!(surround_for("/p/a.html", &[], &[]).iter().any(|s| s.name == "Tag"));
        let (body, indent) = dedent("    a();\n      b();\n");
        assert_eq!((body.as_str(), indent.as_str()), ("a();\n  b();", "    "));
        let iff = items.iter().find(|s| s.name == "if").unwrap();
        let mut c = ctx(); c.indent = indent.clone(); c.vars.insert("TM_SELECTED_TEXT".into(), body);
        let e = expand(&iff.body, &c);
        assert_eq!(format!("{indent}{}", e.text), "    if (condition) {\n        a();\n          b();\n    }");
        assert_eq!(texts(&e)[0], (1, vec!["condition"]));
        let tag = surround_for("/p/a.html", &[], &[]).into_iter().find(|s| s.name == "Tag").unwrap();
        let mut c = ctx(); c.vars.insert("TM_SELECTED_TEXT".into(), "hi".into());
        let e = expand(&tag.body, &c); assert_eq!(e.text, "<div>hi</div>"); assert_eq!(texts(&e)[0], (1, vec!["div", "div"]), "both names are typed together");
    }
}
