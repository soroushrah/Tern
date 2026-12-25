//! (0.18.2) The suggestion list, without the window: what an engine's answer offers, which of it fits what is typed and
//! in which order, and what accepting a row replaces **in the text of now**. An engine answers for the text of the
//! question; keys go on meanwhile. So an answer is kept with the place it was asked for (`Batch`), a row is matched
//! against what stands there now, and its edit is counted from that place, never taken as positions of the old text
//! (which ate `os.` when `path` was accepted after `os.pa`). The window's side is ui/suggestui.rs.
use serde_json::Value;
use std::ops::Range;

/// One row an engine offers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub label: String,
    /// shown at the row's right: the module, the type, the signature
    pub detail: String,
    /// LSP's CompletionItemKind (0: none)
    pub kind: u8,
    /// what the typed text is compared with, and the same in lower case
    pub filter: String,
    low: String,
    sort: String,
    /// what is put in; `snippet`: with places to fill in (`$1`, `${2:name}`)
    pub text: String,
    pub snippet: bool,
    /// how many bytes before and after the question's place it replaces (None: the word that is typed)
    pub range: Option<(usize, usize)>,
    /// other changes that come with it (an import)
    pub extra: Vec<lsp_types::TextEdit>,
    pub doc: String,
    pub old: bool,
    pub first: bool,
    /// the engine's own item, sent back to it for what it left out
    pub raw: Value,
}
/// What one engine (or Tern's snippets) answered to one question.
#[derive(Clone, Debug, Default)]
pub struct Batch {
    /// who (the file's engine 0, the others after it): its rows come first among equals
    pub from: usize,
    /// the byte offset asked for, and the text of its line before it
    pub at: usize, pub lead: String,
    pub items: Vec<Item>,
    /// the engine left some out: asked again with the next key
    pub incomplete: bool,
    /// chosen and put in order already for what is typed (the database's names)
    pub whole: bool,
}
/// The most rows kept of one answer (the engine's first ones).
pub const MOST: usize = 20_000;

/// A character of a name in a file of this kind (`-` in CSS and HTML, `$` in PHP and JavaScript).
pub fn word_char(c: char, ext: &str) -> bool {
    c.is_alphanumeric() || c == '_' || match c { '$' => matches!(ext, "php" | "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts" | "vue" | "svelte" | "sh" | "bash" | "scss"), '-' => matches!(ext, "css" | "scss" | "less" | "html"), '@' => matches!(ext, "css" | "scss" | "less"), _ => false }
}
/// Where the word that ends at the end of `before` starts.
pub fn word_start(before: &str, ext: &str) -> usize { before.char_indices().rev().take_while(|(_, c)| word_char(*c, ext)).last().map_or(before.len(), |(i, _)| i) }

/// A UTF-16 column of a line as a byte offset in it.
fn byte_at(line: &str, col: u64) -> usize { let mut n = 0; for (i, c) in line.char_indices() { if n >= col { return i } n += c.len_utf16() as u64; } line.len() }

