//! The editor's side of the language servers: completion, hover and go-to-definition providers, diagnostics, and
//! the status shown in the status bar (with Install when a server is missing), like lsp.ts + the status bar today.
//! A provider asks the hub for its server at every request, so a server stopped when idle or after a crash is
//! started again and every open tab works again (none keeps a dead server). Without a server, go to definition uses
//! Tern's own symbol reader where the project is (core/lsp_files.rs).
use crate::core::lsp::{self, Event, Hub, Status};
use crate::core::lsp_files;
use crate::ui::shell::Workspace;
use gpui_component::input::{CodeActionProvider, CompletionProvider, DefinitionProvider, EditorState, HoverProvider, InlayHintProvider, Rope, RopeExt};
use gpui_kit::{App, AppContext, Context, Entity, SharedString, Task, WeakEntity, Window};
use lsp_types::{CodeAction, CompletionContext, CompletionResponse, Hover, LocationLink};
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
/// The byte offset of a server's position (UTF-16 columns); past a line's end: its end.
pub fn lsp_offset(text: &Rope, p: &lsp_types::Position) -> usize {
    if p.line as usize >= text.lines_len() { return text.len() }
    let (ls, le) = (text.line_start_offset(p.line as usize), text.line_end_offset(p.line as usize));
    text.offset_utf16_to_offset(text.offset_to_offset_utf16(ls) + p.character as usize).clamp(ls, le)
}
/// A server's position as the editor counts it (characters).
fn editor_pos(text: &Rope, p: &lsp_types::Position) -> lsp_types::Position { text.offset_to_position(lsp_offset(text, p)) }
fn spots(v: &Value) -> Vec<Spot> {
    v.as_array().cloned().unwrap_or_else(|| if v.is_object() { vec![v.clone()] } else { vec![] }).iter().filter_map(|l| {
        let uri = l["uri"].as_str().or(l["targetUri"].as_str())?; let r = if l["targetSelectionRange"].is_object() { &l["targetSelectionRange"] } else { &l["range"] };
        Some((lsp::path_of(uri), r["start"]["line"].as_u64()? as u32, r["start"]["character"].as_u64().unwrap_or(0) as u32))
    }).collect()
}
fn defs_spots(d: Vec<lsp_files::Def>) -> Vec<Spot> { d.into_iter().map(|d| (d.path, d.line.saturating_sub(1) as u32, 0)).collect() }

