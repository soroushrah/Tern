//! Tern's shortcuts: Tern's own defaults, with the changes you make in Settings → Shortcuts (saved with your settings).
use std::collections::{HashMap, HashSet};

pub struct Action { pub id: &'static str, pub title: &'static str, pub keys: Vec<String> }

pub const DEFAULTS: &[(&str, &str, &[&str])] = &[
    ("SearchEverywhere", "Search Everywhere", &["shift shift"]), ("GotoFile", "Go to File", &["meta+shift+o"]), ("GotoClass", "Go to Class", &["meta+o"]), ("GotoSymbol", "Go to Symbol", &["meta+alt+o"]),
    ("RecentFiles", "Recent Files", &["meta+e"]), ("GotoAction", "Find Action", &["meta+shift+a"]), ("FindInPath", "Find in Files", &["meta+shift+f"]), ("ReplaceInPath", "Replace in Files", &["meta+shift+r"]), ("Find", "Find in File", &["meta+f"]),
    ("Replace", "Replace in File", &["meta+r"]), ("GotoLine", "Go to Line", &["meta+l"]), ("CommentByLineComment", "Comment Line", &["meta+/"]), ("EditorDuplicate", "Duplicate Line (in the file tree: the files)", &["meta+d"]),
    ("EditorDeleteLine", "Delete Line (in the file tree: files to the Trash)", &["meta+backspace"]), ("EditorSelectWord", "Extend Selection", &["alt+up"]), ("EditorUnSelectWord", "Shrink Selection", &["alt+down"]),
    ("SelectNextOccurrence", "Select Next Occurrence", &["ctrl+g"]), ("MoveLineUp", "Move Line Up", &["alt+shift+up"]), ("MoveLineDown", "Move Line Down", &["alt+shift+down"]),
    ("MoveStatementUp", "Move Statement Up", &["meta+shift+up"]), ("MoveStatementDown", "Move Statement Down", &["meta+shift+down"]), ("EditorJoinLines", "Join Lines", &["ctrl+shift+j"]),
    ("CollapseRegion", "Fold", &["meta+-"]), ("ExpandRegion", "Unfold", &["meta+="]), ("SaveAll", "Save", &["meta+s"]), ("CloseContent", "Close Tab", &["meta+w"]),
    ("PreviousTab", "Previous Tab", &["meta+shift+["]), ("NextTab", "Next Tab", &["meta+shift+]"]), ("Back", "Back", &["meta+alt+left"]), ("Forward", "Forward", &["meta+alt+right"]),
    ("GotoDeclaration", "Go to Declaration", &["meta+b"]), ("GotoImplementation", "Go to Implementation", &["meta+alt+b"]), ("FindUsages", "Find Usages", &["alt+f7"]), ("RenameElement", "Rename (symbol, or a file in the tree)", &["shift+f6"]),
    ("ParameterInfo", "Parameter Info", &["meta+p"]), ("QuickJavaDoc", "Quick Documentation", &["ctrl+j"]), ("CodeCompletion", "Basic Completion", &["ctrl+space"]), ("ReformatCode", "Reformat Code", &["meta+alt+l"]), ("GotoNextError", "Next Error", &["f2"]),
    ("GotoPreviousError", "Previous Error", &["shift+f2"]), ("ActivateProjectToolWindow", "Toggle Project Panel", &["meta+1"]), ("ActivateTerminalToolWindow", "Toggle Terminal", &["alt+f12"]),
    ("Tern.SendToClaude", "Send Selection to Claude", &["meta+alt+k"]), ("Tern.AgentMode", "Agent Mode: hide the file tree, give Claude the room", &["meta+alt+a"]),
    ("Tern.NewWorktreeSession", "New Claude Session in a Git Worktree", &["meta+alt+w"]), ("Tern.Run", "Run Tasks (scripts, Capacitor, builds)…", &["ctrl+r"]),
    ("Tern.ToggleClaude", "Toggle Claude Panel", &["meta+`", "meta+2"]), ("Tern.Agents", "Show Agents", &["meta+3"]), ("Tern.Inbox", "Agents Inbox", &["meta+alt+i"]), ("Synchronize", "Reload All from Disk", &["meta+alt+y"]), ("Tern.NewSession", "New Claude Session", &["meta+alt+n"]), ("Tern.SwitchProject", "Switch Project", &["meta+alt+p"]),
    ("Tern.ReviewChanges", "Review Changes", &["meta+alt+d"]), ("Tern.OpenFolder", "Open Folder…", &[]), ("ShowSettings", "Settings", &["meta+,"]), ("Tern.ToggleTheme", "Toggle Light/Dark Theme", &[]),
    // the Edit menu's commands, also in Find Action (a tap: no menu bar or keys needed); their keys are the menu's
    ("CloseAllEditorsButActive", "Close Other Tabs", &[]),
    ("EditUndo", "Undo", &[]), ("EditRedo", "Redo", &[]), ("EditCut", "Cut", &[]), ("EditCopy", "Copy", &[]), ("EditPaste", "Paste", &[]), ("EditSelectAll", "Select All", &[]),
];

