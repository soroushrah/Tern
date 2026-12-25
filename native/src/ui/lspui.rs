//! The editor's side of the language servers: completion, hover and go-to-definition providers, diagnostics, and
//! the status shown in the status bar (with Install when a server is missing), like lsp.ts + the status bar today.
//! A provider asks the hub for its server at every request, so a server stopped when idle or after a crash is
//! started again and every open tab works again (none keeps a dead server). Without a server, go to definition uses
//! Tern's own symbol reader where the project is (core/lsp_files.rs).
use crate::core::lsp::{self, Event, Hub, Status};
use crate::core::lsp_ask::{Ask, Found, Place, What};
use crate::core::lsp_files;
use crate::ui::shell::Workspace;
use gpui_component::input::{CodeActionProvider, DefinitionProvider, EditorState, HoverProvider, InlayHintProvider, Rope, RopeExt};
use gpui_kit::{App, AppContext, Context, Entity, SharedString, Task, WeakEntity, Window};
use lsp_types::{CodeAction, Hover, LocationLink};
use serde_json::{json, Value};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// Where a jump puts the cursor: a line (1-based) and a column in UTF-16 units (what servers count), or a byte offset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Jump { At(usize, u32), Offset(usize) }
/// A place: file, line (0-based), column (UTF-16).
pub type Spot = (String, u32, u32);

/// The position a server understands (UTF-16 columns) of a byte offset of the editor's text.
pub fn lsp_pos(text: &Rope, offset: usize) -> lsp_types::Position {
    let offset = offset.min(text.len());
    let row = text.offset_to_point(offset).row; let ls = text.line_start_offset(row);
    lsp_types::Position { line: row as u32, character: (text.offset_to_offset_utf16(offset) - text.offset_to_offset_utf16(ls)) as u32 }
}
/// The editor's text of now, for its engines (the copy is made off the window's thread).
pub fn text_now(text: &Rope) -> lsp::Text { lsp::Text::of(text) }
/// The byte offset of a server's position (UTF-16 columns); past a line's end: its end.
pub fn lsp_offset(text: &Rope, p: &lsp_types::Position) -> usize {
    if p.line as usize >= text.lines_len() { return text.len() }
    let (ls, le) = (text.line_start_offset(p.line as usize), text.line_end_offset(p.line as usize));
    text.offset_utf16_to_offset(text.offset_to_offset_utf16(ls) + p.character as usize).clamp(ls, le)
}
/// An engine's answer with more edits than this in one file goes in as one.
const MANY_EDITS: usize = 60;
/// A server's position as the editor counts it (characters).
pub(crate) fn editor_pos(text: &Rope, p: &lsp_types::Position) -> lsp_types::Position { text.offset_to_position(lsp_offset(text, p)) }
pub(crate) fn as_spots(l: Vec<Place>) -> Vec<Spot> { l.into_iter().map(|p| (p.path, p.line, p.col)).collect() }

/// One open editor's provider: completion, hover and definitions from its language's server (asked for each time:
/// started again when it stopped), definitions from the symbol reader when there is none.
pub struct Provider { hub: Arc<Hub>, tx: futures::channel::mpsc::UnboundedSender<Event>, root: String, own: String, pub path: String, lang_id: Option<&'static str>,
    /// what the last definitions answer was, for a click there (ui/gotoui.rs)
    seen: Arc<Mutex<Option<crate::ui::gotoui::Seen>>>,
    /// the window (a quick fix changes files; "No quick fixes here" is said there)
    ws: WeakEntity<Workspace>,
    /// (0.9.1) Settings → Editor "Inlay hints" (one switch for every editor), and the editor (the rows it shows)
    hints: Rc<std::cell::Cell<bool>>, state: WeakEntity<EditorState>,
    /// the rows inlay hints were last asked for (a big file: the ones shown and around them)
    pub hint_rows: Rc<std::cell::Cell<Option<(usize, usize)>>> }
