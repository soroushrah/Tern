//! The symbols of a file without a language server (Go to Class, Go to Symbol, Search Everywhere): classes, functions,
//! methods, constants and properties found by patterns per language. The patterns are compiled once; a file whose
//! extension has none is never read.
use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;

/// What a symbol is (stored as one byte per symbol in the index).
pub const KINDS: [&str; 14] = ["class", "interface", "trait", "enum", "struct", "type", "mod", "function", "method", "constant", "property", "endpoint", "macro", "record"];
/// The kinds Go to Class lists (the rest are Go to Symbol's).
pub fn is_class(kind: u8) -> bool { matches!(KINDS.get(kind as usize).copied(), Some("class" | "interface" | "trait" | "enum" | "struct" | "type" | "mod" | "record")) }
pub fn kind_of(name: &str) -> u8 {
    let n = match name { "object" | "actor" => "class", "protocol" => "interface", "module" => "mod", "union" => "struct", "def" | "fn" | "fun" | "func" | "const_fn" | "" => "function", "const" | "static" | "define" => "constant", k => k };
    KINDS.iter().position(|k| *k == n).unwrap_or(7) as u8
}
pub fn kind_name(k: u8) -> &'static str { KINDS.get(k as usize).copied().unwrap_or("function") }

/// One pattern: `n` is the name; `k` (when the pattern has it) the kind keyword, else `kind`.
struct Pat { re: Regex, kind: &'static str }
fn pats(list: &[(&str, &'static str)]) -> Vec<Pat> { list.iter().map(|(p, k)| Pat { re: Regex::new(p).unwrap_or_else(|e| panic!("{p}: {e}")), kind: k }).collect() }

const JS: &[(&str, &str)] = &[
    (r"^\s*(?:export\s+)?(?:default\s+)?(?:declare\s+)?(?:abstract\s+)?(?P<k>class|interface|enum|type)\s+(?P<n>[A-Za-z_$][\w$]*)", ""),
    (r"^\s*(?:export\s+)?(?:default\s+)?(?:async\s+)?function\s*\*?\s*(?P<n>[A-Za-z_$][\w$]*)", "function"),
    (r"^\s*(?:export\s+)?(?:const|let|var)\s+(?P<n>[A-Za-z_$][\w$]*)\s*(?::[^=]+)?=\s*(?:async\s+)?(?:function\b|\(|[A-Za-z_$][\w$]*\s*=>|<)", "function"),
    // a class's method: indented, a name and its arguments, then the body (`if (…) {` and friends are left out by name)
    (r"^\s+(?:(?:public|private|protected|static|async|readonly|override|abstract|get|set|declare)\s+)*\*?\s*(?:#)?(?P<n>[A-Za-z_$][\w$]*)\s*(?:<[^>]*>)?\s*\([^)]*\)\s*(?::\s*[^={;]+)?\{\s*(?:\}\s*)?$", "method"),
];
const NOT_METHODS: [&str; 12] = ["if", "for", "while", "switch", "catch", "function", "return", "with", "else", "do", "elseif", "foreach"];

fn table() -> &'static HashMap<&'static str, Vec<Pat>> {
    static T: OnceLock<HashMap<&'static str, Vec<Pat>>> = OnceLock::new();
    T.get_or_init(|| {
        let mut m: HashMap<&'static str, Vec<Pat>> = HashMap::new();
        m.insert("php", pats(&[
            (r"^\s*(?:(?:abstract|final|readonly)\s+)*(?P<k>class|interface|trait|enum)\s+(?P<n>\w+)", ""),
            (r"^\s*(?:(?:public|protected|private|static|abstract|final)\s+)*function\s+&?(?P<n>\w+)", "function"),
            (r"^\s*(?:(?:public|protected|private|final)\s+)*const\s+(?:[\w\\?|]+\s+)?(?P<n>[A-Za-z_]\w*)\s*=", "constant"),
            (r"^\s*(?:(?:public|protected|private|static|readonly|var)\s+)+(?:\??[\w\\|]+\s+)?\$(?P<n>\w+)\s*[;=]", "property"),
            (r#"^\s*define\(\s*['"](?P<n>\w+)['"]"#, "constant"),
        ]));
        m.insert("js", pats(JS));
        m.insert("py", pats(&[(r"^\s*class\s+(?P<n>\w+)", "class"), (r"^\s*(?:async\s+)?def\s+(?P<n>\w+)", "function"), (r"^(?P<n>[A-Z][A-Z0-9_]+)\s*(?::[^=]+)?=", "constant")]));
        m.insert("rs", pats(&[
            (r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?P<k>struct|enum|trait|mod|type|union)\s+(?P<n>\w+)", ""),
            (r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:default\s+)?(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?(?:extern\s+(?:\x22[^\x22]*\x22\s+)?)?fn\s+(?P<n>\w+)", "function"),
            (r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:const|static)\s+(?:mut\s+)?(?P<n>[A-Z_][A-Z0-9_]*)\s*:", "constant"),
            (r"^\s*macro_rules!\s*(?P<n>\w+)", "macro"),
        ]));
        m.insert("java", pats(&[
            (r"^\s*(?:(?:public|protected|private|abstract|final|static|sealed|non-sealed|strictfp)\s+)*(?:@interface\s+(?P<n2>\w+)|(?P<k>class|interface|enum|record)\s+(?P<n>\w+))", ""),
            (r"^\s*(?:@\w+(?:\([^)]*\))?\s+)*(?:public|protected|private)\s+(?:static\s+|final\s+|abstract\s+|synchronized\s+|default\s+|native\s+)*(?:<[^>]+>\s+)?[\w<>\[\],.?]+\s+(?P<n>\w+)\s*\(", "method"),
            (r"^\s*(?:(?:public|protected|private)\s+)?static\s+final\s+[\w<>\[\],.?]+\s+(?P<n>[A-Z_][A-Z0-9_]*)\s*=", "constant"),
        ]));
        m.insert("kt", pats(&[
            (r"^\s*(?:(?:public|private|internal|protected|abstract|open|data|sealed|enum|annotation|inline|value|inner)\s+)*(?P<k>class|interface|object)\s+(?P<n>\w+)", ""),
            (r"^\s*(?:(?:public|private|internal|protected|override|open|suspend|inline|operator|infix|tailrec|abstract)\s+)*fun\s+(?:<[^>]+>\s*)?(?:[\w.]+\.)?(?P<n>\w+)", "function"),
            (r"^\s*(?:(?:private|internal|public)\s+)?const\s+val\s+(?P<n>\w+)", "constant"),
            (r"^\s*typealias\s+(?P<n>\w+)", "type"),
        ]));
        m.insert("go", pats(&[
            (r"^type\s+(?P<n>\w+)(?:\[[^\]]*\])?\s+(?P<k>struct|interface)\b", ""),
            (r"^type\s+(?P<n>\w+)\s", "type"),
            (r"^func\s+(?:\([^)]*\)\s*)?(?P<n>\w+)\s*[\[(]", "function"),
            (r"^(?:const|var)\s+(?P<n>[A-Za-z_]\w*)\s", "constant"),
        ]));
        m.insert("c", pats(&[
            (r"^\s*(?:typedef\s+)?(?:template\s*<[^>]*>\s*)?(?P<k>struct|class|enum|union)\s+(?:class\s+)?(?:[A-Z_]+\s+)?(?P<n>\w+)\s*(?:final\s*)?(?::[^;{]*)?\{?\s*$", ""),
            (r"^\s*#\s*define\s+(?P<n>[A-Za-z_]\w*)", "macro"),
            (r"^\s*namespace\s+(?P<n>\w+)", "mod"),
            (r"^(?:[\w:*&<>,]+[\s*&]+)+(?:\w+::)*(?P<n>~?[A-Za-z_]\w*)\s*\([^;]*\)\s*(?:const\s*)?(?:noexcept\s*)?(?:override\s*)?\{?\s*$", "function"),
            (r"^\s*@(?P<k>interface|protocol)\s+(?P<n>\w+)", ""),
        ]));
        m.insert("cs", pats(&[
            (r"^\s*(?:\[[^\]]*\]\s*)*(?:(?:public|private|protected|internal|static|abstract|sealed|partial|readonly|unsafe|new|file|ref)\s+)*(?P<k>class|interface|struct|enum|record)\s+(?P<n>\w+)", ""),
            (r"^\s*(?:\[[^\]]*\]\s*)*(?:(?:public|private|protected|internal|static|virtual|override|abstract|async|sealed|extern|unsafe|new|partial)\s+)+[\w<>\[\],.?]+\s+(?P<n>\w+)\s*(?:<[^>]*>)?\s*\(", "method"),
            (r"^\s*namespace\s+(?P<n>[\w.]+)", "mod"),
            (r"^\s*(?:(?:public|private|protected|internal)\s+)?const\s+\w+\s+(?P<n>\w+)\s*=", "constant"),
        ]));
        m.insert("rb", pats(&[
            (r"^\s*(?P<k>class|module)\s+(?:\w+::)*(?P<n>[A-Z]\w*)", ""),
            (r"^\s*def\s+(?:self\.)?(?P<n>\w+[?!=]?)", "function"),
            (r"^\s*(?P<n>[A-Z][A-Z0-9_]+)\s*=", "constant"),
        ]));
        m.insert("swift", pats(&[
            (r"^\s*(?:@\w+\s+)*(?:(?:public|private|fileprivate|internal|open|final|indirect)\s+)*(?P<k>class|struct|enum|protocol|actor)\s+(?P<n>\w+)", ""),
            (r"^\s*(?:@\w+(?:\([^)]*\))?\s+)*(?:(?:public|private|fileprivate|internal|open|static|class|override|final|mutating|nonisolated)\s+)*func\s+(?P<n>\w+)", "function"),
            (r"^\s*(?:(?:public|private|fileprivate|internal|open)\s+)?typealias\s+(?P<n>\w+)", "type"),
        ]));
        m
    })
}

/// The extension a file's patterns are chosen by.
pub fn ext_of(path: &str) -> &str { let name = path.rsplit('/').next().unwrap_or(path); name.rsplit_once('.').map(|x| x.1).unwrap_or("") }
/// The pattern group of an extension (one compiled copy per group).
fn group(ext: &str) -> &str { match ext { "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "mts" | "cts" | "vue" | "svelte" => "js", "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" | "m" | "mm" => "c", e => e } }
/// Whether a file can have symbols at all (by its extension): the rest is never read.
pub fn has_patterns(path: &str) -> bool { table().contains_key(group(ext_of(path))) }

/// A symbol found: name, kind (index into KINDS), line (1-based).
#[derive(Debug, Clone, PartialEq)]
pub struct Found { pub name: String, pub kind: u8, pub line: u32 }

pub fn scan(path: &str, text: &str) -> Vec<Found> {
    let ext = ext_of(path);
    let Some(list) = table().get(group(ext)) else { return vec![] };
    let mut out = Vec::new();
    if ext == "vue" || ext == "svelte" { // a single-file component is a class-like symbol named after its file, so ⌘O finds <ProductCard>
        let stem = path.rsplit('/').next().unwrap_or("").rsplit_once('.').map(|x| x.0).unwrap_or("");
        if !stem.is_empty() { out.push(Found { name: stem.to_string(), kind: kind_of("class"), line: 1 }); }
    }
    for (i, line) in text.lines().enumerate() {
        // a cheap first look: no letter at all, or a comment line, has no symbol
        let t = line.trim_start();
        if t.is_empty() || t.starts_with("//") || t.starts_with("/*") || t.starts_with('*') || (t.starts_with('#') && !t.trim_start_matches(['#', ' ']).starts_with("define")) || line.len() > 1000 { continue }
        for p in list {
            let Some(c) = p.re.captures(line) else { continue };
            let Some(n) = c.name("n").or_else(|| c.name("n2")) else { continue };
            let kind = if p.kind.is_empty() { c.name("k").map(|k| k.as_str()).unwrap_or(if c.name("n2").is_some() { "interface" } else { "class" }) } else { p.kind };
            if kind == "method" && NOT_METHODS.contains(&n.as_str()) { break }
            if kind == "function" && group(ext) == "c" && (NOT_METHODS.contains(&n.as_str()) || ["sizeof", "defined", "else"].contains(&n.as_str())) { break }
            out.push(Found { name: n.as_str().to_string(), kind: kind_of(kind), line: i as u32 + 1 });
            break;
        }
    }
    if ext == "java" || ext == "kt" { out.extend(spring_endpoints(path, text)); }
    out
}

/// Spring MVC endpoints (`@GetMapping("/orders")` …) as searchable symbols named like "GET /api/orders", so ⌘O finds a route.
pub fn spring_endpoints(_path: &str, text: &str) -> Vec<Found> {
    static RE: OnceLock<(Regex, Regex)> = OnceLock::new();
    let (ann, class_re) = RE.get_or_init(|| (Regex::new(r#"@(Get|Post|Put|Delete|Patch|Request)Mapping\s*(?:\(\s*(?:(?:value|path)\s*=\s*)?\{?\s*"([^"]*)")?"#).unwrap(), Regex::new(r"^\s*(?:public\s+|abstract\s+|final\s+|open\s+)*(?:class|interface)\s").unwrap()));
    if !text.contains("Mapping") { return vec![] }
    let lines: Vec<&str> = text.lines().collect();
    let mut prefix = String::new(); let mut out = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let Some(c) = ann.captures(l) else { continue };
        let sub = c.get(2).map(|m| m.as_str()).unwrap_or("");
        let is_class_level = lines[i + 1..(i + 4).min(lines.len())].iter().find(|n| !n.trim_start().starts_with('@') && !n.trim().is_empty()).map(|n| class_re.is_match(n)).unwrap_or(false);
        if is_class_level { prefix = sub.to_string(); continue; }
        let verb = if &c[1] == "Request" { "ANY".to_string() } else { c[1].to_uppercase() };
        let route = format!("{}{}", prefix.trim_end_matches('/'), if sub.is_empty() || sub.starts_with('/') { sub.to_string() } else { format!("/{sub}") });
        out.push(Found { name: format!("{verb} {}", if route.is_empty() { "/" } else { &route }), kind: kind_of("endpoint"), line: i as u32 + 1 });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn names(path: &str, text: &str) -> Vec<(String, &'static str)> { scan(path, text).into_iter().map(|f| (f.name, kind_name(f.kind))).collect() }
    /// Audit 2026-12 bug 13: JS/TS class methods, PHP constants and properties, Go, C, C#, Ruby and Swift were not
    /// indexed, so Go to Symbol and ⌘-click without a language server missed them.
    #[test]
    fn methods_constants_and_more_languages_are_found() {
        let ts = names("a.ts", "export class Cart {\n  private items: Item[] = [];\n  async total(tax: number): Promise<number> {\n    if (x) {\n    }\n  }\n  get size() {\n  }\n}\nexport default function main() {}\nconst add = (a: number) => a;\n");
        assert!(ts.contains(&("Cart".into(), "class")) && ts.contains(&("total".into(), "method")) && ts.contains(&("size".into(), "method")) && ts.contains(&("main".into(), "function")) && ts.contains(&("add".into(), "function")), "{ts:?}");
        assert!(!ts.iter().any(|x| x.0 == "if"), "{ts:?}");
        let php = names("a.php", "<?php\nfinal class Order {\n    public const STATUS_PAID = 'paid';\n    private ?string $note = null;\n    protected static int $count;\n    public function pay(): void {}\n}\n");
        assert!(php.contains(&("Order".into(), "class")) && php.contains(&("STATUS_PAID".into(), "constant")) && php.contains(&("note".into(), "property")) && php.contains(&("count".into(), "property")) && php.contains(&("pay".into(), "function")), "{php:?}");
        let go = names("a.go", "package x\ntype Server struct {\n}\ntype Handler interface {\n}\nfunc (s *Server) Serve(addr string) error {\n}\nfunc main() {\n}\n");
        assert!(go.contains(&("Server".into(), "struct")) && go.contains(&("Handler".into(), "interface")) && go.contains(&("Serve".into(), "function")) && go.contains(&("main".into(), "function")), "{go:?}");
        let c = names("a.c", "#define MAX 10\nstruct point {\n};\nstatic int add(int a, int b) {\n  if (a) {\n  }\n}\nint main(void);\n");
        assert!(c.contains(&("MAX".into(), "macro")) && c.contains(&("point".into(), "struct")) && c.contains(&("add".into(), "function")) && !c.iter().any(|x| x.0 == "main" || x.0 == "if"), "{c:?}");
        let cs = names("a.cs", "namespace Shop {\n  public sealed class Basket {\n    public async Task<int> CountAsync(int x) {\n    }\n  }\n}\n");
        assert!(cs.contains(&("Basket".into(), "class")) && cs.contains(&("CountAsync".into(), "method")), "{cs:?}");
        let rb = names("a.rb", "module Billing\n  class Invoice\n    def self.open?\n    end\n  end\nend\n");
        assert!(rb.contains(&("Billing".into(), "mod")) && rb.contains(&("Invoice".into(), "class")) && rb.contains(&("open?".into(), "function")), "{rb:?}");
        let sw = names("a.swift", "public final class Store {\n  @MainActor func load() {}\n}\nprotocol Loader {}\n");
        assert!(sw.contains(&("Store".into(), "class")) && sw.contains(&("load".into(), "function")) && sw.contains(&("Loader".into(), "interface")), "{sw:?}");
        assert!(!has_patterns("logo.png") && !has_patterns("composer.lock") && has_patterns("x/y.php"));
    }
}
