//! (0.9.1) The everyday editor actions of VS Code and JetBrains, without the window: block comments per language, Go
//! to Test's file conventions (and back), change case, sort lines, transpose, all occurrences, cursors at line ends;
//! and the saved shapes of the split editor and of bookmarks (kept with the project).
use serde::{Deserialize, Serialize};
use std::ops::Range;

/// One editor group of a split editor: its tabs and the one shown.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EditorGroup { #[serde(default)] pub tabs: Vec<String>, #[serde(default, skip_serializing_if = "Option::is_none")] pub active: Option<String> }
/// The editor split into groups (2 or 3), side by side (Split Right) or one above the other (Split Down). The group
/// with the keyboard (`focus`) keeps its tabs in the project's own `tabs` / `active` (its slot here stays empty), so
/// everything that works on "the open file" works on that group.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EditorSplit { #[serde(default)] pub down: bool, #[serde(default)] pub focus: usize, #[serde(default)] pub groups: Vec<EditorGroup> }
/// The most groups: two or three side by side stay readable on a laptop.
pub const MAX_GROUPS: usize = 3;
/// A bookmark in code: a file and its line (1-based).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Bookmark { pub path: String, pub line: usize }

// ---------------------------------------------------------------------------------------------------- split editor
use super::store::{Project, Tab};
fn tab(p: &str) -> Tab { Tab { path: p.to_string(), dirty: false } }
/// The tab to show after `gone` leaves a group: the most recently used of the others, else its neighbour.
fn next_active(tabs: &[Tab], gone: &str, at: Option<usize>, mru: &[String]) -> Option<String> {
    mru.iter().find(|m| m.as_str() != gone && tabs.iter().any(|t| &t.path == *m)).cloned()
        .or_else(|| at.and_then(|i| tabs.get(i.min(tabs.len().saturating_sub(1)))).map(|t| t.path.clone()))
}
/// The group `j` takes the keyboard: its tabs become the project's own, the others' go into their slots.
pub fn focus_group(p: &mut Project, j: usize) -> bool {
    let Some(sp) = p.editor_split.as_mut() else { return false };
    if j == sp.focus || j >= sp.groups.len() { return false }
    let mine = EditorGroup { tabs: p.tabs.iter().map(|t| t.path.clone()).collect(), active: p.active.clone() };
    let theirs = std::mem::replace(&mut sp.groups[j], EditorGroup::default());
    sp.groups[sp.focus] = mine; sp.focus = j;
    p.tabs = theirs.tabs.iter().map(|t| tab(t)).collect(); p.active = theirs.active.or_else(|| theirs.tabs.first().cloned());
    true
}
/// Split Right / Split Down: a new group after this one shows the open file. It moves there when this group has other
/// tabs (both stay editable); a group with only this file keeps it too. The new group takes the keyboard.
pub fn split_open(p: &mut Project, down: bool, mru: &[String]) -> Result<(), &'static str> {
    let Some(a) = p.active.clone() else { return Err("Open a file first") };
    let n = p.editor_split.as_ref().map(|s| s.groups.len()).unwrap_or(1);
    if n >= MAX_GROUPS { return Err("Three groups at most: Close Group first") }
    if p.tabs.len() > 1 { let i = p.tabs.iter().position(|t| t.path == a); p.tabs.retain(|t| t.path != a); p.active = next_active(&p.tabs, &a, i, mru); }
    let sp = p.editor_split.get_or_insert_with(|| EditorSplit { down, focus: 0, groups: vec![EditorGroup::default()] });
    sp.down = down;
    let j = sp.focus + 1; sp.groups.insert(j, EditorGroup { tabs: vec![a.clone()], active: Some(a) });
    focus_group(p, j);
    Ok(())
}
/// Move Tab to Other Group: the open file goes to the next group (a new one to the right when not split) and the
/// keyboard goes with it.
pub fn move_to_other(p: &mut Project, mru: &[String]) -> Result<(), &'static str> {
    let Some(a) = p.active.clone() else { return Err("Open a file first") };
    if p.editor_split.is_none() { if p.tabs.len() < 2 { return Err("Only one tab: Split Right shows it in a second group") } return split_open(p, false, mru) }
    let i = p.tabs.iter().position(|t| t.path == a); p.tabs.retain(|t| t.path != a); p.active = next_active(&p.tabs, &a, i, mru);
    let sp = p.editor_split.as_mut().unwrap(); let j = (sp.focus + 1) % sp.groups.len();
    let g = &mut sp.groups[j]; if !g.tabs.contains(&a) { g.tabs.push(a.clone()); } g.active = Some(a);
    focus_group(p, j); normalize(p);
    Ok(())
}
/// Close Group: the group with the keyboard closes; its tabs join the group next to it (nothing is closed).
pub fn close_group(p: &mut Project) -> Result<(), &'static str> {
    let Some(sp) = p.editor_split.as_ref() else { return Err("The editor is not split") };
    let (f, n) = (sp.focus, sp.groups.len());
    let j = if f + 1 < n { f + 1 } else { f.saturating_sub(1) };
    let mine: Vec<String> = p.tabs.iter().map(|t| t.path.clone()).collect(); let active = p.active.clone();
    p.tabs.clear(); p.active = None;
    focus_group(p, j);
    for t in mine { if !p.tabs.iter().any(|x| x.path == t) { p.tabs.push(tab(&t)); } }
    if active.is_some() { p.active = active; }
    if let Some(sp) = p.editor_split.as_mut() { if f < sp.groups.len() && f != sp.focus { sp.groups.remove(f); if sp.focus > f { sp.focus -= 1; } } }
    normalize(p);
    Ok(())
}
/// Keep the split sound: a group with no tabs left goes (the keyboard goes next door when it was this one), slots
/// out of range are fixed, one group left is no split. True when something changed.
pub fn normalize(p: &mut Project) -> bool {
    let Some(sp) = p.editor_split.as_mut() else { return false };
    let before = sp.clone();
    if sp.groups.is_empty() { p.editor_split = None; return true }
    sp.focus = sp.focus.min(sp.groups.len() - 1);
    // the focused slot never keeps tabs of its own (they are the project's)
    let f = sp.focus; sp.groups[f] = EditorGroup::default();
    let mut i = 0;
    while i < sp.groups.len() { if i != sp.focus && sp.groups[i].tabs.is_empty() { sp.groups.remove(i); if sp.focus > i { sp.focus -= 1; } } else { i += 1; } }
    for (i, g) in sp.groups.iter_mut().enumerate() { if i != sp.focus && g.active.as_ref().is_none_or(|a| !g.tabs.contains(a)) { g.active = g.tabs.first().cloned(); } }
    let changed = *sp != before;
    if sp.groups.len() <= 1 { p.editor_split = None; return true }
    if p.tabs.is_empty() { let j = if sp.focus + 1 < sp.groups.len() { sp.focus + 1 } else { sp.focus - 1 }; let f = sp.focus; focus_group(p, j); let sp = p.editor_split.as_mut().unwrap(); sp.groups.remove(f); if sp.focus > f { sp.focus -= 1; } normalize(p); return true }
    changed
}
// (0.15.0) Every group is a tab bar like any other (`ui::wins`: one drag for every bar). Groups are known by their
// place (0, 1, 2: left to right, or top to bottom); which one has the keyboard only says where its tabs are kept.

