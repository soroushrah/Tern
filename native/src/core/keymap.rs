//! Tern's shortcuts, like keymap.ts: JetBrains action ids with Tern's defaults, replaced by the user's own JetBrains
//! keymap (the active keymap of their PhpStorm / IntelliJ config and its parents) when one is found.
use std::collections::{HashMap, HashSet};

pub struct Action { pub id: &'static str, pub title: &'static str, pub keys: Vec<String> }

pub const DEFAULTS: &[(&str, &str, &[&str])] = &[
    ("SearchEverywhere", "Search Everywhere", &["shift shift"]), ("GotoFile", "Go to File", &["meta+shift+o"]), ("GotoClass", "Go to Class", &["meta+o"]), ("GotoSymbol", "Go to Symbol", &["meta+alt+o"]),
    ("RecentFiles", "Recent Files", &["meta+e"]), ("GotoAction", "Find Action", &["meta+shift+a"]), ("FindInPath", "Find in Files", &["ctrl+shift+f"]), ("Find", "Find in File", &["meta+f"]),
    ("Replace", "Replace in File", &["meta+r"]), ("GotoLine", "Go to Line", &["meta+l"]), ("CommentByLineComment", "Comment Line", &["meta+/"]), ("EditorDuplicate", "Duplicate Line", &["meta+d"]),
    ("EditorDeleteLine", "Delete Line", &["meta+backspace"]), ("EditorSelectWord", "Extend Selection", &["alt+up"]), ("EditorUnSelectWord", "Shrink Selection", &["alt+down"]),
    ("SelectNextOccurrence", "Select Next Occurrence", &["ctrl+g"]), ("MoveLineUp", "Move Line Up", &["alt+shift+up"]), ("MoveLineDown", "Move Line Down", &["alt+shift+down"]),
    ("MoveStatementUp", "Move Statement Up", &["meta+shift+up"]), ("MoveStatementDown", "Move Statement Down", &["meta+shift+down"]), ("EditorJoinLines", "Join Lines", &["ctrl+shift+j"]),
    ("CollapseRegion", "Fold", &["meta+-"]), ("ExpandRegion", "Unfold", &["meta+="]), ("SaveAll", "Save", &["meta+s"]), ("CloseContent", "Close Tab", &["meta+w"]),
    ("PreviousTab", "Previous Tab", &["meta+shift+["]), ("NextTab", "Next Tab", &["meta+shift+]"]), ("Back", "Back", &["meta+alt+left"]), ("Forward", "Forward", &["meta+alt+right"]),
    ("GotoDeclaration", "Go to Declaration", &["meta+b"]), ("GotoImplementation", "Go to Implementation", &["meta+alt+b"]), ("FindUsages", "Find Usages", &["alt+f7"]), ("RenameElement", "Rename", &["shift+f6"]),
    ("ParameterInfo", "Parameter Info", &["meta+p"]), ("CodeCompletion", "Basic Completion", &["ctrl+space"]), ("ReformatCode", "Reformat Code", &["meta+alt+l"]), ("GotoNextError", "Next Error", &["f2"]),
    ("GotoPreviousError", "Previous Error", &["shift+f2"]), ("ActivateProjectToolWindow", "Toggle Project Panel", &["meta+1"]), ("ActivateTerminalToolWindow", "Toggle Terminal", &["alt+f12"]),
    ("Tern.SendToClaude", "Send Selection to Claude", &["meta+alt+k"]), ("Tern.AgentMode", "Agent Mode: hide the file tree, give Claude the room", &["meta+alt+a"]),
    ("Tern.NewWorktreeSession", "New Claude Session in a Git Worktree", &["meta+alt+w"]), ("Tern.Run", "Run Tasks (scripts, Capacitor, builds)…", &["ctrl+r"]),
    ("Tern.ToggleClaude", "Toggle Claude Panel", &["meta+`", "meta+2"]), ("Tern.NewSession", "New Claude Session", &["meta+alt+n"]), ("Tern.SwitchProject", "Switch Project", &["meta+alt+p"]),
    ("Tern.ReviewChanges", "Review Changes", &["meta+alt+d"]), ("Tern.OpenFolder", "Open Folder…", &["meta+shift+o"]), ("ShowSettings", "Settings", &["meta+,"]), ("Tern.ToggleTheme", "Toggle Light/Dark Theme", &[]),
];