/// (0.9.1) A file longer than this asks for inlay hints of the rows shown and HINT_MARGIN around them (asked again
/// when you scroll past them); a shorter one for the whole file, as the editor keeps them while it scrolls.
pub const HINT_ALL_ROWS: usize = 3000;
pub const HINT_MARGIN: usize = 300;
/// The rows to ask hints for: all (None) or a window around the rows shown.
pub fn hint_window(lines: usize, shown: Option<std::ops::Range<usize>>) -> Option<(usize, usize)> {
    if lines <= HINT_ALL_ROWS { return None }
    let s = shown.unwrap_or(0..80);
    Some((s.start.saturating_sub(HINT_MARGIN), (s.end + HINT_MARGIN).min(lines)))
}
impl Provider {
    /// Ask the file's server (one being started is waited for off the window's thread: the window never waits).
    fn ask(&self, method: &str, text: &Rope, offset: usize, extra: Value, cx: &mut App) -> Option<Task<anyhow::Result<Value>>> {
        let lang_id = self.lang_id?;
        let soon = self.hub.server_soon(&self.root, &self.path, &self.tx)?;
        let pos = lsp_pos(text, offset);
        let mut p = json!({"textDocument": {"uri": lsp::uri_of(&self.path)}, "position": {"line": pos.line, "character": pos.character}});
        if let (Some(o), Some(e)) = (p.as_object_mut(), extra.as_object()) { for (k, v) in e { o.insert(k.clone(), v.clone()); } }
        let (text, path, method) = (text_now(&text), self.path.clone(), method.to_string());
        Some(cx.background_spawn(async move {
            let srv = soon.get().await.ok_or_else(|| anyhow::anyhow!("no language helper"))?;
            srv.ask(&path, lang_id, &text, &method, p).await.map_err(|e| anyhow::anyhow!(e))
        }))
    }
}
impl HoverProvider for Provider {
    /// While the engine reads the project and knows nothing yet, the name's box says so.
    fn hover(&self, text: &Rope, offset: usize, _: &mut Window, cx: &mut App) -> Task<anyhow::Result<Option<Hover>>> {
        let Some(t) = self.ask("textDocument/hover", text, offset, json!({}), cx) else { return Task::ready(Ok(None)) };
        let (hub, root, path, name) = (self.hub.clone(), self.root.clone(), self.path.clone(), crate::ui::gotoui::name_at(text, offset).is_some());
        let text = text.clone();
        cx.background_spawn(async move { Ok(serde_json::from_value::<Option<Hover>>(t.await?).ok().flatten().map(|mut h| { if let Some(r) = h.range.as_mut() { r.start = editor_pos(&text, &r.start); r.end = editor_pos(&text, &r.end); } h })
            .or_else(|| hub.reading(&root, &path).filter(|_| name).and_then(|r| r.words()).map(|w| Hover { contents: lsp_types::HoverContents::Scalar(lsp_types::MarkedString::String(w)), range: None }))) })
    }
}
impl DefinitionProvider for Provider {
    /// (0.18.0) A web address, or a path that is there, is a link in any file; everything else goes to its declaration.
    fn definitions(&self, text: &Rope, offset: usize, window: &mut Window, cx: &mut App) -> Task<anyhow::Result<Vec<LocationLink>>> {
        // what ⌘ over the last link said goes; a file's full path shows once it is found (below)
        let (ws, at_ptr, handle) = (self.ws.clone(), window.mouse_position(), window.window_handle());
        window.defer(cx, { let ws = ws.clone(); move |window, cx| { let _ = ws.update(cx, |w, cx| w.editor_tip(None, at_ptr, window, cx)); } });
        let (start, found) = crate::ui::gotoui::links_of(text, offset, &self.path);
        if found.is_empty() { return self.declarations(text, offset, cx) }
        // (drawn underlined; where a click goes is ui/gotoui.rs)
        let text2 = text.clone(); let z = lsp_types::Range::default();
        let link = move |r: &std::ops::Range<usize>| Some(LocationLink { origin_selection_range: Some(lsp_types::Range { start: text2.offset_to_position(start + r.start), end: text2.offset_to_position(start + r.end) }), target_uri: "tern-link:x".parse().ok()?, target_range: z, target_selection_range: z });
        let (root, own, path, rest) = (self.root.clone(), self.own.clone(), self.path.clone(), self.declarations(text, offset, cx));
        let looked = cx.background_spawn(async move { match crate::ui::gotoui::real_link(found, &root, &own, &path) { Some((r, _, file)) => { drop(rest); Ok((file, link(&r).into_iter().collect::<Vec<_>>())) } None => rest.await.map(|l| (None, l)) } });
        cx.spawn(async move |cx| {
            let (path, links) = looked.await?;
            if let Some(p) = path { let _ = cx.update_window(handle, |_, window, cx| { let _ = ws.update(cx, |w, cx| w.editor_tip(Some(&p), at_ptr, window, cx)); }); }
            anyhow::Ok(links)
        })
    }
}
impl Provider {
    fn declarations(&self, text: &Rope, offset: usize, cx: &mut App) -> Task<anyhow::Result<Vec<LocationLink>>> {
        let link = |p: &Place| -> Option<LocationLink> { let at = lsp_types::Position { line: p.line, character: p.col }; let r = lsp_types::Range { start: at, end: at }; Some(LocationLink { origin_selection_range: None, target_uri: lsp::uri_of(&p.path).parse().ok()?, target_range: r, target_selection_range: r }) };
        let Some(at) = crate::ui::gotoui::name_at(text, offset) else { return Task::ready(Ok(vec![])) }; let word = text.slice(at.clone()).to_string();
        let pos = lsp_pos(text, offset); let ask = Ask::new(&self.hub, &self.root, &self.path, What::Definition, &self.tx); let (t, len, path, seen) = (text_now(text), text.len(), self.path.clone(), self.seen.clone());
        cx.background_spawn(async move {
            let found = ask.places(&t, pos.line, pos.character, &word).await.map_err(|e| anyhow::anyhow!(e))?; let Found::Places { list, .. } = &found else { return Ok(vec![]) };
            let links = list.iter().filter_map(link).collect(); *seen.lock().unwrap() = Some(crate::ui::gotoui::Seen { path, at, len, found, when: std::time::Instant::now() }); Ok(links)
        })
    }
}