/// How many groups the editor has (1 when it is not split).
pub fn group_count(p: &Project) -> usize { p.editor_split.as_ref().map(|s| s.groups.len()).unwrap_or(1).max(1) }
/// Group `i`'s tabs and the one it shows, wherever they are kept.
pub fn group(p: &Project, i: usize) -> EditorGroup {
    match p.editor_split.as_ref().filter(|s| i != s.focus) {
        Some(s) => s.groups.get(i).cloned().unwrap_or_default(),
        None if i < group_count(p) => EditorGroup { tabs: p.tabs.iter().map(|t| t.path.clone()).collect(), active: p.active.clone() },
        None => EditorGroup::default(),
    }
}
/// Every open file of the project, each once (the groups in order).
pub fn open_files(p: &Project) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    for i in 0..group_count(p) { for t in group(p, i).tabs { if !v.contains(&t) { v.push(t); } } }
    v
}
/// Write the groups back: the one with the keyboard (`focus`) into the project's own tabs, the others into their slots.
fn set_groups(p: &mut Project, gs: Vec<EditorGroup>, focus: usize) {
    let focus = focus.min(gs.len().saturating_sub(1));
    let old = std::mem::take(&mut p.tabs);
    let mine = gs.get(focus).cloned().unwrap_or_default();
    p.tabs = mine.tabs.iter().map(|x| old.iter().find(|t| &t.path == x).cloned().unwrap_or_else(|| tab(x))).collect();
    p.active = mine.active;
    if let Some(sp) = p.editor_split.as_mut() {
        sp.groups = gs; sp.focus = focus;
        sp.groups[focus] = EditorGroup::default();
    }
}
/// (0.15.0) A tab dragged into group `to`, before the tab `before` (None: at the end), as VS Code and JetBrains do: it
/// leaves group `from` (None: it comes back from a window of its own, so it leaves whichever group still lists it), it
/// is shown in `to` and `to` takes the keyboard. A group it leaves empty stays until the drag is over (`normalize`
/// then closes it, as Close Group would).
pub fn put_tab(p: &mut Project, path: &str, from: Option<usize>, to: usize, before: Option<&str>) {
    let n = group_count(p);
    let to = to.min(n - 1);
    let mut gs: Vec<EditorGroup> = (0..n).map(|i| group(p, i)).collect();
    for (i, g) in gs.iter_mut().enumerate() {
        if !(from.is_none_or(|f| f == i) || i == to) { continue }
        let at = g.tabs.iter().position(|t| t == path);
        g.tabs.retain(|t| t != path);
        if i != to && g.active.as_deref() == Some(path) { g.active = at.and_then(|k| g.tabs.get(k.min(g.tabs.len().saturating_sub(1)))).cloned(); }
    }
    let g = &mut gs[to];
    let at = before.and_then(|b| g.tabs.iter().position(|t| t == b)).unwrap_or(g.tabs.len());
    g.tabs.insert(at, path.to_string()); g.active = Some(path.to_string());
    set_groups(p, gs, to);
}
/// (0.15.0) Show an open file: in group `prefer` when it lists it, else the group with the keyboard, else the first
/// group that lists it (that group takes the keyboard); a file no group lists is added to the one with the keyboard.
pub fn show_tab(p: &mut Project, path: &str, prefer: usize) {
    let f = p.editor_split.as_ref().map(|s| s.focus).unwrap_or(0);
    let lists = |p: &Project, i: usize| group(p, i).tabs.iter().any(|t| t == path);
    let j = [prefer, f].into_iter().chain(0..group_count(p)).find(|i| *i < group_count(p) && lists(p, *i));
    match j { Some(j) => { focus_group(p, j); } None => p.tabs.push(tab(path)) }
    p.active = Some(path.to_string());
}
/// (0.15.0) A file leaves for a window of its own: each group that shows it shows another of its tabs (`held`: tabs
/// that are in a window of their own too).
pub fn forget_shown(p: &mut Project, path: &str, held: impl Fn(&str) -> bool) {
    let n = group_count(p); let f = p.editor_split.as_ref().map(|s| s.focus).unwrap_or(0);
    let mut gs: Vec<EditorGroup> = (0..n).map(|i| group(p, i)).collect();
    for g in gs.iter_mut() { if g.active.as_deref() == Some(path) { g.active = g.tabs.iter().find(|t| *t != path && !held(t)).cloned(); } }
    set_groups(p, gs, f);
}