const MOD_ORDER: [&str; 4] = ["ctrl", "meta", "alt", "shift"];
fn modname(p: &str) -> Option<&'static str> { Some(match p.to_lowercase().as_str() { "control" | "ctrl" => "ctrl", "meta" | "cmd" | "command" => "meta", "alt" | "option" => "alt", "shift" => "shift", _ => return None }) }
pub fn canon(combo: &str) -> String {
    if combo == "shift shift" { return combo.into() }
    let mut parts: Vec<&str> = combo.split('+').collect(); let key = parts.pop().unwrap_or("");
    let mut out: Vec<&str> = MOD_ORDER.iter().copied().filter(|m| parts.contains(m)).collect(); out.push(key); out.join("+")
}
/// "meta shift O" / "control LEFT" (JetBrains XML) → "meta+shift+o" / "ctrl+left"
pub fn from_jetbrains(ks: &str) -> String {
    let parts: Vec<&str> = ks.split_whitespace().collect();
    if parts.len() == 2 && parts.iter().all(|p| p.eq_ignore_ascii_case("shift")) { return "shift shift".into() }
    let mods: Vec<&str> = parts.iter().filter_map(|p| modname(p)).collect();
    let key = parts.iter().find(|p| modname(p).is_none()).copied().unwrap_or("");
    let k = match key.to_uppercase().as_str() { "ENTER" => "enter", "BACK_SPACE" => "backspace", "DELETE" => "delete", "ESCAPE" => "escape", "SPACE" => "space", "TAB" => "tab", "UP" => "up", "DOWN" => "down", "LEFT" => "left", "RIGHT" => "right",
        "SLASH" => "/", "OPEN_BRACKET" => "[", "CLOSE_BRACKET" => "]", "MINUS" => "-", "EQUALS" => "=", "COMMA" => ",", "PERIOD" => ".", "BACK_QUOTE" => "`", "SEMICOLON" => ";", "QUOTE" => "'", _ => "" };
    let k = if k.is_empty() { key.to_lowercase() } else { k.to_string() };
    let mut out: Vec<String> = MOD_ORDER.iter().filter(|m| mods.contains(m)).map(|m| m.to_string()).collect(); out.push(k); out.join("+")
}
/// actionId → shortcuts (two-stroke chords skipped, like today)
pub fn parse_xml(xml: &str) -> HashMap<String, Vec<String>> {
    let act = regex::Regex::new(r#"(?s)<action\s+id="([^"]+)"\s*(/>|>(.*?)</action>)"#).unwrap();
    let ks = regex::Regex::new(r#"<keyboard-shortcut\s+first-keystroke="([^"]+)"(\s+second-keystroke="[^"]*")?"#).unwrap();
    let mut out = HashMap::new();
    for c in act.captures_iter(xml) {
        let body = c.get(3).map(|m| m.as_str()).unwrap_or("");
        out.insert(c[1].to_string(), ks.captures_iter(body).filter(|k| k.get(2).is_none()).map(|k| from_jetbrains(&k[1])).collect());
    }
    out
}
fn ctrl_to_meta(c: &str) -> String { if c == "shift shift" { return c.into() } canon(&c.split('+').map(|p| if p == "ctrl" { "meta" } else { p }).collect::<Vec<_>>().join("+")) }
/// Merge a parent-first chain of keymaps (resolveChain).
pub fn resolve_chain(xmls: &[String]) -> HashMap<String, Vec<String>> {
    let known: HashSet<&str> = DEFAULTS.iter().map(|a| a.0).collect();
    let mut eff: HashMap<String, Vec<String>> = HashMap::new();
    for x in xmls {
        let mut own = parse_xml(x);
        if regex::Regex::new(r#"<keymap[^>]*\sname="\$default""#).unwrap().is_match(x) { for v in own.values_mut() { *v = v.iter().map(|c| ctrl_to_meta(c)).collect(); } }
        let claimed: HashSet<String> = own.iter().filter(|(id, _)| known.contains(id.as_str())).flat_map(|(_, v)| v.iter().map(|c| canon(c))).collect();
        for (id, v) in eff.iter_mut() { if !own.contains_key(id) && known.contains(id.as_str()) { v.retain(|c| !claimed.contains(&canon(c))); } }
        for (id, keys) in own { eff.insert(id, keys.iter().map(|c| canon(c)).collect()); }
    }
    eff
}
/// buildKeymap: the user's keymap wins; Tern's fallbacks only where the shortcut is free.
pub fn build(overrides: &HashMap<String, Vec<String>>) -> Vec<Action> {
    let registered: HashSet<&str> = DEFAULTS.iter().map(|a| a.0).collect();
    let mut used: HashSet<String> = overrides.iter().filter(|(id, _)| registered.contains(id.as_str())).flat_map(|(_, v)| v.iter().map(|c| canon(c))).collect();
    DEFAULTS.iter().map(|(id, title, keys)| {
        if let Some(o) = overrides.get(*id) { return Action { id, title, keys: o.iter().map(|c| canon(c)).collect() } }
        let ks: Vec<String> = keys.iter().map(|c| canon(c)).filter(|c| !used.contains(c)).collect();
        for k in &ks { used.insert(k.clone()); }
        Action { id, title, keys: ks }
    }).collect()
}
/// The user's JetBrains keymap chain, or none (then Tern's defaults).
pub fn load() -> (Vec<Action>, String) {
    match futures::executor::block_on(crate::core::files::jbkeymap::jetbrains_keymap()) {
        Ok(k) => { let v = serde_json::to_value(&k).unwrap_or_default(); let chain: Vec<String> = v["chain"].as_array().map(|a| a.iter().filter_map(|x| x[1].as_str().map(String::from)).collect()).unwrap_or_default();
            (build(&resolve_chain(&chain)), v["source"].as_str().unwrap_or("").to_string()) }
        Err(_) => (build(&HashMap::new()), "built-in defaults".into()),
    }
}
/// "meta+shift+o" → GPUI keystroke "cmd-shift-o"
pub fn to_gpui(combo: &str) -> Option<String> {
    if combo == "shift shift" || combo.is_empty() { return None }
    Some(combo.split('+').map(|p| match p { "meta" => "cmd", "ctrl" => "ctrl", "alt" => "alt", "shift" => "shift", k => k }).collect::<Vec<_>>().join("-"))
}
/// "meta+shift+o" → "⌘⇧O"
pub fn label(combo: &str) -> String {
    if combo == "shift shift" { return "⇧⇧".into() }
    combo.split('+').map(|p| match p { "ctrl" => "⌃".into(), "alt" => "⌥".into(), "shift" => "⇧".into(), "meta" => "⌘".into(), "backspace" => "⌫".into(), "enter" => "⏎".into(), "up" => "↑".into(), "down" => "↓".into(), "left" => "←".into(), "right" => "→".into(), "escape" => "⎋".into(), k => k.to_uppercase() }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_child_keymap_wins_and_takes_its_shortcut_from_others() {
        let parent = r#"<keymap version="1" name="Mac OS X" parent="$default"><action id="GotoFile"><keyboard-shortcut first-keystroke="meta shift O" /></action><action id="SelectNextOccurrence"><keyboard-shortcut first-keystroke="control G" /></action></keymap>"#.to_string();
        let child = r#"<keymap version="1" name="mine" parent="Mac OS X"><action id="InsertLiveTemplate" /><action id="SelectNextOccurrence"><keyboard-shortcut first-keystroke="control g" /><keyboard-shortcut first-keystroke="meta j" /></action><action id="Find"><keyboard-shortcut first-keystroke="meta shift O" /></action></keymap>"#.to_string();
        let eff = resolve_chain(&[parent, child]);
        assert_eq!(eff["SelectNextOccurrence"], vec!["ctrl+g", "meta+j"]);
        assert!(eff["GotoFile"].is_empty(), "⌘⇧O went to Find: {:?}", eff["GotoFile"]);
        let map = build(&eff);
        assert_eq!(map.iter().find(|a| a.id == "Find").unwrap().keys, vec!["meta+shift+o"]);
        assert_eq!(to_gpui("meta+shift+o").as_deref(), Some("cmd-shift-o"));
        assert_eq!(label("meta+alt+l"), "⌘⌥L");
    }
}
