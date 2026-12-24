//! (0.18.1) A project's own Run task, added or edited in a small form: its name and its command (Run → Add Task…, the
//! pencil on a row). Kept in the project's `.tern/tasks.json` (core/projtasks.rs), read and written where the project is.
use crate::core::projtasks::{self, Task};
use crate::theme::{Theme, MONO};
use crate::ui::kit::px;
use crate::ui::kit::*;
use crate::ui::shell::Workspace;
use gpui_component::input::{Input, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, FontWeight, Window};
use serde_json::{json, Value};

pub struct TaskForm {
    root: String,
    /// The name of the task edited (None: a new one), and the task when it has come.
    was: Option<String>, task: Option<Task>,
    pub name: Entity<InputState>, pub command: Entity<InputState>,
    /// Being read or saved.
    busy: bool, err: Option<String>,
}

/// A task just deleted: its project and name, and the text of the tasks file before and after it (None: an older Tern on
/// the project's machine does not say).
pub struct Gone { root: String, name: String, texts: Option<(String, String)> }

impl Workspace {
    /// Add Task… (`was` None), or the pencil on one of the project's tasks.
    pub fn task_form_open(&mut self, was: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let first = was.clone().unwrap_or_default();
        let name = cx.new(|cx| { let mut i = InputState::new(window, cx).placeholder("Name"); i.set_value(first, window, cx); i });
        let command = cx.new(|cx| InputState::new(window, cx).placeholder("Command"));
        self.open_overlay("runtask", window, cx);
        let at = if was.is_some() { &command } else { &name };
        at.update(cx, |i, cx| i.focus(window, cx));
        self.task_form = Some(TaskForm { root: root.clone(), was: was.clone(), task: None, name, command, busy: was.is_some(), err: None });
        if let Some(was) = was {
            self.task_call(&root, "get", json!({"name": was}), window, cx, |w, r, window, cx| {
                let got = r.and_then(|v| serde_json::from_value::<Task>(v).map_err(|e| e.to_string()));
                let Some(f) = w.task_form.as_mut() else { return };
                match got { Ok(t) => { let c = t.command.clone(); f.task = Some(t); f.command.update(cx, |i, cx| i.set_value(c, window, cx)); } Err(e) => f.err = Some(e) }
            });
        }
        cx.notify();
    }
    /// One action on the project's tasks, where the project is; its answer comes to the form it was asked from.
    fn task_call(&mut self, root: &str, op: &'static str, args: Value, window: &mut Window, cx: &mut Context<Self>, then: impl FnOnce(&mut Self, Result<Value, String>, &mut Window, &mut Context<Self>) + 'static) {
        let Some(form) = self.task_form.as_mut() else { return };
        form.busy = true; form.err = None;
        let (id, r) = (form.name.entity_id(), root.to_string());
        let task = cx.background_executor().spawn(async move { projtasks::call(&r, op, args) });
        cx.spawn_in(window, async move |w, cx| {
            let got = task.await;
            let _ = w.update_in(cx, |w, window, cx| {
                let Some(f) = w.task_form.as_mut().filter(|f| f.name.entity_id() == id) else { return };
                f.busy = false; then(w, got, window, cx); cx.notify();
            });
        }).detach();
    }
    /// Save (Enter): back to Run, with the task in its list.
    pub fn task_form_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = self.task_form.as_ref().filter(|f| !f.busy) else { return };
        // (a task that could not be read is never saved over with what is not known)
        if f.was.is_some() && f.task.is_none() { return }
        let (root, was) = (f.root.clone(), f.was.clone());
        let args = json!({"was": was, "name": f.name.read(cx).value().trim(), "command": f.command.read(cx).value().trim()});
        self.task_call(&root, "save", args, window, cx, Self::task_form_done);
        cx.notify();
    }
    pub(crate) fn task_form_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((root, was)) = self.task_form.as_ref().filter(|f| !f.busy).and_then(|f| Some((f.root.clone(), f.was.clone()?))) else { return };
        self.task_call(&root, "remove", json!({"name": was}), window, cx, |w, r, window, cx| {
            // (an older Tern there gives no text back: nothing to undo with)
            let gone = r.as_ref().ok().and_then(|v| Some((v[0].as_str()?.to_string(), v[1].as_str()?.to_string())));
            let name = w.task_form.as_ref().and_then(|f| f.was.clone()).unwrap_or_default(); let root = w.task_form.as_ref().map(|f| f.root.clone()).unwrap_or_default();
            let ok = r.is_ok(); w.task_form_done(r, window, cx);
            // (said in Run itself, which is open over the window: with Undo until it closes)
            if ok { w.task_gone = Some(Gone { root, name, texts: gone }); }
        });
        cx.notify();
    }
    /// Undo of a delete: the project's file as it was, unless someone changed it since.
    fn task_undo(&mut self, cx: &mut Context<Self>) {
        let Some(Gone { root, texts: Some((old, left)), .. }) = self.task_gone.take() else { return };
        let task = cx.background_executor().spawn({ let root = root.clone(); async move { projtasks::call(&root, "put_back", json!({"old": old, "left": left})) } });
        cx.spawn(async move |w, cx| { let r = task.await; let _ = w.update(cx, |w, cx| { w.load_run_info(cx); if let Err(e) = r { w.task_trouble = Some((root, e)); } cx.notify(); }); }).detach();
        cx.notify();
    }
    /// Run's line after a delete: what is gone, and Undo.
    pub fn task_gone_row(&self, t: &Theme, root: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let g = self.task_gone.as_ref().filter(|g| g.root == root)?;
        Some(div().flex_none().px(px(14.)).border_t_1().border_color(t.bd).text_size(px(13.)).text_color(t.mu).flex().items_center().gap(px(8.)).min_h(px(44.))
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(format!("Deleted \"{}\"", g.name)))
            .when(g.texts.is_some(), |d| d.child(ghost(t).h(px(32.)).flex().items_center().id("task-undo").relative().child(probe("task-undo")).child("Undo").on_click(cx.listener(|w, _, _, cx| w.task_undo(cx))))).into_any_element())
    }
    fn task_form_done(&mut self, r: Result<Value, String>, window: &mut Window, cx: &mut Context<Self>) {
        match r {
            Ok(_) => { let here = self.overlay.as_ref().is_some_and(|o| o.kind == "runtask"); self.task_form = None; if here { self.open_overlay("run", window, cx); } else { self.load_run_info(cx); } }
            Err(e) => if let Some(f) = self.task_form.as_mut() { f.err = Some(e) },
        }
    }
    /// The project's file of tasks in the editor.
    pub(crate) fn task_file_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        self.overlay = None; self.task_form = None;
        self.open_file(&format!("{}/{}", root.trim_end_matches('/'), projtasks::FILE), window, cx);
        cx.notify();
    }
    /// Tab in the form: the other box.
    pub fn task_form_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = self.task_form.as_ref() else { return };
        let to = if gpui_kit::Focusable::focus_handle(f.name.read(cx), cx).is_focused(window) { &f.command } else { &f.name };
        to.clone().update(cx, |i, cx| i.focus(window, cx));
    }
    pub fn task_form_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(f) = self.task_form.as_ref() else { return div().into_any_element() };
        let own = f.was.is_some() && f.task.as_ref().is_some_and(|x| x.own);
        let label = |s: &str| div().text_size(px(12.5)).text_color(t.mu).child(s.to_string());
        div().w(fit_w(520.)).bg(t.modal).border_1().border_color(t.bd2).rounded(px(16.)).shadow_lg().flex().flex_col().overflow_hidden()
            .child(div().h(px(48.)).flex().items_center().px(px(16.)).border_b_1().border_color(t.bd).font_weight(FontWeight::SEMIBOLD).child(if f.was.is_some() { "Edit Task" } else { "Add Task" }))
            .child(div().p(px(16.)).flex().flex_col().gap(px(10.))
                .child(div().flex().flex_col().gap(px(4.)).child(label("Name")).child(div().relative().child(probe("task-name")).child(Input::new(&f.name))))
                .child(div().flex().flex_col().gap(px(4.)).child(label("Command")).child(div().relative().child(probe("task-command")).font_family(MONO).child(Input::new(&f.command))))
                .when_some(f.err.clone(), |d, e| d.child(div().relative().child(probe("task-err")).text_size(px(12.5)).text_color(t.red).child(e)))
                .child(div().flex().flex_wrap().items_center().gap(px(8.))
                    .when(own, |d| d.child(ghost(t).id("task-delete").relative().child(probe("task-delete")).flex().items_center().text_color(t.red).child("Delete").on_click(cx.listener(|w, _, window, cx| w.task_form_delete(window, cx))))
                        .child(div().id("task-file").relative().child(probe("task-file")).cursor_pointer().text_size(px(12.5)).text_color(t.blue).child("Open file").on_click(cx.listener(|w, _, window, cx| w.task_file_open(window, cx)))))
                    .child(div().flex_1())
                    .child(ghost(t).id("task-cancel").relative().child(probe("task-cancel")).flex().items_center().child("Cancel").on_click(cx.listener(|w, _, window, cx| { w.task_form = None; w.open_overlay("run", window, cx); })))
                    .child(primary(t).id("task-save").relative().child(probe("task-save")).flex().items_center().when(f.busy, |d| d.opacity(0.6)).child("Save").on_click(cx.listener(|w, _, window, cx| w.task_form_save(window, cx))))))
            .into_any_element()
    }
}
