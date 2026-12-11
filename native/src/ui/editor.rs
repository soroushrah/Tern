//! The editor area (EditorArea.tsx): file tabs with badge, unsaved / Claude dot and close; breadcrumbs; the code editor.
use crate::core::fsx;
use crate::theme::{Theme, MONO};
use crate::ui::kit::*;
use crate::ui::tree::file_badge;
use gpui_component::input::{Editor, EditorState, InputEvent};
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, App, Context, Entity, FontWeight, SharedString, Subscription, Window};
use crate::ui::kit::px;
use std::collections::HashMap;

/// The editor's language name for a file kind (tree-sitter grammars bundled with gpui-component).
pub fn language_for(path: &str) -> &'static str {
    match fsx::kind_of(path) {
        "php" => "php", "blade" | "html" | "xml" | "vue" => "html", "java" => "java", "kt" => "kotlin", "js" => "javascript", "ts" => "typescript", "tsx" => "tsx",
        "py" => "python", "rs" => "rust", "json" => "json", "md" => "markdown", "yml" => "yaml", "sql" => "sql", "toml" => "toml", "css" => "css", "sh" | "env" | "props" => "bash",
        _ => "text",
    }
}

pub struct Doc { pub state: Entity<EditorState>, pub saved: String, _sub: Subscription }

#[derive(Default)]
pub struct Editors { pub docs: HashMap<String, Doc> }

impl Editors {
    /// The document for a file, opened (read from disk) the first time.
    pub fn open<V: 'static>(&mut self, path: &str, window: &mut Window, cx: &mut Context<V>, on_change: impl Fn(&mut V, &str, &mut Context<V>) + 'static) -> Result<(), String> {
        if self.docs.contains_key(path) { return Ok(()) }
        let text = fsx::read_file(std::path::Path::new(path))?;
        let lang = language_for(path);
        let t2 = text.clone();
        let state = cx.new(|cx| EditorState::new(window, cx).language(lang).default_value(t2));
        let p = path.to_string();
        let sub = cx.subscribe(&state, move |v, _st, ev: &InputEvent, cx| { if matches!(ev, InputEvent::Change) { on_change(v, &p, cx); } });
        self.docs.insert(path.to_string(), Doc { state, saved: text, _sub: sub });
        Ok(())
    }
    /// Open a file whose text came from elsewhere (another Mac).
    pub fn open_text<V: 'static>(&mut self, path: &str, text: String, window: &mut Window, cx: &mut Context<V>, on_change: impl Fn(&mut V, &str, &mut Context<V>) + 'static) {
        if self.docs.contains_key(path) { return }
        let lang = language_for(path);
        let t2 = text.clone();
        let state = cx.new(|cx| EditorState::new(window, cx).language(lang).default_value(t2));
        let p = path.to_string();
        let sub = cx.subscribe(&state, move |v, _st, ev: &InputEvent, cx| { if matches!(ev, InputEvent::Change) { on_change(v, &p, cx); } });
        self.docs.insert(path.to_string(), Doc { state, saved: text, _sub: sub });
    }
    /// New text of a file from another Mac: shown unless you have unsaved edits in it.
    pub fn reload_text<V: 'static>(&mut self, path: &str, text: String, window: &mut Window, cx: &mut Context<V>) {
        let Some(d) = self.docs.get_mut(path) else { return };
        if d.state.read(cx).value().as_ref() != d.saved || text == d.saved { return }
        d.state.update(cx, |s, cx| s.set_value(text.clone(), window, cx)); d.saved = d.state.read(cx).value().to_string();
    }
    pub fn is_dirty(&self, path: &str, cx: &App) -> bool { self.docs.get(path).is_some_and(|d| d.state.read(cx).value().as_ref() != d.saved) }
    pub fn save(&mut self, path: &str, cx: &App) -> Result<(), String> {
        let Some(d) = self.docs.get_mut(path) else { return Ok(()) };
        let text = d.state.read(cx).value().to_string();
        fsx::write_file(path, &text)?; d.saved = text; Ok(())
    }
    pub fn close(&mut self, path: &str) { self.docs.remove(path); }
    /// Files changed on disk (by Claude, git, a checkpoint) reload in the editor unless they have unsaved edits.
    pub fn reload_clean<V: 'static>(&mut self, window: &mut Window, cx: &mut Context<V>) {
        for (path, d) in self.docs.iter_mut() {
            if d.state.read(cx).value().as_ref() != d.saved { continue }
            let Ok(disk) = fsx::read_file(std::path::Path::new(path)) else { continue };
            if disk != d.saved { d.state.update(cx, |s, cx| s.set_value(disk.clone(), window, cx)); d.saved = d.state.read(cx).value().to_string(); }
        }
    }
    /// Save every unsaved file (before Claude reads the project).
    pub fn save_all(&mut self, cx: &App) { let paths: Vec<String> = self.docs.keys().cloned().collect(); for p in paths { if self.is_dirty(&p, cx) { let _ = self.save(&p, cx); } } }
}