const MOD_ORDER: [&str; 4] = ["ctrl", "meta", "alt", "shift"];
fn modname(p: &str) -> Option<&'static str> { Some(match p.to_lowercase().as_str() { "control" | "ctrl" => "ctrl", "meta" | "cmd" | "command" => "meta", "alt" | "option" => "alt", "shift" => "shift", _ => return None }) }
pub fn canon(combo: &str) -> String {
    if combo == "shift shift" { return combo.into() }
    let mut parts: Vec<&str> = combo.split('+').collect(); let key = parts.pop().unwrap_or("");
    let mut out: Vec<&str> = MOD_ORDER.iter().copied().filter(|m| parts.contains(m)).collect(); out.push(key); out.join("+")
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
/// Tern's shortcuts with your changes (Settings → Shortcuts), read from the saved settings.
pub fn load() -> (Vec<Action>, String) { let o = user_overrides(); let n = o.len(); (build(&o), if n == 0 { "Tern's defaults".into() } else { format!("{n} changed") }) }
pub fn user_overrides() -> HashMap<String, Vec<String>> {
    std::fs::read_to_string(super::store::state_path()).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| serde_json::from_value(v["settings"]["shortcuts"].clone()).ok()).unwrap_or_default()
}
/// A key press while recording a shortcut → "meta+shift+o"; None for a lone modifier. A shortcut needs ⌘, ⌃ or ⌥
/// (or is an F-key), so plain typing never triggers one.
pub fn from_keystroke(ctrl: bool, meta: bool, alt: bool, shift: bool, key: &str) -> Option<Result<String, String>> {
    let k = key.to_lowercase();
    if ["shift", "control", "alt", "platform", "function", "capslock", ""].contains(&k.as_str()) { return None }
    let fkey = k.len() >= 2 && k.starts_with('f') && k[1..].chars().all(|c| c.is_ascii_digit());
    if !(ctrl || meta || alt || fkey) { return Some(Err("Use ⌘, ⌃ or ⌥ with a key (or an F-key)".into())) }
    let mut parts = vec![]; if ctrl { parts.push("ctrl") } if meta { parts.push("meta") } if alt { parts.push("alt") } if shift { parts.push("shift") }
    parts.push(&k);
    Some(Ok(canon(&parts.join("+"))))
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
    fn your_changes_win_and_free_keys_stay_with_the_defaults() {
        let mut o = HashMap::new();
        o.insert("Find".to_string(), vec!["meta+shift+o".to_string()]);
        let map = build(&o);
        assert_eq!(map.iter().find(|a| a.id == "Find").unwrap().keys, vec!["meta+shift+o"]);
        assert!(map.iter().find(|a| a.id == "GotoFile").unwrap().keys.is_empty(), "the key moved: the default holder gives it up");
        assert_eq!(map.iter().find(|a| a.id == "GotoClass").unwrap().keys, vec!["meta+o"], "others keep theirs");
        o.insert("Replace".to_string(), vec![]);
        assert!(build(&o).iter().find(|a| a.id == "Replace").unwrap().keys.is_empty(), "cleared");
        assert_eq!(to_gpui("meta+shift+o").as_deref(), Some("cmd-shift-o"));
    }
    #[test]
    fn a_key_press_becomes_a_shortcut() {
        assert_eq!(from_keystroke(false, true, false, true, "P"), Some(Ok("meta+shift+p".into())));
        assert_eq!(from_keystroke(true, false, true, false, "k"), Some(Ok("ctrl+alt+k".into())));
        assert_eq!(from_keystroke(false, false, false, false, "f5"), Some(Ok("f5".into())));
        assert!(matches!(from_keystroke(false, false, false, true, "a"), Some(Err(_))), "plain typing is not a shortcut");
        assert_eq!(from_keystroke(false, true, false, false, "shift"), None, "a lone modifier: keep listening");
    }
}
