//! A file's structure without a language server (File Structure, breadcrumbs): its classes, functions, methods,
//! constants and properties (the same patterns as Go to Symbol, core/symscan.rs), each with where its block ends and
//! how deep it sits, and a Markdown file's headings. Light (one pass over the text, no index), always on, and computed
//! where the project is: in-process for this Mac's projects (off the window's thread), on the other machine for its
//! projects (host op `outline`).
use serde::{Deserialize, Serialize};

/// One entry: name, kind (symscan's words), first and last line (1-based), and depth (0: top level).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item { pub name: String, pub kind: String, pub line: u32, pub end: u32, pub depth: u8 }

/// How a language's blocks end.
#[derive(Clone, Copy, PartialEq)]
enum Blocks { Braces, Indent }
fn blocks_of(path: &str) -> Blocks {
    match super::symscan::ext_of(path).to_ascii_lowercase().as_str() { "py" | "pyi" | "rb" | "rake" | "ex" | "exs" | "lua" | "yml" | "yaml" => Blocks::Indent, _ => Blocks::Braces }
}

/// Whether a file can have a structure (its language has patterns, or it is Markdown): the rest is never read.
pub fn supported(path: &str) -> bool { super::symscan::has_patterns(path) || matches!(super::symscan::ext_of(path).to_ascii_lowercase().as_str(), "md" | "markdown" | "mdx") }
/// A file's outline (in the order of the file). Files larger than 4 MB, or without patterns, have none.
pub fn outline(path: &str, text: &str) -> Vec<Item> {
    if text.len() > 4 << 20 { return vec![] }
    let ext = super::symscan::ext_of(path).to_ascii_lowercase();
    if matches!(ext.as_str(), "md" | "markdown" | "mdx") { return headings(text) }
    let found = super::symscan::scan(path, text);
    if found.is_empty() { return vec![] }
    let lines: Vec<&str> = text.lines().collect();
    let ends: Vec<u32> = match blocks_of(path) {
        Blocks::Braces => { let depth = depths(&lines, &ext, false); found.iter().map(|f| brace_end(&lines, &depth, f.line)).collect() }
        Blocks::Indent => found.iter().map(|f| indent_end(&lines, f.line)).collect(),
    };
    let mut items: Vec<Item> = found.into_iter().zip(ends).map(|(f, end)| Item { name: f.name, kind: super::symscan::kind_name(f.kind).to_string(), line: f.line, end: end.max(f.line), depth: 0 }).collect();
    items.sort_by_key(|i| (i.line, std::cmp::Reverse(i.end)));
    // depth: how many entries before it hold it (a stack of the open ones)
    let mut open: Vec<u32> = vec![];
    for it in items.iter_mut() {
        while open.last().is_some_and(|&e| e < it.line) { open.pop(); }
        it.depth = open.len().min(255) as u8;
        // only a block that spans lines holds others
        if it.end > it.line { open.push(it.end); }
    }
    items
}