impl InlayHintProvider for Provider {
    /// (0.9.1) The language helper's inlay hints (`textDocument/inlayHint`): the editor asks after each edit (it
    /// waits 100 ms for typing to pause); the hints' positions are turned from the server's UTF-16 columns into the
    /// editor's. Off in Settings → Editor, or a helper without them: none.
    fn inlay_hints(&self, text: &Rope, range: std::ops::Range<usize>, _: &mut Window, cx: &mut App) -> Task<anyhow::Result<Vec<lsp_types::InlayHint>>> {
        let none = || Task::ready(Ok(vec![]));
        if !self.hints.get() { self.hint_rows.set(None); return none() }
        let Some(lang_id) = self.lang_id else { return none() };
        let Some(soon) = self.hub.server_soon(&self.root, &self.path, &self.tx) else { return none() };
        let shown = self.state.upgrade().and_then(|s| s.read(cx).visible_row_range());
        let win = hint_window(text.lines_len(), shown);
        self.hint_rows.set(Some(win.unwrap_or((0, text.lines_len()))));
        let (a, b) = match win { Some((r0, r1)) => (lsp_types::Position { line: r0 as u32, character: 0 }, lsp_pos(text, text.line_end_offset(r1.saturating_sub(1).min(text.lines_len().saturating_sub(1))))), None => (lsp_pos(text, range.start), lsp_pos(text, range.end)) };
        let (t, path, rope) = (text_now(&text), self.path.clone(), text.clone());
        cx.background_spawn(async move {
            let Some(srv) = soon.get().await else { return Ok(vec![]) };
            if !srv.can("inlayHintProvider") { return Ok(vec![]) }
            let v = srv.ask(&path, lang_id, &t, "textDocument/inlayHint", json!({"textDocument": {"uri": lsp::uri_of(&path)}, "range": {"start": a, "end": b}})).await.map_err(|e| anyhow::anyhow!(e))?;
            let mut hints: Vec<lsp_types::InlayHint> = serde_json::from_value(v).unwrap_or_default();
            for h in hints.iter_mut() { h.position = editor_pos(&rope, &h.position); }
            Ok(hints)
        })
    }
}