/// An engine's answer. `line`: the whole line asked in, `at`: the place in it (bytes), `row`: its number.
pub fn read(v: Value, from: usize, offset: usize, line: &str, at: usize, row: u32) -> Batch {
    let (list, incomplete, defaults) = match v {
        Value::Array(a) => (a, false, Value::Null),
        Value::Object(mut o) => (match o.remove("items") { Some(Value::Array(a)) => a, _ => vec![] }, o.get("isIncomplete").and_then(Value::as_bool).unwrap_or(false), o.remove("itemDefaults").unwrap_or(Value::Null)),
        _ => (vec![], false, Value::Null),
    };
    let range = |r: &Value, end: &Value| -> Option<(usize, usize)> {
        let (s, e) = (&r["start"], &end["end"]);
        if s["line"] != row || e["line"] != row { return None }
        let (a, b) = (byte_at(line, s["character"].as_u64()?), byte_at(line, e["character"].as_u64()?));
        Some((at.saturating_sub(a), b.saturating_sub(at)))
    };
    let over = list.len() > MOST;
    let mut items: Vec<Item> = list.into_iter().take(MOST).filter_map(|raw| {
        let s = |k: &str| raw[k].as_str().map(str::to_string);
        let label = s("label")?;
        let edit = &raw["textEdit"];
        // (an edit with an insert and a replace range: the insert one; Tab takes the rest of the word itself)
        let r = if edit.is_object() { let r = if edit["insert"].is_object() { &edit["insert"] } else { &edit["range"] }; range(r, r) } else { let r = &defaults["editRange"]; let r = if r["insert"].is_object() { &r["insert"] } else { r }; if r["start"].is_object() { range(r, r) } else { None } };
        let text = edit["newText"].as_str().map(str::to_string).or_else(|| s("textEditText").filter(|_| r.is_some())).or_else(|| s("insertText")).unwrap_or_else(|| label.clone());
        let filter = s("filterText").unwrap_or_else(|| label.clone());
        let ld = &raw["labelDetails"];
        let (a, b) = (ld["detail"].as_str().unwrap_or("").trim(), ld["description"].as_str().unwrap_or("").trim());
        let detail = if a.is_empty() || b.is_empty() || a.contains(b) { format!("{a}{}", if a.is_empty() { b } else { "" }) } else { format!("{a}  {b}") };
        let detail = if detail.is_empty() { s("detail").unwrap_or_default() } else { detail };
        let snippet = raw["insertTextFormat"].as_u64().or_else(|| defaults["insertTextFormat"].as_u64()) == Some(2);
        let text = if snippet && (takes_something(&label) || takes_something(a)) { into_call(text) } else { text };
        let extra = serde_json::from_value(raw["additionalTextEdits"].clone()).unwrap_or_default();
        Some(Item { detail: detail.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect(), kind: raw["kind"].as_u64().unwrap_or(0) as u8, low: filter.to_lowercase(), filter, sort: s("sortText").unwrap_or_else(|| label.clone()), text, snippet, range: r, extra, doc: doc_of(&raw["documentation"]),
            old: raw["deprecated"] == true || raw["tags"].as_array().is_some_and(|t| t.iter().any(|x| x == 1)), first: raw["preselect"] == true, label, raw })
    }).collect();
    if let Some(d) = defaults.get("data").filter(|d| !d.is_null()) { for i in items.iter_mut() { if i.raw["data"].is_null() { i.raw["data"] = d.clone(); } } }
    // the engine's order, once: what fits what is typed keeps it
    items.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.label.cmp(&b.label)));
    Batch { from, at: offset, lead: line[..at].to_string(), items, incomplete: incomplete || over, whole: false }
}
/// Whether a call as an engine writes it takes something: `find($page = …)`, not `all()`.
fn takes_something(call: &str) -> bool { call.find('(').is_some_and(|i| !call[i + 1..].trim_start().starts_with(')') && call[i + 1..].contains(')')) }
/// A call without anything to fill in, of something that takes arguments one may leave out: the cursor goes between its brackets
/// (engines put it behind them), where parameter help says what it takes.
fn into_call(text: String) -> String { match text.strip_suffix("()$0").or(text.strip_suffix("()")) { Some(name) if !name.contains(['$', '(']) || name.replace("\\$", "").find(['$', '(']).is_none() => format!("{name}($0)"), _ => text } }
/// The engines that name a function and leave its brackets to the editor (the others write them, `completeFunctionCalls` and the like).
pub fn leaves_brackets(label: &str) -> bool { matches!(label, "Vue language server" | "Svelte language server" | "basedpyright") }
/// They are put in, but not where it is only named (`only_named`). `above`: the text before the cursor, some of it.
pub fn with_brackets(b: &mut Batch, line: &str, at: usize, above: &str) {
    if only_named(line, at, above) { return }
    for i in b.items.iter_mut().filter(|i| matches!(i.kind, 2 | 3) && !i.snippet && bare(&i.text)) { i.text.push_str("()"); }
}
/// A plain name (some engines give the point before it too: `.toString`).
fn bare(t: &str) -> bool { let n = t.trim_start_matches(['?', '.']); !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '$')) }
/// Whether a function at this place is named and not called: in an import, given itself (`onclick={add}`, `@add`), or its brackets are there.
fn only_named(line: &str, at: usize, above: &str) -> bool {
    let word = |s: &str| s.chars().rev().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '$')).map(char::len_utf8).sum::<usize>();
    let before = line[..at - word(&line[..at])].trim_end(); let next = line[at..].trim_start_matches(|c: char| c.is_alphanumeric() || matches!(c, '_' | '$'));
    let imports = |l: &str| ["import ", "import{", "from ", "export {", "def ", "async def "].iter().any(|w| l.trim_start().starts_with(w));
    // (an import over several lines: the bracket that is still open began one)
    let open = above.rfind(['{', '(']).filter(|i| !above[*i..].contains(['}', ')'])).is_some_and(|i| imports(above[..=i].rsplit('\n').next().unwrap_or("")));
    before.ends_with("={") || before.ends_with('@') || imports(line) || open || next.starts_with('(')
}
/// The files whose engine (TypeScript's) leaves a constant's or an import's brackets out, and says only in the row's detail that it is a function.
pub fn is_script(ext: &str) -> bool { matches!(ext, "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts" | "vue" | "svelte") }
/// The call's brackets for a row whose detail says it is a function (`const add: (a: number) => number`, `(alias) function add(…)`):
/// each argument that is needed is a place to fill in, as its engine writes them for a declared function.
pub fn call_told(detail: &str) -> Option<String> {
    let mut d = detail.trim_start(); if d.starts_with('(') { d = d[d.find(") ")? + 2..].trim_start(); }
    let (function, d) = match d.split_once(' ') { Some(("function", r)) => (true, r), Some(("const" | "let" | "var", r)) => (false, r), _ => (false, d) };
    let name = d.find(|c: char| !(c.is_alphanumeric() || "_$.#".contains(c)))?; let mut t = &d[name..];
    if !function { t = t.strip_prefix(':')?.trim_start(); }
    if t.starts_with('<') { t = &t[closed(t)?..]; }
    if !t.starts_with('(') { return None }
    let end = closed(t)?; if !function && !t[end..].trim_start().starts_with("=>") { return None }
    // its arguments, by the commas between them
    let (mut args, mut rest) = (vec![], &t[1..end - 1]);
    while !rest.trim().is_empty() { let n = comma(rest); args.push(rest[..n].trim()); rest = rest.get(n + 1..).unwrap_or(""); }
    let (mut out, mut n, mut may) = (vec![], 0, false);
    for a in args {
        let name = a.split([':', ' ']).next().unwrap_or(""); if name == "this" { continue }
        if a.starts_with("...") || name.ends_with('?') { may = true; continue }
        n += 1; out.push(if name.starts_with(['{', '[']) || name.is_empty() { format!("${n}") } else { format!("${{{n}:{}}}", name.replace('$', "\\$")) });
    }
    Some(match (out.is_empty(), may) { (true, false) => "()$0".into(), (true, true) => "($0)".into(), (_, false) => format!("({})$0", out.join(", ")), _ => format!("({}${})$0", out.join(", "), n + 1) })
}
/// How long the bracket a text begins with is, with its end (the `>` of an arrow is none).
fn closed(t: &str) -> Option<usize> {
    let mut deep = 0; let mut was = ' ';
    for (i, c) in t.char_indices() { match c { '(' | '[' | '{' | '<' => deep += 1, '>' if was == '=' => {} ')' | ']' | '}' | '>' => { deep -= 1; if deep == 0 { return Some(i + c.len_utf8()) } } _ => {} } was = c; }
    None
}
/// Where the first comma outside brackets is (the text's end: none).
fn comma(t: &str) -> usize { let mut i = 0; while let Some(c) = t[i..].chars().next() { if c == ',' { return i } i += if "([{<".contains(c) { match closed(&t[i..]) { Some(n) => n, None => return t.len() } } else { c.len_utf8() }; } t.len() }
/// A row that is put in with those brackets: not where a function is only named, also as a tag, a type, a member's name or in short for one.
pub fn told_call(item: &mut Item, call: &str, line: &str, at: usize, above: &str) {
    if item.snippet || !bare(&item.text) || only_named(line, at, above) { return }
    let word = |s: &str| s.chars().rev().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '$')).map(char::len_utf8).sum::<usize>();
    let start = &line[..at - word(&line[..at])]; let before = start.trim_end(); let dot = before.ends_with('.') || item.text.starts_with(['.', '?']);
    if matches!(item.kind, 5 | 10) && !dot { return }
    if !dot { if start.ends_with('<') || start.ends_with("</") || before.ends_with("typeof") || before.ends_with("export default") || in_names(&above[..above.len() - word(above)]) { return } }
    item.text = format!("{}{call}", item.text.replace('$', "\\$")); item.snippet = true;
}
/// The name a text that goes in begins with (`\\Foo\\Bar::of($0)`: all before the bracket, its first line).
pub fn name_of(text: &str) -> String { text.split(['(', '\n']).next().unwrap_or("").trim().to_string() }
/// Whether the place after `above` is in the brackets of an object's or a pattern's names (`{ add, … }`), not of a block.
fn in_names(above: &str) -> bool {
    let t = above.trim_end(); if !t.ends_with(['{', ',']) { return false }
    let mut deep = 0; let Some(i) = t.char_indices().rev().find(|(_, c)| { match c { ')' | ']' | '}' => deep += 1, '(' | '[' | '{' => deep -= 1, _ => {} } deep < 0 }).map(|x| x.0) else { return false };
    if !t[i..].starts_with('{') { return false } let pre = t[..i].trim_end();
    t.ends_with(',') || pre.ends_with(['(', '=', ',', ':', '[', '?', '&', '|']) || ["return", "const", "let", "var", "default"].iter().any(|w| pre.ends_with(w))
}
/// An import a helper adds to a script inside a page is indented as the line it comes before (the Svelte one takes four spaces where the
/// project does not say). `below`: the text from where it is put in.
pub fn import_as_below(ext: &str, new: &str, below: &str) -> Option<String> {
    let lead = |l: &str| l.len() - l.trim_start_matches([' ', '\t']).len(); let full = |l: &&str| !l.trim().is_empty();
    if !matches!(ext, "svelte" | "vue") || !new.lines().any(|l| full(&l)) || !new.lines().filter(full).all(|l| l.trim_start().starts_with("import ") && l.contains(" from ")) { return None }
    let next = below.lines().find(full).filter(|l| !l.trim_start().starts_with("</"))?; let own = &next[..lead(next)];
    Some(new.split_inclusive('\n').map(|l| if full(&l) { format!("{own}{}", &l[lead(l)..]) } else { l.to_string() }).collect())
}
/// Documentation (a text, or marked text) as text.
pub fn doc_of(v: &Value) -> String { v.as_str().or(v["value"].as_str()).unwrap_or("").chars().take(6000).collect() }
/// A row of Tern's own (a snippet, a name of the database), in the order it is given.
pub fn own(label: &str, detail: &str, kind: u8, text: &str, snippet: bool, before: usize, n: usize) -> Item {
    Item { label: label.into(), detail: detail.into(), kind, filter: label.into(), low: label.to_lowercase(), sort: format!("{n:06}"), text: text.into(), snippet, range: Some((before, 0)), ..Default::default() }
}

