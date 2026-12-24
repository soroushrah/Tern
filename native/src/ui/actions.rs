//! Every keymap action (actions.ts runAction): editor commands (comment, duplicate, delete/move/join lines, extend /
//! shrink selection, next occurrence, fold, go to line, find/replace, errors), language-server commands (declaration,
//! implementation, usages, rename, parameter info, completion), and the IDE's own (search, tabs, panels, Claude…).
use crate::core::keymap;
use crate::ui::shell::{Center, Workspace};
use gpui_component::input::{EditorState, RopeExt};
use gpui_kit::{App, Context, Entity, KeyBinding, Window};
use serde_json::json;

#[derive(Clone, PartialEq, Debug, gpui_kit::Action)]
#[action(namespace = tern, no_json)]
pub struct RunAction { pub id: String }
// Tests: how often Reformat Code looked for, set up or ran a formatter on this device (never for a project of another
// machine: there it runs on that machine).
#[cfg(test)] thread_local! { pub static LOCAL_FORMATS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

/// The Edit menu's command for an id of Find Action's list.
fn edit_action(id: &str) -> Option<Box<dyn gpui_kit::Action>> { match id { "EditCopy" => Some(Box::new(gpui_component::input::Copy)), "EditCut" => Some(Box::new(gpui_component::input::Cut)), "EditPaste" => Some(Box::new(gpui_component::input::Paste)), "EditUndo" => Some(Box::new(gpui_component::input::Undo)), "EditRedo" => Some(Box::new(gpui_component::input::Redo)), "EditSelectAll" => Some(Box::new(gpui_component::input::SelectAll)), _ => None } }
pub const EDITOR_IDS: [&str; 31] = ["QuickJavaDoc", "Find", "Replace", "GotoLine", "CommentByLineComment", "EditorDuplicate", "EditorDeleteLine", "EditorSelectWord", "EditorUnSelectWord", "SelectNextOccurrence", "AddCursorAbove", "AddCursorBelow", "MoveLineUp", "MoveLineDown", "MoveStatementUp", "MoveStatementDown",
    "GotoDeclaration", "GotoImplementation", "FindUsages", "RenameElement", "ParameterInfo", "CodeCompletion", "GotoNextError", "GotoPreviousError", "EditorJoinLines", "CollapseRegion", "ExpandRegion",
    "FileStructurePopup", "ShowIntentionActions", "GotoTypeDeclaration", "CallHierarchy"];

/// Bind the keymap: editor commands inside the code editor; the rest everywhere (and inside the editor too, so its
/// own keys never hide one of yours).
/// Editor shortcuts that also act in the file tree (on the selected files).
pub const TREE_IDS: [&str; 3] = ["EditorDuplicate", "EditorDeleteLine", "RenameElement"];
pub fn bind(cx: &mut App, map: &[keymap::Action]) {
    let mut b = vec![]; let mut shortcuts = vec![];
    for a in map { for k in &a.keys { let Some(ks) = keymap::to_gpui(k) else { continue }; let ks: &'static str = Box::leak(ks.into_boxed_str());
        if a.id != "ActivateTerminalToolWindow" && !keymap::is_chord(k) { shortcuts.push(ks); }
        let editor = EDITOR_IDS.contains(&a.id) || crate::ui::editx::EDITOR_IDS.contains(&a.id);
        b.push(KeyBinding::new(ks, RunAction { id: a.id.to_string() }, Some("Input && mode == editor")));
        if !editor { b.push(KeyBinding::new(ks, RunAction { id: a.id.to_string() }, None)); }
        // the file tree: Duplicate, Delete and Rename act on the selected files
        if TREE_IDS.contains(&a.id) { b.push(KeyBinding::new(ks, RunAction { id: a.id.to_string() }, Some("FileTree"))); }
    } }
    cx.bind_keys(b);
    crate::ui::termsurface::bind_keys(cx, &shortcuts);
}

/// Shortcuts changed in Settings: keys no longer used do nothing, the new ones work at once (no restart).
pub fn rebind(cx: &mut App, old: &[keymap::Action], new: &[keymap::Action]) {
    let now: std::collections::HashSet<&String> = new.iter().flat_map(|a| a.keys.iter()).collect();
    let mut b = vec![];
    for a in old { for k in &a.keys { if now.contains(k) { continue } let Some(ks) = keymap::to_gpui(k) else { continue }; let ks: &'static str = Box::leak(ks.into_boxed_str());
        b.push(KeyBinding::new(ks, gpui_kit::NoAction, Some("Input && mode == editor")));
        if !EDITOR_IDS.contains(&a.id) && !crate::ui::editx::EDITOR_IDS.contains(&a.id) { b.push(KeyBinding::new(ks, gpui_kit::NoAction, None)); }
        if TREE_IDS.contains(&a.id) { b.push(KeyBinding::new(ks, gpui_kit::NoAction, Some("FileTree"))); }
    } }
    cx.bind_keys(b);
    bind(cx, new);
}

fn comment_prefix(path: &str) -> (&'static str, &'static str) {
    match crate::core::fsx::kind_of(path) { "py" | "sh" | "yml" | "toml" | "env" | "props" => ("# ", ""), "sql" => ("-- ", ""), "html" | "xml" | "blade" | "vue" | "md" => ("<!-- ", " -->"), "css" => ("/* ", " */"),
        // (0.8.4) the languages highlighted since
        _ => match crate::core::fsx::language_of(path).0 { "ruby" | "elixir" | "make" | "cmake" | "bash" | "python" | "yaml" | "toml" | "graphql" => ("# ", ""), "lua" | "sql" => ("-- ", ""), "svelte" | "erb" | "html" => ("<!-- ", " -->"), "css" => ("/* ", " */"), _ => ("// ", "") } }
}

