//! (0.9.1) The quick fixes and source actions of a file's other language helpers (Ruff next to basedpyright for
//! Python, Laravel LSP next to Intelephense for PHP), in the editor's Show Context Actions menu (⌥⏎ / ⌘.) with the
//! main helper's: each action goes back to the helper that offered it (resolved, its command run there).
use crate::core::lsp::{self, Event, Hub, Server};
use crate::ui::lspui::lsp_pos;
use crate::ui::shell::Workspace;
use gpui_component::input::{CodeActionProvider, EditorState};
use gpui_kit::{App, Entity, SharedString, Task, WeakEntity, Window};
use lsp_types::CodeAction;
use serde_json::json;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

pub struct ExtraActions { hub: Arc<Hub>, tx: futures::channel::mpsc::UnboundedSender<Event>, root: String, path: String, lang_id: &'static str, ws: WeakEntity<Workspace>,
    /// which helper offered each action of the last answer (by its title)
    from: Arc<Mutex<Vec<(String, Arc<Server>)>>> }

/// An editor's actions get the other helpers' too (Python and PHP files: the ones that can have them).
pub fn add_to(l: &mut gpui_component::input::Lsp, hub: Arc<Hub>, tx: futures::channel::mpsc::UnboundedSender<Event>, root: String, path: String, lang_id: Option<&'static str>, ws: WeakEntity<Workspace>) {
    let Some(lang_id) = lang_id else { return };
    if !matches!(lsp::lang_info(&path).map(|i| i.group), Some("py" | "php")) || l.code_action_providers.iter().any(|p| p.id().as_ref() == "tern-lsp-extra") { return }
    l.code_action_providers.push(Rc::new(ExtraActions { hub, tx, root, path, lang_id, ws, from: Default::default() }));
}

impl CodeActionProvider for ExtraActions {
    fn id(&self) -> SharedString { "tern-lsp-extra".into() }
    fn code_actions(&self, state: Entity<EditorState>, range: std::ops::Range<usize>, window: &mut Window, cx: &mut App) -> Task<anyhow::Result<Vec<CodeAction>>> {
        let list: Vec<_> = self.hub.extras(&self.root, &self.path, &self.tx).into_iter().filter(|s| crate::core::lsp_ask::helps(s.group, "textDocument/codeAction")).collect();
        let asked = crate::ui::codeacts::asked(); let family = asked.as_ref().and_then(|a| a.family());
        if list.is_empty() { let _ = self.ws.update(cx, |w, cx| crate::ui::codeacts::told(&asked, &Ok(0), w, window, cx)); return Task::ready(Ok(vec![])) }
        let text = state.read(cx).text().clone();
        let (a, b) = (lsp_pos(&text, range.start), lsp_pos(&text, range.end));
        let diags: Vec<lsp_types::Diagnostic> = self.hub.file_diags(&self.path).into_iter().filter(|d| d.range.start.line <= b.line && d.range.end.line >= a.line).collect();
        let (path, t, lang_id, from) = (self.path.clone(), crate::ui::lspui::text_now(&text), self.lang_id, self.from.clone());
        let ws = self.ws.clone();
        window.spawn(cx, async move |cx| {
            let out: anyhow::Result<Vec<CodeAction>> = cx.background_executor().spawn(async move {
                let mut out = vec![]; let mut by = vec![];
                for s in list {
                    if !s.can("codeActionProvider") { continue }
                    let Ok(l) = crate::ui::lspui::actions_of(&s, &path, lang_id, &t, a, b, &diags, family).await else { continue };
                    for x in l { by.push((x.title.clone(), s.clone())); out.push(x); }
                }
                *from.lock().unwrap() = by;
                Ok(out)
            }).await;
            let out = out.map(|l| match &asked { Some(a) => a.wanted(l), None => l }); let n = Ok(out.as_ref().map_or(0, |l| l.len()));
            let _ = cx.update(|window, cx| ws.update(cx, |w, cx| crate::ui::codeacts::told(&asked, &n, w, window, cx)));
            out
        })
    }
    fn perform_code_action(&self, _state: Entity<EditorState>, action: CodeAction, _push_to_history: bool, window: &mut Window, cx: &mut App) -> Task<anyhow::Result<()>> {
        let srv = self.from.lock().unwrap().iter().find(|x| x.0 == action.title).map(|x| x.1.clone());
        let ws = self.ws.clone();
        window.spawn(cx, async move |cx| {
            let Some(srv) = srv else { return Ok(()) };
            let mut action = action;
            if action.edit.is_none() && action.command.is_none() { if let Ok(Ok(v)) = srv.request("codeAction/resolve", serde_json::to_value(&action).unwrap_or_default()).await { if let Ok(a) = serde_json::from_value::<CodeAction>(v) { action = a; } } }
            if let Some(edit) = &action.edit { let e = serde_json::to_value(edit).unwrap_or_default(); cx.update(|window, cx| { let _ = ws.update(cx, |w, cx| { w.apply_workspace_edit(&e, window, cx); cx.notify(); }); })?; }
            if let Some(c) = &action.command { let _ = srv.request("workspace/executeCommand", json!({"command": c.command, "arguments": c.arguments})).await; }
            Ok(())
        })
    }
}