/// A file is a tab of a group without the keyboard (closing it in this one keeps its editor).
pub fn held_elsewhere(p: &Project, path: &str) -> bool { p.editor_split.as_ref().is_some_and(|s| s.groups.iter().enumerate().any(|(i, g)| i != s.focus && g.tabs.iter().any(|t| t == path))) }
/// Close a tab of a group without the keyboard.
pub fn close_in_group(p: &mut Project, i: usize, path: &str) {
    if let Some(sp) = p.editor_split.as_mut() { if let Some(g) = sp.groups.get_mut(i).filter(|_| i != sp.focus) { let at = g.tabs.iter().position(|t| t == path); g.tabs.retain(|t| t != path); if g.active.as_deref() == Some(path) { g.active = at.and_then(|k| g.tabs.get(k.min(g.tabs.len().saturating_sub(1)))).cloned(); } } }
    normalize(p);
}

// ---------------------------------------------------------------------------------------------------- block comments
/// The block comment of a file's language (Comment with Block Comment): `/* */` for the C family, CSS, SQL, PHP…,
/// `<!-- -->` for HTML, XML, Vue, Svelte and Markdown, `{{-- --}}` for Blade, `"""` for Python, `--[[ ]]` for Lua.
/// None: the language has none (shell, YAML, TOML, Ruby…).
pub fn block_delims(path: &str) -> Option<(&'static str, &'static str)> {
    let n = path.rsplit('/').next().unwrap_or("").to_lowercase();
    if n.ends_with(".blade.php") { return Some(("{{--", "--}}")) }
    let ext = n.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    if ["md", "markdown"].contains(&ext) { return Some(("<!--", "-->")) }
    Some(match super::fsx::language_of(path).0 {
        "html" | "svelte" | "erb" => ("<!--", "-->"),
        "python" => ("\"\"\"", "\"\"\""),
        "lua" => ("--[[", "]]"),
        "php" | "javascript" | "typescript" | "tsx" | "rust" | "go" | "c" | "cpp" | "csharp" | "swift" | "java" | "kotlin" | "zig" | "css" | "scss" | "sql" | "proto" => ("/*", "*/"),
        _ => match ext { "less" | "scala" | "dart" | "groovy" | "gradle" | "m" | "sass" => ("/*", "*/"), _ => return None },
    })
}

/// Comment with Block Comment: the selection (or, with none, the cursor's line without its indentation) wrapped in the
/// block comment, or the comment around it taken away. Returns (range replaced, its new text, the selection after).
pub fn toggle_block(text: &str, sel: Range<usize>, open: &str, close: &str) -> (Range<usize>, String, Range<usize>) {
    let sel = sel.start.min(text.len())..sel.end.min(text.len());
    let caret = sel.is_empty().then_some(sel.start);
    let r = if sel.is_empty() {
        let ls = text[..sel.start].rfind('\n').map(|i| i + 1).unwrap_or(0); let le = text[sel.start..].find('\n').map(|i| sel.start + i).unwrap_or(text.len());
        let line = &text[ls..le]; let a = ls + (line.len() - line.trim_start().len()); let b = ls + line.trim_end().len();
        if a >= b { sel.start..sel.start } else { a..b }
    } else { sel.clone() };
    let s = &text[r.clone()];
    let sp = if open == close { "" } else { " " };
    let strip = |inner: &str| -> String { let inner = inner.strip_prefix(' ').unwrap_or(inner); inner.strip_suffix(' ').unwrap_or(inner).to_string() };
    let after = |start: usize, new_len: usize, removed_before: usize| -> Range<usize> {
        match caret { Some(c) => { let c = c.saturating_sub(removed_before).max(start).min(start + new_len); c..c } None => start..start + new_len }
    };
    // the selection is a comment itself
    if s.len() >= open.len() + close.len() && s.starts_with(open) && s.ends_with(close) {
        let inner = &s[open.len()..s.len() - close.len()]; let new = strip(inner);
        let before = open.len() + if inner.starts_with(' ') { 1 } else { 0 };
        let len = new.len();
        return (r.clone(), new, after(r.start, len, before))
    }
    // the selection is inside a comment (not for `"""`, which opens and closes alike)
    if open != close {
        if let Some(o) = text[..r.start].rfind(open) {
            let closed_between = text[o + open.len()..r.start].contains(close);
            if !closed_between { if let Some(c) = text[r.end..].find(close).map(|i| r.end + i) {
                if !text[r.end..c].contains(open) {
                    let inner = &text[o + open.len()..c]; let new = strip(inner);
                    let before = open.len() + if inner.starts_with(' ') { 1 } else { 0 };
                    let len = new.len();
                    let sel_after = match caret { Some(cp) => { let x = cp.saturating_sub(before).max(o).min(o + len); x..x } None => { let a = r.start.saturating_sub(before).max(o); a..(a + r.len()).min(o + len) } };
                    return (o..c + close.len(), new, sel_after)
                }
            } }
        }
    }
    // wrap it
    let new = if s.is_empty() { format!("{open}{sp}{sp}{close}") } else { format!("{open}{sp}{s}{sp}{close}") };
    let sel_after = match caret { Some(c) => { let x = if s.is_empty() { r.start + open.len() + sp.len() } else { c + open.len() + sp.len() }; x..x } None => r.start..r.start + new.len() };
    (r, new, sel_after)
}