/// (0.18.1) What a line says to a file's structure and its ▶ (core/runnables.rs): how far it is indented, and its braces,
/// quotes, comment marks and `;` with "something" between them. An edit inside one line that leaves this as it was changes
/// neither, so nothing is read again for it (most keys: a word, a number, a comment). None: the line has more to say (a name
/// in it, an attribute, a character literal…), the file is to be read again.
pub fn line_says(path: &str, line: &str) -> Option<String> {
    // (an empty line: as the last one it is none yet)
    let t = line.trim(); if t.is_empty() { return (!line.is_empty()).then(String::new) }
    let ext = super::symscan::ext_of(path).to_ascii_lowercase();
    // (what is looked for by its words: attributes and headings, `package main`, `if __name__`, Java's routes and the class after them, `end`)
    if line.len() > 900 || line.contains(['\'', '#', '@', '~', '\u{b}', '\u{c}', '\r']) || ["__", "class", "interface"].iter().any(|w| line.contains(w)) || ["package", "end", ")"].iter().any(|w| t.starts_with(w)) || !super::symscan::scan(path, line).is_empty() { return None }
    if matches!(ext.as_str(), "md" | "markdown" | "mdx") && t.starts_with('`') { return None }
    // (PHP's heredoc: its beginning, and what may be the word that ends it)
    if ext == "php" && (line.contains("<<<") || ends_here(t)) { return None }
    let mut out: String = line.chars().take_while(|c| c.is_whitespace()).collect();
    // (JavaScript's patterns: a `/` that begins one, and what decides where it ends)
    let begins: Vec<usize> = if is_js(&ext) { t.match_indices('/').map(|x| x.0).filter(|&i| pattern(t.as_bytes(), i).is_some()).collect() } else { vec![] };
    for (i, c) in t.char_indices() { if begins.contains(&i) { out.push('r'); } if "{}\"`/*\\;".contains(c) || !begins.is_empty() && matches!(c, '[' | ']') { out.push(c); } else if !out.ends_with('.') { out.push('.'); } }
    Some(out)
}
/// The entries that hold a line (1-based), outermost first: the breadcrumbs at the cursor.
pub fn path_at(items: &[Item], line: u32) -> Vec<&Item> {
    let mut out: Vec<&Item> = vec![];
    for it in items {
        if it.line > line { break }
        if it.line <= line && line <= it.end {
            while out.last().is_some_and(|o| o.depth >= it.depth) { out.pop(); }
            out.push(it);
        }
    }
    out
}

/// Markdown: `#` headings (not inside ``` fences), nested by level.
fn headings(text: &str) -> Vec<Item> {
    let mut out: Vec<(u8, Item)> = vec![]; let mut fence = false;
    let n = text.lines().count() as u32;
    for (i, l) in text.lines().enumerate() {
        let t = l.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") { fence = !fence; continue }
        if fence || !t.starts_with('#') { continue }
        let level = t.chars().take_while(|c| *c == '#').count();
        if level > 6 || !t[level..].starts_with(' ') { continue }
        let name = t[level..].trim().trim_end_matches('#').trim().to_string();
        if name.is_empty() { continue }
        out.push((level as u8, Item { name, kind: "heading".into(), line: i as u32 + 1, end: n, depth: 0 }));
    }
    // a heading ends before the next one of its level or higher; depth: the open ones above it
    for k in 0..out.len() {
        let lv = out[k].0;
        if let Some(next) = out[k + 1..].iter().find(|x| x.0 <= lv) { out[k].1.end = next.1.line.saturating_sub(1).max(out[k].1.line); }
    }
    let mut stack: Vec<u8> = vec![];
    out.into_iter().map(|(lv, mut it)| { while stack.last().is_some_and(|&s| s >= lv) { stack.pop(); } it.depth = stack.len() as u8; stack.push(lv); it }).collect()
}