/// One open editor's provider: completion, hover and definitions from its language's server (asked for each time:
/// started again when it stopped), definitions from the symbol reader when there is none.
pub struct Provider { hub: Arc<Hub>, tx: futures::channel::mpsc::UnboundedSender<Event>, root: String, own: String, pub path: String, lang_id: Option<&'static str>,
    /// the places of the last definitions answer (more than one: Tern lists them instead of opening the first)
    many: Arc<Mutex<Vec<Spot>>>,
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
        let (text, path, method) = (lsp::Text::new(text.to_string()), self.path.clone(), method.to_string());
        Some(cx.background_spawn(async move {
            let srv = soon.get().await.ok_or_else(|| anyhow::anyhow!("no language server"))?;
            srv.ask(&path, lang_id, &text, &method, p).await.map_err(|e| anyhow::anyhow!(e))
        }))
    }
}
impl Provider {
    /// The project's other servers for this file (Laravel LSP), running; each asked the same question, told the text.
    fn ask_extras(&self, method: &str, text: &Rope, offset: usize, extra: Value, cx: &mut App) -> Option<Task<Vec<Value>>> {
        let lang_id = self.lang_id?;
        let list = self.hub.extras(&self.root, &self.path, &self.tx);
        if list.is_empty() { return None }
        let pos = lsp_pos(text, offset);
        let mut p = json!({"textDocument": {"uri": lsp::uri_of(&self.path)}, "position": {"line": pos.line, "character": pos.character}});
        if let (Some(o), Some(e)) = (p.as_object_mut(), extra.as_object()) { for (k, v) in e { o.insert(k.clone(), v.clone()); } }
        let (text, path, method) = (lsp::Text::new(text.to_string()), self.path.clone(), method.to_string());
        Some(cx.background_spawn(async move {
            let mut out = vec![];
            for r in futures::future::join_all(list.iter().map(|s| s.ask(&path, lang_id, &text, &method, p.clone()))).await { if let Ok(v) = r { out.push(v); } }
            out
        }))
    }
}
fn completion_items(v: Value) -> Vec<lsp_types::CompletionItem> { match serde_json::from_value::<Option<CompletionResponse>>(v).ok().flatten() { Some(CompletionResponse::Array(a)) => a, Some(CompletionResponse::List(l)) => l.items, None => vec![] } }
impl CompletionProvider for Provider {
    fn completions(&self, text: &Rope, offset: usize, trigger: CompletionContext, _: &mut Window, cx: &mut App) -> Task<anyhow::Result<CompletionResponse>> {
        let t = self.ask("textDocument/completion", text, offset, json!({"context": trigger}), cx);
        // Laravel LSP's too (routes, views, config keys), after the PHP server's
        let more = self.ask_extras("textDocument/completion", text, offset, json!({"context": trigger}), cx);
        if t.is_none() && more.is_none() { return Task::ready(Ok(CompletionResponse::Array(vec![]))) }
        cx.background_spawn(async move {
            let mut items = match t { Some(t) => completion_items(t.await.unwrap_or(Value::Null)), None => vec![] };
            if let Some(m) = more { for v in m.await { items.extend(completion_items(v)); } }
            Ok(CompletionResponse::Array(items))
        })
    }
    fn is_completion_trigger(&self, _offset: usize, new_text: &str, _cx: &mut App) -> bool {
        self.lang_id.is_some() && new_text.chars().last().is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.' || c == '$' || c == '>' || c == ':' || c == '\\' || c == '/')
    }
}
impl HoverProvider for Provider {
    fn hover(&self, text: &Rope, offset: usize, _: &mut Window, cx: &mut App) -> Task<anyhow::Result<Option<Hover>>> {
        let Some(t) = self.ask("textDocument/hover", text, offset, json!({}), cx) else { return Task::ready(Ok(None)) };
        let text = text.clone();
        cx.background_spawn(async move { Ok(serde_json::from_value::<Option<Hover>>(t.await?).ok().flatten().map(|mut h| { if let Some(r) = h.range.as_mut() { r.start = editor_pos(&text, &r.start); r.end = editor_pos(&text, &r.end); } h })) })
    }
}
impl DefinitionProvider for Provider {
    /// (0.18.0) A web address, or a path that is there, is a link in any file; everything else goes to its declaration.
    fn definitions(&self, text: &Rope, offset: usize, window: &mut Window, cx: &mut App) -> Task<anyhow::Result<Vec<LocationLink>>> {
        use crate::core::opener;
        // what ⌘ over the last link said goes; a file's full path shows once it is found (below)
        let (ws, at_ptr, handle) = (self.ws.clone(), window.mouse_position(), window.window_handle());
        window.defer(cx, { let ws = ws.clone(); move |window, cx| { let _ = ws.update(cx, |w, cx| w.editor_tip(None, at_ptr, window, cx)); } });
        let (line, at) = crate::ui::opener::line_at(text, offset); let code = crate::ui::opener::is_code(&self.path);
        let found = opener::links_at(&line, at, code);
        if found.is_empty() { return self.declarations(text, offset, cx) }
        let start = offset.min(text.len()) - at; let text2 = text.clone();
        let link = move |r: &std::ops::Range<usize>, target: &str| -> Option<LocationLink> {
            let pos = |o: usize| text2.offset_to_position(start + o); let z = lsp_types::Range::default();
            Some(LocationLink { origin_selection_range: Some(lsp_types::Range { start: pos(r.start), end: pos(r.end) }), target_uri: format!("{}{}", crate::ui::opener::EDITOR_LINK, opener::percent_encode(target)).parse().ok()?, target_range: z, target_selection_range: z })
        };
        if let Some((r, u)) = found.first().filter(|x| opener::is_web(&x.1)) { self.many.lock().unwrap().clear(); return Task::ready(Ok(link(r, u).into_iter().collect())) }
        let (root, own, near) = (self.root.clone(), self.own.clone(), self.path.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default());
        let (rest, many) = (self.declarations(text, offset, cx), self.many.clone());
        let looked = cx.background_spawn(async move {
            for (r, target) in &found {
                let f = opener::resolve(&opener::Ask { target: target.clone(), root: root.clone(), own: own.clone(), near: vec![near.clone()], exact: true, ..Default::default() }).unwrap_or_default();
                // (in code a folder is a module: `import './components'` goes to its declaration)
                if f.kind == opener::Kind::File || (f.kind == opener::Kind::Dir && !code) { drop(rest); many.lock().unwrap().clear(); return Ok((f.paths.into_iter().next(), link(r, target).into_iter().collect::<Vec<_>>())) }
            }
            rest.await.map(|l| (None, l))
        });
        cx.spawn(async move |cx| {
            let (path, links) = looked.await?;
            if let Some(p) = path { let _ = cx.update_window(handle, |_, window, cx| { let _ = ws.update(cx, |w, cx| w.editor_tip(Some(&p), at_ptr, window, cx)); }); }
            anyhow::Ok(links)
        })
    }
}
impl Provider {
    fn declarations(&self, text: &Rope, offset: usize, cx: &mut App) -> Task<anyhow::Result<Vec<LocationLink>>> {
        let many = self.many.clone();
        let link = |(p, l, c): &Spot| -> Option<LocationLink> { let uri: lsp_types::Uri = lsp::uri_of(p).parse().ok()?; let at = lsp_types::Position { line: *l, character: *c }; let r = lsp_types::Range { start: at, end: at }; Some(LocationLink { origin_selection_range: None, target_uri: uri, target_range: r, target_selection_range: r }) };
        let word = text.word_range(offset.min(text.len())).or_else(|| text.word_range(offset.saturating_sub(1))).map(|r| text.slice(r).to_string());
        // without a server's answer: the exact target (Composer's class map, an import's file), else every definition
        let pos = lsp_pos(text, offset);
        let (root, path, full) = (self.root.clone(), self.path.clone(), text.to_string());
        let fallback = move |w: &str| defs_spots(lsp_files::definitions_at(&root, &path, &full, pos.line, pos.character, w));
        let more = self.ask_extras("textDocument/definition", text, offset, json!({}), cx);
        if let Some(t) = self.ask("textDocument/definition", text, offset, json!({}), cx) {
            let word = word.clone();
            return cx.background_spawn(async move {
                let s = match t.await {
                    // a Location / Location[] / LocationLink[]: all as places (the jump itself is Tern's: show_document)
                    Ok(v) => spots(&v),
                    // the server being started did not start after all: as with none
                    Err(e) if e.to_string() == "no language server" => vec![],
                    Err(e) => return Err(e),
                };
                // nothing: the project's other servers (Laravel LSP: `view('home')` to its Blade file), then Tern's own readers
                let s = if s.is_empty() { match more { Some(m) => m.await.iter().flat_map(spots).collect(), None => vec![] } } else { s };
                let s = if s.is_empty() { word.as_deref().map(&fallback).unwrap_or_default() } else { s };
                *many.lock().unwrap() = s.clone();
                Ok(s.iter().filter_map(link).collect())
            })
        }
        // no server: from where the project is (never on the window's thread)
        let Some(word) = word else { return Task::ready(Ok(vec![])) };
        cx.background_spawn(async move {
            let s = fallback(&word); *many.lock().unwrap() = s.clone();
            Ok(s.iter().filter_map(link).collect())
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
        let (t, path, rope) = (lsp::Text::new(text.to_string()), self.path.clone(), text.clone());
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
        let (Some(lang_id), Some(soon)) = (self.lang_id, self.hub.server_soon(&self.root, &self.path, &self.tx)) else { return Task::ready(Ok(vec![])) };
        let text = _state.read(cx).text().clone();
        let (a, b) = (lsp_pos(&text, range.start), lsp_pos(&text, range.end));
        // the problems on those lines go with the question (a server offers fixes for them)
        let diags: Vec<lsp_types::Diagnostic> = self.hub.file_diags(&self.path).into_iter().filter(|d| d.range.start.line <= b.line && d.range.end.line >= a.line).collect();
        let (path, t, ws) = (self.path.clone(), lsp::Text::new(text.to_string()), self.ws.clone());
        // (0.9.1) the file's other helpers (Ruff) answer too (ui/langextra.rs): "No quick fixes" only when none of them does
        let extras = !self.hub.extras(&self.root, &self.path, &self.tx).is_empty();
        window.spawn(cx, async move |cx| {
            let ask = cx.background_executor().spawn(async move {
                let srv = soon.get().await.ok_or_else(|| anyhow::anyhow!("no language server"))?;
                let v = srv.ask(&path, lang_id, &t, "textDocument/codeAction", json!({"textDocument": {"uri": lsp::uri_of(&path)}, "range": {"start": a, "end": b}, "context": {"diagnostics": diags, "triggerKind": 1}})).await.map_err(|e| anyhow::anyhow!(e))?;
                Ok(code_actions_of(&v))
            });
            let list: anyhow::Result<Vec<CodeAction>> = ask.await;
            if !extras && list.as_ref().map(|l| l.is_empty()).unwrap_or(true) { let msg = match &list { Err(e) => e.to_string(), _ => "No quick fixes here".to_string() }; let _ = cx.update(|_, cx| ws.update(cx, |w, cx| w.flash(&msg, cx))); }
            list
        })
    }
    /// A chosen action: its edit (resolved first when the server sends it on request), then its command.
    fn perform_code_action(&self, _state: Entity<EditorState>, action: CodeAction, _push_to_history: bool, window: &mut Window, cx: &mut App) -> Task<anyhow::Result<()>> {
        let (hub, root, path, tx, ws) = (self.hub.clone(), self.root.clone(), self.path.clone(), self.tx.clone(), self.ws.clone());
        window.spawn(cx, async move |cx| {
            let srv = hub.server_soon(&root, &path, &tx);
            let mut action = action;
            if action.edit.is_none() && action.command.is_none() {
                if let Some(srv) = match srv { Some(s) => s.get().await, None => None } {
                    if let Ok(Ok(v)) = srv.request("codeAction/resolve", serde_json::to_value(&action).unwrap_or_default()).await { if let Ok(a) = serde_json::from_value::<CodeAction>(v) { action = a; } }
                }
            }
            if let Some(edit) = &action.edit { let e = serde_json::to_value(edit).unwrap_or_default(); cx.update(|window, cx| { let _ = ws.update(cx, |w, cx| { w.apply_workspace_edit(&e, window, cx); cx.notify(); }); })?; }
            if let Some(c) = &action.command {
                if let Some(srv) = hub.server_soon(&root, &path, &tx) { if let Some(srv) = srv.get().await { let _ = srv.request("workspace/executeCommand", json!({"command": c.command, "arguments": c.arguments})).await; } }
            }
            Ok(())
        })
    }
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
        let root = self.project().map(|p| p.root.clone()).unwrap_or_default(); if root == self.lang.opened { return }
        self.lang.opened = root.clone(); if root.is_empty() { return } self.lang_setup(); self.lsp.open_project(&root, &self.lsp_tx);
    }
    /// Attach a newly opened file to its language server (started on first use); without one, ⌘-click uses the symbol reader.
    pub fn attach_lsp(&mut self, path: &str, state: &Entity<EditorState>, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        // (each project's JDK, as Settings say now: jdtls starts with it)
        self.lang_setup();
        let info = lsp::lang_info(path);
        // started now (diagnostics come), told the file's text
        if let (Some(info), Some(srv)) = (info, info.and_then(|_| self.lsp.server(&root, path, &self.lsp_tx))) { srv.sync(path, info.lang_id, &state.read(cx).text().to_string()); }
        // and the project's other servers for it (Laravel LSP): they hear the file too
        for x in self.lsp.extras(&root, path, &self.lsp_tx) { if let Some(i) = info { x.sync(path, i.lang_id, &state.read(cx).text().to_string()); } }
        self.lang.hints_on.set(self.saved.settings.inlay_hints);
        let p = Rc::new(Provider { hub: self.lsp.clone(), tx: self.lsp_tx.clone(), root, own: self.worktree_at(path), path: path.to_string(), lang_id: info.map(|i| i.lang_id), many: Default::default(), ws: cx.weak_entity(),
            hints: self.lang.hints_on.clone(), state: state.downgrade(), hint_rows: Default::default() });
        if info.is_some() { self.lang.hint_rows.insert(path.to_string(), p.hint_rows.clone()); }
        let (ws, many, here) = (cx.weak_entity(), p.many.clone(), path.to_string());
        state.update(cx, |s, _| {
            let l = s.lsp_mut();
            if info.is_some() { l.completion_provider = Some(p.clone()); l.hover_provider = Some(p.clone()); l.inlay_hint_provider = Some(p.clone()); if l.code_action_providers.is_empty() { l.code_action_providers.push(p.clone()); } crate::ui::langextra::add_to(l, p.hub.clone(), p.tx.clone(), p.root.clone(), p.path.clone(), p.lang_id, p.ws.clone()); }
            l.definition_provider = Some(p.clone());
            l.show_document = Some(Rc::new(move |params: &lsp_types::ShowDocumentParams, window: &mut Window, cx: &mut App| {
                if let Some(l) = params.uri.as_str().strip_prefix(crate::ui::opener::EDITOR_LINK) {
                    let (l, ws, from, at) = (crate::core::opener::percent_decode(l), ws.clone(), crate::ui::opener::Source::File(here.clone()), window.mouse_position());
                    window.defer(cx, move |window, cx| { let _ = ws.update(cx, |w, cx| w.open_target(&l, from, at, window, cx)); });
                    return true
                }
                let path = lsp::path_of(params.uri.as_str()); let at = params.selection.map(|r| r.start).unwrap_or_default();
                let list = many.lock().unwrap().clone();
                // after the editor's own update (it asks from inside it: the jump reads and moves that editor)
                let ws = ws.clone();
                window.defer(cx, move |window, cx| { let _ = ws.update(cx, |w, cx| {
                    // a name defined in several places: all of them, to choose from (never only the first)
                    if list.len() > 1 && list.iter().any(|x| x.0 == path && x.1 == at.line) { w.show_places("definitions", list, window, cx); }
                    else { w.jump_to(&path, Jump::At(at.line as usize + 1, at.character), window, cx); }
                }); });
                true
            }));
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
    pub fn show_places(&mut self, what: &str, places: Vec<Spot>, window: &mut Window, cx: &mut Context<Self>) {
        let mut texts: Vec<Option<String>> = places.iter().map(|(p, l, _)| self.editors.docs.get(p).map(|d| d.state.read(cx).text().slice_line(*l as usize).to_string().trim().chars().take(300).collect())).collect();
        let ask: Vec<(String, usize)> = places.iter().zip(&texts).filter(|(_, t)| t.is_none()).map(|((p, l, _), _)| (p.clone(), *l as usize + 1)).collect();
        // (Find Usages without a server: said above the list, "Text matches for …")
        let note = what.starts_with("Text matches").then(|| what.to_string());
        cx.spawn_in(window, async move |w, cx| {
            let got = cx.background_executor().spawn(async move { lsp_files::lines(&ask) }).await;
            let mut got = got.into_iter();
            for t in texts.iter_mut() { if t.is_none() { *t = Some(got.next().unwrap_or_default()); } }
            let _ = w.update_in(cx, |w, window, cx| {
                w.open_overlay("search", window, cx);
                if let Some(o) = w.overlay.as_mut() { o.tab = "text".into(); o.fixed = true; o.sr.note = note;
                    o.hits = places.iter().zip(texts).map(|((p, l, c), t)| json!({"path": p, "line": *l as usize + 1, "col": *c as usize + 1, "text": t.unwrap_or_default()})).collect(); }
                cx.notify();
            });
        }).detach();
    }
    /// ⌘B: the definition (one: opened; several: listed; none: said). With a language server it answers; without,
    /// Tern's symbol reader where the project is, off the window's thread.
    pub fn goto_declaration(&mut self, path: &str, st: &Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let (text, off) = { let s = st.read(cx); (s.text().clone(), s.cursor()) };
        let word = text.word_range(off.min(text.len())).or_else(|| text.word_range(off.saturating_sub(1))).map(|r| text.slice(r).to_string()).unwrap_or_default();
        let srv = lsp::lang_info(path).and_then(|i| self.lsp.server_soon(&root, path, &self.lsp_tx).map(|s| (s, i)));
        let ask: Task<Vec<Spot>> = match srv {
            Some((soon, info)) => {
                let pos = lsp_pos(&text, off);
                let (t, p, r, wd) = (lsp::Text::new(text.to_string()), path.to_string(), root.clone(), word.clone());
                cx.background_spawn(async move {
                    // (a server being started is waited for here; none after all: the symbol reader)
                    let fallback = |t: &str| if wd.is_empty() { vec![] } else { defs_spots(lsp_files::definitions_at(&r, &p, t, pos.line, pos.character, &wd)) };
                    let Some(srv) = soon.get().await else { return fallback(&t) };
                    let s = match srv.ask(&p, info.lang_id, &t, "textDocument/definition", json!({"textDocument": {"uri": lsp::uri_of(&p)}, "position": {"line": pos.line, "character": pos.character}})).await { Ok(v) => spots(&v), _ => vec![] };
                    // nothing from the server (still indexing, or it does not know): Tern's own readers
                    if s.is_empty() { fallback(&t) } else { s }
                })
            }
            None if word.is_empty() => return,
            None => { let (r, wd, p, t) = (root.clone(), word.clone(), path.to_string(), text.to_string()); let pos = lsp_pos(&text, off); cx.background_spawn(async move { defs_spots(lsp_files::definitions_at(&r, &p, &t, pos.line, pos.character, &wd)) }) }
        };
        cx.spawn_in(window, async move |w, cx| {
            let found = ask.await;
            let _ = w.update_in(cx, |w, window, cx| match found.len() {
                0 => w.flash(&format!("No declaration found for “{word}”"), cx),
                1 => { let (p, l, c) = found[0].clone(); w.jump_to(&p, Jump::At(l as usize + 1, c), window, cx); }
                _ => w.show_places("definitions", found, window, cx),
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
        st.update(cx, |s, cx| {
            let text = s.text().clone(); let cur = s.cursor();
            // from the end back, several at one place in the server's order (lsp_files::edit_order)
            let keep = lsp_files::edit_order(edits.iter().map(|e| (lsp_offset(&text, &e.range.start), lsp_offset(&text, &e.range.end), e.new_text.as_str())).collect());
            let shift: isize = keep.iter().filter(|(_, b, _)| *b <= cur).map(|(a, b, t)| t.len() as isize - (b - a) as isize).sum();
            let as_editor: Vec<lsp_types::TextEdit> = keep.iter().map(|(a, b, t)| lsp_types::TextEdit { range: lsp_types::Range { start: text.offset_to_position(*a), end: text.offset_to_position(*b) }, new_text: t.to_string() }).collect();
            s.apply_lsp_edits(&as_editor, window, cx);
            let c = (cur as isize + shift).max(0) as usize; let c = c.min(s.text().len());
            s.set_selected_range(c..c, cx);
            keep.len()
        })
    }
    /// Keep the server's copy in step after an edit (cheap: only when the text changed), and on save.
    pub fn lsp_changed(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(info) = lsp::lang_info(path) else { return };
        let Some(d) = self.editors.docs.get(path) else { return };
        // the other servers that have it open (Laravel LSP)
        let key_root = self.project().map(|p| format!("{}::", p.root)).unwrap_or_default();
        let others: Vec<Arc<lsp::Server>> = self.lsp.servers.lock().unwrap().iter().filter(|(k, s)| k.starts_with(&key_root) && s.group != info.group && s.has(path)).map(|x| x.1.clone()).collect();
        let all: Vec<Arc<lsp::Server>> = self.lsp.server_of(path).into_iter().chain(others).collect();
        // (the text is only copied when a server is told)
        if all.is_empty() { return }
        let text = d.state.read(cx).text().to_string();
        for s in all { s.sync(path, info.lang_id, &text); }
    }
    pub fn on_lsp(&mut self, ev: Event, cx: &mut Context<Self>) {
        match ev {
            Event::Diagnostics(uri, diags) => {
                let path = lsp::path_of(&uri);
                // the server counts columns in UTF-16, the editor in characters
                // every server's problems for the file (two for a Laravel project's PHP)
                let _ = diags; let all = self.lsp.file_diags(&path);
                if let Some(d) = self.editors.docs.get(&path) { d.state.update(cx, |s, cx| { let text = s.text().clone(); if let Some(set) = s.diagnostics_mut() { set.clear(); for mut x in all { x.range.start = editor_pos(&text, &x.range.start); x.range.end = editor_pos(&text, &x.range.end); set.push(x); } } cx.notify(); }); }
                self.lsp_diag.insert(path, 0);
            }
            Event::Status(key, label, st) => {
                // a server (started again) runs: every open file of its project and language is opened in it, so
                // its errors show and its answers know them (a tab opened before it stopped included)
                if st == Status::Running {
                    let srv = self.lsp.servers.lock().unwrap().get(&key).cloned();
                    if let (Some((root, _, group)), Some(srv)) = (crate::core::lsp_project::parts(&key), srv) {
                        let pre = format!("{}/", root.trim_end_matches('/'));
                        for (p, d) in self.editors.docs.iter().filter(|(p, _)| p.starts_with(&pre)) { let Some(own) = lsp::lang_info(p) else { continue }; let at = crate::core::lsp_project::known(own.group, root, p); if crate::core::lsp_project::name(root, &at, group) != key { continue } if let Some(i) = Some(own).filter(|i| i.group == group).or_else(|| lsp::extra_info(&at, p).into_iter().find(|i| i.group == group)) { srv.sync(p, i.lang_id, &d.state.read(cx).text().to_string());
                            // (0.9.1) its inlay hints, now that it runs
                            if lsp::lang_info(p).is_some_and(|i| i.group == group) { d.state.update(cx, |s, cx| s.refresh(cx)); } } }
                    }
                }
                if st == Status::Stopped { self.lsp_status.remove(&key); } else { self.lsp_status.insert(key, (label, st)); }
                // Settings' list shows the change
                self.lang.report = None;
            }
            // a server asks the editor to change files (a quick fix's command)
            Event::ApplyEdit(edit, reply) => { self.lang.edits.push(crate::ui::langui::HelperEdit { edit, said: "", then: Box::new(move |r, _, _| reply.applied(r.err().as_deref())) }); Self::helpers_soon(cx); }
            // (0.18.2) a page or a file it asks to show (ui/langui.rs, helpers_now)
            Event::Show(p, reply) => { self.lang.shows.push((p, reply)); Self::helpers_soon(cx); }
            // (its messages and how far it is are kept: Hub::said, Hub::message, Hub::reading. A question with choices is answered
            // here as closed until the window shows them)
            Event::Said(id) => { self.lsp.answer(id, None); return }
            Event::Reading(_) => { self.redraw(crate::ui::parts::STATUS, cx); return }
            Event::Refresh(key, what) => {
                if what == "inlayHint" { let g = self.lsp.servers.lock().unwrap().get(&key).cloned(); if let Some(s) = g { for (p, d) in self.editors.docs.iter() { if s.has(p) { d.state.update(cx, |s, cx| s.refresh(cx)); } } } }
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
