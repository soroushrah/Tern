//! "Where do you come from?": which editors are on this Mac, and the person's own shortcuts from them, as Tern
//! shortcut changes on top of the matching preset (core/keymap.rs). Read-only: the editors' files are never written.
//! - VS Code / Cursor: `~/Library/Application Support/Code/User/keybindings.json` (JSON with comments)
//! - JetBrains: the active keymap of `~/Library/Application Support/JetBrains/<product>/` (`options/mac/keymap.xml`,
//!   `keymaps/*.xml`, and a bundled parent other than the macOS one read from the IDE's own jar), as the web-view app did
//! - Sublime Text: `~/Library/Application Support/Sublime Text/Packages/User/Default (OSX).sublime-keymap`
//! - Zed: `~/.config/zed/keymap.json`
use super::keymap::{self, Action};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// What an import found: the shortcut changes to save, how many keys were taken, and what had no Tern action.
#[derive(Debug, Default, Clone)]
pub struct Imported { pub from: String, /** the set these are changes of, when it is not the one asked for (a JetBrains keymap built on Classic) */ pub preset: Option<&'static str>, pub overrides: HashMap<String, Vec<String>>, pub mapped: usize, pub skipped: Vec<String> }

/// An editor on this Mac: its preset, installed or not, and the file with the person's own shortcuts (if any).
#[derive(Debug, Clone, PartialEq)]
pub struct Found { pub preset: &'static str, pub installed: bool, pub own: Option<PathBuf>, pub from: String }

/// Where the editors keep their settings (tests point TERN_EDITORS_HOME at a folder of fixtures, never the real one).
pub fn editors_home() -> PathBuf {
    if let Ok(h) = std::env::var("TERN_EDITORS_HOME") { return h.into() }
    // a test without fixtures sees no editors (never this Mac's real ones)
    if cfg!(test) { return std::env::temp_dir().join("tern-test-no-editors") }
    PathBuf::from(std::env::var("HOME").unwrap_or_default())
}
fn support(home: &Path) -> PathBuf { home.join("Library/Application Support") }

/// The editors of the presets (Tern classic is not an editor): installed, and their own shortcut files.
pub fn detect(home: &Path) -> Vec<Found> {
    let sup = support(home);
    let code = [("Code", "VS Code"), ("Cursor", "Cursor")];
    let vs_inst = code.iter().any(|(d, _)| sup.join(d).is_dir()) || Path::new("/Applications/Visual Studio Code.app").exists() && home == Path::new(&std::env::var("HOME").unwrap_or_default());
    let vs_own = code.iter().map(|(d, n)| (sup.join(d).join("User/keybindings.json"), *n)).find(|(p, _)| p.is_file());
    let jb = jb_product(home); let jb_from = jb.as_ref().map(|p| p.file_name().unwrap_or_default().to_string_lossy().to_string()).unwrap_or("JetBrains".into());
    // (one of the two sets: the one the keymap in use is built on)
    let classic = jb.as_ref().and_then(|p| jb_chain(p, &|_| None)).is_some_and(|c| c.base == "jetbrains-classic");
    let subl = ["Sublime Text", "Sublime Text 3"].iter().map(|d| sup.join(d)).find(|p| p.is_dir());
    let subl_own = subl.as_ref().map(|d| d.join("Packages/User/Default (OSX).sublime-keymap")).filter(|p| p.is_file());
    let zed_own = home.join(".config/zed/keymap.json");
    vec![
        Found { preset: "vscode", installed: vs_inst || vs_own.is_some(), from: vs_own.as_ref().map(|x| x.1).unwrap_or("VS Code").to_string(), own: vs_own.map(|x| x.0) },
        Found { preset: "jetbrains", installed: jb.is_some() && !classic, from: jb_from.clone(), own: jb.clone() },
        Found { preset: "jetbrains-classic", installed: classic, from: jb_from, own: jb },
        Found { preset: "sublime", installed: subl.is_some(), own: subl_own, from: "Sublime Text".into() },
        Found { preset: "zed", installed: home.join(".config/zed").is_dir() || sup.join("Zed").is_dir(), own: zed_own.is_file().then_some(zed_own), from: "Zed".into() },
    ]
}

/// Import the person's own shortcuts of one editor, on top of `current` (the keymap of its preset).
pub fn import(preset: &str, home: &Path, current: &[Action]) -> Result<Imported, String> {
    let f = detect(home).into_iter().find(|f| f.preset == preset).ok_or("No editor for this preset")?;
    let Some(path) = f.own.clone() else { return Err(format!("No shortcuts of your own were found for {}: its preset already has its standard keys.", keymap::preset_name(preset))) };
    let mut r = match preset {
        "jetbrains" | "jetbrains-classic" => jetbrains_dir(&path, preset, &bundled_keymap)?,
        _ => {
            let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            match preset { "vscode" => vscode(&text, current)?, "sublime" => sublime(&text, current)?, "zed" => zed(&text, current)?, _ => return Err("Nothing to import".into()) }
        }
    };
    if r.from.is_empty() { r.from = f.from; }
    Ok(r)
}

// ---------------------------------------------------------------- the formats

/// One change found in a file: a key for an action, a key taken away (from one action, or from any), or an unknown command.
enum Op { Add(&'static str, String), Remove(Option<&'static str>, String), Skip(String) }

/// The person's additions on top of their editor's defaults (VS Code, Sublime, Zed): a key added to an action moves
/// to it (in those editors a user's key wins); a removal takes it away. Only the actions touched are changed.
fn apply(ops: Vec<Op>, current: &[Action]) -> Imported {
    let mut keys: HashMap<&'static str, Vec<String>> = current.iter().map(|a| (a.id, a.keys.clone())).collect();
    let mut touched: Vec<&'static str> = vec![]; let mut r = Imported::default();
    let touch = |id: &'static str, t: &mut Vec<&'static str>| if !t.contains(&id) { t.push(id) };
    for op in ops {
        match op {
            Op::Add(id, k) => {
                for (other, ks) in keys.iter_mut() { if *other != id && ks.contains(&k) { ks.retain(|x| x != &k); touch(other, &mut touched); } }
                let ks = keys.entry(id).or_default(); if !ks.contains(&k) { ks.push(k); } touch(id, &mut touched); r.mapped += 1;
            }
            Op::Remove(id, k) => { for (other, ks) in keys.iter_mut() { if id.is_none_or(|i| i == *other) && ks.contains(&k) { ks.retain(|x| x != &k); touch(other, &mut touched); } } }
            Op::Skip(s) => if !r.skipped.contains(&s) { r.skipped.push(s) },
        }
    }
    r.overrides = touched.into_iter().map(|id| (id.to_string(), keys.get(id).cloned().unwrap_or_default())).collect();
    r
}

/// JSON with comments and trailing commas (VS Code, Sublime and Zed write their files so) → plain JSON.
pub fn strip_jsonc(t: &str) -> String {
    // comments out (strings kept as they are), then trailing commas
    let pass = |t: &str, comments: bool| {
        let (b, mut out, mut i) = (t.as_bytes(), Vec::with_capacity(t.len()), 0);
        while i < b.len() {
            match b[i] {
                b'"' => { let s = i; i += 1; while i < b.len() && b[i] != b'"' { if b[i] == b'\\' { i += 1; } i += 1; } i += 1; out.extend_from_slice(&b[s..i.min(b.len())]); }
                b'/' if comments && b.get(i + 1) == Some(&b'/') => { while i < b.len() && b[i] != b'\n' { i += 1; } }
                b'/' if comments && b.get(i + 1) == Some(&b'*') => { i += 2; while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') { i += 1; } i += 2; }
                b',' if !comments => { let mut j = i + 1; while j < b.len() && b[j].is_ascii_whitespace() { j += 1; } if !matches!(b.get(j), Some(b']') | Some(b'}')) { out.push(b','); } i += 1; }
                c => { out.push(c); i += 1; }
            }
        }
        String::from_utf8(out).unwrap_or_default()
    };
    pass(&pass(t, true), false)
}
fn parse_json(t: &str) -> Result<serde_json::Value, String> { serde_json::from_str(&strip_jsonc(t)).map_err(|e| format!("The file could not be read: {e}")) }

/// A key name of another editor → Tern's (None: a key Tern does not take, such as a numpad key).
fn key_name(k: &str) -> Option<String> {
    let k = k.to_lowercase();
    let k = match k.as_str() { "esc" => "escape", "return" => "enter", "back_space" | "back" => "backspace", "open_bracket" => "[", "close_bracket" => "]", "slash" => "/", "back_slash" => "\\", "minus" | "subtract" => "-",
        "equals" | "add" | "plus" => "=", "comma" => ",", "period" => ".", "back_quote" => "`", "semicolon" => ";", "quote" => "'", "page_up" => "pageup", "page_down" => "pagedown", "forward_delete" => "delete", k => k };
    let named = ["escape", "enter", "backspace", "delete", "tab", "space", "up", "down", "left", "right", "home", "end", "pageup", "pagedown"];
    let fkey = k.len() >= 2 && k.starts_with('f') && k[1..].parse::<u8>().is_ok_and(|n| (1..=19).contains(&n));
    let one = k.chars().count() == 1 && k.chars().all(|c| c.is_ascii_graphic());
    (named.contains(&k) || fkey || one).then(|| k.to_string())
}
/// "cmd+shift+p" / "ctrl+k ctrl+s" (VS Code), "super+shift+p" (Sublime), "cmd-shift-p" (Zed) → Tern's form.
fn combo(s: &str, sep: char) -> Option<String> {
    let mut steps = vec![];
    for step in s.split_whitespace() {
        let (mut mods, mut rest) = (vec![], step);
        loop {
            let Some(i) = rest.find(sep).filter(|&i| i > 0 && i + 1 < rest.len()) else { break };
            let m = match rest[..i].to_lowercase().as_str() { "cmd" | "super" | "meta" | "command" | "primary" | "win" => "meta", "ctrl" | "control" => "ctrl", "alt" | "option" | "opt" => "alt", "shift" => "shift", "fn" => "", _ => break };
            if !m.is_empty() { mods.push(m); } rest = &rest[i + 1..];
        }
        let k = key_name(rest)?;
        mods.push(&k); steps.push(keymap::canon(&mods.join("+")));
    }
    (!steps.is_empty()).then(|| steps.join(" "))
}

/// VS Code (and Cursor) `keybindings.json`: `[{"key": "cmd+k cmd+s", "command": "…", "when": "…"}]`; a command
/// starting with "-" removes that key.
pub fn vscode(text: &str, current: &[Action]) -> Result<Imported, String> {
    let v = parse_json(text)?; let mut ops = vec![];
    for e in v.as_array().ok_or("keybindings.json is not a list")? {
        let (Some(key), Some(cmd)) = (e["key"].as_str(), e["command"].as_str()) else { continue };
        let Some(k) = combo(key, '+') else { ops.push(Op::Skip(format!("{key} (a key Tern does not use)"))); continue };
        let (remove, c) = match cmd.strip_prefix('-') { Some(c) => (true, c), None => (false, cmd) };
        match (vscode_action(c), remove) { (Some(id), false) => ops.push(Op::Add(id, k)), (Some(id), true) => ops.push(Op::Remove(Some(id), k)), (None, true) => {}, (None, false) => ops.push(Op::Skip(format!("{c} ({})", keymap::label(&k)))) }
    }
    Ok(apply(ops, current))
}
fn vscode_action(c: &str) -> Option<&'static str> {
    Some(match c {
        "workbench.action.quickOpen" => "GotoFile", "workbench.action.showCommands" => "GotoAction", "workbench.action.showAllSymbols" => "GotoSymbol",
        // (0.8.5) VS Code's ⇧⌘O is the symbols of this file (Tern's File Structure); ⌘. the quick fixes; ⇧⌘M the problems
        "workbench.action.gotoSymbol" => "FileStructurePopup", "editor.action.quickFix" => "ShowIntentionActions", "workbench.actions.view.problems" => "ActivateProblemsViewToolWindow",
        "workbench.action.gotoLine" => "GotoLine", "workbench.action.findInFiles" => "FindInPath", "workbench.action.replaceInFiles" => "ReplaceInPath", "actions.find" => "Find", "editor.action.startFindReplaceAction" => "Replace",
        "editor.action.commentLine" => "CommentByLineComment", "editor.action.copyLinesDownAction" | "editor.action.duplicateSelection" => "EditorDuplicate", "editor.action.deleteLines" => "EditorDeleteLine",
        "editor.action.smartSelect.expand" => "EditorSelectWord", "editor.action.smartSelect.shrink" => "EditorUnSelectWord", "editor.action.addSelectionToNextFindMatch" => "SelectNextOccurrence",
        "editor.action.insertCursorAbove" => "AddCursorAbove", "editor.action.insertCursorBelow" => "AddCursorBelow",
        "editor.action.moveLinesUpAction" => "MoveLineUp", "editor.action.moveLinesDownAction" => "MoveLineDown", "editor.action.joinLines" => "EditorJoinLines", "editor.fold" => "CollapseRegion", "editor.unfold" => "ExpandRegion",
        "workbench.action.files.save" | "workbench.action.files.saveAll" => "SaveAll", "workbench.action.closeActiveEditor" => "CloseContent", "workbench.action.closeOtherEditors" => "CloseAllEditorsButActive", "workbench.action.terminal.killAll" => "Tern.CloseAllTerminals",
        "workbench.action.previousEditor" => "PreviousTab", "workbench.action.nextEditor" => "NextTab", "workbench.action.navigateBack" => "Back", "workbench.action.navigateForward" => "Forward",
        "editor.action.revealDefinition" | "editor.action.goToDeclaration" => "GotoDeclaration", "editor.action.goToImplementation" => "GotoImplementation",
        "editor.action.goToReferences" | "editor.action.referenceSearch.trigger" | "references-view.findReferences" => "FindUsages", "editor.action.rename" => "RenameElement",
        "editor.showCallHierarchy" | "references-view.showCallHierarchy" | "editor.showIncomingCalls" => "CallHierarchy", "editor.showTypeHierarchy" | "editor.showSupertypes" | "editor.showSubtypes" => "TypeHierarchy",
        "editor.action.triggerParameterHints" => "ParameterInfo", "editor.action.showHover" => "QuickJavaDoc", "editor.action.triggerSuggest" => "CodeCompletion", "editor.action.formatDocument" => "ReformatCode",
        "editor.action.marker.nextInFiles" | "editor.action.marker.next" => "GotoNextError", "editor.action.marker.prevInFiles" | "editor.action.marker.prev" => "GotoPreviousError",
        "workbench.action.toggleSidebarVisibility" => "ActivateProjectToolWindow", "workbench.action.terminal.toggleTerminal" => "ActivateTerminalToolWindow",
        "workbench.action.openSettings" => "ShowSettings", "workbench.action.openGlobalKeybindings" => "Tern.Keymap", "workbench.action.openRecent" => "Tern.SwitchProject", "workbench.files.action.showActiveFileInExplorer" => "SelectOpenedFileInProjectView", "workbench.action.nextWindow" => "Tern.NextProject", "workbench.action.previousWindow" => "Tern.PreviousProject",
        "workbench.action.files.openFolder" | "workbench.action.files.openFileFolder" => "Tern.OpenFolder", "workbench.action.tasks.runTask" => "Tern.Run",
        "workbench.action.quickOpenRecent" => "RecentFiles",
        // (0.9.1) the tab switcher, closed tabs, the split editor, zen and the editor commands of ui/editx.rs
        "workbench.action.openPreviousRecentlyUsedEditor" | "workbench.action.quickOpenPreviousRecentlyUsedEditorInGroup" | "workbench.action.quickOpenLeastRecentlyUsedEditorInGroup" => "Switcher",
        "workbench.action.reopenClosedEditor" => "ReopenClosedTab", "workbench.action.splitEditor" | "workbench.action.splitEditorRight" => "SplitVertically",
        "workbench.action.splitEditorOrthogonal" | "workbench.action.splitEditorDown" => "SplitHorizontally", "workbench.action.moveEditorToNextGroup" => "MoveEditorToOppositeTabGroup",
        "workbench.action.closeEditorsInGroup" | "workbench.action.closeGroup" => "Unsplit", "workbench.action.toggleZenMode" => "HideAllWindows",
        "editor.action.blockComment" => "CommentByBlockComment", "editor.action.selectHighlights" => "SelectAllOccurrences", "editor.action.insertCursorAtEndOfEachLineSelected" => "EditorAddCaretPerSelectedLine",
        "editor.action.sourceAction" => "Generate", "editor.action.refactor" => "ShowIntentionActions", "editor.action.insertLineAfter" => "EditorStartNewLine", "editor.action.insertLineBefore" => "EditorStartNewLineBefore", "copyRelativeFilePath" => "CopyReference", "outline.focus" => "ActivateStructureToolWindow", "workbench.action.files.openFile" => "Tern.OpenFile",
        "editor.action.organizeImports" => "OptimizeImports", "editor.action.peekDefinition" => "QuickImplementations", "editor.action.transposeLetters" => "Tern.Transpose",
        "editor.action.transformToUppercase" => "Tern.Uppercase", "editor.action.transformToLowercase" => "Tern.Lowercase", "editor.action.transformToTitlecase" => "Tern.TitleCase", "editor.action.sortLinesAscending" => "Tern.SortLines",
        "undo" => "EditUndo", "redo" => "EditRedo", "editor.action.clipboardCutAction" => "EditCut", "editor.action.clipboardCopyAction" => "EditCopy", "editor.action.clipboardPasteAction" => "EditPaste", "editor.action.selectAll" => "EditSelectAll",
        _ => return None,
    })
}

/// Sublime Text `.sublime-keymap`: `[{"keys": ["super+shift+p"], "command": "show_overlay", "args": {…}}]`.
pub fn sublime(text: &str, current: &[Action]) -> Result<Imported, String> {
    let v = parse_json(text)?; let mut ops = vec![];
    for e in v.as_array().ok_or("the keymap is not a list")? {
        let Some(cmd) = e["command"].as_str() else { continue };
        let steps: Vec<&str> = e["keys"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default();
        let Some(k) = combo(&steps.join(" "), '+') else { ops.push(Op::Skip(format!("{} (a key Tern does not use)", steps.join(" ")))); continue };
        match sublime_action(cmd, &e["args"]) { Some(id) => ops.push(Op::Add(id, k)), None => ops.push(Op::Skip(format!("{cmd} ({})", keymap::label(&k)))) }
    }
    Ok(apply(ops, current))
}
fn sublime_action(c: &str, args: &serde_json::Value) -> Option<&'static str> {
    let s = |k: &str| args[k].as_str().unwrap_or("");
    Some(match c {
        "show_overlay" if s("overlay") == "command_palette" => "GotoAction",
        "show_overlay" if s("overlay") == "goto" && s("text") == ":" => "GotoLine",
        "show_overlay" if s("overlay") == "goto" && s("text") == "@" => "FileStructurePopup",
        "show_overlay" if s("overlay") == "goto" && s("text") == "#" => "GotoSymbol",
        "show_overlay" if s("overlay") == "goto" => "GotoFile",
        "goto_symbol_in_project" => "GotoSymbol", "goto_definition" | "lsp_symbol_definition" => "GotoDeclaration", "goto_reference" | "lsp_symbol_references" => "FindUsages", "lsp_symbol_implementation" => "GotoImplementation",
        "show_panel" if s("panel") == "find_in_files" => "FindInPath", "show_panel" if s("panel") == "replace" => "Replace", "show_panel" if s("panel") == "find" || s("panel") == "incremental_find" => "Find",
        "toggle_comment" if args["block"].as_bool() != Some(true) => "CommentByLineComment", "duplicate_line" => "EditorDuplicate",
        "run_macro_file" if s("file").contains("Delete Line") => "EditorDeleteLine", "find_under_expand" => "SelectNextOccurrence", "find_all_under" => "SelectAllOccurrences", "split_selection_into_lines" => "EditorAddCaretPerSelectedLine", "reopen_last_file" => "ReopenClosedTab",
        "toggle_comment" => "CommentByBlockComment", "upper_case" => "Tern.Uppercase", "lower_case" => "Tern.Lowercase", "title_case" => "Tern.TitleCase", "sort_lines" => "Tern.SortLines", "transpose" => "Tern.Transpose",
        "select_lines" if args["forward"].as_bool() == Some(false) => "AddCursorAbove", "select_lines" => "AddCursorBelow",
        "swap_line_up" => "MoveLineUp", "swap_line_down" => "MoveLineDown", "join_lines" => "EditorJoinLines", "fold" => "CollapseRegion", "unfold" => "ExpandRegion",
        "save" => "SaveAll", "close" | "close_file" => "CloseContent", "prev_view" => "PreviousTab", "next_view" => "NextTab", "jump_back" => "Back", "jump_forward" => "Forward",
        "expand_selection" => "EditorSelectWord", "toggle_side_bar" => "ActivateProjectToolWindow", "build" => "Tern.Run", "prompt_open_folder" => "Tern.OpenFolder", "edit_settings" => "ShowSettings",
        "lsp_symbol_rename" => "RenameElement", "lsp_format_document" => "ReformatCode", "lsp_hover" => "QuickJavaDoc", "auto_complete" => "CodeCompletion", "lsp_signature_help_show" => "ParameterInfo",
        "undo" => "EditUndo", "redo" | "redo_or_repeat" => "EditRedo", "cut" => "EditCut", "copy" => "EditCopy", "paste" => "EditPaste", "select_all" => "EditSelectAll",
        _ => return None,
    })
}

/// Zed `keymap.json`: `[{"context": "Editor", "bindings": {"cmd-p": "file_finder::Toggle", "f12": null}}]`; null
/// removes a key, an action may come with its arguments (`["pane::CloseActiveItem", {…}]`).
pub fn zed(text: &str, current: &[Action]) -> Result<Imported, String> {
    let v = parse_json(text)?; let mut ops = vec![];
    for block in v.as_array().ok_or("keymap.json is not a list")? {
        let Some(b) = block["bindings"].as_object() else { continue };
        for (key, act) in b {
            let Some(k) = combo(key, '-') else { ops.push(Op::Skip(format!("{key} (a key Tern does not use)"))); continue };
            let name = act.as_str().or_else(|| act.as_array().and_then(|a| a.first()).and_then(|x| x.as_str()));
            match name { None if act.is_null() => ops.push(Op::Remove(None, k)), None => {}, Some(n) => match zed_action(n) { Some(id) => ops.push(Op::Add(id, k)), None => ops.push(Op::Skip(format!("{n} ({})", keymap::label(&k)))) } }
        }
    }
    Ok(apply(ops, current))
}
fn zed_action(a: &str) -> Option<&'static str> {
    Some(match a {
        "file_finder::Toggle" => "GotoFile", "command_palette::Toggle" => "GotoAction", "project_symbols::Toggle" => "GotoSymbol", "outline::Toggle" => "FileStructurePopup",
        "editor::ToggleCodeActions" => "ShowIntentionActions", "diagnostics::Deploy" => "ActivateProblemsViewToolWindow", "go_to_line::Toggle" => "GotoLine", "tab_switcher::Toggle" => "Switcher",
        "pane::ReopenClosedItem" => "ReopenClosedTab", "pane::SplitRight" => "SplitVertically", "pane::SplitDown" => "SplitHorizontally", "workspace::ToggleZoom" => "HideAllWindows",
        "editor::SelectAllMatches" => "SelectAllOccurrences", "editor::OrganizeImports" => "OptimizeImports", "editor::Transpose" => "Tern.Transpose", "editor::ConvertToUpperCase" => "Tern.Uppercase", "editor::ConvertToLowerCase" => "Tern.Lowercase", "editor::SortLinesCaseInsensitive" => "Tern.SortLines",
        "pane::DeploySearch" | "workspace::NewSearch" => "FindInPath", "buffer_search::Deploy" => "Find", "buffer_search::DeployReplace" => "Replace",
        "editor::ToggleComments" => "CommentByLineComment", "editor::DuplicateLineDown" => "EditorDuplicate", "editor::DeleteLine" => "EditorDeleteLine",
        "editor::SelectLargerSyntaxNode" => "EditorSelectWord", "editor::SelectSmallerSyntaxNode" => "EditorUnSelectWord", "editor::SelectNext" => "SelectNextOccurrence",
        "editor::AddSelectionAbove" => "AddCursorAbove", "editor::AddSelectionBelow" => "AddCursorBelow",
        "editor::MoveLineUp" => "MoveLineUp", "editor::MoveLineDown" => "MoveLineDown", "editor::JoinLines" => "EditorJoinLines", "editor::Fold" => "CollapseRegion", "editor::UnfoldLines" => "ExpandRegion",
        "workspace::Save" => "SaveAll", "pane::CloseActiveItem" => "CloseContent", "pane::CloseInactiveItems" | "pane::CloseOtherItems" => "CloseAllEditorsButActive",
        "pane::ActivatePreviousItem" | "pane::ActivatePrevItem" => "PreviousTab", "pane::ActivateNextItem" => "NextTab", "pane::GoBack" => "Back", "pane::GoForward" => "Forward",
        "editor::GoToDefinition" | "editor::GoToDeclaration" => "GotoDeclaration", "editor::GoToImplementation" => "GotoImplementation", "editor::FindAllReferences" => "FindUsages", "editor::Rename" => "RenameElement",
        "editor::ShowSignatureHelp" => "ParameterInfo", "editor::Hover" => "QuickJavaDoc", "editor::ShowCompletions" => "CodeCompletion", "editor::Format" => "ReformatCode",
        "editor::GoToDiagnostic" => "GotoNextError", "editor::GoToPreviousDiagnostic" | "editor::GoToPrevDiagnostic" => "GotoPreviousError",
        "workspace::ToggleLeftDock" => "ActivateProjectToolWindow", "terminal_panel::ToggleFocus" | "terminal_panel::Toggle" | "workspace::ToggleBottomDock" => "ActivateTerminalToolWindow",
        "zed::OpenSettings" => "ShowSettings", "zed::OpenKeymap" | "zed::OpenKeymapEditor" => "Tern.Keymap", "projects::OpenRecent" => "Tern.SwitchProject", "workspace::Open" => "Tern.OpenFolder", "task::Spawn" => "Tern.Run",
        "editor::NewlineBelow" => "EditorStartNewLine", "editor::NewlineAbove" => "EditorStartNewLineBefore", "outline_panel::ToggleFocus" => "ActivateStructureToolWindow", "editor::Undo" => "EditUndo", "editor::Redo" => "EditRedo", "editor::Cut" => "EditCut", "editor::Copy" => "EditCopy", "editor::Paste" => "EditPaste", "editor::SelectAll" => "EditSelectAll",
        _ => return None,
    })
}

// ---------------------------------------------------------------- JetBrains (what the web-view app's import did)

/// The JetBrains keymaps Tern's sets already are (IntelliJ's macOS keymap and what both build on; "IntelliJ IDEA Classic", its
/// file's name): what a person changed is taken on top of the set.
const JB_BASES: [(&str, &str); 3] = [("Mac OS X 10.5+", "jetbrains"), ("$default", "jetbrains"), ("Mac OS X", "jetbrains-classic")];
fn jb_base(name: &str) -> Option<&'static str> { JB_BASES.iter().find(|b| b.0 == name).map(|b| b.1) }
/// A JetBrains action id → Tern's (mostly the same ids).
fn jb_action(id: &str) -> Option<&'static str> {
    const EDIT_MENU: [&str; 6] = ["EditUndo", "EditRedo", "EditCut", "EditCopy", "EditPaste", "EditSelectAll"];
    if let Some(a) = keymap::DEFAULTS.iter().find(|a| a.0 == id && !a.0.starts_with("Tern.") && !EDIT_MENU.contains(&a.0)) { return Some(a.0) }
    // (ShowIntentionActions, FileStructurePopup, ActivateProblemsViewToolWindow, GotoTypeDeclaration: Tern's own since 0.8.4, straight through above)
    Some(match id { "EditorCloneCaretAbove" => "AddCursorAbove", "EditorCloneCaretBelow" => "AddCursorBelow", "Run" => "Tern.Run", "ChooseRunConfiguration" => "Tern.Run",
        "$Undo" => "EditUndo", "$Redo" => "EditRedo", "$Cut" => "EditCut", "$Copy" => "EditCopy", "$Paste" => "EditPaste", "$SelectAll" => "EditSelectAll", "OpenFile" => "Tern.OpenFolder", "ActivateClaudeToolWindow" => "Tern.ToggleClaude", _ => return None })
}
/// "meta shift O" (JetBrains) → "meta+shift+o"
fn jb_key(ks: &str) -> Option<String> {
    let parts: Vec<&str> = ks.split_whitespace().collect();
    let mut mods = vec![]; let mut key = None;
    for p in parts { match p.to_lowercase().as_str() { "meta" => mods.push("meta"), "control" | "ctrl" => mods.push("ctrl"), "alt" => mods.push("alt"), "shift" => mods.push("shift"), _ => key = Some(p) } }
    let k = key_name(key?)?; mods.push(&k); Some(keymap::canon(&mods.join("+")))
}
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> { let i = tag.find(&format!(" {name}=\""))? + name.len() + 3; let j = tag[i..].find('"')?; Some(&tag[i..i + j]) }
fn unescape(s: &str) -> String { s.replace("&quot;", "\"").replace("&apos;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&") }
/// One keymap XML: (its parent, action id → its shortcuts). An action listed with no shortcut has none.
pub fn jb_parse(xml: &str) -> (Option<String>, Vec<(String, Vec<Option<String>>)>) {
    let head = xml.find("<keymap").map(|i| &xml[i..xml[i..].find('>').map(|j| i + j).unwrap_or(xml.len())]).unwrap_or("");
    let parent = attr(head, "parent").map(unescape);
    let mut out = vec![]; let mut rest = xml;
    while let Some(i) = rest.find("<action ") {
        let tail = &rest[i..]; let open_end = tail.find('>').unwrap_or(tail.len()); let open = &tail[..open_end];
        let (body, next) = if open.ends_with('/') { ("", &tail[open_end..]) } else { let e = tail.find("</action>").unwrap_or(tail.len()); (&tail[open_end..e], &tail[e..]) };
        if let Some(id) = attr(open, "id") {
            let mut keys = vec![];
            let mut b = body;
            while let Some(j) = b.find('<') { let t = &b[j..]; let e = t.find('>').unwrap_or(t.len()); let tag = &t[..e];
                if tag.starts_with("<keyboard-shortcut") { let first = attr(tag, "first-keystroke").and_then(jb_key); let second = attr(tag, "second-keystroke").map(jb_key);
                    keys.push(match (first, second) { (Some(f), None) => Some(f), (Some(f), Some(Some(s))) => Some(format!("{f} {s}")), _ => None }); }
                else if tag.starts_with("<keyboard-gesture-shortcut") { keys.push((attr(tag, "keystroke") == Some("shift") && attr(tag, "modifier") == Some("dblClick")).then(|| "shift shift".to_string())); }
                b = &t[e.min(t.len())..]; if b.is_empty() { break } }
            out.push((unescape(id), keys));
        }
        rest = next; if rest.is_empty() { break }
    }
    (parent, out)
}
/// A keymap chain, parent first (the person's own keymaps, then bundled ones up to IntelliJ's macOS keymap), resolved:
/// a child's action replaces its parent's keys, and a key a child gives an action is taken from the others.
pub fn jb_resolve(chain: &[String]) -> Imported {
    let mut eff: HashMap<&'static str, Vec<String>> = HashMap::new(); let mut r = Imported::default();
    for xml in chain {
        let (_, acts) = jb_parse(xml);
        let own: Vec<(&'static str, Vec<String>)> = acts.iter().filter_map(|(id, ks)| {
            let Some(t) = jb_action(id) else { if ks.iter().any(Option::is_some) && !r.skipped.iter().any(|s| s.starts_with(&format!("{id} ("))) { r.skipped.push(format!("{id} ({})", ks.iter().flatten().map(|k| keymap::label(k)).collect::<Vec<_>>().join(", "))); } return None };
            let good: Vec<String> = ks.iter().flatten().filter(|k| *k != "shift shift" || t == "SearchEverywhere").cloned().collect();
            Some((t, good))
        }).collect();
        let claimed: Vec<&String> = own.iter().flat_map(|(_, ks)| ks.iter()).collect();
        for (id, ks) in eff.iter_mut() { if !own.iter().any(|(o, _)| o == id) { ks.retain(|k| !claimed.contains(&k)); } }
        let mut merged: HashMap<&'static str, Vec<String>> = HashMap::new();
        for (id, ks) in own { let e = merged.entry(id).or_default(); for k in ks { if !e.contains(&k) { e.push(k); } } }
        for (id, ks) in merged { r.mapped += ks.len(); eff.insert(id, ks); }
    }
    r.overrides = eff.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    r
}
/// The product folder to import from: the one used last (with a keymap of its own or settings).
fn jb_product(home: &Path) -> Option<PathBuf> {
    let base = support(home).join("JetBrains");
    let mut dirs: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(&base).ok()?.flatten().map(|e| e.path()).filter(|p| p.join("options").is_dir() || p.join("keymaps").is_dir())
        .map(|p| (std::fs::metadata(p.join("options")).or_else(|_| std::fs::metadata(&p)).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), p)).collect();
    dirs.sort(); dirs.pop().map(|d| d.1)
}
/// The keymap in use of a JetBrains product folder: its name, the files it is made of up to a set of Tern's (its own first), and
/// that set.
struct Chain { name: String, files: Vec<String>, base: &'static str }
fn jb_chain(cfg: &Path, bundled: &dyn Fn(&str) -> Option<String>) -> Option<Chain> {
    let active = std::fs::read_to_string(cfg.join("options/mac/keymap.xml")).or_else(|_| std::fs::read_to_string(cfg.join("options/keymap.xml"))).ok()
        .and_then(|s| s.find("active_keymap").and_then(|i| attr(&s[i..], "name").map(unescape)));
    // no active keymap of their own, but one keymap file: that one
    let own: Vec<PathBuf> = std::fs::read_dir(cfg.join("keymaps")).map(|d| d.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "xml")).collect()).unwrap_or_default();
    let name = match active { Some(a) => a, None if own.len() == 1 => own[0].file_stem().unwrap_or_default().to_string_lossy().to_string(), None => "Mac OS X 10.5+".into() };
    let (mut files, mut n, mut base) = (vec![], name.clone(), "jetbrains");
    for _ in 0..8 {
        if let Some(b) = jb_base(&n) { base = b; break }
        // the person's own file has the keymap's name (spaces kept) or its name in the file
        let file = own.iter().find(|p| p.file_stem().is_some_and(|s| s.to_string_lossy() == n)).cloned()
            .or_else(|| own.iter().find(|p| std::fs::read_to_string(p).ok().is_some_and(|t| t.find("<keymap").and_then(|i| attr(&t[i..], "name").map(unescape)).as_deref() == Some(n.as_str()))).cloned());
        let Some(xml) = file.and_then(|f| std::fs::read_to_string(f).ok()).or_else(|| bundled(&n)) else { break };
        let (parent, _) = jb_parse(&xml); files.push(xml);
        match parent { Some(p) => n = p, None => break }
    }
    (!files.is_empty() || jb_base(&name).is_some()).then_some(Chain { name, files, base })
}
/// What the person changed in the active keymap of a JetBrains product folder (and in the ones it builds on), and the set it is
/// built on when that is not `preset`.
pub fn jetbrains_dir(cfg: &Path, preset: &str, bundled: &dyn Fn(&str) -> Option<String>) -> Result<Imported, String> {
    let product = cfg.file_name().unwrap_or_default().to_string_lossy().to_string();
    let Some(mut c) = jb_chain(cfg, bundled) else { return Err(format!("The keymap in use of {product} could not be read")) };
    let other = (c.base != preset).then_some(c.base);
    if c.files.is_empty() && other.is_none() { return Err(format!("{product} uses its standard keymap: {} already has its keys.", keymap::preset_name(preset))) }
    c.files.reverse();
    let mut r = jb_resolve(&c.files); r.preset = other; r.from = format!("{product} · {}", if c.name == "Mac OS X" { "Classic" } else { &c.name });
    Ok(r)
}
/// A keymap that comes with a JetBrains IDE (an IDE in /Applications; read from its jar, never changed).
fn bundled_keymap(name: &str) -> Option<String> {
    let apps: Vec<PathBuf> = std::fs::read_dir("/Applications").ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "app") && p.join("Contents/lib").is_dir() && p.join("Contents/bin/idea.properties").exists()).collect();
    for app in apps {
        let Ok(jars) = std::fs::read_dir(app.join("Contents/lib")) else { continue };
        for jar in jars.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "jar") && p.file_name().is_some_and(|n| { let n = n.to_string_lossy(); n.starts_with("app") || n.contains("platform.ide.impl") || n.starts_with("platform-") })) {
            let Ok(f) = std::fs::File::open(&jar) else { continue }; let Ok(mut z) = zip::ZipArchive::new(f) else { continue };
            if let Ok(mut e) = z.by_name(&format!("keymaps/{name}.xml")) { let mut s = String::new(); if std::io::Read::read_to_string(&mut e, &mut s).is_ok() { return Some(s) } }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tmp(name: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("tern-keyimport-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); d }
    fn keys(r: &Imported, id: &str) -> Vec<String> { r.overrides.get(id).cloned().unwrap_or_default() }

    #[test]
    fn vs_code_keybindings_with_comments_become_your_changes() {
        let cur = keymap::build_for("vscode", &HashMap::new());
        let text = r#"// Place your key bindings in this file
[
  { "key": "cmd+e", "command": "workbench.action.quickOpen" }, // my old habit
  /* a chord */ { "key": "cmd+k cmd+d", "command": "editor.action.revealDefinition", "when": "editorTextFocus" },
  { "key": "f12", "command": "-editor.action.revealDefinition" },
  { "key": "cmd+u", "command": "gitlens.showQuickCommitFileDetails" },
  { "key": "cmd+d", "command": "editor.action.copyLinesDownAction" },
]"#;
        let r = vscode(text, &cur).unwrap();
        assert_eq!(keys(&r, "GotoFile"), vec!["meta+p", "meta+e"], "added to VS Code's own");
        assert_eq!(keys(&r, "GotoDeclaration"), vec!["ctrl+alt+b", "meta+k meta+d"], "F12 removed, the chord added");
        assert_eq!(keys(&r, "EditorDuplicate"), vec!["alt+shift+down", "meta+d"]);
        assert!(keys(&r, "SelectNextOccurrence").is_empty(), "⌘D moved to Duplicate");
        assert!(r.skipped.iter().any(|s| s.starts_with("gitlens.showQuickCommitFileDetails")), "{:?}", r.skipped);
        assert_eq!(r.mapped, 3);
        let m = keymap::build_for("vscode", &r.overrides);
        assert!(m.iter().find(|a| a.id == "SelectNextOccurrence").unwrap().keys.is_empty());
    }
    #[test]
    fn jetbrains_keymaps_resolve_child_first_as_the_web_app_did() {
        let d = tmp("jb"); let p = d.join("Library/Application Support/JetBrains/PhpStorm2026.1");
        std::fs::create_dir_all(p.join("keymaps")).unwrap(); std::fs::create_dir_all(p.join("options/mac")).unwrap();
        std::fs::write(p.join("options/mac/keymap.xml"), r#"<application><component name="KeymapManager"><active_keymap name="Mine" /></component></application>"#).unwrap();
        std::fs::write(p.join("keymaps/Mine.xml"), r#"<keymap version="1" name="Mine" parent="Classic copy">
  <action id="SelectNextOccurrence"><keyboard-shortcut first-keystroke="meta J" /></action>
  <action id="GotoFile"><keyboard-shortcut first-keystroke="meta shift N" /><keyboard-shortcut first-keystroke="control K" second-keystroke="control F" /></action>
  <action id="CheckinProject"><keyboard-shortcut first-keystroke="meta K" /></action>
  <action id="ReformatCode" />
</keymap>"#).unwrap();
        // its parent: another keymap of theirs, built on a bundled one Tern reads from the IDE
        std::fs::write(p.join("keymaps/Classic copy.xml"), r#"<keymap version="1" name="Classic copy" parent="Theirs"><action id="FindInPath"><keyboard-shortcut first-keystroke="control shift F" /></action><action id="SearchEverywhere"><keyboard-gesture-shortcut keystroke="shift" modifier="dblClick" /></action></keymap>"#).unwrap();
        let bundled = |n: &str| (n == "Theirs").then(|| r#"<keymap version="1" name="Theirs" parent="$default"><action id="GotoFile"><keyboard-shortcut first-keystroke="meta shift O" /></action><action id="Back"><keyboard-shortcut first-keystroke="meta OPEN_BRACKET" /></action></keymap>"#.to_string());
        assert_eq!(detect(&d).iter().find(|f| f.preset == "jetbrains").map(|f| f.installed), Some(true));
        let r = jetbrains_dir(&p, "jetbrains", &bundled).unwrap(); assert_eq!(r.preset, None);
        assert_eq!(keys(&r, "SelectNextOccurrence"), vec!["meta+j"]);
        assert_eq!(keys(&r, "GotoFile"), vec!["meta+shift+n", "ctrl+k ctrl+f"], "the child replaces the parent's keys; chords come along");
        assert_eq!(keys(&r, "FindInPath"), vec!["ctrl+shift+f"]);
        assert_eq!(keys(&r, "Back"), vec!["meta+["]);
        assert!(r.overrides.get("ReformatCode").is_some_and(|k| k.is_empty()), "an action listed with no key has none");
        assert_eq!(keys(&r, "SearchEverywhere"), vec!["shift shift"]);
        assert!(r.skipped.iter().any(|s| s.starts_with("CheckinProject")), "{:?}", r.skipped);
        assert!(r.from.contains("PhpStorm2026.1") && r.from.contains("Mine"));
        // the standard keymap: nothing to import
        std::fs::write(p.join("options/mac/keymap.xml"), r#"<application><component name="KeymapManager"><active_keymap name="Mac OS X 10.5+" /></component></application>"#).unwrap();
        assert!(jetbrains_dir(&p, "jetbrains", &bundled).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
    /// (0.18.2) A keymap built on Classic: that set, and on top of it only what the person changed.
    #[test]
    fn a_jetbrains_keymap_built_on_classic_brings_the_classic_set() {
        let d = tmp("jbc"); let p = d.join("Library/Application Support/JetBrains/PyCharm2026.1"); std::fs::create_dir_all(p.join("keymaps")).unwrap(); std::fs::create_dir_all(p.join("options/mac")).unwrap();
        let active = |n: &str| std::fs::write(p.join("options/mac/keymap.xml"), format!(r#"<application><component name="KeymapManager"><active_keymap name="{n}" /></component></application>"#)).unwrap();
        active("My keys"); std::fs::write(p.join("keymaps/My keys.xml"), r#"<keymap version="1" name="My keys" parent="Mac OS X"><action id="GotoLine"><keyboard-shortcut first-keystroke="meta L" /></action><action id="Generate"><keyboard-shortcut first-keystroke="meta alt G" /></action></keymap>"#).unwrap();
        let here = |d: &Path| detect(d).into_iter().filter(|f| f.installed).map(|f| f.preset).collect::<Vec<_>>();
        assert_eq!(here(&d), ["jetbrains-classic"], "the one of the two sets that is theirs");
        let r = jetbrains_dir(&p, "jetbrains", &|n| panic!("{n}: no file of the editor itself is needed")).unwrap();
        assert_eq!((r.preset, r.mapped, r.overrides.len()), (Some("jetbrains-classic"), 2, 2)); assert_eq!(keys(&r, "GotoLine"), ["meta+l"]);
        let m = keymap::build_for("jetbrains-classic", &r.overrides); let of = |id: &str| m.iter().find(|a| a.id == id).unwrap().keys.clone();
        assert_eq!((of("GotoClass"), of("Generate"), of("GotoFile"), of("EditorDeleteLine")), (vec!["meta+n".into()], vec!["meta+alt+g".into()], vec!["meta+shift+n".into()], vec!["meta+y".into()]));
        assert_eq!(jetbrains_dir(&p, "jetbrains-classic", &|_| None).unwrap().preset, None);
        // Classic as it is: only the set changes; and back
        active("Mac OS X"); let r = jetbrains_dir(&p, "jetbrains", &|_| None).unwrap(); assert_eq!((r.preset, r.overrides.len()), (Some("jetbrains-classic"), 0)); assert!(jetbrains_dir(&p, "jetbrains-classic", &|_| None).is_err());
        active("Mac OS X 10.5+"); assert_eq!(here(&d), ["jetbrains"]); assert_eq!(jetbrains_dir(&p, "jetbrains-classic", &|_| None).unwrap().preset, Some("jetbrains"));
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn sublime_and_zed_keymaps_become_your_changes() {
        let cur = keymap::build_for("sublime", &HashMap::new());
        let s = r#"[ // mine
  { "keys": ["super+shift+o"], "command": "show_overlay", "args": {"overlay": "goto", "show_files": true} },
  { "keys": ["super+k", "super+l"], "command": "lsp_format_document" },
  { "keys": ["super+alt+j"], "command": "my_plugin_thing" },
]"#;
        let r = sublime(s, &cur).unwrap();
        assert_eq!(keys(&r, "GotoFile"), vec!["meta+p", "meta+t", "meta+shift+o"]);
        assert_eq!(keys(&r, "ReformatCode"), vec!["meta+alt+l", "meta+k meta+l"]);
        assert!(r.skipped.iter().any(|x| x.starts_with("my_plugin_thing")));
        let cur = keymap::build_for("zed", &HashMap::new());
        let z = r#"[ { "context": "Editor", "bindings": { "cmd-e": "file_finder::Toggle", "f12": null, "cmd-k cmd-r": ["pane::CloseActiveItem", {"close_pinned": false}], "cmd-y": "vim::Something" } } ]"#;
        let r = zed(z, &cur).unwrap();
        assert_eq!(keys(&r, "GotoFile"), vec!["meta+p", "meta+e"]);
        assert_eq!(keys(&r, "GotoDeclaration"), vec!["ctrl+alt+b"], "null removes F12");
        assert_eq!(keys(&r, "CloseContent"), vec!["meta+w", "meta+k meta+r"]);
        assert!(r.skipped.iter().any(|x| x.starts_with("vim::Something")));
    }
    #[test]
    fn language_actions_of_other_editors_map_to_terns_own() {
        assert_eq!(vscode_action("editor.action.quickFix"), Some("ShowIntentionActions"));
        assert_eq!(vscode_action("workbench.action.gotoSymbol"), Some("FileStructurePopup"));
        assert_eq!(vscode_action("workbench.action.showAllSymbols"), Some("GotoSymbol"));
        assert_eq!(vscode_action("workbench.actions.view.problems"), Some("ActivateProblemsViewToolWindow"));
        assert_eq!(zed_action("outline::Toggle"), Some("FileStructurePopup"));
        assert_eq!(zed_action("project_symbols::Toggle"), Some("GotoSymbol"));
        assert_eq!(zed_action("editor::ToggleCodeActions"), Some("ShowIntentionActions"));
        assert_eq!(zed_action("diagnostics::Deploy"), Some("ActivateProblemsViewToolWindow"));
        for id in ["ShowIntentionActions", "FileStructurePopup", "ActivateProblemsViewToolWindow", "GotoTypeDeclaration", "CallHierarchy", "TypeHierarchy"] { assert_eq!(jb_action(id), Some(id), "JetBrains {id} straight through"); }
        assert_eq!(vscode_action("editor.showCallHierarchy"), Some("CallHierarchy"));
        // (0.9.1) the editor actions come along from each editor
        assert_eq!(vscode_action("workbench.action.reopenClosedEditor"), Some("ReopenClosedTab")); assert_eq!(vscode_action("editor.action.blockComment"), Some("CommentByBlockComment"));
        assert_eq!(vscode_action("workbench.action.quickOpenPreviousRecentlyUsedEditorInGroup"), Some("Switcher")); assert_eq!(zed_action("tab_switcher::Toggle"), Some("Switcher"));
        assert_eq!(sublime_action("toggle_comment", &serde_json::json!({"block": true})), Some("CommentByBlockComment")); assert_eq!(sublime_action("find_all_under", &serde_json::json!({})), Some("SelectAllOccurrences"));
        for id in ["ReopenClosedTab", "Switcher", "RecentLocations", "SplitVertically", "GotoTest", "ToggleBookmark", "HideAllWindows", "OptimizeImports", "QuickImplementations"] { assert_eq!(jb_action(id), Some(id), "JetBrains {id} straight through"); }
        let goto = |t: &str| sublime_action("show_overlay", &serde_json::json!({"overlay": "goto", "text": t}));
        assert_eq!(goto("@"), Some("FileStructurePopup")); assert_eq!(goto("#"), Some("GotoSymbol")); assert_eq!(goto(":"), Some("GotoLine")); assert_eq!(goto(""), Some("GotoFile"));
        // through a whole file too
        let r = vscode(r#"[{"key": "cmd+shift+o", "command": "workbench.action.gotoSymbol"}, {"key": "cmd+.", "command": "editor.action.quickFix"}]"#, &keymap::build_for("classic", &HashMap::new())).unwrap();
        assert!(keys(&r, "FileStructurePopup").contains(&"meta+shift+o".to_string()) && keys(&r, "ShowIntentionActions").contains(&"meta+.".to_string()), "{:?}", r.overrides);
    }
    #[test]
    fn installed_editors_are_found_in_their_folders() {
        let d = tmp("detect");
        assert!(detect(&d).iter().all(|f| !f.installed && f.own.is_none()));
        std::fs::create_dir_all(d.join("Library/Application Support/Code/User")).unwrap();
        std::fs::write(d.join("Library/Application Support/Code/User/keybindings.json"), "[]").unwrap();
        std::fs::create_dir_all(d.join(".config/zed")).unwrap();
        let f = detect(&d);
        assert!(f[0].installed && f[0].own.is_some()); assert!(f[4].installed && f[4].own.is_none()); assert!(!f[3].installed);
        assert!(import("zed", &d, &[]).is_err(), "no file of their own: nothing to import");
        let r = import("vscode", &d, &keymap::build_for("vscode", &HashMap::new())).unwrap();
        assert!(r.overrides.is_empty()); assert_eq!(r.from, "VS Code");
        assert_eq!(strip_jsonc(r#"{"a": "x // not a comment", /* c */ "b": [1,2,],}"#), r#"{"a": "x // not a comment",  "b": [1,2]}"#);
        let _ = std::fs::remove_dir_all(&d);
    }
}