/// Languages where `'` starts a character literal, not a string (`'x'`, `'\n'`, `'\u{1F600}'`): Rust (whose `'a` and
/// `'static` are lifetimes, and loop labels `'outer:`), C / C++ / Objective-C, Java, Kotlin, Scala, Go, C#, Swift, Zig.
fn char_quotes(ext: &str) -> bool { matches!(ext, "rs" | "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" | "m" | "mm" | "java" | "kt" | "kts" | "scala" | "go" | "cs" | "swift" | "zig") }
/// The length of a character literal that starts at `i` (a `'`), when one closes there: `'x'` (any one character),
/// `'\n'`, `'\''`, `'\x41'`, `'\u{..}'`. None: a lifetime, a label or a lone apostrophe (nothing to skip).
fn char_literal(b: &[u8], i: usize) -> Option<usize> {
    let at = |k: usize| b.get(i + k).copied();
    if at(1) == Some(b'\\') {
        if at(2) == Some(b'u') && at(3) == Some(b'{') { let close = (4..14).find(|&k| at(k) == Some(b'}'))?; return (at(close + 1) == Some(b'\'')).then_some(close + 2) }
        if at(2) == Some(b'x') { return (at(5) == Some(b'\'')).then_some(6) }
        if matches!(at(2), Some(b'0'..=b'7')) && at(5) == Some(b'\'') && matches!(at(3), Some(b'0'..=b'7')) { return Some(6) } // C's '\033'
        return (at(2).is_some() && at(3) == Some(b'\'')).then_some(4)
    }
    let c = at(1)?;
    if c == b'\'' || c == b'\n' { return None }
    // one character, of however many bytes
    let n = if c < 0x80 { 1 } else if c >= 0xF0 { 4 } else if c >= 0xE0 { 3 } else { 2 };
    (at(1 + n) == Some(b'\'')).then_some(n + 2)
}
/// Whether a language's blocks are in braces.
pub fn braces(path: &str) -> bool { blocks_of(path) == Blocks::Braces }
/// How many brackets of every kind are open at the end of each line (see `depths`).
pub fn bracket_depths(path: &str, lines: &[&str]) -> Vec<i32> { depths(lines, &super::symscan::ext_of(path).to_ascii_lowercase(), true) }
/// The brace depth at the end of each line (`all`: of every bracket), without what is in strings, comments, PHP's heredocs and
/// JavaScript's patterns.
fn depths(lines: &[&str], ext: &str, all: bool) -> Vec<i32> {
    let hash = matches!(ext, "php" | "sh" | "bash" | "zsh" | "rb" | "rake" | "py" | "pyi" | "ex" | "exs" | "yml" | "yaml"); let chars = char_quotes(ext); let slash = !matches!(ext, "py" | "pyi" | "rb" | "rake" | "ex" | "exs" | "yml" | "yaml" | "sh" | "bash" | "zsh");
    let js = is_js(ext);
    let mut d = 0i32; let mut out = Vec::with_capacity(lines.len());
    let mut block = false; // inside /* */
    let mut tmpl = false; // inside a JS template string (spans lines)
    let mut here: Option<&str> = None; // inside a PHP heredoc, up to this word
    for l in lines {
        let b = l.as_bytes(); let mut i = 0;
        if let Some(w) = here { let t = l.trim_start(); if !t.starts_with(w) || t[w.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_') || !ends_here(t) { out.push(d); continue } here = None; i = l.len() - t.len() + w.len(); }
        let mut q: u8 = if tmpl { b'`' } else { 0 };
        while i < b.len() {
            let c = b[i];
            if block { if c == b'*' && b.get(i + 1) == Some(&b'/') { block = false; i += 2; continue } i += 1; continue }
            if q != 0 { if c == b'\\' { i += 2; continue } if c == q { q = 0; } i += 1; continue }
            match c {
                // a character literal is skipped whole; a lifetime ('a, 'static) or a label is just a mark
                b'\'' if chars => { i += char_literal(b, i).unwrap_or(1); continue }
                b'"' | b'\'' | b'`' => q = c,
                b'/' if slash && b.get(i + 1) == Some(&b'/') => break,
                b'/' if slash && b.get(i + 1) == Some(&b'*') => { block = true; i += 2; continue }
                b'/' if js && let Some(n) = pattern(b, i) => { i += n; continue }
                // (not `$#`, `${#a}` of a shell; `#[` is PHP's attribute)
                b'#' if hash && (i == 0 || matches!(b[i - 1], b' ' | b'\t' | b';' | b'{' | b'}' | b'(' | b')' | b',') && !(b[i - 1] == b'{' && i > 1 && b[i - 2] == b'$')) && !(ext == "php" && b.get(i + 1) == Some(&b'[')) => break,
                b'<' if ext == "php" && b[i..].starts_with(b"<<<") => { let w = l[i + 3..].trim_start().trim_start_matches(['"', '\'']); let w = &w[..w.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(w.len())]; if !w.is_empty() { here = Some(w); break } }
                b'{' => d += 1,
                b'}' => d -= 1,
                b'(' | b'[' if all => d += 1,
                b')' | b']' if all => d -= 1,
                _ => {}
            }
            i += 1;
        }
        // a quote left open ends with its line, except a template string
        tmpl = q == b'`';
        out.push(d);
    }
    out
}
/// Whether a line can end a heredoc: a word (or what is left after it) with nothing but `;`, `,`, `)` or `]` behind it.
fn ends_here(t: &str) -> bool { let r = t.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_').trim_end(); r.is_empty() || r.starts_with([';', ',', ')', ']']) }
fn is_js(ext: &str) -> bool { matches!(ext, "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts" | "vue" | "svelte") }
/// The length of a JavaScript pattern (`/["{]/g`) that starts at `i` (a `/` where a value can start and that closes on its line).
fn pattern(b: &[u8], i: usize) -> Option<usize> {
    let p = b[..i].trim_ascii_end(); let word = p.iter().rposition(|c| !c.is_ascii_alphanumeric()).map_or(p, |k| &p[k + 1..]);
    if !(p.is_empty() || b"(=,:[!&|?{};+->~^%*".contains(p.last()?) || matches!(word, b"return" | b"typeof" | b"case" | b"in" | b"of")) { return None }
    let (mut k, mut class) = (i + 1, false);
    while k < b.len() { match b[k] { b'\\' => k += 1, b'[' => class = true, b']' => class = false, b'/' if !class => return Some(k + 1 - i), _ => {} } k += 1; }
    None
}
/// Where a block that starts on `line` (1-based) ends: the line where the depth comes back to what it was before it,
/// after its `{` (looked for on its first three lines, before a `;`). No body (a constant, a property, an abstract
/// method): its own line.
fn brace_end(lines: &[&str], depth: &[i32], line: u32) -> u32 {
    let k = line as usize - 1;
    if k >= lines.len() { return line }
    let before = if k == 0 { 0 } else { depth[k - 1] };
    // the body opens on this line or within the next two (a signature over several lines)
    let mut opened = None;
    for j in k..(k + 3).min(lines.len()) {
        let l = lines[j];
        if l.contains('{') || depth[j] > before { opened = Some(j); break }
        if l.trim_end().ends_with(';') { return line }
    }
    let Some(o) = opened else { return line };
    let mut up = false;
    for (j, d) in depth.iter().enumerate().skip(o) { if *d > before { up = true; } if *d <= before && (up || j == o) { return j as u32 + 1 } }
    lines.len() as u32
}
/// Where an indented block (Python, Ruby, Elixir, Lua) that starts on `line` ends: before the next line indented as
/// much or less (a closing `end` / `)` at its indentation belongs to it).
fn indent_end(lines: &[&str], line: u32) -> u32 {
    let k = line as usize - 1;
    let ind = |l: &str| l.len() - l.trim_start().len();
    let Some(first) = lines.get(k) else { return line };
    let own = ind(first);
    let mut last = k;
    for (j, l) in lines.iter().enumerate().skip(k + 1) {
        if l.trim().is_empty() { continue }
        if ind(l) <= own {
            let t = l.trim();
            if t == "end" || t.starts_with("end ") || t.starts_with("end)") || t == ")" || t == "end," { last = j; }
            break
        }
        last = j;
    }
    last as u32 + 1
}

/// A file's outline where it is: `text` is what the editor shows (unsaved edits included); None: the file as saved
/// there. A file of another machine is outlined there. Waits (not for the window's thread).
pub fn outline_any(path: &str, text: Option<&str>) -> Result<Vec<Item>, String> {
    if super::remote::is_remote(path) {
        // (0.9.1) unsaved text the other machine has from the last question: only the edit since goes (a letter typed
        // sends a letter); it answers "no-base" when it does not have that text (restarted, another device), and an
        // older Tern there does not know the question: then the whole text, as before
        let Some(t) = text else { SENT.lock().unwrap().remove(path); return super::remote::call_as::<Vec<Item>>(path, "outline", serde_json::json!({"path": path, "text": text})) };
        let prev = SENT.lock().unwrap().get(path).cloned();
        if let Some(prev) = prev {
            let (s, e, new) = super::lsp::byte_change(&prev, t).unwrap_or((0, 0, ""));
            if let Ok(v) = super::remote::call_as::<Vec<Item>>(path, "outline_edit", serde_json::json!({"path": path, "base": text_hash(&prev), "start": s, "end": e, "text": new})) { SENT.lock().unwrap().insert(path.to_string(), t.to_string()); return Ok(v) }
        }
        #[cfg(test)] FULL_SENDS.with(|n| n.set(n.get() + 1));
        let v = super::remote::call_as::<Vec<Item>>(path, "outline", serde_json::json!({"path": path, "text": text}))?;
        let mut m = SENT.lock().unwrap(); if m.len() > 64 { m.clear(); } m.insert(path.to_string(), t.to_string());
        return Ok(v)
    }
    outline_here(path, text)
}
/// The unsaved texts last sent to another machine for its outline (one per file, a few at most).
static SENT: std::sync::Mutex<std::collections::BTreeMap<String, String>> = std::sync::Mutex::new(std::collections::BTreeMap::new());
/// What the other machine was sent, for an outline asked as an edit: the texts it was given (kept a short while).
static HAVE: std::sync::Mutex<std::collections::BTreeMap<String, String>> = std::sync::Mutex::new(std::collections::BTreeMap::new());
#[cfg(test)] thread_local! { pub static FULL_SENDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
pub fn text_hash(t: &str) -> String { use std::hash::{Hash, Hasher}; let mut h = std::collections::hash_map::DefaultHasher::new(); t.hash(&mut h); format!("{:x}", h.finish()) }
/// (host) The outline of unsaved text given whole: kept for the edits that follow.
pub fn outline_kept(path: &str, text: Option<&str>) -> Result<Vec<Item>, String> {
    match text { Some(t) => { let mut m = HAVE.lock().unwrap(); if m.len() > 64 { m.clear(); } m.insert(path.to_string(), t.to_string()); } None => { HAVE.lock().unwrap().remove(path); } }
    outline_here(path, text)
}
/// (host) The outline of the kept text with one edit (bytes `start..end` replaced): Err "no-base" when this machine
/// does not have the text the edit was made on.
pub fn outline_edit(path: &str, base: &str, start: usize, end: usize, new: &str) -> Result<Vec<Item>, String> {
    let mut m = HAVE.lock().unwrap();
    let Some(old) = m.get(path).filter(|o| text_hash(o) == base) else { return Err("no-base".into()) };
    if start > end || end > old.len() || !old.is_char_boundary(start) || !old.is_char_boundary(end) { return Err("no-base".into()) }
    let t = format!("{}{new}{}", &old[..start], &old[end..]);
    let items = outline(path, &t);
    m.insert(path.to_string(), t);
    Ok(items)
}
pub fn outline_here(path: &str, text: Option<&str>) -> Result<Vec<Item>, String> {
    match text { Some(t) => Ok(outline(path, t)), None => { let t = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?; Ok(outline(path, &t)) } }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn names(v: &[Item]) -> Vec<(String, u32, u32, u8)> { v.iter().map(|i| (i.name.clone(), i.line, i.end, i.depth)).collect() }
    /// File Structure and breadcrumbs without a server: nesting and block ends from braces, indentation, headings.
    /// Whatever is typed or deleted inside a line: when the line says the same as before, the structure and the ▶ are the same.
    #[test]
    fn an_edit_that_says_the_same_changes_nothing() {
        let files = [
            ("/p/src/main.rs", "//! it's here\nuse a::b;\n/* a { block */\nconst MAX: u32 = 5;\n#[cfg(test)]\nmod tests {\n    // helps \"it\n    #[test]\n    // between\n    fn adds() {\n        let c = '{'; let s = \"a \\\" } b\\\\\";\n        if x { y } else { z }\n    }\n\n    #[bench]\n    fn fast<'a>(\n        x: &'a str,\n    ) {\n        call(x) / 2;\n    }\n}\nfn main() {\n    run();\n}\n"),
            ("/p/a_test.go", "package main\n\nimport \"testing\"\n\nfunc main() {\n\tx := `raw {\n}`\n}\n// TestB is\nfunc TestA(t *testing.T) {\n\tt.Log(\"a\") // {\n}\nfunc ExampleB() {\n}\n"),
            ("/p/test_a.py", "import os\n\nMAX = 3\nclass TestX(unittest.TestCase):\n    def test_y(self):\n        x = \"a\"\n        return x\n\n    # note\n    def helper(self):\n        pass\ndef test_z():\n    y = 1\n    return y\nif __name__ == \"__main__\":\n    main()\n"),
            ("/p/a.ts", "export class A {\n  run(a: number) {\n    const t = `x ${a} {\n    `;\n    return a / 2; // }\n  }\n}\nconst f = (x) => {\n  go(x);\n};\n"),
            ("/p/a.php", "<?php\nclass Order {\n    private int $note = 1;\n    # comment {\n    public function pay()\n    {\n        $this->go(\"a\");\n    }\n}\n"),
            ("/p/b.js", "function a(s) {\n  return s.replace(/[\"({]/g, \"\") / 2;\n}\nfunction b(s) {\n  if (/}/.test(s)) { return [s] }\n}\n"), ("/p/b.php", "<?php\nfunction a() {\n    return f(<<<SQL\n        a { b\n        SQL);\n}\nfunction b() {\n    GO;\n}\n"),
            ("/p/A.java", "@RequestMapping(\"/api\")\npublic class A {\n    @GetMapping(\"/orders\")\n    public int all() {\n        return go(\"x\");\n    }\n}\n"),
            ("/p/a.rb", "class A\n  def go\n    x = 1\n    run x\n  end\nend\n"),
            ("/p/a.md", "# One\n\ntext\n```\n# not\n```\n## Two\nmore\n"),
        ];
        let put: Vec<char> = "a1 {}\"'`/*\\;#@()=:.,_~\tdfn[]<L".chars().collect(); let mut n = 7u64; let mut rnd = |m: usize| { n ^= n << 13; n ^= n >> 7; n ^= n << 17; (n % m as u64) as usize };
        let (mut same, mut all) = (0, 0);
        for (path, src) in files {
            let read = |t: &str| (outline(path, t), crate::core::runnables::scan(path, t));
            for _ in 0..3000 {
                let mut ls: Vec<String> = src.split('\n').map(str::to_string).collect(); let i = rnd(ls.len());
                // (from a line somewhere on its way, as typing leaves it)
                for step in 0..2 {
                    let was = (ls[i].clone(), ls.join("\n")); let mut c: Vec<char> = ls[i].chars().collect(); let at = rnd(c.len() + 1);
                    if rnd(3) == 0 && at < c.len() { c.remove(at); } else { let w = put[rnd(put.len())]; c.insert(at, w); }
                    ls[i] = c.into_iter().collect(); if step == 0 { continue }
                    all += 1; let (a, b) = (line_says(path, &was.0), line_says(path, &ls[i]));
                    if a.is_some() && a == b { same += 1; assert_eq!(read(&was.1), read(&ls.join("\n")), "{path}:{} {:?} -> {:?}", i + 1, was.0, ls[i]); }
                }
            }
        }
        assert!(same * 6 > all, "worth it: {same} of {all}");
        // plain typing
        for (p, a, b) in [("/p/a.rs", "    let total = su", "    let total = sum"), ("/p/a.rs", "// a note", "// a note m"), ("/p/a.rs", "    f(\"text\");", "    f(\"texts\");"), ("/p/a.py", "    y = 1", "    y = 12")] { assert!(line_says(p, a).is_some() && line_says(p, a) == line_says(p, b), "{a}"); }
    }
    #[test]
    fn outlines_nest_and_know_where_blocks_end() {
        let php = "<?php\nnamespace App;\n\nclass Order\n{\n    public const PAID = 'paid'; // {\n    private string $note = \"}\";\n\n    public function pay(): void\n    {\n        if ($x) { y(); }\n    }\n\n    abstract protected function cancel();\n}\n\nfunction helper() {\n}\n";
        let o = outline("a.php", php);
        assert_eq!(names(&o), vec![("Order".into(), 4, 15, 0), ("PAID".into(), 6, 6, 1), ("note".into(), 7, 7, 1), ("pay".into(), 9, 12, 1), ("cancel".into(), 14, 14, 1), ("helper".into(), 17, 18, 0)], "{o:?}");
        let crumbs: Vec<&str> = path_at(&o, 11).iter().map(|i| i.name.as_str()).collect();
        assert_eq!(crumbs, vec!["Order", "pay"]);
        assert!(path_at(&o, 16).is_empty());
        let ts = "export class Cart {\n  total(a: number) {\n    return `${a}}`;\n  }\n  /* } */\n  get size() {\n  }\n}\nexport function main() {}\n";
        let o = outline("a.ts", ts);
        assert_eq!(names(&o), vec![("Cart".into(), 1, 8, 0), ("total".into(), 2, 4, 1), ("size".into(), 6, 7, 1), ("main".into(), 9, 9, 0)], "{o:?}");
        let py = "class A:\n    x = 1\n\n    def f(self):\n        return 1\n\n    async def g(self):\n        pass\n\ndef top():\n    pass\n";
        let o = outline("a.py", py);
        assert_eq!(names(&o), vec![("A".into(), 1, 8, 0), ("f".into(), 4, 5, 1), ("g".into(), 7, 8, 1), ("top".into(), 10, 11, 0)], "{o:?}");
        let rb = "module Billing\n  class Invoice\n    def total\n      1\n    end\n  end\nend\n";
        assert_eq!(names(&outline("a.rb", rb)), vec![("Billing".into(), 1, 7, 0), ("Invoice".into(), 2, 6, 1), ("total".into(), 3, 5, 2)]);
        let go = "package x\n\ntype Server struct {\n\taddr string\n}\n\nfunc (s *Server) Serve(\n\taddr string,\n) error {\n\treturn nil\n}\n";
        assert_eq!(names(&outline("a.go", go)), vec![("Server".into(), 3, 5, 0), ("Serve".into(), 7, 11, 0)]);
        let md = "# Title\n\n## Install\ntext\n```\n# not a heading\n```\n## Use\n### Keys\n# Other\n";
        assert_eq!(names(&outline("README.md", md)), vec![("Title".into(), 1, 9, 0), ("Install".into(), 3, 7, 1), ("Use".into(), 8, 9, 1), ("Keys".into(), 9, 9, 2), ("Other".into(), 10, 10, 0)]);
        assert!(outline("a.txt", "class X {}\n").is_empty());
    }
    /// Rust's lifetimes (`'a`, `'static`) and labels (`'outer:`) are not strings ('static str { lost its brace), a
    /// character literal ('{', '\'', '\u{7b}') is skipped whole, and an apostrophe in a comment changes nothing.
    #[test]
    fn rust_lifetimes_and_char_literals_keep_the_blocks() {
        let rs = "mod parse {\n    pub struct Parser<'a> {\n        src: &'a str,\n    }\n    pub fn name<'a>(p: &Parser<'a>) -> &'static str {\n        let c = '{'; let q = '\\''; let u = '\\u{7b}'; // it's '{\n        \"x\"\n    }\n    fn next(s: &str) -> Option<char> {\n        'outer: loop { break 'outer; }\n        s.chars().next()\n    }\n}\nfn after() {}\n";
        assert_eq!(names(&outline("a.rs", rs)), vec![("parse".into(), 1, 13, 0), ("Parser".into(), 2, 4, 1), ("name".into(), 5, 8, 1), ("next".into(), 9, 12, 1), ("after".into(), 14, 14, 0)]);
        // in Java and C, '{' is a character too; in JavaScript ' still starts a string
        let java = "class A {\n    char c = '}';\n    public void f() {\n    }\n}\n";
        let o = outline("A.java", java); let end = |n: &str| o.iter().find(|x| x.name == n).map(|x| x.end);
        assert_eq!((end("A"), end("f")), (Some(5), Some(4)), "{o:?}");
        let js = "class B {\n  s = 'a{b';\n  g() {\n  }\n}\n";
        let o = outline("b.js", js); let end = |n: &str| o.iter().find(|x| x.name == n).map(|x| x.end);
        assert_eq!((end("B"), end("g")), (Some(5), Some(4)), "{o:?}");
    }
}
