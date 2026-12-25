//! (0.18.2) Commands on code, without the window: which of an engine's actions are "Generate", "Extract Method"… (engines name
//! them each in their own way: kinds first, then the words of their titles), Complete Statement, Start New Line, Copy Reference
//! and what Safe Delete takes away. One table of words for every language; nothing here is for one engine.
use super::outline::Item;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family { Generate, Implement, Override, Method, Variable, Inline, Move }
impl Family {
    pub fn of(id: &str) -> Option<Self> { Some(match id { "Generate" => Self::Generate, "ImplementMethods" => Self::Implement, "OverrideMethods" => Self::Override, "ExtractMethod" => Self::Method, "IntroduceVariable" => Self::Variable, "Inline" => Self::Inline, "Move" => Self::Move, _ => return None }) }
    /// The kinds an engine is asked for first (some work these out only when asked for them by name).
    pub fn kinds(self) -> &'static [&'static str] { match self { Self::Generate => &["source.generate", "refactor.rewrite", "source"], Self::Implement | Self::Override => &["quickfix", "source", "refactor"], Self::Method | Self::Variable => &["refactor.extract"], Self::Inline => &["refactor.inline"], Self::Move => &["refactor.move"] } }
    /// Said when the engine has none here.
    pub fn none(self, selected: bool) -> &'static str {
        match self { Self::Generate => "Nothing to generate here", Self::Implement => "Nothing to implement here", Self::Override => "Nothing to override here", Self::Inline => "Nothing to inline here", Self::Move => "Nothing to move here",
            Self::Method | Self::Variable => if selected { "This cannot be extracted" } else { "Select the code to extract first" } }
    }
    /// Whether an engine's action is one of these.
    pub fn takes(self, title: &str, kind: &str) -> bool {
        let t = title.trim().to_lowercase(); let has = |l: &[&str]| l.iter().any(|w| t.contains(w)); let begins = |l: &[&str]| l.iter().any(|w| t.starts_with(w)); let k = |p: &str| kind == p || kind.strip_prefix(p).is_some_and(|r| r.starts_with('.'));
        let named = |l: &[&str]| t.split(|c: char| !c.is_alphanumeric()).any(|w| l.contains(&w));
        // (a type, a file or a parameter made from code is neither a variable nor a method: they stay in Show Context Actions)
        let other = begins(&["convert ", "extract interface", "extract superclass", "extract class", "introduce parameter", "extract declarations"]);
        let extract = (k("refactor.extract") || begins(&["extract", "introduce"])) && !other;
        // (`refactor.extract.function` says it by its kind; the others by the words of the title)
        let value = kind.ends_with(".constant") || kind.ends_with(".variable") || kind.ends_with(".field") || named(&["variable", "constant", "local", "field", "property", "static", "subexpression", "let", "const"]);
        let made = kind.ends_with(".function") || kind.ends_with(".method") || named(&["method", "function", "closure", "fn", "module", "helper"]);
        match self {
            Self::Implement => has(&["implement ", "unimplemented", "missing method", "missing member", "abstract method", "inherited abstract", "method stub"]) && !has(&["go to", "show "]),
            Self::Override => has(&["override"]) || Self::Implement.takes(title, kind),
            Self::Generate => k("source.generate") || begins(&["generate ", "add constructor", "add getter", "add setter", "add phpdoc", "add docblock", "add docstring", "add documentation", "add javadoc", "add jsdoc", "fill ", "add test", "add missing match arms", "create constructor", "declare implicit"]) || has(&["getter", "setter", "accessor", "constructor", "tostring", "hashcode"]) && !extract || Self::Override.takes(title, kind),
            Self::Variable => extract && value && !kind.ends_with(".function") && !kind.ends_with(".method"),
            Self::Method => extract && made && !(value && !made) && !kind.ends_with(".constant") && !kind.ends_with(".variable") && !kind.ends_with(".field"),
            Self::Inline => k("refactor.inline") || begins(&["inline "]),
            Self::Move => k("refactor.move") || kind == "refactor.extract.toNewFile" || begins(&["move to ", "move symbol", "move function", "move class", "move static"]),
        }
    }
}

