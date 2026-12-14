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
        Blocks::Braces => { let depth = brace_depths(&lines, matches!(ext.as_str(), "php" | "sh" | "rb")); found.iter().map(|f| brace_end(&lines, &depth, f.line)).collect() }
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

/// The brace depth at the end of each line, strings and comments left out (`#` comments too where `hash`).
fn brace_depths(lines: &[&str], hash: bool) -> Vec<i32> {
    let mut d = 0i32; let mut out = Vec::with_capacity(lines.len());
    let mut block = false; // inside /* */
    let mut tmpl = false; // inside a JS template string (spans lines)
    for l in lines {
        let b = l.as_bytes(); let mut i = 0;
        let mut q: u8 = if tmpl { b'`' } else { 0 };
        while i < b.len() {
            let c = b[i];
            if block { if c == b'*' && b.get(i + 1) == Some(&b'/') { block = false; i += 2; continue } i += 1; continue }
            if q != 0 { if c == b'\\' { i += 2; continue } if c == q { q = 0; } i += 1; continue }
            match c {
                b'"' | b'\'' | b'`' => q = c,
                b'/' if b.get(i + 1) == Some(&b'/') => break,
                b'/' if b.get(i + 1) == Some(&b'*') => { block = true; i += 2; continue }
                b'#' if hash => break,
                b'{' => d += 1,
                b'}' => d -= 1,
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
        return super::remote::call_as::<Vec<Item>>(path, "outline", serde_json::json!({"path": path, "text": text}))
    }
    outline_here(path, text)
}
pub fn outline_here(path: &str, text: Option<&str>) -> Result<Vec<Item>, String> {
    match text { Some(t) => Ok(outline(path, t)), None => { let t = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?; Ok(outline(path, &t)) } }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn names(v: &[Item]) -> Vec<(String, u32, u32, u8)> { v.iter().map(|i| (i.name.clone(), i.line, i.end, i.depth)).collect() }
    /// File Structure and breadcrumbs without a server: nesting and block ends from braces, indentation, headings.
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
}