pub fn tabs_bar(t: &Theme, root: &str, tabs: &[String], active: Option<&str>, dirty: &dyn Fn(&str) -> bool, claude: &[String], on: &dyn Fn(gpui_kit::Stateful<gpui_kit::Div>, String) -> gpui_kit::Stateful<gpui_kit::Div>, close: &dyn Fn(gpui_kit::Stateful<gpui_kit::Div>, String) -> gpui_kit::Stateful<gpui_kit::Div>) -> AnyElement {
    let _ = root;
    div().h(px(44.)).flex_none().flex().items_center().gap(px(4.)).px(px(8.)).border_b_1().border_color(t.bd).overflow_hidden()
        .children(tabs.iter().map(|p| {
            let is = Some(p.as_str()) == active; let name = p.rsplit('/').next().unwrap_or(p).to_string();
            let tab = div().id(SharedString::from(format!("tab:{p}"))).relative().child(probe(format!("tab:{p}"))).h(px(32.)).flex().items_center().gap(px(8.)).pl(px(10.)).pr(px(8.)).rounded(px(9.)).text_color(t.mu).whitespace_nowrap()
                .when(is, |d| d.bg(t.island2).text_color(t.tx).font_weight(FontWeight::MEDIUM))
                .child(file_badge(p, 22.)).child(name)
                .when(claude.contains(p), |d| d.child(div().size(px(6.)).rounded(px(3.)).bg(t.clay)))
                .when(!claude.contains(p) && dirty(p), |d| d.child(div().size(px(6.)).rounded(px(3.)).bg(t.amber)))
                .child(close(div().id(SharedString::from(format!("x:{p}"))).flex().rounded(px(5.)).hover(|s| s.bg(t.bd2)).child(icon("x", 14., t.fa)), p.clone()));
            on(tab, p.clone())
        })).into_any_element()
}

pub fn crumbs(t: &Theme, root: &str, active: &str) -> AnyElement {
    let rel = active.strip_prefix(&format!("{root}/")).unwrap_or(active);
    let parts: Vec<&str> = rel.split('/').collect(); let n = parts.len();
    div().h(px(30.)).flex_none().flex().items_center().gap(px(6.)).px(px(16.)).text_size(px(13.)).text_color(t.fa)
        .children(parts.into_iter().enumerate().map(|(i, c)| div().flex().items_center().gap(px(6.)).when(i > 0, |d| d.child(icon("chev", 11., t.fa))).child(div().when(i == n - 1, |d| d.text_color(t.tx)).child(c.to_string()))))
        .into_any_element()
}

pub fn editor_view(state: &Entity<EditorState>, font_size: f32) -> AnyElement {
    div().flex_1().min_h_0().font_family(MONO).text_size(px(font_size)).child(Editor::new(state).bordered(false).h_full()).into_any_element()
}