/// How well a name fits what is typed: 0 the best, None: not at all. `low` is the name in lower case.
fn tier(name: &str, low: &str, typed: &str, typed_low: &str) -> Option<u8> {
    if typed.is_empty() { return Some(3) }
    if name == typed { return Some(0) }
    if low == typed_low { return Some(1) }
    if name.starts_with(typed) { return Some(2) }
    if low.starts_with(typed_low) { return Some(3) }
    let hits = hits(name, typed)?;
    // whole beginnings of its words (`gUN`, `get_user_n`) before a piece in the middle, before letters here and there
    let starts = |i: usize| i == 0 || { let c: Vec<char> = name.chars().collect(); !c[i - 1].is_alphanumeric() || (c[i].is_uppercase() && !c[i - 1].is_uppercase()) };
    let runs = hits.iter().enumerate().filter(|(k, i)| *k == 0 || hits[k - 1] + 1 != **i).map(|x| *x.1).collect::<Vec<_>>();
    if runs.iter().all(|i| starts(*i)) { Some(4) } else if low.contains(typed_low) { Some(5) } else { Some(6) }
}
/// The characters of a name that what is typed stands for (by their number); None: it does not fit. The first one
/// must begin a word of the name, or all stand together: letters found anywhere would fit nearly everything.
pub fn hits(name: &str, typed: &str) -> Option<Vec<usize>> {
    let low = |c: char| c.to_lowercase().next().unwrap_or(c);
    let n: Vec<char> = name.chars().collect(); let t: Vec<char> = typed.chars().map(low).collect();
    if t.is_empty() { return Some(vec![]) }
    if t.len() > n.len() { return None }
    let starts = |i: usize| i == 0 || !n[i - 1].is_alphanumeric() || (n[i].is_uppercase() && !n[i - 1].is_uppercase());
    // together
    if let Some(s) = (0..=n.len() - t.len()).filter(|s| t.iter().enumerate().all(|(k, c)| low(n[s + k]) == *c)).min_by_key(|s| (!starts(*s), *s)) { return Some((s..s + t.len()).collect()) }
    // the beginnings of words first, going on in a word while it fits
    fn go(k: usize, from: usize, prev: Option<usize>, n: &[char], t: &[char], starts: &dyn Fn(usize) -> bool, low: &dyn Fn(char) -> char, left: &mut u32) -> Option<Vec<usize>> {
        if k == t.len() { return Some(vec![]) }
        if *left == 0 { return None } *left -= 1;
        if let Some(p) = prev { if p + 1 < n.len() && low(n[p + 1]) == t[k] { if let Some(mut r) = go(k + 1, p + 2, Some(p + 1), n, t, starts, low, left) { r.insert(0, p + 1); return Some(r) } } }
        for i in from..n.len() { if starts(i) && low(n[i]) == t[k] { if let Some(mut r) = go(k + 1, i + 1, Some(i), n, t, starts, low, left) { r.insert(0, i); return Some(r) } } }
        None
    }
    let mut left = 400;
    if let Some(r) = go(0, 0, None, &n, &t, &starts, &low, &mut left) { return Some(r) }
    // letters in this order, from the beginning of a word on
    let first = (0..n.len()).find(|i| starts(*i) && low(n[*i]) == t[0])?;
    let mut out = vec![first]; let mut i = first + 1;
    for c in &t[1..] { while i < n.len() && low(n[i]) != *c { i += 1; } if i == n.len() { return None } out.push(i); i += 1; }
    Some(out)
}