// ---------------------------------------------------------------------------------------------- lines
fn ext(path: &str) -> String { super::symscan::ext_of(path).to_ascii_lowercase() }
/// Languages whose statements end with `;` (JavaScript and TypeScript: when the file does it so).
fn semicolons(path: &str, text: &str) -> bool {
    match ext(path).as_str() {
        "php" | "java" | "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" | "cs" | "rs" | "css" | "scss" | "less" | "dart" | "proto" | "pl" | "m" | "mm" | "zig" => true,
        "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts" | "vue" | "svelte" => { let (mut with, mut without) = (0, 0); for l in text.lines().take(4000) { let l = l.trim_end(); if l.ends_with(';') { with += 1; } else if l.ends_with([')', '\'', '"', ']']) && !l.trim_start().starts_with("//") { without += 1; } } with >= without }
        _ => false,
    }
}
fn braces(path: &str) -> bool { !matches!(ext(path).as_str(), "py" | "pyi" | "rb" | "rake" | "ex" | "exs" | "lua" | "yml" | "yaml" | "sh" | "bash" | "zsh" | "sql" | "md" | "html" | "xml" | "toml" | "ini") }
fn unit(text: &str) -> String { match super::indent::detect(text) { Some(i) if i.tabs => "\t".into(), Some(i) => " ".repeat(i.size.clamp(1, 8) as usize), None => "    ".into() } }
fn indent_of(line: &str) -> &str { &line[..line.len() - line.trim_start().len()] }
fn line_at(text: &str, at: usize) -> Range<usize> { let s = text[..at].rfind('\n').map(|i| i + 1).unwrap_or(0); let e = text[at..].find('\n').map(|i| at + i).unwrap_or(text.len()); s..if text[s..e].ends_with('\r') { e - 1 } else { e } }
/// What a line leaves open (a quote, brackets), and where its code ends (before a comment and the spaces at the end).
fn open_in(line: &str, path: &str) -> (String, usize) {
    let hash = matches!(ext(path).as_str(), "py" | "pyi" | "rb" | "rake" | "ex" | "exs" | "sh" | "bash" | "zsh"); let slash = !hash && !matches!(ext(path).as_str(), "css" | "sql" | "lua");
    let (mut stack, mut quote, mut skip, mut end): (Vec<char>, Option<char>, bool, usize) = (vec![], None, false, line.len()); let b = line.as_bytes();
    for (i, c) in line.char_indices() {
        if skip { skip = false; continue }
        if let Some(q) = quote { if c == '\\' { skip = true; } else if c == q { quote = None; } continue }
        match c {
            '"' | '`' => quote = Some(c),
            // (an apostrophe between letters or a Rust lifetime opens nothing)
            '\'' => if line[i + 1..].contains('\'') || !line[..i].ends_with(|p: char| p.is_alphanumeric() || p == '&' || p == '<') { if ext(path) != "rs" || line[i + 1..].chars().nth(1) == Some('\'') || line[i + 1..].starts_with('\\') { quote = Some(c); } },
            '(' | '[' | '{' => stack.push(match c { '(' => ')', '[' => ']', _ => '}' }),
            ')' | ']' | '}' => if stack.last() == Some(&c) { stack.pop(); },
            '#' if hash => { end = i; break }
            '/' if slash && b.get(i + 1) == Some(&b'/') && !line[..i].ends_with(':') => { end = i; break }
            _ => {}
        }
    }
    let mut out = String::new(); if let Some(q) = quote { out.push(q); end = line.len(); } out.extend(stack.iter().rev());
    (out, line[..end].trim_end().len())
}
/// The words and signs of a piece of code outside its brackets and quotes, each with where it is; what a bracket holds is one `()`
/// (`(`: never closed).
fn bare<'a>(path: &str, code: &'a str) -> Vec<(usize, &'a str)> {
    let mut out: Vec<(usize, &str)> = vec![]; let b = code.as_bytes(); let mut i = 0;
    while i < b.len() {
        let c = code[i..].chars().next().unwrap(); let n = c.len_utf8();
        if c.is_alphanumeric() || c == '_' { let e = code[i..].find(|c: char| !(c.is_alphanumeric() || c == '_')).map_or(code.len(), |e| i + e); out.push((i, &code[i..e])); i = e; continue }
        if matches!(c, '(' | '[' | '{') {
            // (where it closes: the first place that leaves nothing of it open)
            let e = code[i..].char_indices().filter(|(_, c)| matches!(c, ')' | ']' | '}')).map(|(k, _)| i + k + 1).find(|&e| open_in(&code[i..e], path).0.is_empty());
            match e { Some(e) => { out.push((i, match c { '(' => "()", '[' => "[]", _ => "{}" })); i = e; } None => { out.push((i, &code[i..i + 1])); break } } continue
        }
        if matches!(c, '"' | '\'' | '`') { let e = code[i + 1..].char_indices().filter(|(_, x)| *x == c).map(|(k, _)| i + 1 + k + 1).find(|&e| open_in(&code[i..e], path).0.is_empty()); if let Some(e) = e { i = e; continue } }
        let two = ["=>", "->", "::", "==", "<=", ">=", "!="].into_iter().find(|t| code[i..].starts_with(t));
        if !c.is_whitespace() { out.push((i, two.unwrap_or(&code[i..i + n]))); } i += two.map_or(n, str::len);
    }
    out
}
/// Whether a line of code is the head of a block: a declaration where one can start, or `if (…)` and its like with nothing after the
/// bracket. What comes after the block's `}` (`return function () {…};`, `go func() {…}()`).
fn block_after(path: &str, code: &str) -> Option<&'static str> {
    const BEFORE: &[&str] = &["export", "default", "declare", "async", "public", "private", "protected", "internal", "static", "final", "abstract", "readonly", "sealed", "open", "override", "virtual", "pub", "unsafe", "extern", "const", "inline", "partial", "data", "suspend", "operator", "inner", "annotation", "value", "fileprivate", "mutating", "indirect", "strictfp", "synchronized", "typedef", "return", "new", "go", "defer", "()"];
    let ext = ext(path); let mut w = bare(path, code); if w.first().is_some_and(|w| w.1 == "}") { w.remove(0); if w.first().is_some_and(|w| w.1 == "while") { return None } }
    let is = |k: usize, l: &[&str]| w.get(k).is_some_and(|w| l.contains(&w.1)); let first = w.first()?.1;
    // `if (a) return`: a statement, not a head. (Rust, Go, Swift: no brackets around what is asked)
    let asks = |k: usize| if matches!(ext.as_str(), "rs" | "go" | "swift" | "zig") { true } else { w.len() <= k + 1 || is(k + 1, &["()", "("]) && w.len() == k + 2 };
    if is(0, &["if", "for", "foreach", "while", "switch", "elseif", "catch", "match"]) { return (asks(0) || first == "for" && is(1, &["await"]) && asks(1)).then_some("") }
    if first == "else" { return (w.len() == 1 || is(1, &["if"]) && asks(1)).then_some("") }
    if is(0, &["try", "do", "finally", "loop"]) || first == "unsafe" && w.len() == 1 { return (w.len() == 1).then_some("") }
    let k = w.iter().position(|w| !BEFORE.contains(&w.1))?; let word = w[k].1; let rest = &w[k + 1..];
    if !matches!(word, "function" | "fn" | "func" | "fun" | "class" | "interface" | "trait" | "enum" | "struct" | "impl" | "namespace") || word == "namespace" && ext == "php" { return None }
    // (`fn($x) => 1`, `fun a() = 1`; an abstract method has no block; C: `struct point p`)
    // (what stands in `<…>` is a type parameter's)
    let mut deep = 0; let mut has = false; for w in rest { match w.1 { "<" => deep += 1, ">" => deep -= 1, "=" | "=>" | "{}" if deep <= 0 => has = true, _ => {} } }
    if has || w[..k].iter().any(|w| w.1 == "abstract") && matches!(word, "function" | "fn" | "func" | "fun") { return None }
    if matches!(ext.as_str(), "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh") && word != "namespace" && !rest.iter().any(|w| w.1 == ":") && rest.iter().filter(|w| !matches!(w.1, "class" | "struct" | "final")).count() > 1 { return None }
    Some(match first { "return" => ";", "go" | "defer" => "()", _ => "" })
}
/// What Complete Statement does to the line of the cursor: brackets and quotes left open are closed, a block's head gets its
/// block, a statement its `;`; on a line that needs nothing a new line starts. (what is replaced, by what, the cursor after it)
pub fn complete_statement(path: &str, text: &str, at: usize) -> (Range<usize>, String, usize) {
    let r = line_at(text, at.min(text.len())); let line = &text[r.clone()]; let (mut close, end) = open_in(line, path); let code = line[..end].trim_start(); let (ind, u) = (indent_of(line), unit(text));
    if code.is_empty() { return start_new_line(text, at, false) }
    let words: Vec<&str> = code.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).collect(); let first = words.first().copied().unwrap_or("");
    let spot = r.start + end;
    if braces(path) && ext(path) != "css" {
        // (a `{` left open at the end of the line is a block that has its lines below, not something to close here)
        if close.starts_with('}') && code.ends_with('{') { let at = start_new_line(text, at, false); return at }
        let tail = block_after(path, code).filter(|_| !code.ends_with([';', '{', '}', ',']));
        if let Some(tail) = tail.filter(|_| close.chars().all(|c| c == ')' || c == ']')) {
            let tail = if tail == ";" && !semicolons(path, text) { "" } else { tail };
            let next = text[r.end..].trim_start(); if next.starts_with('{') && text[r.end..].len() - next.len() < 200 { return (spot..spot, close.clone(), spot + close.len()) }
            if matches!(first, "if" | "for" | "foreach" | "while" | "switch" | "catch" | "elseif") && !code.contains('(') && !matches!(ext(path).as_str(), "rs" | "go" | "swift" | "zig") { close = " ()".into(); let c = spot + 2; return (spot..spot, format!("{close} {{\n{ind}{u}\n{ind}}}"), c) }
            let head = format!("{close} {{\n{ind}{u}"); let c = spot + head.len(); return (spot..spot, format!("{head}\n{ind}}}{tail}"), c)
        }
    }
    if matches!(ext(path).as_str(), "py" | "pyi") && matches!(first, "if" | "elif" | "else" | "for" | "while" | "def" | "class" | "try" | "except" | "finally" | "with" | "async" | "match" | "case") && !code.ends_with(':') { let s = format!("{close}:\n{ind}{u}"); let c = spot + s.len(); return (spot..spot, s, c) }
    if matches!(ext(path).as_str(), "rb" | "rake") && matches!(first, "def" | "class" | "module" | "if" | "unless" | "while" | "until" | "case" | "begin") && !words.contains(&"end") { let s = format!("{close}\n{ind}{u}"); let c = spot + s.len(); return (spot..spot, format!("{s}\n{ind}end"), c) }
    let done = code.ends_with([';', '{', '}', ',', ':']) || code.starts_with(['#', '@', '*', '/', '<']) || matches!(code.chars().last(), Some('+' | '-' | '&' | '|' | '=' | '.' | '?'));
    if semicolons(path, text) && (!done || !close.is_empty()) && !code.ends_with(';') {
        // (PHP: `'a' => 1` is one of an array's, or an arm of a `match`: what stands before its `=>` says so)
        let item = ext(path) == "php" && { let w = bare(path, code); w.iter().position(|w| w.1 == "=>").is_some_and(|k| !w[..k].iter().any(|w| matches!(w.1, "fn" | "foreach" | "=" | "yield"))) }; close.push(if item { ',' } else { ';' });
    }
    if close.is_empty() { return start_new_line(text, at, false) }
    let c = spot + close.len(); (spot..spot, close, c)
}
/// A new line under the cursor's (or over it), as deep as the code there; the line itself stays whole.
pub fn start_new_line(text: &str, at: usize, before: bool) -> (Range<usize>, String, usize) {
    let r = line_at(text, at.min(text.len())); let line = &text[r.clone()]; let ind = indent_of(line);
    if before { return (r.start..r.start, format!("{ind}\n"), r.start + ind.len()) }
    let deeper = if line.trim_end().ends_with(['{', '(', '[', ':']) { unit(text) } else { String::new() };
    let s = format!("\n{ind}{deeper}"); let c = r.end + s.len(); (r.end..r.end, s, c)
}
/// The one thing declared on a line (0-based): what Safe Delete takes away. Several: none.
pub fn declared(items: &[Item], line: u32) -> Option<&Item> { let mut on = items.iter().filter(|i| i.line == line + 1); on.next().filter(|_| on.next().is_none()) }
/// Whether a line declares something with this name itself (`function save(`, `def save`): the same name elsewhere, no usage.
pub fn declares(line: &str, name: &str) -> bool {
    let words: Vec<&str> = line.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).collect();
    words.windows(2).any(|w| w[1] == name && matches!(w[0], "function" | "fn" | "func" | "fun" | "def" | "class" | "interface" | "trait" | "enum" | "struct" | "type" | "module" | "mod" | "record" | "object" | "const" | "macro_rules"))
}
/// Next / Previous Method: the line (1-based) of the function after or before the cursor's; in a file without any, of what its
/// structure has (headings, rules).
pub fn method_near(items: &[Item], line: u32, next: bool) -> Option<u32> {
    let is = |i: &&Item| matches!(i.kind.as_str(), "function" | "method" | "constructor" | "test"); let some = items.iter().any(|i| is(&i));
    let mut l = items.iter().filter(|i| !some || is(i)).map(|i| i.line); if next { l.find(|&x| x > line) } else { l.filter(|&x| x < line).next_back() }
}