// ---------------------------------------------------------------------------------------------------- go to test
fn split_name(name: &str) -> (&str, &str) { match name.rsplit_once('.') { Some((s, e)) if !s.is_empty() => (s, e), _ => (name, "") } }
const JS: [&str; 6] = ["ts", "tsx", "js", "jsx", "mjs", "cjs"];
const JS_SUBJECT: [&str; 8] = ["ts", "tsx", "js", "jsx", "mjs", "cjs", "vue", "svelte"];

/// Whether a file is a test, by its name or folder (FooTest.php, foo.test.ts, foo.spec.js, foo_test.go, test_foo.py,
/// FooTests.swift, foo_spec.rb, a Rust file under tests/).
pub fn is_test(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path); let (stem, ext) = split_name(name);
    if JS.contains(&ext) && (stem.ends_with(".test") || stem.ends_with(".spec")) { return true }
    match ext {
        "php" | "java" | "kt" | "cs" | "swift" | "scala" | "groovy" | "dart" => stem.ends_with("Test") || stem.ends_with("Tests") || stem.ends_with("Spec") || stem.ends_with("_test"),
        "go" => stem.ends_with("_test"),
        "py" => stem.starts_with("test_") || stem.ends_with("_test"),
        "rb" => stem.ends_with("_spec") || stem.ends_with("_test") || stem.starts_with("test_"),
        "exs" => stem.ends_with("_test"),
        "rs" => path.contains("/tests/") || stem.ends_with("_test") || stem.ends_with("_tests"),
        _ => false,
    }
}
/// The names a file's test would have.
pub fn test_names(path: &str) -> Vec<String> {
    let name = path.rsplit('/').next().unwrap_or(path); let (stem, ext) = split_name(name);
    let mut v: Vec<String> = vec![];
    match ext {
        e if JS_SUBJECT.contains(&e) => { for k in ["test", "spec"] { for x in JS { v.push(format!("{stem}.{k}.{x}")); } } }
        "php" | "java" | "kt" | "cs" | "swift" | "scala" | "groovy" => { for k in ["Test", "Tests", "Spec"] { v.push(format!("{stem}{k}.{ext}")); } }
        "dart" | "go" => v.push(format!("{stem}_test.{ext}")),
        "py" => { v.push(format!("test_{stem}.py")); v.push(format!("{stem}_test.py")); }
        "rb" => { v.push(format!("{stem}_spec.rb")); v.push(format!("{stem}_test.rb")); v.push(format!("test_{stem}.rb")); }
        "ex" => v.push(format!("{stem}_test.exs")),
        "rs" => { v.push(format!("{stem}_test.rs")); v.push(format!("{stem}_tests.rs")); v.push(name.to_string()); }
        _ => {}
    }
    v
}
/// The names of the file a test tests.
pub fn subject_names(path: &str) -> Vec<String> {
    let name = path.rsplit('/').next().unwrap_or(path); let (stem, ext) = split_name(name);
    let mut v: Vec<String> = vec![];
    if JS.contains(&ext) { if let Some(s) = stem.strip_suffix(".test").or_else(|| stem.strip_suffix(".spec")) { for x in JS_SUBJECT { v.push(format!("{s}.{x}")); } } return v }
    match ext {
        "php" | "java" | "kt" | "cs" | "swift" | "scala" | "groovy" => { if let Some(s) = stem.strip_suffix("Tests").or_else(|| stem.strip_suffix("Test")).or_else(|| stem.strip_suffix("Spec")) { v.push(format!("{s}.{ext}")); } }
        "go" | "dart" => { if let Some(s) = stem.strip_suffix("_test") { v.push(format!("{s}.{ext}")); } }
        "py" => { if let Some(s) = stem.strip_prefix("test_").or_else(|| stem.strip_suffix("_test")) { v.push(format!("{s}.py")); } }
        "rb" => { if let Some(s) = stem.strip_suffix("_spec").or_else(|| stem.strip_suffix("_test")).or_else(|| stem.strip_prefix("test_")) { v.push(format!("{s}.rb")); } }
        "exs" => { if let Some(s) = stem.strip_suffix("_test") { v.push(format!("{s}.ex")); } }
        "rs" => { match stem.strip_suffix("_tests").or_else(|| stem.strip_suffix("_test")) { Some(s) => v.push(format!("{s}.rs")), None => v.push(name.to_string()) } }
        _ => {}
    }
    v
}
/// Go to Test (and back from a test): the project's files that are this file's test, or the file a test tests, best
/// first. Best: the same folder, then the folder that mirrors it (src/main/java/a/b ↔ src/test/java/a/b, app/Models ↔
/// tests/Unit/Models: the most folder names in common from the end), then the shortest path.
pub fn related(path: &str, files: &[String]) -> Vec<String> {
    let test = is_test(path);
    let names = if test { subject_names(path) } else { test_names(path) };
    if names.is_empty() { return vec![] }
    let dir = |p: &str| p.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default();
    let my_dir = dir(path);
    const SKIP: [&str; 10] = ["test", "tests", "spec", "specs", "__tests__", "unit", "feature", "integration", "src", "app"];
    let parts = |d: &str| -> Vec<String> { d.split('/').filter(|s| !s.is_empty() && !SKIP.contains(&s.to_lowercase().as_str())).map(str::to_string).collect() };
    let mine = parts(&my_dir);
    let mut hits: Vec<(usize, usize, String)> = files.iter().filter(|f| f.as_str() != path).filter(|f| { let n = f.rsplit('/').next().unwrap_or(f); names.iter().any(|x| x == n) })
        // (from a test: never another test; to a test: only tests)
        .filter(|f| is_test(f) != test)
        .map(|f| { let d = dir(f); let same = if d == my_dir { 1000 } else { 0 }; let theirs = parts(&d);
            let common = mine.iter().rev().zip(theirs.iter().rev()).take_while(|(a, b)| a == b).count();
            (same + common * 10, f.len(), f.clone()) }).collect();
    hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    hits.into_iter().map(|h| h.2).collect()
}