impl Batch {
    /// What stands now where the item goes in, up to the cursor (`before`: the text of now before the cursor, `base`: its
    /// offset). None: the text before the question's place is another one, the answer is not for here any more.
    fn typed<'a>(&self, i: &Item, before: &'a str, base: usize, word: usize) -> Option<&'a str> {
        let at = self.at.checked_sub(base)?;
        let start = match i.range { Some((b, _)) if at <= before.len() => at.saturating_sub(b), _ => word };
        before.get(start..)
    }
    /// Whether this answer is still for the line as it is: what stood before the word that is typed did not change.
    pub fn fits(&self, before: &str, base: usize, word: usize) -> bool { self.at >= base && word <= self.lead.len() && self.at - base == self.lead.len() && before.get(..word) == self.lead.get(..word) }
}
/// The rows that fit, best first: (batch, item). `before`: the line's text up to the cursor, which starts at `base`;
/// `word`: where in it the typed word starts.
pub fn rank(all: &[Batch], before: &str, base: usize, word: usize) -> Vec<(u16, u32)> {
    let mut tiers: [Vec<(u16, u32)>; 7] = Default::default(); let mut seen = std::collections::HashSet::new();
    let mut order: Vec<usize> = (0..all.len()).collect(); order.sort_by_key(|b| all[*b].from);
    let typed_word = &before[word..]; let word_low = typed_word.to_lowercase();
    for b in order {
        let batch = &all[b]; if !batch.fits(before, base, word) { continue }
        if batch.whole { tiers[0].extend((0..batch.items.len()).map(|k| (b as u16, k as u32))); continue }
        let mut last: Option<(&str, String)> = None;
        for (k, i) in batch.items.iter().enumerate() {
            let Some(typed) = batch.typed(i, before, base, word) else { continue };
            if last.as_ref().is_none_or(|l| l.0 != typed) { last = Some((typed, typed.to_lowercase())); }
            let low = &last.as_ref().unwrap().1;
            // (an edit from further left whose name does not say so: compared with the word alone)
            let fit = tier(&i.filter, &i.low, typed, low).or_else(|| (typed.len() != typed_word.len()).then(|| tier(&i.filter, &i.low, typed_word, &word_low)).flatten());
            let Some(t) = fit else { continue };
            // (two engines that say the same: once)
            if batch.from > 0 && !i.label.is_empty() && seen.contains(&(i.label.as_str(), i.kind)) { continue }
            if all.len() > 1 { seen.insert((i.label.as_str(), i.kind)); }
            tiers[t as usize].push((b as u16, k as u32));
        }
    }
    tiers.concat()
}
/// The row a list with nothing typed starts on: the one its engine marked.
pub fn start_row(all: &[Batch], rows: &[(u16, u32)], typed: bool) -> usize { if typed { 0 } else { rows.iter().position(|(b, i)| all[*b as usize].items[*i as usize].first).unwrap_or(0) } }