// ---------------------------------------------------------------------------------------------- names
/// The full name of what is declared on a line (0-based), as its language writes it: `\App\Models\User::save`,
/// `com.shop.Cart#total`, `shop.cart.Cart.total`. None: this language has no such names, or nothing is declared there.
pub fn full_name(rel: &str, text: &str, items: &[Item], line: u32) -> Option<String> {
    let chain = super::outline::path_at(items, line + 1); if chain.last().is_none_or(|i| i.line != line + 1) { return None }
    let is = |i: &Item| matches!(i.kind.as_str(), "class" | "interface" | "trait" | "enum" | "struct" | "record" | "object" | "type"); let names: Vec<&str> = chain.iter().map(|i| i.name.as_str()).collect(); let last_type = chain.last().is_some_and(|i| is(i));
    let package = |word: &str| text.lines().take(200).find_map(|l| l.trim().strip_prefix(word).and_then(|r| r.strip_prefix(' ')).map(|r| r.trim().trim_end_matches([';', '{']).trim().to_string()));
    let member = |types: &str, sep: &str| if last_type || names.len() < 2 { names.join(types) } else { format!("{}{sep}{}", names[..names.len() - 1].join(types), names[names.len() - 1]) };
    let put = |p: Option<String>, sep: &str, n: String| match p { Some(p) if !p.is_empty() => format!("{p}{sep}{n}"), _ => n };
    Some(match ext(rel).as_str() {
        "php" => format!("\\{}", put(package("namespace"), "\\", member("\\", "::"))),
        "java" | "kt" | "kts" | "scala" | "groovy" => put(package("package"), ".", member(".", "#")),
        "cs" => put(package("namespace"), ".", names.join(".")),
        "go" => put(package("package"), ".", names.join(".")),
        "py" | "pyi" => { let m = rel.rsplit_once('.').map(|x| x.0).unwrap_or(rel).trim_start_matches("src/").trim_end_matches("/__init__").replace('/', "."); put(Some(m), ".", names.join(".")) }
        "rb" => member("::", "#"),
        _ => return None,
    })
}
/// The names in the head of a type (`class A extends B implements C, D`), after its own: where each is (line, 0-based, and byte
/// column of its last part). `line`: the head's first line (0-based).
pub fn supers(path: &str, text: &str, line: u32) -> Vec<(u32, usize, String)> {
    const WORDS: &[&str] = &["class", "interface", "trait", "enum", "struct", "record", "object", "extends", "implements", "with", "where", "for", "impl", "abstract", "final", "public", "private", "protected", "internal", "static", "readonly", "export", "default", "open", "data", "sealed", "pub", "crate", "dyn", "partial", "virtual", "override", "val", "var", "metaclass", "int", "string", "bool", "float", "permits", "unsafe", "non", "const", "declare", "type", "func", "let"];
    let mut out: Vec<(u32, usize, String)> = vec![]; let mut own = ext(path) == "rs"; let mut depth = 0i32;
    // (`class A < B`: no type parameters there)
    let ruby = matches!(ext(path).as_str(), "rb" | "rake");
    'lines: for (n, l) in text.lines().enumerate().skip(line as usize).take(12) {
        let b = l.as_bytes(); let mut i = 0;
        while i < l.len() {
            let c = l[i..].chars().next().unwrap();
            if c == '{' || c == ';' || (c == ':' && depth == 0 && l[i + 1..].trim().is_empty()) { break 'lines }
            if c == '/' && matches!(b.get(i + 1), Some(b'/' | b'*')) || c == '#' { break }
            if matches!(c, '<' | '[') && !ruby { depth += 1; } if matches!(c, '>' | ']') && !ruby { depth -= 1; }
            // (Kotlin's and a record's parameters are no supertypes; Python's bases are in the brackets)
            if c == '(' && !matches!(ext(path).as_str(), "py" | "pyi") { let mut d = 0; for (k, x) in l[i..].char_indices() { if x == '(' { d += 1; } if x == ')' { d -= 1; if d == 0 { i += k; break } } } if d > 0 { break } i += 1; continue }
            if c.is_alphabetic() || c == '_' || c == '\\' {
                let w: usize = l[i..].find(|x: char| !(x.is_alphanumeric() || x == '_' || x == '\\' || x == '.')).unwrap_or(l.len() - i); let full = &l[i..i + w]; let name = full.rsplit(['\\', '.']).next().unwrap_or(full);
                if depth <= 0 && !name.is_empty() && !WORDS.contains(&name) && !l[i + w..].trim_start().starts_with('=') { if own { out.push((n as u32, i + w - name.len(), name.to_string())); } else { own = true; } }
                i += w;
                // (`metaclass=M`: the value is no supertype)
                if l[i..].trim_start().starts_with('=') { i += l[i..].find([',', ')']).unwrap_or(l.len() - i); }
                continue
            }
            i += c.len_utf8();
        }
        if matches!(ext(path).as_str(), "py" | "pyi" | "rb" | "rake") && !l.trim_end().ends_with([',', '(']) { break }
    }
    out
}
/// The type a line is in and the function it is in directly (both 0-based lines): what Go to Super starts from. Rust has the
/// `impl` for the type.
pub fn method_of(path: &str, text: &str, items: &[Item], line: u32) -> Option<(u32, Option<String>)> {
    let is_type = |i: &Item| matches!(i.kind.as_str(), "class" | "interface" | "trait" | "enum" | "struct" | "record" | "object" | "type"); let is_fn = |i: &Item| matches!(i.kind.as_str(), "function" | "method" | "constructor");
    let chain = super::outline::path_at(items, line + 1);
    if ext(path) == "rs" && let Some(f) = chain.iter().find(|i| is_fn(i)) {
        let l: Vec<&str> = text.lines().take(f.line as usize).collect(); let deep = indent_of(l.last()?).len();
        let at = l.iter().rposition(|x| !x.trim().is_empty() && indent_of(x).len() < deep)?; let head = l[at].trim_start().trim_start_matches("unsafe ");
        return (head.starts_with("impl") && head.contains(" for ")).then(|| (at as u32, Some(f.name.clone())));
    }
    let at = chain.iter().rposition(|i| is_type(i))?; Some((chain[at].line - 1, chain.get(at + 1).filter(|i| is_fn(i)).map(|i| i.name.clone())))
}
/// What a safe delete takes away with what is declared on a line (0-based lines, the end one not in it): the comments, attributes and
/// decorators right over it too, and one of two empty lines around it. None: where it ends is not clear (its brackets do not match).
pub fn whole_declaration(path: &str, text: &str, items: &[Item], it: &Item) -> Option<Range<u32>> {
    let l: Vec<&str> = text.lines().collect(); let depth = super::outline::bracket_depths(path, &l); let before = |i: usize| if i == 0 { 0 } else { depth[i - 1] };
    let (mut a, to) = (it.line as usize - 1, it.end as usize - 1); if to >= l.len() { return None } let one = a == to;
    // what holds it ends after it
    let limit = super::outline::path_at(items, it.line).iter().rev().find(|p| p.depth < it.depth).map_or(l.len(), |p| p.end as usize - usize::from(p.end > p.line));
    // its brackets may go on below (`const A = [`, a head over several lines and then its block)
    let end = (to..limit.max(to + 1).min(l.len())).find(|&i| depth[i] <= before(a) && !(one && !l[i].trim_end().ends_with([';', '}', ',']) && l.get(i + 1).is_some_and(|n| n.trim_start().starts_with('{'))));
    let mut b = match end { Some(i) => i + 1, None if one || !super::outline::braces(path) => to + 1, None => return None };
    // (`=>`, a type of several, a chain: a line that does not end there goes on in the deeper ones below it, and in what they opened)
    if one && end.is_some() && !l[b - 1][..open_in(l[b - 1], path).1].ends_with([';', '}', ',']) {
        let deep = indent_of(l[a]).len(); let limit = limit.min(l.len()); let on = (b..limit).find(|&i| l[i].trim().is_empty() || indent_of(l[i]).len() <= deep).unwrap_or(limit).max(b);
        if depth[on - 1] <= before(a) { b = on; } else if let Some(i) = (on..limit).find(|&i| depth[i] <= before(a)) { b = i + 1; }
    }
    let e = ext(path); let hash = matches!(e.as_str(), "py" | "pyi" | "rb" | "rake" | "ex" | "exs" | "sh" | "bash" | "zsh" | "php" | "yml" | "yaml" | "toml" | "r" | "pl"); let style = matches!(e.as_str(), "css" | "scss" | "less");
    let mark = |t: &str| t.starts_with('@') && !style || t.starts_with("#[") && matches!(e.as_str(), "rs" | "php") || t.starts_with('[') && t.ends_with(']') && matches!(e.as_str(), "cs" | "c" | "cc" | "cpp" | "cxx" | "h" | "hh" | "hpp");
    while a > 0 {
        let t = l[a - 1].trim();
        if t.starts_with("//") && !hash || t.starts_with("//") && e == "php" || t.starts_with('#') && hash && !t.starts_with("#!") || t.starts_with("--") && matches!(e.as_str(), "lua" | "sql") || mark(t) { a -= 1; continue }
        // a comment or a decorator of several lines, from its first
        let from = if t.ends_with("*/") { (0..a).rev().take(500).find(|&i| l[i].contains("/*")).filter(|&i| l[i].trim_start().starts_with("/*")) }
            else if t.ends_with([')', ']']) { (0..a).rev().take(200).find(|&i| before(i) <= depth[a - 1]).filter(|&i| mark(l[i].trim())) } else { None };
        match from { Some(i) => a = i, None => break }
    }
    let empty = |i: usize| l.get(i).is_some_and(|x| x.trim().is_empty());
    if empty(b) && (a == 0 || empty(a - 1) || l[a - 1].trim_end().ends_with(['{', ':'])) { b += 1; } else if a > 0 && empty(a - 1) && (b >= l.len() || l[b].trim_start().starts_with('}')) { a -= 1; }
    Some(a as u32..b as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_engines_actions_are_found_by_what_they_do() {
        // (title, kind) as the engines send them
        let all: &[(&str, &str, &[Family])] = &[
            ("Generate Getters and Setters...", "source.generate.accessors", &[Family::Generate]), ("Generate Constructors...", "source.generate.constructors", &[Family::Generate]), ("Override/Implement Methods...", "source.overrideMethods", &[Family::Generate, Family::Implement, Family::Override]),
            ("Extract to method", "refactor.extract.function", &[Family::Method]), ("Extract to local variable (replace all occurrences)", "refactor.extract.variable", &[Family::Variable]), ("Extract to constant", "refactor.extract.constant", &[Family::Variable]), ("Extract to field", "refactor.extract.field", &[Family::Variable]),
            ("Extract to function in module scope", "refactor.extract.function.function_scope_0", &[Family::Method]), ("Extract to constant in enclosing scope", "refactor.extract.constant.scope_0", &[Family::Variable]), ("Generate 'get' and 'set' accessors", "refactor.rewrite.property.generateAccessors", &[Family::Generate]),
            ("Implement interface 'Shape'", "quickfix", &[Family::Generate, Family::Implement, Family::Override]), ("Implement inherited abstract class", "quickfix", &[Family::Generate, Family::Implement, Family::Override]), ("Extract into function", "refactor.extract", &[Family::Method]), ("Extract into variable", "refactor.extract", &[Family::Variable]),
            ("Implement missing members", "quickfix", &[Family::Generate, Family::Implement, Family::Override]), ("Generate `new`", "generate", &[Family::Generate]), ("Declare missing methods of io.Reader", "quickfix", &[Family::Generate, Family::Implement, Family::Override]), ("Fill Point", "refactor.rewrite.fillStruct", &[Family::Generate]),
            ("Extract function", "refactor.extract.function", &[Family::Method]), ("Extract variable", "refactor.extract.variable", &[Family::Variable]), ("Inline call to f", "refactor.inline.call", &[Family::Inline]), ("Inline variable", "refactor.inline", &[Family::Inline]), ("Extract subexpression to variable", "refactor", &[Family::Variable]),
            ("Move to a new file", "refactor.move.newFile", &[Family::Move]), ("Move to file", "refactor.move.file", &[Family::Move]), ("Add PHPDoc", "refactor.rewrite", &[Family::Generate]), ("Generate constructor", "refactor.rewrite", &[Family::Generate]), ("Implement missing methods", "quickfix", &[Family::Generate, Family::Implement, Family::Override]),
            ("Import class 'Foo'", "quickfix", &[]), ("Organize Imports", "source.organizeImports", &[]), ("Convert to arrow function", "refactor.rewrite.arrow", &[]), ("Remove unused variable", "quickfix", &[]), ("Rename to _x", "quickfix", &[]),
            // read from the engines themselves on small classes: PHPantom 1.1.0, Pyrefly 1.5.3, gopls 0.25.0, vtsls 0.2.9
            ("Implement 2 missing methods", "quickfix", &[Family::Generate, Family::Implement, Family::Override]), ("Inline variable $x", "refactor.inline", &[Family::Inline]), ("Convert $x to instance variable", "refactor.extract", &[]), ("Extract interface", "refactor.extract", &[]), ("Extract function", "refactor.extract", &[Family::Method]), ("Extract variable", "refactor.extract", &[Family::Variable]),
            ("Generate promoted constructor", "refactor.rewrite", &[Family::Generate]), ("Generate getter and setter", "refactor", &[Family::Generate]), ("Generate get hook", "refactor", &[Family::Generate]), ("Make private", "refactor.rewrite", &[]), ("Remove unused property App\\Box::$w", "quickfix", &[]), ("Sort use statements", "source.organizeImports", &[]),
            ("Extract into variable `extracted_value`", "refactor.extract", &[Family::Variable]), ("Extract into helper `extracted_function`", "refactor.extract", &[Family::Method]), ("Extract into method `extracted_method` on `Box`", "refactor.extract", &[Family::Method]), ("Extract superclass `BaseBox`", "refactor.extract", &[]), ("Introduce parameter `param`", "refactor.extract", &[]),
            ("Pull `sum` up to `Shape`", "refactor.move", &[Family::Move]), ("Move `Box` to new file", "refactor.move", &[Family::Move]), ("Implement abstract members", "quickfix", &[Family::Generate, Family::Implement, Family::Override]), ("Generate class `Path`", "quickfix", &[Family::Generate]), ("Insert inferred type `: int`", "quickfix", &[]), ("Invert boolean `x`", "refactor.rewrite", &[]),
            ("Declare missing methods of Shape", "quickfix", &[Family::Generate, Family::Implement, Family::Override]), ("Extract method", "refactor.extract.method", &[Family::Method]), ("Extract declarations to new file", "refactor.extract.toNewFile", &[Family::Move]), ("Add test for Sum", "source.addTest", &[Family::Generate]), ("Fill Box", "refactor.rewrite.fillStruct", &[Family::Generate]), ("Split package \"act\"", "source.splitPackage", &[]),
            ("Extract to inner function in method 'sum'", "refactor.extract.function", &[Family::Method]), ("Extract to method in class 'Box'", "refactor.extract.function", &[Family::Method]), ("Convert parameters to destructured object", "refactor.rewrite.parameters.toDestructured", &[]), ("Convert named export to default export", "refactor.rewrite.export.default", &[]),
        ];
        for (t, k, want) in all { for f in [Family::Generate, Family::Implement, Family::Override, Family::Method, Family::Variable, Family::Inline, Family::Move] { assert_eq!(f.takes(t, k), want.contains(&f), "{t} ({k}) as {f:?}"); } }
    }
    /// The line with `|` as the cursor, before and after.
    fn does(path: &str, before: &str) -> String { let at = before.find('|').unwrap(); let t = before.replacen('|', "", 1); let (r, s, c) = complete_statement(path, &t, at); let mut out = format!("{}{s}{}", &t[..r.start], &t[r.end..]); out.insert(c, '|'); out }
    #[test]
    fn a_statement_is_completed_as_its_language_writes_it() {
        for (p, a, b) in [("a.php", "    $x = foo(1, bar('a|", "    $x = foo(1, bar('a'));|"), ("a.php", "    return $x|", "    return $x;|"), ("a.php", "    return $x;|", "    return $x;\n    |"), ("a.php", "    if ($a|", "    if ($a) {\n        |\n    }"), ("a.php", "    foo($a| // why", "    foo($a);| // why"),
            ("a.php", "    public function save()|\n    {\n    }", "    public function save()|\n    {\n    }"), ("a.php", "    abstract protected function x()|", "    abstract protected function x();|"), ("a.php", "    public function save($a|", "    public function save($a) {\n        |\n    }"), ("a.php", "    if|", "    if (|) {\n        \n    }"),
            ("a.py", "    if x == (1|", "    if x == (1):\n        |"), ("a.py", "x = foo(1|", "x = foo(1)|"), ("a.py", "def f(a|", "def f(a):\n    |"), ("a.rb", "def save|", "def save\n    |\nend"), ("a.go", "\tx := foo(1|", "\tx := foo(1)|"), ("a.go", "\tfor _, v := range list|", "\tfor _, v := range list {\n\t\t|\n\t}"),
            // a declaration only where one can start; `if (…)` a head only with nothing after it
            ("a.php", "    return $this->belongsTo(User::class|", "    return $this->belongsTo(User::class);|"), ("a.java", "    log(Foo.class|", "    log(Foo.class);|"), ("a.js", "    if (x) return y|", "    if (x) return y;|"), ("a.php", "    if (!$x) return null|", "    if (!$x) return null;|"), ("a.java", "    if (a) foo(b|", "    if (a) foo(b);|"), ("a.php", "    dispatch(new Job(User::class|", "    dispatch(new Job(User::class));|"),
            ("a.ts", "  } while (x|", "  } while (x);|"), ("a.ts", "  } else if (x|", "  } else if (x) {\n    |\n  }"), ("a.php", "    } catch (A $e|", "    } catch (A $e) {\n        |\n    }"), ("a.php", "    while ($x--)|", "    while ($x--) {\n        |\n    }"), ("a.php", "    try|", "    try {\n        |\n    }"), ("a.ts", "export class A|", "export class A {\n    |\n}"), ("a.ts", "  const f = async () => foo(1|", "  const f = async () => foo(1);|"),
            ("a.php", "    return new class|", "    return new class {\n        |\n    };"), ("a.php", "    return function ($a) use ($b|", "    return function ($a) use ($b) {\n        |\n    };"), ("a.php", "    public function save($a = [1], $b = 2|", "    public function save($a = [1], $b = 2) {\n        |\n    }"), ("a.php", "    'a' => User::class|", "    'a' => User::class,|"), ("a.go", "\tgo func() { x() }(|", "\tgo func() { x() }()|"), ("a.go", "\tdefer func()|", "\tdefer func() {\n\t\t|\n\t}()"),
            ("a.c", "struct point p|", "struct point p;|"), ("a.c", "struct point|", "struct point {\n    |\n}"), ("a.go", "func (s *Shop) Total(a int) int|", "func (s *Shop) Total(a int) int {\n    |\n}"), ("a.rs", "    if a == (b)|", "    if a == (b) {\n        |\n    }"), ("a.rs", "pub(crate) fn a(x: u8) -> u8|", "pub(crate) fn a(x: u8) -> u8 {\n    |\n}"),
            // PHP: an item's own `=>` comes first; a generator's pair is a statement. TypeScript: what a type parameter extends is no block
            ("a.php", "    yield 'a' => [1]|", "    yield 'a' => [1];|"), ("a.php", "    yield $k => $v|", "    yield $k => $v;|"), ("a.php", "    'cb' => fn($x) => $x|", "    'cb' => fn($x) => $x,|"), ("a.php", "    default => $x = 1|", "    default => $x = 1,|"), ("a.php", "    $f = fn($x) => $x|", "    $f = fn($x) => $x;|"), ("a.php", "    array_map(fn($x) => $x, $a|", "    array_map(fn($x) => $x, $a);|"),
            ("a.ts", "function f<T extends { a: 1 }>(x: T|", "function f<T extends { a: 1 }>(x: T) {\n    |\n}"), ("a.ts", "class A<T = {}> extends B<T>|", "class A<T = {}> extends B<T> {\n    |\n}"),
            ("a.ts", "const a = f(1);\nconst b = f(2|", "const a = f(1);\nconst b = f(2);|"), ("a.ts", "const a = f(1)\nconst b = f(2|", "const a = f(1)\nconst b = f(2)|"), ("a.java", "  String s = \"a|", "  String s = \"a\";|"), ("a.rs", "    let x: &'a str = f(1|", "    let x: &'a str = f(1);|")] {
            assert_eq!(does(p, a), b, "{p}");
        }
    }
    #[test]
    fn a_new_line_starts_under_or_over_the_whole_line() {
        let t = "    if (a) {\n        b();\n"; assert_eq!(start_new_line(t, 6, false), (12..12, "\n        ".into(), 21)); assert_eq!(start_new_line(t, 6, true), (0..0, "    \n".into(), 4)); assert_eq!(start_new_line(t, 15, false).1, "\n        ");
        let i = |line, kind: &str| Item { name: "x".into(), kind: kind.into(), line, end: line, depth: 0 }; let l = [i(1, "class"), i(3, "method"), i(9, "method")];
        assert_eq!((method_near(&l, 3, true), method_near(&l, 3, false), method_near(&l, 9, false), method_near(&[i(4, "heading")], 1, true)), (Some(9), None, Some(3), Some(4)));
    }
    #[test]
    fn a_name_is_copied_in_full_as_its_language_writes_it() {
        let name = |rel: &str, t: &str, line| full_name(rel, t, &crate::core::outline::outline(rel, t), line);
        let php = "<?php\nnamespace App\\Models;\nclass User\n{\n    public function save()\n    {\n    }\n}\n"; assert_eq!(name("app/Models/User.php", php, 4).as_deref(), Some("\\App\\Models\\User::save")); assert_eq!(name("app/Models/User.php", php, 2).as_deref(), Some("\\App\\Models\\User")); assert_eq!(name("app/Models/User.php", php, 5), None);
        let java = "package com.shop;\npublic class Cart {\n    public int total() {\n        return 1;\n    }\n}\n"; assert_eq!(name("src/Cart.java", java, 2).as_deref(), Some("com.shop.Cart#total"));
        let py = "class Cart:\n    def total(self):\n        return 1\n"; assert_eq!(name("shop/cart.py", py, 1).as_deref(), Some("shop.cart.Cart.total"));
        assert_eq!(name("a.ts", "export class A {}\n", 0), None);
    }
    #[test]
    fn the_names_a_type_comes_from() {
        let s = |p: &str, t: &str| supers(p, t, 0).into_iter().map(|x| x.2).collect::<Vec<_>>();
        assert_eq!(s("a.php", "final class A extends \\App\\B implements C,\n    D\n{\n}"), ["B", "C", "D"]); assert_eq!(s("a.py", "class A(B, m.C, metaclass=M):\n    x: int"), ["B", "C"]); assert_eq!(s("a.kt", "class A(val x: Int) : B(x), C {"), ["B", "C"]);
        assert_eq!(s("a.ts", "export class A<T> extends B<T> implements C {"), ["B", "C"]); assert_eq!(s("a.rs", "impl Draw for Circle {"), ["Draw", "Circle"]); assert_eq!(s("a.java", "class A {"), Vec::<String>::new()); assert_eq!(s("a.cs", "class A : B, IC"), ["B", "IC"]); assert_eq!(s("a.rb", "class A < B\n  def x"), ["B"]);
    }
    #[test]
    fn a_method_and_its_type_are_known_at_a_line() {
        let of = |p: &str, t: &str, l| method_of(p, t, &crate::core::outline::outline(p, t), l);
        let php = "<?php\nclass A extends B {\n    public function save() {\n        return 1;\n    }\n    public $x;\n}\n"; assert_eq!(of("a.php", php, 3), Some((1, Some("save".into())))); assert_eq!(of("a.php", php, 1), Some((1, None))); assert_eq!(of("a.php", php, 0), None);
        let rs = "impl Draw for Circle {\n    fn draw(&self) {\n        one();\n    }\n}\nimpl Circle {\n    fn own(&self) {}\n}\n"; assert_eq!(of("a.rs", rs, 2), Some((0, Some("draw".into())))); assert_eq!(of("a.rs", rs, 6), None);
        assert!(declares("    public function save($x)", "save") && declares("def save(self):", "save") && !declares("  $this->save();", "save") && !declares("return save", "save"));
    }
    #[test]
fn a_declaration_goes_with_its_comments_and_nothing_else() {
        // (the line of the declaration, what is left)
        let gone = |p: &str, t: &str, line: u32| -> Option<String> { let items = crate::core::outline::outline(p, t); let own = Item { name: String::new(), kind: "constant".into(), line: line + 1, end: line + 1, depth: 0 }; let it = declared(&items, line).unwrap_or(&own); whole_declaration(p, t, &items, it).map(|r| t.lines().enumerate().filter(|(i, _)| !r.contains(&(*i as u32))).map(|(_, l)| format!("{l}\n")).collect()) };
        let ts = "class A {\n    a() {}\n\n    /** says */\n    @x\n    b() {\n    }\n\n    c() {}\n}\n";
        assert_eq!(gone("a.ts", ts, 5).unwrap(), "class A {\n    a() {}\n\n    c() {}\n}\n"); assert_eq!(gone("a.ts", ts, 8).unwrap(), "class A {\n    a() {}\n\n    /** says */\n    @x\n    b() {\n    }\n}\n"); assert_eq!(gone("a.ts", "const A = [\n  1,\n];\nconst B = 2;\n", 0).unwrap(), "const B = 2;\n");
        // brackets in quotes, comments and patterns are text
        assert_eq!(gone("a.php", "<?php\nclass A {\n    const OPEN = '(';\n    const B = 1;\n    public function save() {\n        return 1;\n    }\n}\n$x = 1;\n", 2).unwrap(), "<?php\nclass A {\n    const B = 1;\n    public function save() {\n        return 1;\n    }\n}\n$x = 1;\n");
        assert_eq!(gone("a.ts", "const OPEN = '(';\nconst b = f(1));\nconst c = 2;\n", 0).unwrap(), "const b = f(1));\nconst c = 2;\n"); assert_eq!(gone("a.ts", "function q(s) {\n  return s.replace(/[\"({]/g, '')\n}\nfunction r() {\n  return 1\n}\n", 0).unwrap(), "function r() {\n  return 1\n}\n");
        assert_eq!(gone("a.php", "<?php\nclass A {\n    public function q() {\n        return <<<SQL\n            it's (a { select\n            SQL;\n    }\n    public function r() {\n    }\n}\n", 2).unwrap(), "<?php\nclass A {\n    public function r() {\n    }\n}\n");
        // what goes on below without a bracket goes along, up to its end and never past what holds it
        assert_eq!(gone("a.ts", "const f = (a) =>\n  g(a);\nconst b = 1;\n", 0).unwrap(), "const b = 1;\n"); assert_eq!(gone("a.ts", "type A =\n  | 'a'\n  | 'b';\ntype B = 1;\n", 0).unwrap(), "type B = 1;\n"); assert_eq!(gone("a.ts", "const f = (a) =>\n  g(a, {\n  b: 1\n});\nconst b = 1;\n", 0).unwrap(), "const b = 1;\n"); assert_eq!(gone("a.ts", "const f = g(\n  1\n)\n  .h()\n  .i() // why\nconst b = 1\n", 0).unwrap(), "const b = 1\n");
        assert_eq!(gone("a.kt", "class A {\n    fun a() =\n        b()\n    fun c() = 1\n}\n", 1).unwrap(), "class A {\n    fun c() = 1\n}\n"); assert_eq!(gone("a.php", "<?php\nclass A {\n    const A = 'a'\n        . 'b';\n    const B = 1;\n}\n", 2).unwrap(), "<?php\nclass A {\n    const B = 1;\n}\n");
        assert_eq!(gone("a.ts", "const a = 1; // one\n  odd();\n", 0).unwrap(), "  odd();\n");
        // never closed inside what holds it: its own line only; a block that does not match: nothing
        assert_eq!(gone("a.php", "<?php\nclass A {\n    const X = foo(;\n    const B = 1;\n}\nfoo());\n", 2).unwrap(), "<?php\nclass A {\n    const B = 1;\n}\nfoo());\n"); assert_eq!(gone("a.ts", "function a() {\n  if (x) {\n}\nfunction b() {\n}\n", 0), None);
        // C: what the preprocessor reads is no comment of the function's; Rust's and PHP's attributes go along
        assert_eq!(gone("a.c", "#include <a.h>\n#define MAX 10\n#endif\nstatic int foo(void) {\n}\n\nint x;\n", 3).unwrap(), "#include <a.h>\n#define MAX 10\n#endif\n\nint x;\n"); assert_eq!(gone("a.rs", "#[derive(Debug)]\n/// says\nstruct A {\n}\nstruct B {\n}\n", 2).unwrap(), "struct B {\n}\n"); assert_eq!(gone("a.php", "<?php\n#[Route('/a')]\n# says\nfunction a() {\n}\nfunction b() {\n}\n", 3).unwrap(), "<?php\nfunction b() {\n}\n");
        assert_eq!(gone("a.py", "import a\n# says\n@mark(\n    1,\n)\ndef f():\n    return 1\n\n\ndef g():\n    pass\n", 5).unwrap(), "import a\n\n\ndef g():\n    pass\n"); assert_eq!(gone("a.cs", "class A\n{\n    [Test]\n    void F(\n        int a,\n        int b,\n        int c)\n    {\n    }\n    void G()\n    {\n    }\n}\n", 3).unwrap(), "class A\n{\n    void G()\n    {\n    }\n}\n");
    }
}