// ---------------------------------------------------------------------------------------------------- text commands
fn is_word(c: char) -> bool { c.is_alphanumeric() || c == '_' }
/// The word at an offset (letters, digits, `_`), if any.
pub fn word_at(text: &str, o: usize) -> Option<Range<usize>> {
    let o = o.min(text.len()); if !text.is_char_boundary(o) { return None }
    let s = text[..o].char_indices().rev().take_while(|(_, c)| is_word(*c)).last().map(|(i, _)| i).unwrap_or(o);
    let e = text[o..].char_indices().find(|(_, c)| !is_word(*c)).map(|(i, _)| o + i).unwrap_or(text.len());
    (s < e).then_some(s..e)
}
/// Select All Occurrences: every place of `needle` (as a whole word when `word`), in text order.
pub fn all_occurrences(text: &str, needle: &str, word: bool) -> Vec<Range<usize>> {
    if needle.is_empty() { return vec![] }
    let mut out = vec![]; let mut from = 0;
    while let Some(i) = text[from..].find(needle) {
        let (a, b) = (from + i, from + i + needle.len());
        let ok = !word || (text[..a].chars().next_back().is_none_or(|c| !is_word(c)) && text[b..].chars().next().is_none_or(|c| !is_word(c)));
        if ok { out.push(a..b); if out.len() >= 10_000 { break } }
        from = b;
    }
    out
}
/// Add Cursors to Line Ends (Split Selection into Lines): the end of every line the selection touches (a last line
/// the selection only reaches the start of does not count).
pub fn line_ends(text: &str, sel: Range<usize>) -> Vec<usize> {
    let (s, mut e) = (sel.start.min(text.len()), sel.end.min(text.len()));
    if e > s && text[..e].ends_with('\n') { e -= 1; }
    let mut out = vec![]; let mut o = s;
    loop { let le = text[o..].find('\n').map(|i| o + i).unwrap_or(text.len()); out.push(le); if le >= e || le >= text.len() { break } o = le + 1; }
    out
}
/// Toggle Case (JetBrains ⌘⇧U): uppercase when there is a lowercase letter, else lowercase.
pub fn toggle_case(s: &str) -> String { if s.chars().any(|c| c.is_lowercase()) { s.to_uppercase() } else { s.to_lowercase() } }
/// Transform to Title Case: each word's first letter uppercase, the rest lowercase.
pub fn title_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len()); let mut start = true;
    for c in s.chars() { if c.is_alphanumeric() { if start { out.extend(c.to_uppercase()); } else { out.extend(c.to_lowercase()); } start = false; } else { out.push(c); start = c != '\''; } }
    out
}
/// Sort Lines: case-insensitive, ties case-sensitive; a final newline stays at the end.
pub fn sort_lines(s: &str) -> String {
    let nl = s.ends_with('\n'); let body = if nl { &s[..s.len() - 1] } else { s };
    let mut lines: Vec<&str> = body.split('\n').collect();
    lines.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then(a.cmp(b)));
    let mut out = lines.join("\n"); if nl { out.push('\n'); } out
}
/// Transpose (VS Code, ⌃T in macOS text): the characters on either side of the cursor change places and the cursor
/// moves after them; at the end of a line the two before it. Returns (range, its new text, the cursor after).
pub fn transpose(text: &str, caret: usize) -> Option<(Range<usize>, String, usize)> {
    let c = caret.min(text.len()); if !text.is_char_boundary(c) { return None }
    let prev = text[..c].chars().next_back().filter(|x| *x != '\n')?;
    match text[c..].chars().next().filter(|x| *x != '\n') {
        Some(next) => { let a = c - prev.len_utf8(); let b = c + next.len_utf8(); Some((a..b, format!("{next}{prev}"), b)) }
        None => { let p0 = c - prev.len_utf8(); let pp = text[..p0].chars().next_back().filter(|x| *x != '\n')?; let a = p0 - pp.len_utf8(); Some((a..c, format!("{prev}{pp}"), c)) }
    }
}
/// The whole lines a selection touches (Sort Lines): from the start of its first line to the end of its last.
pub fn line_span(text: &str, sel: Range<usize>) -> Range<usize> {
    let (s, mut e) = (sel.start.min(text.len()), sel.end.min(text.len()));
    if e > s && text[..e].ends_with('\n') { e -= 1; }
    let a = text[..s].rfind('\n').map(|i| i + 1).unwrap_or(0); let b = text[e..].find('\n').map(|i| e + i).unwrap_or(text.len());
    a..b
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn block_comments_per_language() {
        assert_eq!(block_delims("/p/a.ts"), Some(("/*", "*/"))); assert_eq!(block_delims("/p/a.php"), Some(("/*", "*/"))); assert_eq!(block_delims("/p/a.rs"), Some(("/*", "*/")));
        assert_eq!(block_delims("/p/a.css"), Some(("/*", "*/"))); assert_eq!(block_delims("/p/a.sql"), Some(("/*", "*/"))); assert_eq!(block_delims("/p/A.kt"), Some(("/*", "*/")));
        assert_eq!(block_delims("/p/index.html"), Some(("<!--", "-->"))); assert_eq!(block_delims("/p/App.vue"), Some(("<!--", "-->"))); assert_eq!(block_delims("/p/README.md"), Some(("<!--", "-->")));
        assert_eq!(block_delims("/p/welcome.blade.php"), Some(("{{--", "--}}"))); assert_eq!(block_delims("/p/a.py"), Some(("\"\"\"", "\"\"\""))); assert_eq!(block_delims("/p/a.lua"), Some(("--[[", "]]")));
        assert_eq!(block_delims("/p/a.sh"), None); assert_eq!(block_delims("/p/a.yml"), None); assert_eq!(block_delims("/p/a.json"), None);
    }
    #[test]
    fn a_block_comment_wraps_and_unwraps() {
        let t = "let a = 1;\n  let b = 2;\n";
        // a selection
        let (r, n, s) = toggle_block(t, 4..5, "/*", "*/"); assert_eq!((r.clone(), n.as_str()), (4..5, "/* a */")); let t2 = format!("{}{n}{}", &t[..r.start], &t[r.end..]); assert_eq!(&t2[s.clone()], "/* a */");
        // the same selection again: taken away
        let (r, n, s2) = toggle_block(&t2, s, "/*", "*/"); let t3 = format!("{}{n}{}", &t2[..r.start], &t2[r.end..]); assert_eq!(t3, t); assert_eq!(&t3[s2], "a");
        // no selection: the cursor's line without its indentation, and back (the cursor stays on its letter)
        let (r, n, s) = toggle_block(t, 15..15, "/*", "*/"); let t4 = format!("{}{n}{}", &t[..r.start], &t[r.end..]); assert_eq!(t4, "let a = 1;\n  /* let b = 2; */\n"); assert_eq!(&t4[s.start..s.start + 1], "t");
        let (r, n, _) = toggle_block(&t4, s.clone(), "/*", "*/"); let t5 = format!("{}{n}{}", &t4[..r.start], &t4[r.end..]); assert_eq!(t5, t, "inside a comment: taken away");
        // HTML, Blade and Python
        let (_, n, _) = toggle_block("<p>x</p>", 0..8, "<!--", "-->"); assert_eq!(n, "<!-- <p>x</p> -->");
        let (_, n, _) = toggle_block("{{ $a }}", 0..8, "{{--", "--}}"); assert_eq!(n, "{{-- {{ $a }} --}}");
        let (_, n, _) = toggle_block("x = 1", 0..5, "\"\"\"", "\"\"\""); assert_eq!(n, "\"\"\"x = 1\"\"\"");
        let (_, n, _) = toggle_block("\"\"\"x = 1\"\"\"", 0..11, "\"\"\"", "\"\"\""); assert_eq!(n, "x = 1");
        // an empty line: an empty comment with the cursor inside
        let (r, n, s) = toggle_block("a\n\nb", 2..2, "/*", "*/"); assert_eq!((r, n.as_str(), s), (2..2, "/*  */", 5..5));
    }
    #[test]
    fn go_to_test_finds_the_test_and_back() {
        let files: Vec<String> = ["/p/app/Models/User.php", "/p/tests/Unit/Models/UserTest.php", "/p/tests/Feature/UserTest.php", "/p/src/cart.ts", "/p/src/cart.test.ts", "/p/src/other/cart.spec.ts",
            "/p/pkg/foo.go", "/p/pkg/foo_test.go", "/p/lib/calc.py", "/p/tests/test_calc.py", "/p/src/main/kotlin/a/Foo.kt", "/p/src/test/kotlin/a/FooTest.kt", "/p/src/test/kotlin/b/FooTest.kt",
            "/p/web/Button.vue", "/p/web/__tests__/Button.spec.ts", "/p/lib/x.rb", "/p/spec/x_spec.rb", "/p/README.md"].iter().map(|s| s.to_string()).collect();
        assert_eq!(related("/p/app/Models/User.php", &files), vec!["/p/tests/Unit/Models/UserTest.php", "/p/tests/Feature/UserTest.php"], "the mirror first");
        assert_eq!(related("/p/tests/Unit/Models/UserTest.php", &files), vec!["/p/app/Models/User.php"], "and back");
        assert_eq!(related("/p/src/cart.ts", &files)[0], "/p/src/cart.test.ts", "the same folder first");
        assert_eq!(related("/p/src/cart.test.ts", &files), vec!["/p/src/cart.ts"]);
        assert_eq!(related("/p/pkg/foo.go", &files), vec!["/p/pkg/foo_test.go"]); assert_eq!(related("/p/pkg/foo_test.go", &files), vec!["/p/pkg/foo.go"]);
        assert_eq!(related("/p/lib/calc.py", &files), vec!["/p/tests/test_calc.py"]); assert_eq!(related("/p/tests/test_calc.py", &files), vec!["/p/lib/calc.py"]);
        assert_eq!(related("/p/src/main/kotlin/a/Foo.kt", &files)[0], "/p/src/test/kotlin/a/FooTest.kt", "the mirrored package");
        assert_eq!(related("/p/web/Button.vue", &files), vec!["/p/web/__tests__/Button.spec.ts"]);
        assert_eq!(related("/p/lib/x.rb", &files), vec!["/p/spec/x_spec.rb"]);
        assert!(related("/p/README.md", &files).is_empty(), "no convention: no test");
        assert!(is_test("/p/a/FooTests.swift") && is_test("/p/a/b.spec.tsx") && !is_test("/p/a/contest.py") && !is_test("/p/a/Latest.php"));
        assert!(!is_test("/p/src/cart.ts") && is_test("/p/crate/tests/api.rs") && !is_test("/p/crate/src/api.rs"));
        assert_eq!(related("/p/crate/src/api.rs", &["/p/crate/tests/api.rs".to_string()]), vec!["/p/crate/tests/api.rs"]);
    }
    #[test]
    fn text_commands() {
        assert_eq!(all_occurrences("foo food foo_ foo", "foo", true), vec![0..3, 14..17]);
        assert_eq!(all_occurrences("foo food foo", "foo", false).len(), 3);
        assert_eq!(word_at("let abc = 1", 5), Some(4..7)); assert_eq!(word_at("a  b", 2), None);
        assert_eq!(line_ends("ab\ncd\nef", 1..4), vec![2, 5]); assert_eq!(line_ends("ab\ncd\nef", 0..6), vec![2, 5], "a line only reached at its start does not count"); assert_eq!(line_ends("ab", 0..2), vec![2]);
        assert_eq!(toggle_case("Hello"), "HELLO"); assert_eq!(toggle_case("HELLO"), "hello");
        assert_eq!(title_case("hello WORLD it's"), "Hello World It's");
        assert_eq!(sort_lines("b\nA\na\nc\n"), "A\na\nb\nc\n");
        assert_eq!(transpose("abc", 1), Some((0..2, "ba".into(), 2))); assert_eq!(transpose("abc", 3), Some((1..3, "cb".into(), 3))); assert_eq!(transpose("abc", 0), None); assert_eq!(transpose("a\nb", 2), None);
        assert_eq!(line_span("aa\nbb\ncc", 4..4), 3..5); assert_eq!(line_span("aa\nbb\ncc", 1..7), 0..8);
    }
    fn proj(tabs: &[&str], active: &str) -> Project {
        let mut p: Project = serde_json::from_value(serde_json::json!({"id": "p", "name": "p", "root": "/p", "color": "#7aa2ff"})).unwrap();
        p.tabs = tabs.iter().map(|t| tab(t)).collect(); p.active = Some(active.to_string()); p
    }
    fn tabs_of(p: &Project) -> Vec<String> { p.tabs.iter().map(|t| t.path.clone()).collect() }
    #[test]
    fn the_editor_splits_into_groups_and_back() {
        let mut p = proj(&["/a", "/b", "/c"], "/b");
        // Split Right: /b moves to the new group, which has the keyboard; the first group shows its most recent other tab
        split_open(&mut p, false, &["/b".into(), "/c".into(), "/a".into()]).unwrap();
        let sp = p.editor_split.clone().unwrap(); assert_eq!((sp.focus, sp.groups.len(), sp.down), (1, 2, false));
        assert_eq!(tabs_of(&p), vec!["/b"]); assert_eq!(sp.groups[0].tabs, vec!["/a", "/c"]); assert_eq!(sp.groups[0].active.as_deref(), Some("/c"));
        assert!(held_elsewhere(&p, "/a") && !held_elsewhere(&p, "/b"));
        // the first group takes the keyboard: its tabs are the project's again
        assert!(focus_group(&mut p, 0)); assert_eq!(tabs_of(&p), vec!["/a", "/c"]); assert_eq!(p.active.as_deref(), Some("/c"));
        // Move Tab to Other Group: /c joins /b
        move_to_other(&mut p, &[]).unwrap(); assert_eq!(tabs_of(&p), vec!["/b", "/c"]); assert_eq!(p.active.as_deref(), Some("/c"));
        assert_eq!(p.editor_split.as_ref().unwrap().groups[0].tabs, vec!["/a"]);
        // a third group, never a fourth
        split_open(&mut p, false, &[]).unwrap(); assert_eq!(p.editor_split.as_ref().unwrap().groups.len(), 3);
        assert!(split_open(&mut p, true, &[]).is_err());
        // Close Group: its tabs join the next one; nothing closes
        close_group(&mut p).unwrap(); let all: Vec<String> = { let mut v = tabs_of(&p); for g in &p.editor_split.as_ref().unwrap().groups { v.extend(g.tabs.clone()); } v.sort(); v };
        assert_eq!(all, vec!["/a", "/b", "/c"]);
        close_group(&mut p).unwrap(); assert!(p.editor_split.is_none(), "one group: no split"); let mut t = tabs_of(&p); t.sort(); assert_eq!(t, vec!["/a", "/b", "/c"]);
        assert!(close_group(&mut p).is_err());
        // a single tab: Split Down shows it in both groups; closing the other group's tab ends the split
        let mut p = proj(&["/a"], "/a"); split_open(&mut p, true, &[]).unwrap();
        assert_eq!(tabs_of(&p), vec!["/a"]); assert_eq!(p.editor_split.as_ref().unwrap().groups[0].tabs, vec!["/a"]); assert!(p.editor_split.as_ref().unwrap().down);
        close_in_group(&mut p, 0, "/a"); assert!(p.editor_split.is_none());
        // the group with the keyboard lost its last tab: the other one takes it
        let mut p = proj(&["/a", "/b"], "/b"); split_open(&mut p, false, &[]).unwrap(); p.tabs.clear(); p.active = None;
        assert!(normalize(&mut p)); assert!(p.editor_split.is_none()); assert_eq!(tabs_of(&p), vec!["/a"]);
        assert!(move_to_other(&mut proj(&["/a"], "/a"), &[]).is_err(), "one tab, not split: nothing to move");
    }
    /// (0.15.0) Every group is a bar of its own, known by its place: a dragged tab is put in any group, before any of its
    /// tabs, from any group or from a window of its own; the group it goes to shows it and takes the keyboard; a group it
    /// empties stays until `normalize` (the drag's end).
    #[test]
    fn a_tab_is_put_in_any_group() {
        let mut p = proj(&["/a", "/b", "/c"], "/c");
        split_open(&mut p, false, &[]).unwrap(); // [/a /b] | [/c] (keyboard)
        assert_eq!((group_count(&p), group(&p, 0).tabs, group(&p, 1).tabs), (2, vec!["/a".to_string(), "/b".into()], vec!["/c".to_string()]));
        put_tab(&mut p, "/b", Some(0), 0, Some("/a")); // sorted in the group without the keyboard
        assert_eq!(group(&p, 0).tabs, vec!["/b", "/a"]); assert_eq!(p.editor_split.as_ref().unwrap().focus, 0); assert_eq!(p.active.as_deref(), Some("/b"));
        put_tab(&mut p, "/a", Some(0), 1, Some("/c")); // to the other group, before /c
        assert_eq!((group(&p, 0).tabs, group(&p, 1).tabs), (vec!["/b".to_string()], vec!["/a".to_string(), "/c".into()]));
        assert_eq!((p.editor_split.as_ref().unwrap().focus, p.active.as_deref()), (1, Some("/a")));
        put_tab(&mut p, "/b", Some(0), 1, None); // the first group's last tab: it stays, empty, until the drag ends
        assert_eq!(group_count(&p), 2); assert!(group(&p, 0).tabs.is_empty());
        put_tab(&mut p, "/b", Some(1), 0, None); // and back
        assert_eq!(group(&p, 0).tabs, vec!["/b"]);
        put_tab(&mut p, "/c", None, 0, Some("/b")); // from a window of its own: out of every group that lists it
        assert_eq!((group(&p, 0).tabs, group(&p, 1).tabs), (vec!["/c".to_string(), "/b".into()], vec!["/a".to_string()]));
        assert_eq!(open_files(&p), vec!["/c", "/b", "/a"]);
        put_tab(&mut p, "/a", Some(1), 0, None); assert!(normalize(&mut p)); assert!(p.editor_split.is_none(), "an emptied group closes");
        assert_eq!(tabs_of(&p), vec!["/c", "/b", "/a"]);
        // shown in a group that lists it: that group takes the keyboard
        let mut p = proj(&["/a", "/b"], "/b"); split_open(&mut p, false, &[]).unwrap();
        show_tab(&mut p, "/a", 0); assert_eq!((p.editor_split.as_ref().unwrap().focus, p.active.as_deref()), (0, Some("/a")));
    }
    #[test]
    fn the_split_and_bookmarks_are_saved_with_the_project() {
        let s = EditorSplit { down: false, focus: 1, groups: vec![EditorGroup { tabs: vec!["/a".into()], active: Some("/a".into()) }, EditorGroup::default()] };
        let v = serde_json::to_value(&s).unwrap(); assert_eq!(serde_json::from_value::<EditorSplit>(v).unwrap(), s);
        let b: Bookmark = serde_json::from_str(r#"{"path":"/a","line":3}"#).unwrap(); assert_eq!(b.line, 3);
    }
}
