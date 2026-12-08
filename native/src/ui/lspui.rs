//! The editor's side of the language servers: completion, hover and go-to-definition providers, diagnostics, and
//! the status shown in the status bar (with Install when a server is missing), like lsp.ts + the status bar today.
use crate::core::lsp::{self, Event, Server, Status};
use crate::ui::shell::Workspace;
use gpui_component::input::{CompletionProvider, DefinitionProvider, EditorState, HoverProvider, Rope, RopeExt};
use gpui_kit::{App, AppContext, Context, Entity, Task, Window};
use lsp_types::{CompletionContext, CompletionResponse, GotoDefinitionResponse, Hover, LocationLink};
use serde_json::{json, Value};
use std::rc::Rc;
use std::sync::Arc;

pub struct Provider { pub srv: Arc<Server>, pub path: String, pub lang_id: &'static str }
impl Provider {
    fn ask(&self, method: &str, text: &Rope, offset: usize, extra: Value, cx: &mut App) -> Task<anyhow::Result<Value>> {
        self.srv.sync(&self.path, self.lang_id, &text.to_string());
        let pos = text.offset_to_position(offset);
        let mut p = json!({"textDocument": {"uri": lsp::uri_of(&self.path)}, "position": {"line": pos.line, "character": pos.character}});
        if let (Some(o), Some(e)) = (p.as_object_mut(), extra.as_object()) { for (k, v) in e { o.insert(k.clone(), v.clone()); } }
        let rx = self.srv.request(method, p);
        cx.background_spawn(async move { match rx.await { Ok(Ok(v)) => Ok(v), Ok(Err(e)) => Err(anyhow::anyhow!(e)), Err(_) => Err(anyhow::anyhow!("server stopped")) } })
    }
}
impl CompletionProvider for Provider {
    fn completions(&self, text: &Rope, offset: usize, trigger: CompletionContext, _: &mut Window, cx: &mut App) -> Task<anyhow::Result<CompletionResponse>> {
        let t = self.ask("textDocument/completion", text, offset, json!({"context": trigger}), cx);
        cx.background_spawn(async move { let v = t.await?; Ok(serde_json::from_value::<Option<CompletionResponse>>(v).ok().flatten().unwrap_or(CompletionResponse::Array(vec![]))) })
    }
    fn is_completion_trigger(&self, _offset: usize, new_text: &str, _cx: &mut App) -> bool {
        new_text.chars().last().is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.' || c == '$' || c == '>' || c == ':' || c == '\\' || c == '/')
    }
}
impl HoverProvider for Provider {
    fn hover(&self, text: &Rope, offset: usize, _: &mut Window, cx: &mut App) -> Task<anyhow::Result<Option<Hover>>> {
        let t = self.ask("textDocument/hover", text, offset, json!({}), cx);
        cx.background_spawn(async move { Ok(serde_json::from_value::<Option<Hover>>(t.await?).ok().flatten()) })
    }
}
impl DefinitionProvider for Provider {
    fn definitions(&self, text: &Rope, offset: usize, _: &mut Window, cx: &mut App) -> Task<anyhow::Result<Vec<LocationLink>>> {
        let t = self.ask("textDocument/definition", text, offset, json!({}), cx);
        cx.background_spawn(async move {
            let v = t.await?;
            Ok(match serde_json::from_value::<Option<GotoDefinitionResponse>>(v).ok().flatten() {
                Some(GotoDefinitionResponse::Scalar(l)) => vec![LocationLink { origin_selection_range: None, target_uri: l.uri, target_range: l.range, target_selection_range: l.range }],
                Some(GotoDefinitionResponse::Array(a)) => a.into_iter().map(|l| LocationLink { origin_selection_range: None, target_uri: l.uri, target_range: l.range, target_selection_range: l.range }).collect(),
                Some(GotoDefinitionResponse::Link(a)) => a,
                None => vec![],
            })
        })
    }
}

impl Workspace {
    /// Attach a newly opened file to its language server (started on first use).
    pub fn attach_lsp(&mut self, path: &str, state: &Entity<EditorState>, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let Some(info) = lsp::lang_info(path) else { return };
        let Some(srv) = self.lsp.server(&root, path, &self.lsp_tx) else { return };
        let text = state.read(cx).value().to_string();
        srv.sync(path, info.lang_id, &text);
        let p = Rc::new(Provider { srv, path: path.to_string(), lang_id: info.lang_id });
        let ws = cx.weak_entity();
        state.update(cx, |s, _| {
            let l = s.lsp_mut();
            l.completion_provider = Some(p.clone()); l.hover_provider = Some(p.clone()); l.definition_provider = Some(p.clone());
            l.show_document = Some(Rc::new(move |params: &lsp_types::ShowDocumentParams, window: &mut Window, cx: &mut App| {
                let path = lsp::path_of(params.uri.as_str()); let line = params.selection.map(|r| r.start.line as usize + 1).unwrap_or(1);
                ws.update(cx, |w, cx| { w.open_file(&path, window, cx); w.goto_line(&path, line, window, cx); }).is_ok()
            }));
        });
    }
    /// Keep the server's copy in step after an edit (cheap: only when the text changed), and on save.
    pub fn lsp_changed(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let Some(info) = lsp::lang_info(path) else { return };
        let key = format!("{root}::{}", info.group);
        let Some(srv) = self.lsp.servers.lock().unwrap().get(&key).cloned() else { return };
        if let Some(d) = self.editors.docs.get(path) { srv.sync(path, info.lang_id, &d.state.read(cx).value()); }
    }
    pub fn on_lsp(&mut self, ev: Event, cx: &mut Context<Self>) {
        match ev {
            Event::Diagnostics(uri, diags) => {
                let path = lsp::path_of(&uri);
                if let Some(d) = self.editors.docs.get(&path) { d.state.update(cx, |s, cx| { if let Some(set) = s.diagnostics_mut() { set.clear(); for x in diags { set.push(x); } } cx.notify(); }); }
                self.lsp_diag.insert(path, 0);
            }
            Event::Status(key, label, st) => { if st == Status::Stopped { self.lsp_status.remove(&key); } else { self.lsp_status.insert(key, (label, st)); } }
        }
        cx.notify();
    }
    pub fn install_lsp(&mut self, lang_key: &str, cx: &mut Context<Self>) {
        let lang = lang_key.rsplit("::").next().unwrap_or("");
        let Some(script) = lsp::install_script(lang) else { return };
        self.lsp.status.lock().unwrap().remove(lang_key); self.lsp_status.remove(lang_key);
        self.run_in_terminal(&format!("Install {}", match lang { "php" => "Intelephense", "ts" => "TypeScript server", "py" => "Pyright", _ => "rust-analyzer" }), script, cx);
        self.flash("Installing — reopen the file when it finishes", cx);
    }
}