impl CodeActionProvider for Provider {
    fn id(&self) -> SharedString { "tern-lsp".into() }
    /// The server's quick fixes and refactorings for the selection (or the cursor), with the problems there.
    fn code_actions(&self, _state: Entity<EditorState>, range: std::ops::Range<usize>, window: &mut Window, cx: &mut App) -> Task<anyhow::Result<Vec<CodeAction>>> {
        let asked = crate::ui::codeacts::asked(); let family = asked.as_ref().and_then(|a| a.family());
        let (Some(lang_id), Some(soon)) = (self.lang_id, self.hub.server_soon(&self.root, &self.path, &self.tx)) else { let _ = self.ws.update(cx, |w, cx| crate::ui::codeacts::told(&asked, &Ok(0), w, window, cx)); return Task::ready(Ok(vec![])) };
        let text = _state.read(cx).text().clone();
        let (a, b) = (lsp_pos(&text, range.start), lsp_pos(&text, range.end));
        // the problems on those lines go with the question (a server offers fixes for them)
        let diags: Vec<lsp_types::Diagnostic> = self.hub.file_diags(&self.path).into_iter().filter(|d| d.range.start.line <= b.line && d.range.end.line >= a.line).collect();
        let (path, t, ws) = (self.path.clone(), text_now(&text), self.ws.clone());
        window.spawn(cx, async move |cx| {
            let ask = cx.background_executor().spawn(async move {
                let srv = soon.get().await.ok_or_else(|| anyhow::anyhow!("no language helper"))?;
                actions_of(&srv, &path, lang_id, &t, a, b, &diags, family).await.map_err(|e| anyhow::anyhow!(e))
            });
            let list: anyhow::Result<Vec<CodeAction>> = ask.await.map(|l: Vec<CodeAction>| match &asked { Some(a) => a.wanted(l), None => l });
            // (0.9.1) the file's other helpers (Ruff) answer too (ui/langextra.rs): "No quick fixes" only when none of them has any
            let n = list.as_ref().map(|l| l.len()).map_err(|e| e.to_string()); let _ = cx.update(|window, cx| ws.update(cx, |w, cx| crate::ui::codeacts::told(&asked, &n, w, window, cx)));
            list
        })
    }
    /// A chosen action: its edit (resolved first when the server sends it on request), then its command.
    fn perform_code_action(&self, _state: Entity<EditorState>, action: CodeAction, _push_to_history: bool, window: &mut Window, cx: &mut App) -> Task<anyhow::Result<()>> {
        let (hub, root, path, tx, ws) = (self.hub.clone(), self.root.clone(), self.path.clone(), self.tx.clone(), self.ws.clone());
        window.spawn(cx, async move |cx| {
            let srv = hub.server_soon(&root, &path, &tx);
            if let Some(srv) = match srv { Some(s) => s.get().await, None => None } { carry_out(srv, action, ws, cx).await?; }
            Ok(())
        })
    }
}
/// A chosen action of an engine is done: its edit, asked for when it did not come with it (also when it has a command: TypeScript's
/// refactorings have both), then its command. One that does nothing says so.
pub async fn carry_out(srv: std::sync::Arc<lsp::Server>, action: CodeAction, ws: gpui_kit::WeakEntity<Workspace>, cx: &mut gpui_kit::AsyncWindowContext) -> anyhow::Result<()> {
    let (mut action, mut err) = (action, None); let title = action.title.clone();
    let whole = action.edit.is_none() && (action.command.is_none() || action.data.is_some());
    if whole { match srv.request("codeAction/resolve", serde_json::to_value(&action).unwrap_or_default()).await { Ok(Ok(v)) => if let Ok(a) = serde_json::from_value::<CodeAction>(v) { action = a; }, Ok(Err(e)) => err = Some(e), Err(_) => {} } }
    if let Some(edit) = &action.edit { let e = serde_json::to_value(edit).unwrap_or_default(); cx.update(|window, cx| { let _ = ws.update(cx, |w, cx| { w.apply_workspace_edit(&e, window, cx); cx.notify(); }); })?; }
    // (asked of the window, not of the engine: the new name is to be typed)
    if let Some(c) = action.command.as_ref().filter(|c| c.command == "editor.action.rename") {
        let at = c.arguments.as_ref().and_then(|a| a.first()).map(|a| if a.is_array() { a.clone() } else { serde_json::Value::Array(c.arguments.clone().unwrap_or_default()) }).and_then(|a| Some((a[0].as_str().map(lsp::path_of)?, a[1]["line"].as_u64()? as usize, a[1]["character"].as_u64()? as u32)));
        if let Some((f, l, ch)) = at { cx.update(|window, cx| { let _ = ws.update(cx, |w, cx| if w.project().and_then(|p| p.active.as_deref()) == Some(f.as_str()) { w.jump_in(&f, Jump::At(l + 1, ch), window, cx); w.run_keymap_action("RenameElement", window, cx); }); })?; }
        return Ok(())
    }
    if let Some(c) = &action.command { if let Ok(Err(e)) = srv.request("workspace/executeCommand", json!({"command": c.command, "arguments": c.arguments})).await { err.get_or_insert(e); } }
    if action.edit.is_none() && (action.command.is_none() || err.is_some()) { let t = err.unwrap_or_else(|| format!("{} changed nothing for “{title}”", srv.label)); cx.update(|_, cx| { let _ = ws.update(cx, |w, cx| w.flash(&t, cx)); })?; }
    Ok(())
}
/// An engine's actions at a place. A family of them is asked for by its kinds first (some engines work those out only then); nothing
/// of it: whatever it has there (others name no kinds).
#[allow(clippy::too_many_arguments)]
pub async fn actions_of(srv: &lsp::Server, path: &str, lang_id: &'static str, t: &lsp::Text, a: lsp_types::Position, b: lsp_types::Position, diags: &[lsp_types::Diagnostic], family: Option<crate::core::codeacts::Family>) -> Result<Vec<CodeAction>, String> {
    let ask = |only: Option<&[&str]>| { let mut c = json!({"diagnostics": diags, "triggerKind": 1}); if let Some(o) = only { c["only"] = json!(o); } srv.ask(path, lang_id, t, "textDocument/codeAction", json!({"textDocument": {"uri": lsp::uri_of(path)}, "range": {"start": a, "end": b}, "context": c})) };
    if let Some(f) = family && let Ok(v) = ask(Some(f.kinds())).await { let l = code_actions_of(&v); if l.iter().any(|x| f.takes(&x.title, x.kind.as_ref().map_or("", |k| k.as_str()))) { return Ok(l) } }
    Ok(code_actions_of(&ask(None).await?))
}
/// A `textDocument/codeAction` answer (actions and bare commands) as actions the editor's menu lists.
pub fn code_actions_of(v: &Value) -> Vec<CodeAction> {
    v.as_array().into_iter().flatten().filter_map(|x| {
        if x["command"].is_string() { let c: lsp_types::Command = serde_json::from_value(x.clone()).ok()?; return Some(CodeAction { title: c.title.clone(), command: Some(c), ..Default::default() }) }
        serde_json::from_value::<CodeAction>(x.clone()).ok().filter(|a| a.disabled.is_none())
    }).collect()
}