/// What accepting a row replaces at each cursor, in the text of now (byte ranges, in the order of the cursors given).
/// `cursors`: the one with the list first. `rest`: also the rest of the word after the cursor (Tab).
pub fn ranges(batch: &Batch, item: &Item, line_of: &dyn Fn(usize) -> (usize, String), cursors: &[usize], rest: bool, ext: &str) -> Vec<Range<usize>> {
    let Some(&main) = cursors.first() else { return vec![] };
    let (base, line) = line_of(main); let at = main - base; let word = word_start(&line[..at], ext);
    // (an answer that is not for this place: only the word goes)
    let start = match item.range { Some((b, _)) if batch.fits(&line[..at], base, word.min(batch.lead.len())) => (batch.at - base).saturating_sub(b), _ => word };
    let tail = |line: &str, at: usize| line[at..].chars().take_while(|c| word_char(*c, ext)).map(char::len_utf8).sum::<usize>();
    let after = if rest { tail(&line, at).max(item.range.map_or(0, |r| r.1)) } else { item.range.map_or(0, |r| r.1) }.min(line.trim_end_matches(['\n', '\r']).len() - at);
    let (gone, next) = (line[start..at].to_string(), line[at..at + after].to_string());
    cursors.iter().map(|c| {
        if *c == main { return base + start..main + after }
        let (b, l) = line_of(*c); let p = c - b;
        let s = if l[..p].ends_with(&gone) { p - gone.len() } else { word_start(&l[..p], ext) };
        b + s..c + if l[p..].starts_with(&next) { next.len() } else if rest { tail(&l, p) } else { 0 }
    }).collect()
}
/// The text a row puts in where a call's brackets are there already: without its own (`name|(…)`).
pub fn without_call(item: &Item, next: Option<char>) -> String {
    let name = item.text.find('(').filter(|i| *i > 0 && next == Some('(') && item.text[..*i].chars().all(|c| c.is_alphanumeric() || "_$.:\\!?".contains(c)));
    match name { Some(i) => item.text[..i].to_string(), None => item.text.clone() }
}
/// An edit's new text with the line's indentation after each new line (a snippet gets it when it is expanded).
pub fn indented(text: &str, indent: &str) -> String { if indent.is_empty() || !text.contains('\n') { text.to_string() } else { text.replace('\n', &format!("\n{indent}")) } }

/// (0.18.2) A call as its engine tells it: how it is written, each argument's place in that and what is said about it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Call { pub label: String, pub args: Vec<(Range<usize>, String)>, pub doc: String,
    /// the argument at the cursor (None: none, `f()`)
    pub arg: Option<usize> }
