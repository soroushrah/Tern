//! A file of the project's with a list in it (`.tern/tasks.json`, `.tern/debug.json`): JSON, where people may write
//! comments and trailing commas. One entry of the list is added, changed or taken out as text, so their comments, their
//! order and their layout stay exactly as they were. A file whose list is not found for certain is never written.
use serde_json::{json, Value};

/// JSON with comments and trailing commas as plain JSON.
pub fn strip_comments(s: &str) -> String {
    let b: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let (mut i, mut in_str) = (0, false);
    while i < b.len() {
        let c = b[i];
        if in_str { out.push(c); if c == '\\' && i + 1 < b.len() { out.push(b[i + 1]); i += 2; continue } if c == '"' { in_str = false; } i += 1; continue }
        if c == '"' { in_str = true; out.push(c); i += 1; continue }
        if c == '/' && b.get(i + 1) == Some(&'/') { while i < b.len() && b[i] != '\n' { i += 1; } continue }
        if c == '/' && b.get(i + 1) == Some(&'*') { i += 2; while i + 1 < b.len() && !(b[i] == '*' && b[i + 1] == '/') { i += 1; } i += 2; continue }
        if c == ',' {
            // a trailing comma: the next thing that is not white space closes the list or object
            let mut j = i + 1; while j < b.len() && b[j].is_whitespace() { j += 1; }
            // (a comment after it is looked past too)
            if j + 1 < b.len() && b[j] == '/' && (b[j + 1] == '/' || b[j + 1] == '*') { let rest: String = b[j..].iter().collect(); let r = strip_comments(&rest); if r.trim_start().starts_with(['}', ']']) { i += 1; continue } }
            if j < b.len() && (b[j] == '}' || b[j] == ']') { i += 1; continue }
        }
        out.push(c); i += 1;
    }
    out
}
/// The file as JSON (`what`: its name in a message).
pub fn read(text: &str, what: &str) -> Result<Value, String> { serde_json::from_str(&strip_comments(text)).map_err(|e| format!("{what} does not read as JSON: {e}")) }