impl Workspace {
    fn active_editor(&self) -> Option<(String, Entity<EditorState>)> { let p = self.project()?.active.clone()?; if self.editors.views.contains_key(&p) { return None } Some((p.clone(), self.editors.docs.get(&p)?.state.clone())) }

    pub fn run_keymap_action(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        // the key types its character here, or a web page shows and the key is the browser's (ui/keys.rs)
        if self.keys_intercepted(id, window, cx) { return }
        // (0.12.0) windows: Move Tab to New Window, Move to Main Window, Merge All Windows, Reset Layout (ui/wins.rs)
        if self.wins_command(id, window, cx) { return }
        // (0.12.0) in a window of its own: ⌘W closes its tab; ⌘F in a chat window finds in that chat
        if let Some(pc) = self.wins.cur_piece().cloned() {
            if id == "CloseContent" {
                // a Web or Databases panel: its page or tab, as ⌘W does in the main window; any other tab: itself
                if pc.kind == "view" && pc.id == "web" { if let Some(t) = self.web_shown() { self.web_close(&t, cx); return } }
                if pc.kind == "view" && pc.id == "database" { if let Some(t) = self.db_shown() { self.db_close_tab(&t, true, cx); return } }
                self.ctx_leave(false); self.piece_close(&pc, cx); cx.notify(); return
            }
            if id == "Find" && pc.kind == "session" { self.open_find(&pc.id, window, cx); return }
            // ⌘⇧] / ⌘⇧[ switch the window's own tabs (as in a Chrome window)
            if id == "NextTab" || id == "PreviousTab" { let wid = self.wins.cur_id(); self.ctx_leave(false); if let Some(w) = self.wins.get_mut(wid) { let n = w.pieces.len(); if n > 1 { w.active = if id == "NextTab" { (w.active + 1) % n } else { (w.active + n - 1) % n }; } } self.wins_changed(cx); cx.notify(); return }
        }
        // ⌘F in the web view finds in the page
        if id == "Find" && self.center == Center::Web && self.web_shown().is_some() { self.web_open_find(window, cx); return }
        // ⌘F in the Claude chat (or with no file open) searches the conversation
        if id == "Find" && self.center != Center::Editor || id == "Find" && self.active_editor().is_none() { if let Some(s) = self.project().and_then(|p| p.active_session.clone()) { self.open_find(&s, window, cx); } return }
        // in the file tree: Duplicate, Delete and Rename act on the selected files
        if self.tree_focus.is_focused(window) && self.files.edit.is_none() {
            match id {
                "EditorDuplicate" => { self.files_duplicate(cx); return }
                "EditorDeleteLine" => { let t = self.files_targets(); self.files_delete(t, false, cx); return }
                "RenameElement" => { if let [one] = self.files.sel.as_slice() { let p = one.clone(); self.files_start_rename(&p, window, cx); } return }
                _ => {}
            }
        }
        // the Edit menu's commands from Find Action: to whatever had the keyboard before it opened (the file, the message
        // box, any text box), never to the file by default
        if let Some(a) = edit_action(id) {
            match self.focus_before.take() { Some(f) => { window.focus(&f, cx); window.dispatch_action(a, cx); } None => self.flash("Nothing to act on: tap in a file or a text box first", cx) }
            return
        }
        // (0.14.0) Basic Completion in a database console
        if id == "CodeCompletion" && self.center == Center::Database { self.db_complete_now(window, cx); return }
        if EDITOR_IDS.contains(&id) || crate::ui::editx::EDITOR_IDS.contains(&id) { if self.center == Center::Editor { if let Some((path, st)) = self.active_editor() { if self.md_cmd_in_preview(id, &path, &st, window, cx) { return } self.editor_cmd(id, &path, &st, window, cx); } } return }
        // the web view: ⌘W closes the page's tab
        if id == "CloseContent" && self.center == Center::Web { if let Some(t) = self.web_shown() { self.web_close(&t, cx); return } }
        let p = self.project().cloned();
        match id {
            "SearchEverywhere" => self.open_overlay("search", window, cx), "GotoFile" => self.open_overlay("files", window, cx), "GotoClass" => self.open_overlay("classes", window, cx),
            "RecentFiles" => self.open_overlay("recent", window, cx),
            "GotoAction" => self.open_overlay("actions", window, cx), "GotoSymbol" => self.open_overlay("symbols", window, cx),
            // Find / Replace in Files (⌘⇧F / ⌘⇧R): the selected text to find, in the tree's folder when it has the keyboard
            "FindInPath" | "ReplaceInPath" => { let scope = if self.tree_focus.is_focused(window) { self.project().and_then(|p| p.sel_dir.clone()) } else { None }; let sel = self.active_editor().map(|(_, st)| st.read(cx).selected_value().to_string()).filter(|s| !s.is_empty() && s.len() < 80 && !s.contains('\n'));
                self.open_overlay("text", window, cx); if let Some(o) = self.overlay.as_mut() { o.scope = scope; o.sr.replacing = id == "ReplaceInPath"; } if let (Some(s), Some(i)) = (sel, self.overlay.as_ref().and_then(|o| o.input.clone())) { i.update(cx, |st, cx| { st.set_value(s, window, cx); st.select_all(window, cx); }); } self.search_query(cx); }
            "SaveAll" => self.save_active(cx),
            "CloseContent" => { if let Some(a) = p.as_ref().and_then(|p| p.active.clone()) { self.close_tab(&a, cx); } }
            // (⌥-click on a tab's ✕ as well): by a tap from Find Action
            "CloseAllEditorsButActive" => { if let Some(a) = p.as_ref().and_then(|p| p.active.clone()) { self.close_other_tabs(&a, cx); } }
            "Tern.CloseAllTerminals" | "Tern.CloseOtherTerminals" => self.term_close_command(id == "Tern.CloseOtherTerminals", cx),
            "PreviousTab" | "NextTab" => self.cycle_tab(id == "NextTab", window, cx),
            "Tern.ProjectSettings" => { if let Some(pid) = self.project().map(|p| p.id.clone()) { self.open_proj_dlg(&pid, cx); } }
            "Tern.ProjectNetwork" => { if let Some(pid) = self.project().map(|p| p.id.clone()) { self.open_net_dlg(&pid, cx); } }
            "Tern.ProjectAccount" => { if let Some(pid) = self.project().map(|p| p.id.clone()) { self.open_acct_dlg(&pid, cx); } }
            "SelectOpenedFileInProjectView" => { self.show_tree(); self.tree_reveal(true); }
            "Tern.PreviousProject" | "Tern.NextProject" => self.cycle_project(id == "Tern.NextProject", window, cx),
            "Back" | "Forward" => self.nav_back(if id == "Back" { -1 } else { 1 }, window, cx),
            "ActivateProjectToolWindow" => self.toggle_tree(cx),
            "Tern.Agents" => self.toggle_view(Center::Agents, cx),
            "Synchronize" => { self.fs_resync(cx); self.flash("Reloaded from disk", cx); }
            "Tern.Inbox" => { self.agents.page = crate::ui::agents::Page::Inbox(None); self.open_agents(cx); }
            "ActivateTerminalToolWindow" => { if self.proj_terms().next().is_none() { self.open_term(cx); } else { self.show_term = !self.show_term; } }
            "Tern.ToggleClaude" => {
                let sid = p.as_ref().and_then(|p| p.active_session.clone());
                let in_claude = sid.as_ref().and_then(|s| self.panes_ui.get(s)).is_some_and(|u| gpui_kit::Focusable::focus_handle(u.input.read(cx), cx).is_focused(window));
                if !self.show_claude { self.show_claude = true; if let Some(s) = sid { self.focus_box(&s, window, cx); } }
                else if !in_claude { if let Some(s) = sid { self.focus_box(&s, window, cx); } }
                else { self.show_claude = false; if let Some((_, st)) = self.active_editor() { st.update(cx, |s, cx| s.focus(window, cx)); } }
            }
            "Tern.SendToClaude" => { if let Some(r) = self.selection_ref(cx) { self.ask_claude(r, window, cx); } }
            "Tern.AgentMode" => {
                // (0.17.1) the second time brings the tree back only if it was on
                let on = self.center == Center::Editor && !self.saved.show_tree && self.show_claude && self.saved.layout.claude_max;
                if on { self.saved.show_tree = self.editx.agent_tree.take().unwrap_or(true); } else { self.editx.agent_tree = Some(self.saved.show_tree && self.center == Center::Editor); self.saved.show_tree = false; }
                self.center = Center::Editor; self.show_claude = true; self.saved.layout.claude_max = !on; self.persist();
            }
            "Tern.NewWorktreeSession" => { self.new_worktree_session(cx); self.show_claude = true; }
            // (0.11.1) File → New File…: in the folder chosen in the file tree, else the project's own folder
            "Tern.NewFile" => { if let Some(p) = self.project() { let d = p.sel_dir.clone().unwrap_or(p.root.clone()); self.show_tree(); self.files_start_new(&d, false, window, cx); } }
            "Tern.Run" => self.open_overlay("run", window, cx), "Tern.NewSession" => { self.new_session_ui(cx); } "Tern.SwitchProject" => self.open_overlay("switcher", window, cx),
            "Tern.ReviewChanges" => { self.review = None; self.toggle_view(Center::Review, cx); }
            "ReformatCode" => self.reformat(window, cx),
            "ShowSettings" => self.open_overlay("settings", window, cx),
            "ActivateProblemsViewToolWindow" => self.open_overlay("problems", window, cx),
            "Tern.Keymap" => self.open_keymap_settings(window, cx),
            "Tern.ToggleTheme" => { self.saved.settings.theme = if self.light() { "dark".into() } else { "light".into() }; self.retheme = true; self.persist(); }
            // (0.11.1) the whole window bigger or smaller (Settings → Interface size), as View → Zoom in browsers
            "Tern.Minimize" => self.wins_minimize(window),
            "Tern.ZoomIn" | "Tern.ZoomOut" | "Tern.ZoomReset" => {
                const STEPS: [f32; 8] = [0.8, 0.9, 0.95, 1.0, 1.1, 1.25, 1.4, 1.6];
                let z = self.saved.settings.ui_zoom;
                let i = STEPS.iter().position(|s| (s - z).abs() < 0.01).unwrap_or(4);
                self.saved.settings.ui_zoom = match id { "Tern.ZoomIn" => STEPS[(i + 1).min(STEPS.len() - 1)], "Tern.ZoomOut" => STEPS[i.saturating_sub(1)], _ => 1.1 };
                self.retheme = true; self.persist(); self.flash(&format!("Interface size {}%", (self.saved.settings.ui_zoom / 1.1 * 100.0).round()), cx);
            }
            "Tern.OpenFolder" => self.open_folder(window, cx),
            // (0.8.5) packages and runtimes (ui/pkgui.rs)
            "Tern.InstallDependencies" => self.pkg_install_all(cx),
            "Tern.AddPackage" => self.pkg_dialog_open(false, window, cx), "Tern.RemovePackage" => self.pkg_dialog_open(true, window, cx),
            "Tern.OutdatedPackages" => self.pkg_outdated(cx),
            "Tern.DownloadToMac" => { let v = self.download_targets(); self.download_here(v, cx); }
            "Tern.DownloadTo" => { let v = self.download_targets(); self.download_to(v, cx); }
            "Tern.Runtimes" => { self.open_overlay("settings", window, cx); if let Some(o) = self.overlay.as_mut() { o.tab = "runtimes".into(); } }
            // (0.9.1, ui/debugui.rs) Start / Continue, steps, Stop, Restart, Toggle Breakpoint, Evaluate, the Debug panel
            id if crate::ui::debugui::is_debug_action(id) => { self.debug_action(id, window, cx); }
            // (0.9.1, ui/gitgutter.rs) next / previous change, Annotate, Local History, Insert Live Template, Surround With
            id if crate::ui::gitgutter::ACTIONS.contains(&id) => { self.gx_action(id, window, cx); }
            // (0.9.1, ui/editx.rs) closed tabs, the tab switcher, Recent Locations, the split editor, zen, Go to Test, bookmarks
            _ => { self.editx_action(id, window, cx); }
        }
        cx.notify();
    }
/// (0.9.3) Next / Previous Tab (⌘⇧] / ⌘⇧[) in the tabs of where you are: the terminal's
    /// or Claude's when it has the keyboard, else the middle's (Databases, Web, or the files).
    fn cycle_tab(&mut self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
        let step = |ids: &[String], cur: Option<&String>| -> Option<String> {
            if ids.len() < 2 { return None }
            let n = ids.len() as isize; let i = cur.and_then(|c| ids.iter().position(|x| x == c)).unwrap_or(0) as isize;
            Some(ids[(((i + if next { 1 } else { -1 }) % n + n) % n) as usize].clone())
        };
        let Some(p) = self.project().cloned() else { return };
        // the terminal has the keyboard: its tabs
        if self.show_term && self.proj_terms().any(|t| t.surf.focus.is_focused(window)) {
            let ids: Vec<String> = self.proj_terms().map(|t| t.id.clone()).collect();
            if let Some(j) = step(&ids, self.active_term_id().as_ref()) { self.pick_term(&j, cx); if let Some(t) = self.terms.iter().find(|t| t.id == j) { let f = t.surf.focus.clone(); window.focus(&f, cx); } }
            return
        }
        // Claude's message box has the keyboard: the sessions
        if p.sessions.iter().any(|x| self.panes_ui.get(&x.id).is_some_and(|u| gpui_kit::Focusable::focus_handle(u.input.read(cx), cx).is_focused(window))) {
            let ids: Vec<String> = p.sessions.iter().map(|x| x.id.clone()).collect();
            if let Some(j) = step(&ids, p.active_session.as_ref()) { self.set_session(&j, cx); self.focus_box(&j, window, cx); }
            return
        }
        match self.center {
            Center::Database => { let ids: Vec<String> = self.db_visible().iter().map(|t| t.id.clone()).collect(); if let Some(j) = step(&ids, self.db_shown().as_ref()) { self.db.active = Some(j); cx.notify(); } }
            Center::Web => { let ids: Vec<String> = self.web_visible().iter().map(|t| t.id.clone()).collect(); if let Some(j) = step(&ids, self.web_shown().as_ref()) { self.web.active = Some(j); self.web.url_force = true; cx.notify(); } }
            _ => { let ids: Vec<String> = p.tabs.iter().map(|t| t.path.clone()).collect(); if let Some(f) = step(&ids, p.active.as_ref()) { self.open_file(&f, window, cx); } }
        }
    }
    /// (0.9.3) Next / Previous Project (⌃⌘→ / ⌃⌘←): the project tabs at the top, in their order, round.
    fn cycle_project(&mut self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
        // (0.13.0) the projects of this window
        let ids: Vec<String> = self.win_projects();
        if ids.len() < 2 { return }
        let n = ids.len() as isize; let i = self.saved.active_id.as_ref().and_then(|a| ids.iter().position(|x| x == a)).unwrap_or(0) as isize;
        let j = ids[(((i + if next { 1 } else { -1 }) % n + n) % n) as usize].clone();
        self.switch_project(&j); cx.notify();
        // the keyboard goes to that project (the next key steps on): its open file, else its file tree, else Claude's box
        if let Some((_, st)) = self.active_editor() { st.update(cx, |s, cx| s.focus(window, cx)); }
        else if self.saved.show_tree { let f = self.tree_focus.clone(); window.focus(&f, cx); }
        else if let Some(sid) = self.project().and_then(|p| p.active_session.clone()).filter(|s| self.show_claude && self.panes_ui.contains_key(s)) { self.focus_box(&sid, window, cx); }
        // (0.17.1) none of them shown: the window itself (what had it is gone, and the next key was lost)
        else if let Some(f) = self.wins.root_focus.clone() { window.focus(&f, cx); }
    }
    fn focus_box(&mut self, sid: &str, window: &mut Window, cx: &mut Context<Self>) { if let Some(u) = self.panes_ui.get(sid) { let i = u.input.clone(); i.update(cx, |s, cx| s.focus(window, cx)); } }
    /// `@file#Lx-y` plus the code itself for short selections (selectionRef).
    pub fn selection_ref(&self, cx: &App) -> Option<String> {
        let (path, st) = self.active_editor()?; let root = self.project()?.root.clone();
        let s = st.read(cx); let r = s.selected_range(); let text = s.text();
        let rel = path.strip_prefix(&format!("{root}/")).unwrap_or(&path).to_string();
        if r.is_empty() { return Some(format!("@{rel} ")) }
        let (l1, l2) = (text.offset_to_position(r.start).line + 1, text.offset_to_position(r.end).line + 1);
        let code = s.selected_value().to_string();
        Some(format!("@{rel}#L{l1}{}{}", if l2 > l1 { format!("-{l2}") } else { String::new() }, if l2 - l1 < 60 { format!("\n```\n{code}\n```\n") } else { " ".into() }))
    }
    /// Put text into the focused Claude pane's box (askClaude).
    /// (0.11.1) Help → Ask Claude about Tern…: the Claude panel, its box ready with the question's start (Claude reads
    /// Tern's manual with tern_help).
    pub fn help_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_claude = true;
        if self.project().and_then(|p| p.active_session.clone()).is_none() { self.new_session(cx); }
        if let Some(sid) = self.project().and_then(|p| p.active_session.clone()) { self.set_draft(&sid, "In Tern, how do I ".into(), cx); } let _ = window;
        cx.notify();
    }
    pub fn ask_claude(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let sid = match self.project().and_then(|p| p.active_session.clone().or(p.sessions.first().map(|s| s.id.clone()))) { Some(s) => s, None => self.new_session(cx) };
        let cur = self.chat.drafts.get(&sid).cloned().unwrap_or_default();
        self.set_draft(&sid, format!("{}{text}", if cur.is_empty() { String::new() } else { format!("{}\n", cur.trim_end()) }), cx);
        self.show_claude = true; let _ = window;
    }
    /// Reformat Code (⌘⌥L): the project's formatter (Pint, Prettier, ruff/black, rustfmt), set up the first time.
    pub fn reformat(&mut self, window: &mut Window, cx: &mut Context<Self>) { if let Some((path, _)) = self.active_editor() { self.reformat_smart(path, window, cx); } }
    pub fn reformat_path(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        if crate::core::remote::is_remote(&path) && self.editors.changed.contains(&path) { self.flash("Choose which version to keep first: Load Their Version, Keep Mine or Discard Mine", cx); return }
        if let Err(e) = self.editors.save(&path, cx) { self.flash(&crate::ui::shell::not_saved(&path, &e), cx); self.redraw(crate::ui::parts::CENTER, cx); return }
        // a project of another machine: formatted there, with its formatter (set up there the first time), never here
        if crate::core::remote::is_remote(&path) { self.reformat_remote(root, path, cx); return }
        // (tests: a formatter looked for, set up or run on this device)
        #[cfg(test)] LOCAL_FORMATS.with(|n| n.set(n.get() + 1));
        if crate::core::files::formatters::formatter_for(std::path::Path::new(&root), std::path::Path::new(&path)).is_none() { self.flash("Setting up the formatter (first time only)…", cx); }
        let (p2, r2) = (path.clone(), root.clone());
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move { futures::executor::block_on(crate::core::files::formatters::format_file(r2, p2)) }).await;
            let _ = w.update(cx, |w, cx| { match r { Ok(tool) => { w.reload_clean(cx); w.flash(&format!("Formatted with {tool}"), cx); } Err(e) => w.flash(&e.chars().take(140).collect::<String>(), cx) } w.refresh_git(); });
        }).detach();
    }

    fn reformat_remote(&mut self, root: String, path: String, cx: &mut Context<Self>) {
        self.flash("Formatting on the other machine…", cx);
        let (p2, r2) = (path.clone(), root.clone());
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move {
                // the save just made goes first (the formatter reads the file there)
                let t0 = std::time::Instant::now();
                while crate::core::remote::saving(&p2) && t0.elapsed() < std::time::Duration::from_secs(20) { std::thread::sleep(std::time::Duration::from_millis(50)); }
                crate::core::remote::call(&p2, "format", json!({"root": r2, "path": p2}))
            }).await;
            let _ = w.update(cx, |w, cx| { match r {
                Ok(v) => {
                    // the formatted text in the editor (read again), unless the user typed meanwhile: then the bar asks
                    // (the save that went first may not be answered yet: text equal to what was sent counts as saved)
                    let sent_now = w.editors.docs.get(&path).is_some_and(|d| { let t = d.state.read(cx).value().to_string(); w.editors.sent.get(&path).is_some_and(|v| v.iter().any(|s| *s == t)) });
                    if w.editors.docs.contains_key(&path) && (!w.editors.is_dirty(&path, cx) || sent_now) { w.remote.take_theirs.insert(path.clone()); crate::core::remote::read_async(&path); }
                    w.flash(&format!("Formatted with {}", v["tool"].as_str().unwrap_or("the formatter")), cx);
                }
                Err(e) => w.flash(&e.chars().take(140).collect::<String>(), cx) } w.refresh_git(); cx.notify(); });
        }).detach();
    }

    fn editor_cmd(&mut self, id: &str, path: &str, st: &Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) {

        let text = st.read(cx).value().to_string(); let sel = st.read(cx).selected_range();
        let line_start = |o: usize| text[..o.min(text.len())].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let line_end = |o: usize| text[o.min(text.len())..].find('\n').map(|i| o + i).unwrap_or(text.len());
        let (ls, le) = (line_start(sel.start), line_end(if sel.end > sel.start && text[..sel.end].ends_with('\n') { sel.end - 1 } else { sel.end }));
        let replace = |st: &Entity<EditorState>, range: std::ops::Range<usize>, new: String, after: std::ops::Range<usize>, window: &mut Window, cx: &mut Context<Workspace>| {
            st.update(cx, |s, cx| { s.set_selected_range(range, cx); s.replace(new, window, cx); s.set_selected_range(after, cx); });
        };
        // commands the editor itself handles go to it (from Find Action the focus was still in Find Action's box)
        if matches!(id, "Find" | "Replace" | "CodeCompletion" | "GotoDeclaration" | "AddCursorAbove" | "AddCursorBelow") { st.update(cx, |s, cx| s.focus(window, cx)); }
        match id {
            "Find" => window.dispatch_action(Box::new(gpui_component::input::Search), cx),
            "Replace" => window.dispatch_action(Box::new(gpui_component::input::Replace), cx),
            "CodeCompletion" => window.dispatch_action(Box::new(gpui_component::input::ShowCompletions), cx),
            "AddCursorAbove" | "AddCursorBelow" => { if let Ok(a) = cx.build_action(if id == "AddCursorAbove" { "input::AddCursorAbove" } else { "input::AddCursorBelow" }, None) { window.dispatch_action(a, cx); } }
            "GotoDeclaration" => self.goto_declaration(path, st, window, cx),
            "GotoLine" => self.open_overlay("gotoline", window, cx),
            "CommentByLineComment" => {
                let (pre, post) = comment_prefix(path); let block = &text[ls..le];
                let lines: Vec<&str> = block.split('\n').collect();
                let all = lines.iter().filter(|l| !l.trim().is_empty()).all(|l| l.trim_start().starts_with(pre.trim_end()));
                let indent = lines.iter().filter(|l| !l.trim().is_empty()).map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
                let out: Vec<String> = lines.iter().map(|l| if l.trim().is_empty() { l.to_string() } else if all {
                    let i = l.len() - l.trim_start().len(); let rest = l.trim_start().strip_prefix(pre).or_else(|| l.trim_start().strip_prefix(pre.trim_end())).unwrap_or(l.trim_start()); let rest = if post.is_empty() { rest.to_string() } else { rest.strip_suffix(post).or_else(|| rest.strip_suffix(post.trim_start())).unwrap_or(rest).to_string() }; format!("{}{rest}", &l[..i])
                } else { format!("{}{pre}{}{post}", &l[..indent.min(l.len())], &l[indent.min(l.len())..]) }).collect();
                let new = out.join("\n"); let delta = new.len() as isize - block.len() as isize;
                let after = if sel.is_empty() { let c = (sel.start as isize + if all { delta.max(-((sel.start - ls) as isize)) } else { pre.len() as isize }).max(ls as isize) as usize; c..c } else { ls..(le as isize + delta) as usize };
                replace(st, ls..le, new, after, window, cx);
            }
            "EditorDuplicate" => { if sel.is_empty() { let line = text[ls..le].to_string(); let c = sel.start + line.len() + 1; replace(st, le..le, format!("\n{line}"), c..c, window, cx); } else { let s = text[sel.clone()].to_string(); let e = sel.end + s.len(); replace(st, sel.end..sel.end, s, sel.end..e, window, cx); } }
            "EditorDeleteLine" => { let end = if le < text.len() { le + 1 } else { le }; let start = if end == le && ls > 0 { ls - 1 } else { ls }; let c = start.min(text.len()); replace(st, start..end, String::new(), c..c, window, cx); }
            "MoveLineUp" | "MoveStatementUp" => { if ls == 0 { return } let ps = line_start(ls - 1); let above = text[ps..ls - 1].to_string(); let cur = text[ls..le].to_string(); let off = sel.start - ls; let nc = ps + off; replace(st, ps..le, format!("{cur}\n{above}"), nc..nc + (sel.end - sel.start), window, cx); }
            "MoveLineDown" | "MoveStatementDown" => { if le >= text.len() { return } let ne = line_end(le + 1); let below = text[le + 1..ne].to_string(); let cur = text[ls..le].to_string(); let nc = ls + below.len() + 1 + (sel.start - ls); replace(st, ls..ne, format!("{below}\n{cur}"), nc..nc + (sel.end - sel.start), window, cx); }
            "EditorJoinLines" => { if le >= text.len() { return } let ne = line_end(le + 1); let next = text[le + 1..ne].trim_start().to_string(); let c = le + 1; replace(st, le..ne, format!(" {next}"), c..c, window, cx); }
            "SelectNextOccurrence" => {
                let (needle, from) = if sel.is_empty() { let s = text[..sel.start].rfind(|c: char| !(c.is_alphanumeric() || c == '_')).map(|i| i + 1).unwrap_or(0); let e = text[sel.start..].find(|c: char| !(c.is_alphanumeric() || c == '_')).map(|i| sel.start + i).unwrap_or(text.len()); if s == e { return } st.update(cx, |x, cx| x.set_selected_range(s..e, cx)); (text[s..e].to_string(), None) } else { (text[sel.clone()].to_string(), Some(st.read(cx).selections().iter().map(|r| r.0.end).max().unwrap_or(sel.end))) };
                if let Some(from) = from { let hit = text[from..].find(&needle).map(|i| from + i).or_else(|| text.find(&needle)); if let Some(h) = hit { if !st.read(cx).selections().iter().any(|r| r.0.start == h) { st.update(cx, |x, cx| x.add_selection(h..h + needle.len(), cx)); } } }
            }
            "EditorSelectWord" | "EditorUnSelectWord" => {
                let stack = self.sel_stack.entry(path.to_string()).or_default();
                if id == "EditorUnSelectWord" { if let Some(prev) = stack.pop() { st.update(cx, |x, cx| x.set_selected_range(prev, cx)); } return }
                stack.push(sel.clone());
                let word = || { let s = text[..sel.start].rfind(|c: char| !(c.is_alphanumeric() || c == '_')).map(|i| i + 1).unwrap_or(0); let e = text[sel.end..].find(|c: char| !(c.is_alphanumeric() || c == '_')).map(|i| sel.end + i).unwrap_or(text.len()); s..e };
                let w = word();
                let next = if sel.is_empty() || (w.start < sel.start || w.end > sel.end) && w.len() > sel.len() { w } else {
                    // the enclosing brackets / quotes, then the line, then everything
                    let pairs = [('(', ')'), ('[', ']'), ('{', '}'), ('"', '"'), ('\'', '\''), ('`', '`')];
                    let mut best: Option<std::ops::Range<usize>> = None;
                    for (o, c) in pairs { let b = text.as_bytes(); let mut depth = 0i32; let mut i = sel.start; let mut open = None;
                        while i > 0 { i -= 1; let ch = b[i] as char; if ch == c && o != c { depth += 1; } else if ch == o { if depth == 0 { open = Some(i); break } depth -= 1; } }
                        if let Some(op) = open { let mut d = 0i32; let mut j = sel.end; let mut close = None; while j < b.len() { let ch = b[j] as char; if ch == o && o != c { d += 1; } else if ch == c { if d == 0 { close = Some(j); break } d -= 1; } j += 1; }
                            if let Some(cl) = close { let inner = op + 1..cl; let r = if inner.start == sel.start && inner.end == sel.end { op..cl + 1 } else { inner }; if r.len() > sel.len() && best.as_ref().is_none_or(|b| r.len() < b.len()) { best = Some(r); } } } }
                    best.unwrap_or_else(|| if sel.start == ls && sel.end == le { 0..text.len() } else { ls..le })
                };
                st.update(cx, |x, cx| x.set_selected_range(next, cx));
            }
            "CollapseRegion" | "ExpandRegion" => { let line = text[..sel.start].matches('\n').count(); let fold = id == "CollapseRegion";
                st.update(cx, |x, cx| { let best = x.fold_candidates().iter().filter(|f| f.start_line <= line && f.end_line >= line).max_by_key(|f| f.start_line).map(|f| f.start_line); if let Some(l) = best { x.set_folded(l, fold, cx); } }); }
            "GotoNextError" | "GotoPreviousError" => {
                let ranges: Vec<usize> = st.read(cx).diagnostics().map(|d| d.range(0..text.len()).map(|e| e.range.start).collect()).unwrap_or_default();
                let t = if id == "GotoNextError" { ranges.iter().copied().filter(|&o| o > sel.start).min().or(ranges.iter().copied().min()) } else { ranges.iter().copied().filter(|&o| o < sel.start).max().or(ranges.iter().copied().max()) };
                match t { Some(o) => st.update(cx, |x, cx| x.set_selected_range(o..o, cx)), None => self.flash("No problems in this file", cx) }
            }
            "GotoImplementation" | "RenameElement" | "ParameterInfo" | "QuickJavaDoc" => self.lsp_cmd(id, path, st, window, cx),
            // (0.8.4, ui/langui.rs) text matches without a server; the file's structure; quick fixes; the type
            "FindUsages" => self.find_usages(path, st, window, cx),
            "FileStructurePopup" => self.open_structure(window, cx),
            "ShowIntentionActions" => self.context_actions(path, st, window, cx),
            "GotoTypeDeclaration" => self.goto_type(path, st, window, cx),
            // (0.9.1, ui/langui.rs) who calls it, what it calls
            "CallHierarchy" => self.call_hierarchy(path, st, window, cx),
            // (0.9.1, ui/editx.rs) block comment, all occurrences, cursors at line ends, case, sort, transpose, bookmarks,
            // Organize Imports, Peek Definition
            _ => self.editx_cmd(id, path, st, window, cx),
        }
        // a box that opened (Go to Line, Rename) keeps the keyboard
        if self.overlay.is_some() { return }
        st.update(cx, |s, cx| s.focus(window, cx));
    }
    /// What to say when a language feature has no server yet: starting (here or on the other machine), or none.
    fn lsp_missing_text(&self, root: &str, path: &str) -> &'static str {
        if !self.lsp.starting(root, path) { "No language server for this file (see Settings ⌘,)" }
        else if crate::core::remote::is_remote(root) { "The language server is starting on the other machine…" }
        else { "The language server is starting… try again in a moment" }
    }
    fn lsp_cmd(&mut self, id: &str, path: &str, st: &Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let Some(info) = crate::core::lsp::lang_info(path) else { self.flash("No language server for this file (see Settings ⌘,)", cx); return };
        // asked for now: one stopped when idle (or after a crash) starts again
        let Some(srv) = self.lsp.server(&root, path, &self.lsp_tx) else { let t = self.lsp_missing_text(&root, path); self.flash(t, cx); return };
        let (text, off) = { let s = st.read(cx); (s.text().clone(), s.cursor()) };
        srv.sync(path, info.lang_id, &text.to_string());
        // servers count columns in UTF-16 units
        let pos = crate::ui::lspui::lsp_pos(&text, off); let uri = crate::core::lsp::uri_of(path);
        let base = json!({"textDocument": {"uri": uri}, "position": {"line": pos.line, "character": pos.character}});
        if id == "RenameElement" { self.rename_at = Some((path.to_string(), pos.line, pos.character)); self.open_overlay("rename", window, cx); return }
        let (method, params) = match id { "GotoImplementation" => ("textDocument/implementation", base), "FindUsages" => ("textDocument/references", { let mut b = base; b["context"] = json!({"includeDeclaration": true}); b }), "QuickJavaDoc" => ("textDocument/hover", base), _ => ("textDocument/signatureHelp", base) };
        let rx = srv.request(method, params); let id = id.to_string();
        cx.spawn_in(window, async move |w, cx| {
            let r = rx.await;
            let _ = w.update_in(cx, |w, window, cx| {
                let v = match r { Ok(Ok(v)) => v, Ok(Err(e)) => { w.flash(&e, cx); return } Err(_) => return };
                let locs: Vec<crate::ui::lspui::Spot> = v.as_array().cloned().unwrap_or_else(|| if v.is_object() { vec![v.clone()] } else { vec![] }).iter().filter_map(|l| { let uri = l["uri"].as_str().or(l["targetUri"].as_str())?; let r = if l["targetSelectionRange"].is_object() { &l["targetSelectionRange"] } else { &l["range"] }; Some((crate::core::lsp::path_of(uri), r["start"]["line"].as_u64()? as u32, r["start"]["character"].as_u64().unwrap_or(0) as u32)) }).collect();
                match id.as_str() {
                    // what a mouse hover shows, by a tap (Find Action) or ⌃J: the symbol's documentation
                    "QuickJavaDoc" => { let c = &v["contents"]; let text = match c { serde_json::Value::String(s) => s.clone(), serde_json::Value::Array(a) => a.iter().map(|x| x.as_str().map(str::to_string).unwrap_or_else(|| x["value"].as_str().unwrap_or("").to_string())).collect::<Vec<_>>().join("\n\n"), _ => c["value"].as_str().unwrap_or("").to_string() };
                        if text.trim().is_empty() { w.flash("No documentation here", cx); } else { w.param_info = Some(text.trim().chars().take(1500).collect()); cx.notify(); } }
                    "ParameterInfo" => { let sig = v["signatures"][v["activeSignature"].as_u64().unwrap_or(0) as usize]["label"].as_str().unwrap_or("").to_string(); if sig.is_empty() { w.flash("No parameter info here", cx); } else { w.param_info = Some(sig); cx.notify(); } }
                    _ if locs.is_empty() => w.flash(if id == "FindUsages" { "No usages found" } else { "No implementation found" }, cx),
                    _ if locs.len() == 1 && id == "GotoImplementation" => { let (p, l, c) = locs[0].clone(); w.jump_to(&p, crate::ui::lspui::Jump::At(l as usize + 1, c), window, cx); }
                    _ => w.show_places(if id == "FindUsages" { "usages" } else { "implementations" }, locs, window, cx),
                }
            });
        }).detach();
    }
    /// Rename (⇧F6): the language server computes the edits on what the editors show (unsaved edits included); open
    /// files are changed in their editor (saved like any edit), the others on disk where the project is.
    pub fn do_rename(&mut self, new_name: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, line, ch)) = self.rename_at.take() else { return };
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let Some(info) = crate::core::lsp::lang_info(&path) else { return };
        let Some(srv) = self.lsp.server(&root, &path, &self.lsp_tx) else { let t = self.lsp_missing_text(&root, &path); self.flash(t, cx); return };
        // the server knows every open file's text as shown (it computes positions on it)
        let open: Vec<(String, String)> = self.editors.docs.iter().filter(|(p, _)| crate::core::lsp::lang_info(p).is_some_and(|i| i.group == info.group)).map(|(p, d)| (p.clone(), d.state.read(cx).text().to_string())).collect();
        for (p, t) in &open { if let Some(i) = crate::core::lsp::lang_info(p) { srv.sync(p, i.lang_id, t); } }
        let rx = srv.request("textDocument/rename", json!({"textDocument": {"uri": crate::core::lsp::uri_of(&path)}, "position": {"line": line, "character": ch}, "newName": new_name}));
        cx.spawn_in(window, async move |w, cx| {
            let r = rx.await;
            let Ok(Some(far)) = w.update_in(cx, |w, window, cx| {
                let v = match r { Ok(Ok(v)) => v, Ok(Err(e)) => { w.flash(&e, cx); return None } Err(_) => return None };
                // (0.9.1 review) made for an older text than the editor's: never applied (it would corrupt the file)
                if !w.lsp_edit_fits(&v, cx) { w.flash(crate::core::lsp::STALE_EDIT, cx); return None }
                let mut files: std::collections::HashMap<String, Vec<lsp_types::TextEdit>> = Default::default();
                if let Some(ch) = v["changes"].as_object() { for (u, e) in ch { files.entry(crate::core::lsp::path_of(u)).or_default().extend(serde_json::from_value::<Vec<lsp_types::TextEdit>>(e.clone()).unwrap_or_default()); } }
                for d in v["documentChanges"].as_array().cloned().unwrap_or_default() { if let Some(u) = d["textDocument"]["uri"].as_str() { files.entry(crate::core::lsp::path_of(u)).or_default().extend(serde_json::from_value::<Vec<lsp_types::TextEdit>>(d["edits"].clone()).unwrap_or_default()); } }
                let mut n = 0; let mut far = vec![];
                for (f, edits) in files { if w.editors.docs.contains_key(&f) { n += w.edit_buffer(&f, &edits, window, cx); } else { far.push((f, edits)); } }
                if far.is_empty() { w.flash(&format!("Renamed ({n} place{})", if n == 1 { "" } else { "s" }), cx); return None }
                Some((n, far))
            }) else { return };
            // files no editor shows: changed on disk where they are (this Mac or the project's machine), off the window's thread
            let (n0, far) = far;
            let r = cx.background_executor().spawn(async move { let mut n = 0; let mut err = None; for (f, e) in far { match crate::core::lsp_files::edit_file(&f, &e) { Ok(k) => n += k, Err(x) => err = Some(x) } } (n, err) }).await;
            let _ = w.update(cx, |w, cx| { let n = n0 + r.0; w.reload_clean(cx); w.refresh_git();
                match r.1 { Some(e) => w.flash(&format!("Renamed ({n} places); some files could not be changed: {}", e.chars().take(120).collect::<String>()), cx), None => w.flash(&format!("Renamed ({n} place{})", if n == 1 { "" } else { "s" }), cx) } });
        }).detach();
    }
}