impl Workspace {
    /// (0.18.2) Another project is in front (opened, or come back to): its languages' helpers start now, not with the first question.
    /// Looked at once a second, after the window is up; all of it runs in the background.
    pub(crate) fn engines_tick(&mut self) {
        let root = self.project().map_or("", |p| p.root.as_str()); if root == self.lang.opened { return }
        let root = root.to_string(); self.lang.opened = root.clone(); if root.is_empty() { return } self.lang_setup(); self.lsp.open_project(&root, &self.lsp_tx);
    }
    /// Attach a newly opened file to its language server (started on first use); without one, ⌘-click uses the symbol reader.
    pub fn attach_lsp(&mut self, path: &str, state: &Entity<EditorState>, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()).filter(|_| !self.editors.is_large(path)) else { return };
        // (each project's JDK, as Settings say now: jdtls starts with it)
        self.lang_setup();
        let info = lsp::lang_info(path);
        // started now (diagnostics come), told the file's text
        if let (Some(info), Some(srv)) = (info, info.and_then(|_| self.lsp.server(&root, path, &self.lsp_tx))) { srv.sync(path, info.lang_id, &text_now(state.read(cx).text())); }
        // and the project's other servers for it (Laravel LSP): they hear the file too
        for x in self.lsp.extras(&root, path, &self.lsp_tx) { if let Some(i) = info { x.sync(path, i.lang_id, &text_now(state.read(cx).text())); } }
        self.lang.hints_on.set(self.saved.settings.inlay_hints);
        let p = Rc::new(Provider { hub: self.lsp.clone(), tx: self.lsp_tx.clone(), root, own: self.worktree_at(path), path: path.to_string(), lang_id: info.map(|i| i.lang_id), seen: self.go.seen.clone(), ws: cx.weak_entity(),
            hints: self.lang.hints_on.clone(), state: state.downgrade(), hint_rows: Default::default() });
        if info.is_some() { self.lang.hint_rows.insert(path.to_string(), p.hint_rows.clone()); }
        // (0.18.2) what is typed opens Tern's suggestion list, in every file (snippets need no engine)
        let typed = Rc::new(crate::ui::suggestui::Typed { ws: cx.weak_entity(), src: crate::ui::suggestui::Src::File(path.to_string()), st: state.downgrade() });
        state.update(cx, |s, _| {
            let l = s.lsp_mut();
            l.completion_provider = Some(typed);
            if info.is_some() { l.hover_provider = Some(p.clone()); l.inlay_hint_provider = Some(p.clone()); if l.code_action_providers.is_empty() { l.code_action_providers.push(p.clone()); } crate::ui::langextra::add_to(l, p.hub.clone(), p.tx.clone(), p.root.clone(), p.path.clone(), p.lang_id, p.ws.clone()); }
            l.definition_provider = Some(p.clone());
            // (a click on a name is ui/gotoui.rs's: the editor itself opens nothing)
            l.show_document = Some(Rc::new(|_: &lsp_types::ShowDocumentParams, _: &mut Window, _: &mut App| true));
        });
    }
    /// Open a file at a place, as a place of Back / Forward (a file of another machine: the place is taken when it comes).
    pub fn jump_to(&mut self, path: &str, j: Jump, window: &mut Window, cx: &mut Context<Self>) {
        let path = &self.own_path(path);
        self.open_file(path, window, cx);
        self.jump_in(path, j, window, cx);
    }
    /// Put the cursor at a place of an open file (still on its way from another machine: when it comes).
    pub fn jump_in(&mut self, path: &str, j: Jump, window: &mut Window, cx: &mut Context<Self>) {
        // (a tab brought back where its cursor was keeps its view)
        if matches!(j, Jump::At(..)) { self.md_show_code(path); }
        if self.big(path).is_some() { self.big_jump(path, j, cx); return }
        let Some(st) = self.editors.docs.get(path).map(|d| d.state.clone()) else {
            if crate::core::remote::is_remote(path) && self.remote.opening.contains(path) { self.remote.goto.insert(path.to_string(), j); }
            return
        };
        st.update(cx, |s, cx| {
            let o = match j { Jump::Offset(o) => o.min(s.text().len()), Jump::At(l, c) => lsp_offset(s.text(), &lsp_types::Position { line: l.saturating_sub(1) as u32, character: c }) };
            let p = s.text().offset_to_position(o);
            s.set_cursor_position(p, window, cx);
        });
    }
    /// A list of places (definitions, usages, implementations) in the search popup's Text tab, with each line's text
    /// (an open file's from its editor, the others read where they are, off the window's thread).
    /// `note`: said above it.
    pub fn show_places(&mut self, note: Option<String>, places: Vec<Spot>, window: &mut Window, cx: &mut Context<Self>) { self.show_places_ask(note, None, places, window, cx) }
    /// The same with a button by the note (Safe Delete's "Delete Anyway").
    #[allow(clippy::type_complexity)]
    pub(crate) fn show_places_ask(&mut self, note: Option<String>, ask_for: Option<(&'static str, Rc<dyn Fn(&mut Workspace, &mut Window, &mut Context<Workspace>)>)>, places: Vec<Spot>, window: &mut Window, cx: &mut Context<Self>) {
        let mut texts: Vec<Option<String>> = places.iter().map(|(p, l, _)| self.editors.docs.get(p).map(|d| d.state.read(cx).text().slice_line(*l as usize).to_string().trim().chars().take(300).collect())).collect();
        let ask: Vec<(String, usize)> = places.iter().zip(&texts).filter(|(_, t)| t.is_none()).map(|((p, l, _), _)| (p.clone(), *l as usize + 1)).collect();
        cx.spawn_in(window, async move |w, cx| {
            let got = cx.background_executor().spawn(async move { lsp_files::lines(&ask) }).await;
            let mut got = got.into_iter();
            for t in texts.iter_mut() { if t.is_none() { *t = Some(got.next().unwrap_or_default()); } }
            let _ = w.update_in(cx, |w, window, cx| {
                w.open_overlay("search", window, cx);
                if let Some(o) = w.overlay.as_mut() { o.tab = "text".into(); o.fixed = true; o.sr.note = note; o.sr.ask = ask_for;
                    o.hits = places.iter().zip(texts).map(|((p, l, c), t)| json!({"path": p, "line": *l as usize + 1, "col": *c as usize + 1, "text": t.unwrap_or_default()})).collect(); }
                cx.notify();
            });
        }).detach();
    }
    /// The name under the Rename box's position, from the open editor (never the disk: it may have unsaved edits).
    pub fn rename_word(&self, path: &str, line: u32, ch: u32, cx: &App) -> String {
        let Some(d) = self.editors.docs.get(path) else { return String::new() };
        let t = d.state.read(cx).text(); let o = lsp_offset(t, &lsp_types::Position { line, character: ch });
        // PHP's `$name`: the `$` is part of the name the server renames
        let Some(r) = t.word_range(o.min(t.len())).or_else(|| t.word_range(o.saturating_sub(1))) else { return String::new() };
        let s = if r.start > 0 && t.char_at(r.start - 1) == Some('$') { r.start - 1 } else { r.start };
        t.slice(s..r.end).to_string()
    }
    /// A server's edits applied to an open editor (one undo; the cursor stays on its text). How many were applied.
    pub fn edit_buffer(&mut self, path: &str, edits: &[lsp_types::TextEdit], window: &mut Window, cx: &mut Context<Self>) -> usize {
        let Some(st) = self.editors.docs.get(path).map(|d| d.state.clone()) else { return 0 };
        let (text, cur) = { let s = st.read(cx); (s.text().clone(), s.cursor()) };
        // from the end back, several at one place in the server's order (lsp_files::edit_order)
        let mut keep: Vec<(std::ops::Range<usize>, String)> = lsp_files::edit_order(edits.iter().map(|e| (lsp_offset(&text, &e.range.start), lsp_offset(&text, &e.range.end), e.new_text.as_str())).collect()).into_iter().map(|(a, b, t)| (a..b, crate::ui::suggestui::as_below(path.rsplit('.').next().unwrap_or(""), &text, b, t))).collect();
        if keep.is_empty() { return 0 }
        let shift: isize = keep.iter().filter(|(r, _)| r.end <= cur).map(|(r, t)| t.len() as isize - r.len() as isize).sum(); let n = keep.len();
        // (0.18.2) one ⌘Z takes all of it back (ui/edits.rs); a whole file reformatted: one edit from the first place to the last
        if n > MANY_EDITS {
            let (from, to) = (keep[n - 1].0.start, keep.iter().map(|k| k.0.end).max().unwrap_or(0)); let mut new = text.slice(from..to).to_string();
            for (r, t) in &keep { new.replace_range(r.start - from..r.end - from, t); } keep = vec![(from..to, new)];
        }
        let mut act = crate::ui::edits::Act::start(&st, cx); act.edits(&keep, window, cx);
        st.update(cx, |s, cx| { let c = ((cur as isize + shift).max(0) as usize).min(s.text().len()); s.set_selected_range(c..c, cx); });
        self.act_done(act, cx); n
    }
    /// Keep the server's copy in step after an edit (cheap: only when the text changed), and on save.
    pub fn lsp_changed(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(info) = lsp::lang_info(path) else { return };
        let Some(d) = self.editors.docs.get(path) else { return };
        // the other servers that have it open (Laravel LSP)
        let key_root = self.project().map(|p| format!("{}::", p.root)).unwrap_or_default();
        let others: Vec<Arc<lsp::Server>> = self.lsp.servers.lock().unwrap().iter().filter(|(k, s)| k.starts_with(&key_root) && s.group != info.group && s.has(path)).map(|x| x.1.clone()).collect();
        let all: Vec<Arc<lsp::Server>> = self.lsp.server_of(path).into_iter().chain(others).collect();
        if all.is_empty() { return }
        // (the server's copy shares its pieces with the editor's text: only what this key changed is read and sent. One that wants the
        // whole text at each change gets it off the window's thread; an older text never comes after a newer one, `Text`)
        let text = text_now(d.state.read(cx).text());
        for s in all { if s.incremental() { s.sync(path, info.lang_id, &text); } else { let (p, t) = (path.to_string(), text.clone()); cx.background_executor().spawn(async move { s.sync(&p, info.lang_id, &t); }).detach(); } }
    }
    pub fn on_lsp(&mut self, ev: Event, cx: &mut Context<Self>) {
        if matches!(ev, Event::Status(..) | Event::Reading) { self.go.look = crate::ui::gotoui::LOOK; }
        match ev {
            Event::Diagnostics(uri, diags) => {
                let path = lsp::path_of(&uri);
                let _ = diags; self.show_problems(&path, cx); return
            }
            Event::Status(key, label, st) => {
                // a server (started again) runs: every open file of its project and language is opened in it, so
                // its errors show and its answers know them (a tab opened before it stopped included)
                if st == Status::Running {
                    let srv = self.lsp.servers.lock().unwrap().get(&key).cloned();
                    if let (Some((root, _, group)), Some(srv)) = (crate::core::lsp_project::parts(&key), srv) {
                        let pre = format!("{}/", root.trim_end_matches('/'));
                        for (p, d) in self.editors.docs.iter().filter(|(p, _)| p.starts_with(&pre)) { let Some(own) = lsp::lang_info(p) else { continue }; let at = crate::core::lsp_project::known(own.group, root, p); if crate::core::lsp_project::name(root, &at, group) != key { continue } if let Some(i) = Some(own).filter(|i| i.group == group).or_else(|| lsp::extra_info(&at, p).into_iter().find(|i| i.group == group)) { srv.sync(p, i.lang_id, &text_now(d.state.read(cx).text()));
                            // (0.9.1) its inlay hints, now that it runs
                            if lsp::lang_info(p).is_some_and(|i| i.group == group) { d.state.update(cx, |s, cx| s.refresh(cx)); } } }
                    }
                }
                // (its helper is here by now: set up from another device or project)
                if st == Status::Running { if let Some((root, _, g)) = crate::core::lsp_project::parts(&key) { if let Some(l) = crate::ui::installui::lang_of_group(g) { if self.inst.qs.iter().any(|q| q.root == root && q.lang == l) { self.inst_answered(&root.to_string(), l, cx); } } } }
                let runs = st == Status::Running; if matches!(st, Status::Missing(_)) { self.inst_missing(&key, cx); } if !matches!(st, Status::Running | Status::Starting) { self.says_ended(&key); } if st == Status::Stopped { self.lsp_status.remove(&key); } else { self.lsp_status.insert(key, (label, st)); }
                // Settings' list shows the change
                self.inst_list_old();
                if runs { self.sem_again(None, cx); }
                // (the status bar, the question over the editor, the helpers' menu and Settings: nothing else shows it)
                self.redraw(crate::ui::parts::STATUS.and(crate::ui::parts::CENTER).and(crate::ui::parts::OVER), cx); return
            }
            // a server asks the editor to change files (a quick fix's command)
            Event::ApplyEdit(edit, reply) => { self.lang.edits.push(crate::ui::langui::HelperEdit { edit, said: String::new(), then: Box::new(move |r, _, _| reply.applied(r.err().as_deref())) }); Self::helpers_soon(cx); }
            // (0.18.2) a page or a file it asks to show (ui/langui.rs, helpers_now)
            Event::Show(p, reply) => { self.lang.shows.push((p, reply)); Self::helpers_soon(cx); }
            Event::Said(id) => { self.helper_said(id, cx); return }
            Event::Reading => { self.redraw(crate::ui::parts::STATUS, cx); return }
            Event::Refresh(key, what) => {
                let g = self.lsp.servers.lock().unwrap().get(&key).cloned();
                if let Some(s) = g { if what == "inlayHint" { for (p, d) in self.editors.docs.iter() { if s.has(p) { d.state.update(cx, |s, cx| s.refresh(cx)); } } } else { self.sem_again(Some(&s), cx); } }
                return
            }
        }
        cx.notify();
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    /// Servers count columns in UTF-16 units; the editor in bytes and characters: an emoji is 2 / 4 / 1.
    #[test]
    fn positions_count_utf16_like_the_servers() {
        let t = Rope::from("$msg = \"üü\"; $total\n😀 x\n");
        let o = "$msg = \"üü\"; ".len();
        assert_eq!(lsp_pos(&t, o), lsp_types::Position { line: 0, character: 13 });
        assert_eq!(lsp_offset(&t, &lsp_types::Position { line: 0, character: 13 }), o);
        let x = t.to_string().find(" x").unwrap() + 1;
        assert_eq!(lsp_pos(&t, x), lsp_types::Position { line: 1, character: 3 });
        assert_eq!(editor_pos(&t, &lsp_types::Position { line: 1, character: 3 }), lsp_types::Position { line: 1, character: 2 });
        assert_eq!(lsp_offset(&t, &lsp_types::Position { line: 0, character: 999 }), "$msg = \"üü\"; $total".len());
        assert_eq!(lsp_offset(&t, &lsp_types::Position { line: 9, character: 0 }), t.len());
    }
}