/// The calls of a `textDocument/signatureHelp` answer (one name can have several forms) and the one that fits. None: no call here.
pub fn calls(v: &Value) -> Option<(Vec<Call>, usize)> {
    let list: Vec<Call> = v["signatures"].as_array()?.iter().take(50).filter_map(|s| {
        let label: String = s["label"].as_str()?.chars().take(2000).collect(); let mut from = label.find('(').map_or(0, |i| i + 1);
        let args = s["parameters"].as_array().into_iter().flatten().map(|p| {
            let r = match &p["label"] {
                Value::Array(a) => { let u = |i: usize| { let n = a.get(i).and_then(Value::as_u64).unwrap_or(0) as usize; let mut k = 0; label.char_indices().find(|(_, c)| { let at = k; k += c.len_utf16(); at >= n }).map_or(label.len(), |x| x.0) }; let (a, b) = (u(0), u(1)); a..b.max(a) }
                l => { let l = l.as_str().unwrap_or(""); label.get(from..).and_then(|x| x.find(l)).map_or(0..0, |i| from + i..from + i + l.len()) }
            };
            from = from.max(r.end); (r, doc_of(&p["documentation"]))
        }).collect::<Vec<_>>();
        // (a form may tell its own argument; one past the last is none)
        let arg = s.get("activeParameter").or(v.get("activeParameter")).map_or(Some(0), Value::as_u64).map(|x| x as usize).filter(|i| *i < args.len());
        Some(Call { label, args, doc: doc_of(&s["documentation"]), arg })
    }).collect();
    (!list.is_empty()).then(|| { let on = (v["activeSignature"].as_u64().unwrap_or(0) as usize).min(list.len() - 1); (list, on) })
}
/// Where the bracket of the call around the end of `text` is (what stands before the cursor). Brackets in quotes do not count.
pub fn open_call(text: &str) -> Option<usize> {
    // (the cursor is in quotes: from where they open; a lone apostrophe opens none)
    let line = text.rfind('\n').map_or(0, |i| i + 1); let (mut quote, mut skip) = (None, false);
    for (i, c) in text[line..].char_indices() { if std::mem::take(&mut skip) { continue } match (c, quote) { ('\\', _) => skip = true, ('"' | '\'' | '`', None) => quote = Some((c, line + i)), (c, Some((q, _))) if c == q => quote = None, _ => {} } }
    quote.and_then(|(_, i)| bracket(&text[..i])).or_else(|| bracket(text))
}
fn bracket(text: &str) -> Option<usize> {
    let (mut deep, mut end) = (0usize, text.len());
    while let Some((i, c)) = text[..end].char_indices().next_back() {
        end = i;
        match c {
            ')' | ']' | '}' => deep += 1,
            '(' if deep == 0 => return Some(i),
            '(' | '[' | '{' => deep = deep.saturating_sub(1),
            // a text on this line: over it
            '"' | '\'' | '`' => { let line = text[..i].rfind('\n').map_or(0, |x| x + 1); if let Some(q) = text[line..i].rfind(c) { end = line + q; } }
            ';' if deep == 0 => return None,
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Svelte: brackets for a function, not for one that is given on; its import is indented as the script is.
    #[test]
    fn a_script_in_a_page_is_written_as_the_others() {
        let texts = |line: &str, at: usize| { let mut b = read(json!([{"label": "onMount", "kind": 3}, {"label": "count", "kind": 6}, {"label": "f", "kind": 3, "insertText": "f($1)", "insertTextFormat": 2}, {"label": "z", "kind": 2, "insertText": ".z"}]), 0, at, line, at, 0); with_brackets(&mut b, line, at, &line[..at]); b.items.iter().map(|i| i.text.clone()).collect::<Vec<_>>() };
        assert_eq!(texts("  onMo", 6), ["count", "f($1)", "onMount()", ".z()"]); for (l, at) in [("<b onclick={onMo}>", 16), ("import { onMo } from 'svelte'", 13), ("  onMo(1)", 6)] { assert_eq!(texts(l, at)[2], "onMount", "{l}"); }
        let mut b = read(json!([{"label": "onMount", "kind": 3}]), 0, 9, "  onM", 5, 0); with_brackets(&mut b, "  onM", 5, "import {\n  tick,\n  onM"); assert_eq!(b.items[0].text, "onMount"); with_brackets(&mut b, "  onM", 5, "import {\n  tick } from 'svelte'\nif (a) {\n  onM"); assert_eq!(b.items[0].text, "onMount()");
        let new = "\n    import { onMount } from \"svelte\";\n";
        assert_eq!(import_as_below("svelte", new, "\n  let a = 1\n").as_deref(), Some("\n  import { onMount } from \"svelte\";\n")); assert_eq!(import_as_below("svelte", new, "\n\tlet a\n").as_deref(), Some("\n\timport { onMount } from \"svelte\";\n"));
        assert_eq!(import_as_below("svelte", new, "\n</script>"), None); assert_eq!(import_as_below("ts", new, "\n  let a"), None); assert_eq!(import_as_below("svelte", "\n    let b;\n", "\n  let a"), None);
    }
    /// TypeScript's own words for a constant that is a function (taken from its engine, vtsls 0.2.9).
    #[test]
    fn a_constant_that_is_a_function_is_told_by_its_detail() {
        for (d, want) in [("(alias) const addNumbers: (a: number, b: number) => number\nimport addNumbers", Some("(${1:a}, ${2:b})$0")), ("(alias) const later: <T>(x: T) => Promise<T>\nimport later", Some("(${1:x})$0")), ("const g: <T extends () => void>(x: Map<string, T>, y: T) => T", Some("(${1:x}, ${2:y})$0")),
            ("(alias) const nowTime: () => number", Some("()$0")), ("(alias) const typed: (s: string) => (n: number) => void", Some("(${1:s})$0")), ("(alias) function plain(a: string): string\nimport plain", Some("(${1:a})$0")), ("(property) cb: (x: number) => number", Some("(${1:x})$0")), ("(property) Box<T>.cb: () => void", None),
            ("const arrowFn: (a: string, b?: number, ...rest: string[]) => string", Some("(${1:a}$2)$0")), ("const o: (b?: number) => string", Some("($0)")), ("const pat: ({ x, y }: {\n    x: number;\n    y: number;\n}, $k: string) => number", Some("($1, ${2:\\$k})$0")), ("const t: (this: Window, a: (n: number, m: string) => void) => void", Some("(${1:a})$0")),
            ("(alias) const maybe: ((s: string) => void) | undefined", None), ("(alias) const named: Fn", None), ("(alias) const num: 5", None), ("(alias) const value: {\n    cb: (x: number) => number;\n}", None), ("const c: new (a: string) => Date", None), ("class Date", None), ("const cut: (a: { b: num", None), ("", None), ("(", None), ("const é", None)] { assert_eq!(call_told(d).as_deref(), want, "{d}"); }
        let put = |text: &str, kind: u8, name: &str| { let mut i = Item { text: name.into(), kind, ..Default::default() }; let line = text.rsplit('\n').next().unwrap(); told_call(&mut i, "(${1:a})$0", line, line.len(), text); i.text };
        for t in ["ad", "x = ad", "if (a) { ad", "const f = () => { ad", "f(1, ad", "[1, ad", "return ad", "a < ad", "const x = { a: ad", "f({ a }, ad"] { assert_eq!(put(t, 6, "add"), "add(${1:a})$0", "{t}"); }
        for t in ["import { ad", "import {\n  a,\n  ad", "export { ad", "x = <Ad", "</Ad", "let t: typeof ad", "export default ad", "const { ad", "const { a, ad", "f({ ad", "return { a: 1, ad", "onClick={ad"] { assert_eq!(put(t, 6, "add"), "add", "{t}"); }
        assert_eq!((put("x.c", 5, "cb"), put("x.c", 5, ".cb"), put("f({ c", 5, "cb"), put("a", 6, "$a")), ("cb(${1:a})$0".into(), ".cb(${1:a})$0".into(), "cb".into(), "\\$a(${1:a})$0".into()));
    }
    use serde_json::json;
    fn labels(all: &[Batch], before: &str) -> Vec<String> { rank(all, before, 0, word_start(before, "py")).iter().map(|(b, i)| all[*b as usize].items[*i as usize].label.clone()).collect() }
    fn accept(b: &Batch, label: &str, text: &str, cursors: &[usize], rest: bool) -> String {
        let i = b.items.iter().find(|i| i.label == label).unwrap(); let mut out = text.to_string();
        let line = |o: usize| { let s = text[..o].rfind('\n').map_or(0, |x| x + 1); let e = text[s..].find('\n').map_or(text.len(), |x| s + x); (s, text[s..e].to_string()) };
        let mut r = ranges(b, i, &line, cursors, rest, "py"); r.sort_by_key(|r| std::cmp::Reverse(r.start)); for r in r { out.replace_range(r, &i.text); } out
    }
    /// The failure this file was written for: asked after `os.`, answered with an edit for that place, `pa` typed since.
    #[test]
    fn accepting_replaces_what_stands_there_now() {
        let e = |a: u32, b: u32, t: &str| json!({"range": {"start": {"line": 0, "character": a}, "end": {"line": 0, "character": b}}, "newText": t});
        // the edit is empty at the question's place, or replaces what was typed then, or goes further back
        let b = read(json!([{"label": "path", "textEdit": e(3, 3, "path")}, {"label": "plain"}, {"label": "whole", "filterText": "os.whole", "textEdit": e(0, 3, "shutil.whole")}]), 0, 3, "os.", 3, 0);
        assert_eq!(accept(&b, "path", "os.pa", &[5], false), "os.path");
        assert_eq!(accept(&b, "path", "os.", &[3], false), "os.path");
        assert_eq!(accept(&b, "plain", "os.pl", &[5], false), "os.plain");
        assert_eq!(accept(&b, "whole", "os.wh", &[5], false), "shutil.whole");
        let b = read(json!([{"label": "path", "textEdit": e(3, 5, "path")}]), 0, 5, "os.pa", 5, 0);
        assert_eq!((accept(&b, "path", "os.pat", &[6], false), accept(&b, "path", "os.p", &[4], false)), ("os.path".into(), "os.path".into()), "typed on, and taken back");
        // the rest of the word: only with Tab; an engine that asks for it: always
        assert_eq!((accept(&b, "path", "os.pa_old + 1", &[5], false), accept(&b, "path", "os.pa_old + 1", &[5], true)), ("os.path_old + 1".into(), "os.path + 1".into()));
        // an answer for another line never edits by its old places
        assert_eq!(accept(&b, "path", "import sys\nsys.pa", &[17], false), "import sys\nsys.path");
    }
    #[test]
    fn every_cursor_gets_it() {
        let b = read(json!([{"label": "path", "textEdit": {"range": {"start": {"line": 0, "character": 3}, "end": {"line": 0, "character": 3}}, "newText": "path"}}]), 0, 3, "os.", 3, 0);
        assert_eq!(accept(&b, "path", "os.pa\nx = os.pa\nother", &[5, 15], false), "os.path\nx = os.path\nother");
        assert_eq!(accept(&b, "path", "os.pa\nzz", &[5, 8], false), "os.path\npath", "another word there: that word");
    }
    /// The engine's order among what fits equally well; the exact name first, then beginnings, then words of the name.
    #[test]
    fn what_is_typed_decides_then_the_engines_order() {
        let b = read(json!([{"label": "Path", "sortText": "1"}, {"label": "pathlib", "sortText": "0"}, {"label": "path", "sortText": "9"}, {"label": "get_path", "sortText": "0"}, {"label": "isPath", "sortText": "0"}, {"label": "xpathy", "sortText": "0"}, {"label": "platform", "sortText": "0"}, {"label": "other", "sortText": "0"}]), 0, 0, "", 0, 0);
        assert_eq!(labels(&[b.clone()], "path"), ["path", "Path", "pathlib", "get_path", "isPath", "xpathy"]);
        assert_eq!(labels(&[b.clone()], ""), ["get_path", "isPath", "other", "pathlib", "platform", "xpathy", "Path", "path"], "nothing typed: as the engine says");
        assert_eq!(labels(&[b], "zz"), Vec::<String>::new());
        assert_eq!((hits("getUserName", "gun"), hits("get_user_name", "usna"), hits("wallet", "all"), hits("banana", "nn")), (Some(vec![0, 3, 7]), Some(vec![4, 5, 9, 10]), Some(vec![1, 2, 3]), None));
        assert_eq!(hits("überName", "übn"), Some(vec![0, 1, 4]));
    }
    #[test]
    fn the_first_engines_answer_stays_first_and_nothing_is_said_twice() {
        let a = read(json!([{"label": "route", "kind": 3}, {"label": "router", "kind": 3}]), 0, 0, "", 0, 0);
        let b = read(json!({"isIncomplete": true, "items": [{"label": "routes", "kind": 3, "sortText": "!"}, {"label": "route", "kind": 3}]}), 1, 0, "", 0, 0);
        assert!(b.incomplete && !a.incomplete);
        assert_eq!(labels(&[b, a], "rout"), ["route", "router", "routes"]);
    }
    /// Defaults for the whole list, an edit with two ranges, signs outside the basic plane before the word.
    #[test]
    fn answers_are_read_as_they_come() {
        let b = read(json!({"itemDefaults": {"editRange": {"insert": {"start": {"line": 4, "character": 5}, "end": {"line": 4, "character": 6}}, "replace": {}}, "insertTextFormat": 2, "data": 7}, "items": [{"label": "abc", "textEditText": "abc($0)", "tags": [1]}]}), 0, 100, "😀 = a", 8, 4);
        let i = &b.items[0]; assert_eq!((i.text.as_str(), i.snippet, i.range, i.old, &i.raw["data"]), ("abc($0)", true, Some((1, 0)), true, &json!(7)));
        assert_eq!((without_call(i, Some('(')), without_call(i, Some(' '))), ("abc".into(), "abc($0)".into()));
        assert_eq!(indented("a\n  b", "  "), "a\n    b");
        // as Pyrefly and PHPantom say them
        let b = read(json!([{"label": "f", "detail": "\n@overload\ndef f(\n    a: int\n) -> str"}, {"label": "j", "labelDetails": {"detail": " (import helpers)", "description": "helpers"}}, {"label": "p", "labelDetails": {"detail": ": void", "description": "Widget"}}]), 0, 0, "", 0, 0);
        assert_eq!(b.items.iter().map(|i| i.detail.as_str()).collect::<Vec<_>>(), ["@overload def f( a: int ) -> str", "(import helpers)", ": void Widget"]);
        assert_eq!(crate::core::snippets::preview("drawIt(${1:\\$size})$0"), "drawIt($size)");
        assert_eq!((word_start("a.b-c", "css"), word_start("a.b-c", "py"), word_start("$foo", "php"), word_start("$foo", "py")), (2, 4, 0, 1));
        assert!(read(Value::Null, 0, 0, "", 0, 0).items.is_empty());
    }
    /// Ranking a very long list stays far below a frame.
    #[test]
    fn a_long_list_is_ranked_fast() {
        let l: Vec<Value> = (0..MOST).map(|i| json!({"label": format!("module{i}_getUserName"), "sortText": format!("{i:05}")})).collect();
        let b = [read(json!(l), 0, 0, "", 0, 0)]; let t = std::time::Instant::now();
        for w in ["m", "mo", "mod", "gun", "zq"] { std::hint::black_box(rank(&b, w, 0, 0)); }
        let ms = t.elapsed().as_millis() / 5; println!("{ms} ms a key for {MOST} rows (debug build)"); assert!(ms < 400);
    }
    #[test]
    fn a_call_and_its_argument_are_read_as_engines_say_them() {
        let (l, on) = calls(&json!({"signatures": [{"label": "f(a, b: a)", "parameters": [{"label": "a"}, {"label": "b: a", "documentation": "the **b**"}]}, {"label": "f(ü😀, x)", "activeParameter": 1, "parameters": [{"label": [2, 5]}, {"label": [7, 8]}]}], "activeSignature": 7, "activeParameter": 1})).unwrap();
        assert_eq!((on, l[0].args[0].0.clone(), l[0].args[1].clone(), l[0].arg), (1, 2..3, (5..9, "the **b**".to_string()), Some(1)));
        assert_eq!((&l[1].label[l[1].args[0].0.clone()], &l[1].label[l[1].args[1].0.clone()]), ("ü😀", "x"));
        let one = |v: Value| calls(&json!({"signatures": [v]})).unwrap().0.remove(0).arg; assert_eq!((one(json!({"label": "f()"})), one(json!({"label": "f(a)", "parameters": [{"label": "a"}]})), one(json!({"label": "f(a)", "activeParameter": 3, "parameters": [{"label": "a"}]}))), (None, Some(0), None));
        assert!(calls(&Value::Null).is_none() && calls(&json!({"signatures": []})).is_none());
    }
    #[test]
    fn a_call_with_only_optional_arguments_keeps_the_cursor_inside() {
        let put = |label: &str, detail: &str, text: &str| read(json!([{"label": label, "labelDetails": {"detail": detail}, "insertText": text, "insertTextFormat": 2}]), 0, 0, "", 0, 0).items[0].text.clone();
        assert_eq!(put("findLatest($page = ..., $tag = ...)", ": Page", "findLatest()$0"), "findLatest($0)"); assert_eq!(put("get", "(a?: number)", "get()"), "get($0)");
        for (l, d, t) in [("all()", ": list<Post>", "all()$0"), ("find($id)", "", "find(${1:\\$id})$0"), ("map", "", "map()$0"), ("f(int)", "", "g(${1:a})()$0")] { assert_eq!(put(l, d, t), t); }
    }
    #[test]
    fn the_bracket_of_the_call_around_the_cursor() {
        for (t, at) in [("f(", Some(1)), ("f(a, g(b), ", Some(1)), ("f(a, g(b", Some(6)), ("f(a)", None), ("f(\")\", ", Some(1)), ("f(\"it (is", Some(1)), ("f(\"it is)", Some(1)), ("f(\n  [1, 2],\n  {a: (1)}, ", Some(1)), ("f(a; b", None), ("it's f(", Some(6)), ("ü(ö", Some(2))] { assert_eq!(open_call(t), at, "{t}"); }
    }
}