/// The file with `item` after the last entry of its list `list` (None: no file yet).
pub fn add(existing: Option<&str>, what: &str, list: &str, item: &Value) -> Result<String, String> {
    let Some(text) = existing.filter(|t| !t.trim().is_empty()) else { return Ok(serde_json::to_string_pretty(&json!({ list: [item] })).unwrap_or_default() + "\n") };
    let (mut v, pretty) = (read(text, what)?, serde_json::to_string_pretty(item).unwrap_or_default());
    let t = tokens(text); let odd = || odd(what);
    let out = match list_at(text, &t, &v, list).map_err(|_| odd())? {
        Some((open, close)) => append_member(text, &t, open, close, &indent_block(&pretty, "")),
        // no list yet: one is added to the top-level object
        None => append_member(text, &t, 0, close_of(&t, 0).ok_or_else(odd)?, &format!("\"{list}\": [\n{{IND}}  {}\n{{IND}}]", indent_block(&pretty, "  "))),
    };
    if !v[list].is_array() { v[list] = json!([]); }
    if let Some(a) = v[list].as_array_mut() { a.push(item.clone()); }
    same(out, &v, what)
}
/// The file with these fields of the entry called `name` changed (or added to it); its other fields stay.
pub fn set(text: &str, what: &str, list: &str, name: &str, fields: &[(&str, Value)]) -> Result<String, String> {
    let mut v = read(text, what)?; let odd = || odd(what);
    let i = v[list].as_array().and_then(|a| a.iter().position(|x| x["name"].as_str() == Some(name))).ok_or_else(|| format!("{what} has no \"{name}\" any more"))?;
    let mut out = text.to_string();
    for (key, new) in fields {
        let t = tokens(&out); let (open, close) = list_at(&out, &t, &v, list).map_err(|_| odd())?.ok_or_else(odd)?;
        let (a, b) = *members(&t, open, close).get(i).ok_or_else(odd)?;
        let quoted = format!("\"{key}\"");
        let at = members(&t, a, b).into_iter().find(|(f, _)| out[t[*f].at..t[*f].end] == quoted);
        out = match at { Some((f, l)) if l >= f + 2 => format!("{}{new}{}", &out[..t[f + 2].at], &out[t[l].end..]), _ => append_member(&out, &t, a, b, &format!("{quoted}: {new}")) };
        v[list][i][*key] = new.clone();
    }
    same(out, &v, what)
}
/// The file without the entry called `name` (as it is when there is none).
pub fn take(text: &str, what: &str, list: &str, name: &str) -> Result<String, String> {
    let mut v = read(text, what)?; let odd = || odd(what);
    let Some(i) = v[list].as_array().and_then(|a| a.iter().position(|x| x["name"].as_str() == Some(name))) else { return Ok(text.to_string()) };
    let t = tokens(text); let (open, close) = list_at(text, &t, &v, list).map_err(|_| odd())?.ok_or_else(odd)?;
    let (a, b) = *members(&t, open, close).get(i).ok_or_else(odd)?;
    // (with its comma, or the one before it when it is the last; with its line when nothing else is on it)
    let comma = t.get(b + 1).filter(|x| x.c == ',').map(|x| x.end);
    let (mut from, mut to) = (t[a].at, comma.unwrap_or(t[b].end));
    let line = text[..from].rfind('\n').map_or(0, |x| x + 1); let end = text[to..].find('\n').map(|x| to + x);
    if text[line..from].trim().is_empty() && end.is_some_and(|e| text[to..e].trim().is_empty()) { (from, to) = (line, end.unwrap() + 1); }
    let head = match t.get(a - 1).filter(|x| comma.is_none() && x.c == ',') { Some(x) => format!("{}{}", &text[..x.at], &text[x.end..from]), None => text[..from].to_string() };
    if let Some(l) = v[list].as_array_mut() { l.remove(i); }
    same(format!("{head}{}", &text[to..]), &v, what)
}
fn odd(what: &str) -> String { format!("{what} has a shape Tern cannot change safely: change it there yourself (Tern left it as it is)") }
/// What was written must read as what was meant.
fn same(out: String, want: &Value, what: &str) -> Result<String, String> { if read(&out, what).is_ok_and(|v| v == *want) { Ok(out) } else { Err(odd(what)) } }
/// The tokens of the top-level list `list`: its brackets (None: the file has no such list yet).
fn list_at(text: &str, t: &[Tok], v: &Value, list: &str) -> Result<Option<(usize, usize)>, ()> {
    if t.first().map(|x| x.c) != Some('{') || !v.is_object() { return Err(()) }
    let (mut d, name) = (0i32, format!("\"{list}\""));
    for (i, x) in t.iter().enumerate() {
        match x.c {
            '{' | '[' => d += 1, '}' | ']' => d -= 1,
            '"' if d == 1 && text[x.at..x.end] == name && t.get(i + 1).is_some_and(|y| y.c == ':') => return if t.get(i + 2).is_some_and(|y| y.c == '[') { close_of(t, i + 2).map(|c| Some((i + 2, c))).ok_or(()) } else { Err(()) },
            _ => {}
        }
    }
    Ok(None)
}
fn close_of(t: &[Tok], open: usize) -> Option<usize> { let mut d = 0i32; for (i, x) in t.iter().enumerate().skip(open) { match x.c { '{' | '[' => d += 1, '}' | ']' => { d -= 1; if d == 0 { return Some(i) } } _ => {} } } None }
/// The first and last token of each member of a list.
fn members(t: &[Tok], open: usize, close: usize) -> Vec<(usize, usize)> {
    let (mut v, mut d, mut from) = (vec![], 0i32, open + 1);
    for i in open + 1..close { match t[i].c { '{' | '[' => d += 1, '}' | ']' => d -= 1, ',' if d == 0 => { if i > from { v.push((from, i - 1)); } from = i + 1; } _ => {} } }
    if close > from { v.push((from, close - 1)); }
    v
}
/// A significant piece of the text (outside comments): a string (`c` is '"', `at..end` the whole literal), else one
/// character.
struct Tok { at: usize, end: usize, c: char }
fn tokens(s: &str) -> Vec<Tok> {
    let b = s.as_bytes(); let mut out = vec![]; let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => { let st = i; i += 1; while i < b.len() && b[i] != b'"' { if b[i] == b'\\' { i += 1; } i += 1; } i += 1; out.push(Tok { at: st, end: i.min(b.len()), c: '"' }); }
            b'/' if b.get(i + 1) == Some(&b'/') => { while i < b.len() && b[i] != b'\n' { i += 1; } }
            b'/' if b.get(i + 1) == Some(&b'*') => { i += 2; while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') { i += 1; } i += 2; }
            c if c.is_ascii_whitespace() => i += 1,
            c => { out.push(Tok { at: i, end: i + 1, c: c as char }); i += 1; }
        }
    }
    out
}
/// The white space a line starts with (the line `at` is on).
fn line_indent(s: &str, at: usize) -> &str { let st = s[..at].rfind('\n').map(|i| i + 1).unwrap_or(0); let l = &s[st..]; &l[..l.len() - l.trim_start_matches([' ', '\t']).len()] }
/// Every line after the first moved right by `ind` (a pretty-printed value placed at an indentation).
fn indent_block(v: &str, ind: &str) -> String { v.lines().enumerate().map(|(i, l)| if i == 0 { l.to_string() } else { format!("{{IND}}{ind}{l}") }).collect::<Vec<_>>().join("\n") }
/// `item` added as the last member of the list or object from token `open` to token `close`: a comma after the
/// current last one (unless it has one), the item on a line of its own at the members' indentation (`{IND}` in
/// `item` is that indentation); comments stay where they are.
fn append_member(s: &str, t: &[Tok], open: usize, close: usize, item: &str) -> String {
    let last = &t[close - 1];
    let empty = close - 1 == open;
    let close_ind = line_indent(s, t[close].at).to_string();
    // the members' indentation: the first member's, when it starts a line of its own; else the closing line's + 2
    let first_line = |at: usize| s[..at].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let ind = if !empty && s[first_line(t[open + 1].at)..t[open + 1].at].trim().is_empty() { line_indent(s, t[open + 1].at).to_string() } else { format!("{close_ind}  ") };
    let item = item.replace("{IND}", &ind);
    let comma = if empty || last.c == ',' { "" } else { "," };
    let line_end = s[last.end..].find('\n').map(|i| last.end + i).unwrap_or(s.len());
    if t[close].at < line_end || line_end == s.len() {
        // the list closes on the same line: the item before its bracket, the bracket on a line of its own
        format!("{}{comma}{}\n{ind}{item}\n{close_ind}{}", &s[..last.end], &s[last.end..t[close].at].trim_end(), &s[t[close].at..])
    } else {
        // after the last member's line (a comment at its end stays with it)
        format!("{}{comma}{}\n{ind}{item}{}", &s[..last.end], &s[last.end..line_end], &s[line_end..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FILE: &str = "{\n  // what we run\n  \"tasks\": [\n    { \"name\": \"build\", \"command\": \"make\" }, // the slow one\n    /* for the web */\n    {\n      \"name\": \"serve\",\n      \"command\": \"npm start\",\n    }\n  ],\n  \"notes\": \"ours\"\n}\n";
    fn names(t: &str) -> Vec<String> { read(t, "x").unwrap()["tasks"].as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap().to_string()).collect() }

    /// (0.18.1) An entry changed or taken out in `.tern/tasks.json` leaves the person's comments, order and layout.
    #[test]
    fn one_entry_is_changed_or_taken_out_and_the_rest_stays() {
        let keeps = |t: &str| ["// what we run", "// the slow one", "/* for the web */", "\"notes\": \"ours\""].iter().all(|c| t.contains(c));
        let new = json!({"name": "serve", "command": "npm run dev"});
        let out = set(FILE, "x", "tasks", "serve", &[("name", json!("web")), ("command", json!("npm run \"dev\"")), ("folder", json!("web"))]).unwrap();
        assert!(keeps(&out) && names(&out) == ["build", "web"], "{out}");
        assert_eq!(read(&out, "x").unwrap()["tasks"][1], json!({"name": "web", "command": "npm run \"dev\"", "folder": "web"}));
        assert!(out.contains("    {\n      \"name\": \"web\",\n"), "at its place and indentation:\n{out}");
        // a comment inside the entry stays too; an entry on one line
        let out = set("{\"tasks\": [{\"name\": \"a\", /* why */ \"command\": \"x\", \"env\": {\"command\": \"no\"}}]}", "x", "tasks", "a", &[("command", json!("y"))]).unwrap();
        assert_eq!(out, "{\"tasks\": [{\"name\": \"a\", /* why */ \"command\": \"y\", \"env\": {\"command\": \"no\"}}]}");
        assert!(set(FILE, "x", "tasks", "gone", &[("command", json!("y"))]).is_err());
        // a new one: after the last one
        let out = add(Some(FILE), "x", "tasks", &json!({"name": "test"})).unwrap();
        assert!(keeps(&out) && names(&out) == ["build", "serve", "test"], "{out}");
        // taken out: the last one (the comma before it goes too), the first one, all
        let last = take(FILE, "x", "tasks", "serve").unwrap(); assert!(keeps(&last) && names(&last) == ["build"], "{last}");
        let first = take(FILE, "x", "tasks", "build").unwrap(); assert!(names(&first) == ["serve"] && first.contains("/* for the web */"), "{first}");
        assert_eq!(names(&take(&last, "x", "tasks", "build").unwrap()), Vec::<String>::new());
        assert_eq!(take(FILE, "x", "tasks", "gone").unwrap(), FILE);
        // a new file, and one that does not read: nothing is made of it
        assert_eq!(names(&add(None, "x", "tasks", &new).unwrap()), ["serve"]);
        assert_eq!(names(&add(Some("// mine\n{}"), "x", "tasks", &new).unwrap()), ["serve"], "a file without the list yet");
        for bad in ["{ \"tasks\": [", "[1, 2]", "{\"tasks\": 3}"] { assert!(add(Some(bad), "x", "tasks", &new).is_err(), "{bad}"); }
    }
}
