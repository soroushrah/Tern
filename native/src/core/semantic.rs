//! (0.18.2) Colours by meaning, as a file's engine tells them (`textDocument/semanticTokens`): only what the words alone do
//! not say (a name that is a type, a function, a property, one that is no longer to be used). Keywords, texts, numbers and
//! comments keep the colours of the editor's own reading, so an engine that is slow or gone never leaves the text plain.
use serde_json::Value;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Plain, Type, Function, Property, Value }
/// A name: where (bytes), what it is, whether it is no longer to be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name { pub at: Range<usize>, pub kind: Kind, pub old: bool }
/// At most this many are kept of one file.
const MOST: usize = 20_000;

fn kind_of(t: &str) -> Option<Kind> {
    Some(match t {
        "type" | "class" | "struct" | "interface" | "enum" | "typeParameter" | "typeAlias" | "union" | "trait" | "builtinType" => Kind::Type,
        "function" | "method" | "member" | "macro" => Kind::Function, "property" | "event" => Kind::Property, "enumMember" => Kind::Value,
        "variable" | "parameter" => Kind::Plain, _ => return None,
    })
}
/// The names of an answer. `text`: what it was asked for; `rows`: only these (first, past the last).
pub fn read(answer: &Value, legend: &Value, text: &str, rows: Option<(usize, usize)>) -> Vec<Name> {
    let kinds: Vec<Option<Kind>> = legend["tokenTypes"].as_array().into_iter().flatten().map(|t| kind_of(t.as_str().unwrap_or(""))).collect();
    let old = legend["tokenModifiers"].as_array().and_then(|a| a.iter().position(|m| m == "deprecated")).filter(|i| *i < 64).map_or(0u64, |i| 1 << i);
    let Some(data) = answer["data"].as_array() else { return vec![] }; let (mut row, mut col) = (0usize, 0usize); let mut out = vec![];
    // (the lines are gone through once, beside the names)
    let mut lines = text.split_inclusive('\n'); let (mut at, mut line, mut on) = (0usize, lines.next().unwrap_or(""), 0usize);
    for t in data.chunks_exact(5) {
        let n = |i: usize| t[i].as_u64().unwrap_or(0) as usize;
        if n(0) > 0 { row += n(0); col = n(1); } else { col += n(1); }
        if rows.is_some_and(|(a, _)| row < a) { continue } if rows.is_some_and(|(_, b)| row >= b) || out.len() >= MOST { break }
        let (Some(Some(kind)), is_old) = (kinds.get(n(3)), n(4) as u64 & old != 0) else { continue };
        while on < row { at += line.len(); let Some(l) = lines.next() else { return out }; line = l; on += 1; }
        // columns are UTF-16 units
        let (a, b) = if line.is_ascii() { (col, col + n(2)) } else { let u = |c: usize| { let mut k = 0; line.char_indices().find(|(_, ch)| { let x = k; k += ch.len_utf16(); x >= c }).map_or(line.len(), |x| x.0) }; (u(col), u(col + n(2))) };
        let Some(word) = line.get(a..b).filter(|w| !w.is_empty()) else { continue };
        // (a variable written LIKE_THIS keeps the colour of a constant)
        if *kind == Kind::Plain && !is_old && word.chars().any(char::is_alphabetic) && !word.chars().any(char::is_lowercase) && word.len() > 1 { continue }
        out.push(Name { at: at + a..at + b, kind: *kind, old: is_old });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn names_are_read_where_the_editor_has_them() {
        let legend = json!({"tokenTypes": ["class", "variable", "keyword", "method"], "tokenModifiers": ["static", "deprecated"]});
        let text = "class A:\n  \"ü😀\" x = MAX\n  A.old()\n";
        // (line, start, length, kind, modifiers), each from the one before
        let v = json!({"data": [0, 0, 5, 2, 0, 0, 6, 1, 0, 0, 1, 8, 1, 1, 0, 0, 4, 3, 1, 0, 1, 2, 1, 0, 1, 0, 2, 3, 3, 2, 9, 0, 1, 0, 0]});
        let l = read(&v, &legend, text, None); let said: Vec<(&str, Kind, bool)> = l.iter().map(|n| (&text[n.at.clone()], n.kind, n.old)).collect();
        assert_eq!(said, [("A", Kind::Type, false), ("x", Kind::Plain, false), ("A", Kind::Type, false), ("old", Kind::Function, true)]);
        assert_eq!(read(&v, &legend, text, Some((2, 3))).len(), 2); assert!(read(&Value::Null, &legend, text, None).is_empty() && read(&v, &Value::Null, text, None).is_empty());
    }
}
