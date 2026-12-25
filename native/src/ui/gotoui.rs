//! (0.18.2) One way to go somewhere from a name: ⌘-click, ⌘B, the editor's menu, Peek, usages, implementations and types all
//! come here, ask the same question (core/lsp_ask.rs) and do the same with its answer. What is asked for waits: while the
//! engine still reads the project a small card at the name says how far it is, and the place opens when it is known. Esc,
//! Cancel, the next key or a click elsewhere call it off. A name that no engine knows is never the answer by itself: places
//! found by the same name only are said to be that. The pointer with ⌘ over a name (underlined) asks the same.
use crate::core::lsp_ask::{self, Ask, By, Found, Place, What};
use crate::core::{lsp, opener};
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::lspui::{as_spots, lsp_pos, text_now, Jump, Spot};
use crate::ui::parts::OVER;
use crate::ui::shell::Workspace;
use gpui_component::input::{EditorState, Rope, RopeExt};
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, MouseButton, Pixels, Point, Subscription, Task, WeakEntity, Window};
use std::ops::Range;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What the pointer with ⌘ found last (its name's place in a text of that length): a click there goes at once.
#[derive(Clone)]
pub struct Seen { pub path: String, pub at: Range<usize>, pub len: usize, pub found: Found, pub when: std::time::Instant }
/// Where a click goes when the name is a link: an address, or a path that is there.
pub enum Goes { Link(String), Found(Found) }
/// What is done with the places found (ui/codeacts.rs has the last three).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then { Go, Peek, /** Go to Super: asked for in its own way */ Super, /** Safe Delete, with its usages */ Delete, /** Copy Reference: the name of what is there */ Name }
struct Now { id: u64, path: String, st: WeakEntity<EditorState>, /** the name, the cursor, the text's length: anything else calls it off */ at: usize, cur: Range<usize>, len: usize, say: String, shown: bool, _task: Task<()>, _late: Task<()>, _watch: Subscription }
#[derive(Default)]
pub struct GoUi { now: Option<Now>, next: u64, pub seen: Arc<Mutex<Option<Seen>>>,
    /// how many more seconds `offers_tick` looks, and what it looked at: the file in front, the helpers there are, what is known of them
    pub look: u8, looked: (Option<String>, usize, usize), #[cfg(test)] pub looks: usize }
/// For how many seconds after a helper said something its commands are looked at (it hears of the open file a moment later).
pub const LOOK: u8 = 3;
/// The card comes after this long (most answers are there before), and the engine is asked again this often while it reads.
const CARD: Duration = Duration::from_millis(250);
const AGAIN: Duration = Duration::from_millis(400);
/// What the pointer found is an answer for this long.
const FRESH: Duration = Duration::from_secs(5);

/// The name at a place: its range (the end of a name counts).
pub fn name_at(text: &Rope, at: usize) -> Option<Range<usize>> { text.word_range(at.min(text.len())).or_else(|| text.word_range(at.saturating_sub(1))) }
/// The links written at a place, for `opener::resolve`.
pub fn links_of(text: &Rope, at: usize, path: &str) -> (usize, Vec<(Range<usize>, String)>) { let (line, o) = crate::ui::opener::line_at(text, at); (at.min(text.len()) - o, opener::links_at(&line, o, crate::ui::opener::is_code(path))) }
/// The first link that is one: an address, or a path that is there (its full path too).
pub fn real_link(found: Vec<(Range<usize>, String)>, root: &str, own: &str, path: &str) -> Option<(Range<usize>, String, Option<String>)> {
    let (near, code) = (path.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default(), crate::ui::opener::is_code(path));
    for (r, target) in found {
        if opener::is_web(&target) { return Some((r, target, None)) }
        let f = opener::resolve(&opener::Ask { target: target.clone(), root: root.into(), own: own.into(), near: vec![near.clone()], exact: true, ..Default::default() }).unwrap_or_default();
        // (in code a folder is a module: `import './components'` goes to its declaration)
        if f.kind == opener::Kind::File || (f.kind == opener::Kind::Dir && !code) { return Some((r, target, f.paths.into_iter().next())) }
    }
    None
}
/// ⌘-click goes to the name under the pointer, however long its answer takes (the editor's own only knows an answer that is there
/// already). Anywhere else the click is the editor's.
pub fn clicks<E: InteractiveElement>(el: E, st: &Entity<EditorState>, path: &str) -> E {
    let (st, path) = (st.clone(), path.to_string()); let (st2, p2) = (st.clone(), path.clone());
    el.capture_any_mouse_down(move |e, window, cx| {
        let m = e.modifiers; if e.button != MouseButton::Left || !m.platform || m.alt || m.shift || m.control { return }
        let Some(at) = pointed(&st, e.position, &path, cx) else { return }; cx.stop_propagation();
        let (st, path) = (st.clone(), path.clone()); st.update(cx, |s, cx| { s.focus(window, cx); s.set_selected_range(at..at, cx); });
        crate::ui::shell::with_ws(cx, move |w, window, cx| w.go(What::Definition, false, &path, &st, window, cx));
    }).capture_action(move |_: &gpui_component::input::GoToDefinition, _, cx| { cx.stop_propagation(); let (st, path) = (st2.clone(), p2.clone()); crate::ui::shell::with_ws(cx, move |w, window, cx| w.go(What::Definition, false, &path, &st, window, cx)); })
}
/// The place in the text of a name or a link right under the pointer.
fn pointed(st: &Entity<EditorState>, at: Point<Pixels>, path: &str, cx: &gpui_kit::App) -> Option<usize> {
    let s = st.read(cx); let (o, _) = s.index_for_mouse_position(at); let t = s.text(); let (start, links) = links_of(t, o, path);
    let in_it = |r: Range<usize>| s.range_to_bounds(&r).is_some_and(|b| b.contains(&at));
    (name_at(t, o).is_some_and(in_it) || links.into_iter().any(|(r, _)| in_it(start + r.start..start + r.end))).then_some(o)
}
fn words(what: What) -> &'static str { match what { What::Definition => "definition", What::Type => "type", What::Implementation => "implementation", What::Usages => "usages" } }

impl Workspace {
    /// Go to what the name at the cursor is (`peek`: show it in a small popup).
    pub fn go(&mut self, what: What, peek: bool, path: &str, st: &Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) { let at = st.read(cx).cursor(); self.go_then(what, if peek { Then::Peek } else { Then::Go }, at, path, st, window, cx) }
    /// The same for something else than going there. `at`: the name asked for (the cursor may be elsewhere on its line).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn go_then(&mut self, what: What, then: Then, at: usize, path: &str, st: &Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        if matches!(what, What::Type | What::Implementation) && lsp::lang_info(path).is_none() { self.flash("No language helper for this file", cx); return }
        let (text, cur) = { let s = st.read(cx); (s.text().clone(), s.selected_range()) }; let word = name_at(&text, at).map(|r| text.slice(r).to_string()).unwrap_or_default();
        self.go.next += 1; let id = self.go.next;
        let seen = (what == What::Definition && then != Then::Super).then(|| self.go.seen.lock().unwrap().clone()).flatten().filter(|s| s.path == path && s.when.elapsed() < FRESH && s.len == text.len() && s.at.start <= at && at <= s.at.end).map(|s| Goes::Found(s.found));
        let (own, links) = (self.worktree_at(path), if what == What::Definition && then == Then::Go { links_of(&text, at, path).1 } else { vec![] });
        let (p, r2, wd, st2, rope) = (path.to_string(), root.clone(), word.clone(), st.downgrade(), text.clone());
        let open: Arc<lsp_ask::Open> = Arc::new(if then == Then::Super { self.open_texts(cx) } else { Default::default() }); let (hub, tx) = (self.lsp.clone(), self.lsp_tx.clone());
        let task = cx.spawn_in(window, async move |w, cx| {
            let got = loop {
                if let Some(s) = seen { break Ok(s) }
                // (made on the window's thread at each turn: an engine that stopped is started again)
                let Ok(ask) = w.update(cx, |w, _| Ask::new(&w.lsp, &r2, &p, what, &w.lsp_tx)) else { return };
                let (open, hub, tx) = (open.clone(), hub.clone(), tx.clone()); let (t, wd, rope, links, root, own, p2) = (text_now(&rope), wd.clone(), rope.clone(), links.clone(), r2.clone(), own.clone(), p.clone());
                let r = cx.background_executor().spawn(async move { if let Some(l) = real_link(links, &root, &own, &p2) { return Ok(Goes::Link(l.1)) } let pos = lsp_pos(&rope, at); if then == Then::Super { return lsp_ask::over(&hub, &root, &p2, pos.line, &tx, &open).await.map(Goes::Found) }
                    ask.places(&t, pos.line, pos.character, &wd).await.map(Goes::Found) }).await;
                // (nothing is deleted while the engine may still find more)
                let r = match r { Ok(Goes::Found(Found::Places { part: true, .. })) if then == Then::Delete => Ok(Goes::Found(Found::Reading("Reading project…".into()))), r => r };
                let Ok(Goes::Found(Found::Reading(say))) = r else { break r };
                if w.update(cx, |w, cx| w.go_says(id, say, cx)).is_err() { return }
                cx.background_executor().timer(AGAIN).await;
            };
            let _ = w.update_in(cx, |w, window, cx| w.go_got(id, what, then, word, got, window, cx));
        });
        let late = cx.spawn(async move |w, cx| { cx.background_executor().timer(CARD).await; let _ = w.update(cx, |w, cx| if let Some(n) = w.go.now.as_mut().filter(|n| n.id == id) { n.shown = true; w.redraw(OVER, cx); }); });
        // the text or the cursor changed: the person went on
        let watch = cx.observe(st, move |w, st, cx| { let now = { let s = st.read(cx); (s.selected_range(), s.text().len()) }; if w.go.now.as_ref().is_some_and(|n| n.id == id && (n.cur != now.0 || n.len != now.1)) { w.go_stop(cx); } });
        self.go.now = Some(Now { id, path: path.to_string(), st: st2, at, cur, len: text.len(), say: match then { Then::Super => "Looking for the super…".into(), Then::Delete => "Looking for usages…".into(), _ => format!("Looking for the {}…", words(what)) }, shown: false, _task: task, _late: late, _watch: watch });
    }
    fn go_says(&mut self, id: u64, say: String, cx: &mut Context<Self>) { if let Some(n) = self.go.now.as_mut().filter(|n| n.id == id) { if n.say != say || !n.shown { n.say = say; n.shown = true; self.redraw(OVER, cx); } } }
    /// Esc in the editor that waits for a place, or shows what a call takes: called off. (Esc anywhere else is not for them.)
    pub(crate) fn over_esc(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let on = |st: Option<&WeakEntity<EditorState>>| st.and_then(|s| s.upgrade()).is_some_and(|s| gpui_kit::Focusable::focus_handle(s.read(cx), cx).is_focused(window));
        let (go, par) = (on(self.go.now.as_ref().map(|n| &n.st)), on(self.par.now.as_ref().map(|p| p.editor()))); (go && self.go_stop(cx)) || (par && self.par_close(cx))
    }
    /// Called off. True: something was on its way.
    pub(crate) fn go_stop(&mut self, cx: &mut Context<Self>) -> bool { let had = self.go.now.take().is_some(); if had { self.redraw(OVER, cx); } had }
    #[allow(clippy::too_many_arguments)]
    fn go_got(&mut self, id: u64, what: What, then: Then, word: String, got: Result<Goes, String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(n) = self.go.now.take_if(|n| n.id == id) else { return }; self.redraw(OVER, cx);
        if then == Then::Delete { return match got { Err(e) => self.flash(&e, cx), Ok(Goes::Found(Found::Places { list, by, .. })) => self.delete_unused(n.path, n.at, word, list, by, window, cx), Ok(_) => self.delete_unused(n.path, n.at, word, vec![], By::Name, window, cx) } }
        if then == Then::Name { return self.reference_got(n.path, n.at, match got { Ok(Goes::Found(Found::Places { list, .. })) => list, _ => vec![] }, window, cx) }
        let (list, by, part) = match got {
            Err(e) => { self.flash(&e, cx); return }
            Ok(Goes::Link(l)) => { self.open_target(&l, crate::ui::opener::Source::File(n.path), window.mouse_position(), window, cx); return }
            Ok(Goes::Found(Found::Places { list, by, part })) => (list, by, part),
            Ok(Goes::Found(_)) if then == Then::Super => { self.flash("Nothing above this", cx); return }
            Ok(Goes::Found(_)) => { let k = words(what); self.flash(&if word.is_empty() { format!("No {k} here") } else if what == What::Usages { format!("No usages of “{word}”") } else { format!("No {k} of “{word}” found") }, cx); return }
        };
        let name = by == By::Name;
        if what == What::Usages {
            self.show_places(name.then(|| format!("Text matches for “{word}”: every place with the same name")), as_spots(list), window, cx);
            if part { self.flash("Reading project… there may be more", cx); } return
        }
        match <[Place; 1]>::try_from(list) {
            Ok([p]) => { if then == Then::Peek { self.peek_at(p, window, cx); } else { self.nav_record(cx); let (p, l, c): Spot = (p.path, p.line, p.col); self.jump_to(&p, Jump::At(l as usize + 1, c), window, cx); } if name { self.flash("Found by its name only", cx); } }
            Err(list) => self.show_places(name.then(|| format!("Same name only: “{word}”")), as_spots(list), window, cx),
        }
    }
    /// The card at the name: what is waited for, and Cancel.
    pub(crate) fn go_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        // (another file is in front: the person went on)
        let front = self.project().and_then(|p| p.active.clone()); if self.go.now.as_ref().is_some_and(|n| front.as_deref() != Some(n.path.as_str())) { self.go.now = None; }
        let n = self.go.now.as_ref().filter(|n| n.shown)?; let st = n.st.upgrade()?; let place = st.read(cx).range_to_bounds(&(n.at..n.at))?; let view = window.viewport_size();
        let left = place.origin.x.min(view.width - px(300.)).max(px(8.)); let under = view.height - place.bottom() > px(60.);
        let card = div().occlude().absolute().left(left).max_w(view.width - px(16.)).flex().items_center().gap(px(8.)).pl(px(10.)).pr(px(4.)).h(px(34.)).bg(t.modal).border_1().border_color(t.bd2).rounded(px(10.)).shadow_lg().text_size(px(12.5)).text_color(t.tx).child(probe("go-card"))
            .child(spin(13., t.blue)).child(div().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(n.say.clone()))
            .child(div().id("go-stop").relative().child(probe("go-stop")).flex_none().h(px(26.)).px(px(8.)).flex().items_center().rounded(px(7.)).cursor_pointer().text_color(t.mu).hover(|s| s.bg(t.hover)).child("Cancel").on_click(cx.listener(|w, _, _, cx| { w.go_stop(cx); })));
        Some(div().absolute().inset_0().child(if under { card.top(place.bottom() + px(4.)) } else { card.bottom(view.height - place.top() + px(4.)) }).into_any_element())
    }
    #[cfg(test)] pub fn go_said(&self) -> Option<String> { self.go.now.as_ref().filter(|n| n.shown).map(|n| n.say.clone()) }

    /// Whether a command of the editor can do something in this file: what its engine says it cannot is not offered (menus, Find
    /// Action). An engine that is not up yet, or stopped until it is needed, is asked when the command runs.
    pub fn offers(&self, id: &str, path: &str) -> bool {
        let (method, cap) = match id {
            "GotoTypeDeclaration" => ("textDocument/typeDefinition", "typeDefinitionProvider"), "GotoImplementation" => ("textDocument/implementation", "implementationProvider"), "RenameElement" => ("textDocument/rename", "renameProvider"),
            "Generate" | "ImplementMethods" | "OverrideMethods" | "ExtractMethod" | "IntroduceVariable" | "Inline" => ("textDocument/codeAction", "codeActionProvider"), "GotoSuperMethod" => ("textDocument/definition", "definitionProvider"),
            "ParameterInfo" => ("textDocument/signatureHelp", "signatureHelpProvider"), "QuickJavaDoc" => ("textDocument/hover", "hoverProvider"), "ShowIntentionActions" | "OptimizeImports" => ("textDocument/codeAction", "codeActionProvider"),
            "CallHierarchy" => ("textDocument/prepareCallHierarchy", "callHierarchyProvider"), "TypeHierarchy" => ("textDocument/prepareTypeHierarchy", "typeHierarchyProvider"), _ => return true,
        };
        let (Some(info), Some(root)) = (lsp::lang_info(path), self.project().map(|p| p.root.clone())) else { return false };
        let up: Vec<Arc<lsp::Server>> = self.lsp.running(&root).into_iter().map(|x| x.1).filter(|s| s.has(path) && crate::core::lsp_ask::helps(s.group, method)).collect();
        if up.iter().any(|s| s.reading() == crate::core::lsp::Reading::Starting || s.can(cap)) { return true }
        up.is_empty() && !matches!(self.lsp_status.get(&self.lsp.key_of(&root, info.group, path)).map(|x| &x.1), Some(lsp::Status::Missing(_) | lsp::Status::Off | lsp::Status::Error(_)))
    }
    /// The commands of the menu bar that do nothing in the file in front: shown as not available. Asked for once a second, and looked at
    /// only when another file is in front, or a helper came, went or said something (`on_lsp`).
    pub(crate) fn offers_tick(&mut self, cx: &mut Context<Self>) {
        let front = self.project().and_then(|p| p.active.as_deref()).filter(|p| self.editors.docs.contains_key(*p) && !self.editors.views.contains_key(*p)); let (here, known) = (self.lsp.servers.lock().unwrap().len(), self.lsp_status.len());
        if front != self.go.looked.0.as_deref() || (here, known) != (self.go.looked.1, self.go.looked.2) { self.go.looked = (front.map(str::to_string), here, known); self.go.look = LOOK; }
        if self.go.look == 0 { return } self.go.look -= 1; #[cfg(test)] { self.go.looks += 1; }
        let path = self.go.looked.0.clone(); let off: Vec<&'static str> = ASKED.iter().copied().filter(|id| path.as_ref().is_some_and(|p| !self.offers(id, p))).collect();
        let mut now = OFF.lock().unwrap(); if *now != off { *now = off; drop(now); cx.set_menus(crate::app::menus()); }
    }
}
/// The commands an engine may not know.
pub const ASKED: [&str; 16] = ["Generate", "ImplementMethods", "OverrideMethods", "ExtractMethod", "IntroduceVariable", "Inline", "GotoSuperMethod", "GotoTypeDeclaration", "GotoImplementation", "RenameElement", "ParameterInfo", "QuickJavaDoc", "ShowIntentionActions", "OptimizeImports", "CallHierarchy", "TypeHierarchy"];
/// Those of the menu bar that are not available now.
pub static OFF: Mutex<Vec<&'static str>> = Mutex::new(vec![]);
