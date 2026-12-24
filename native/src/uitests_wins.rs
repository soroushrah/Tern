//! Windows and dragging (0.12.0 windows of their own, 0.13.0 project windows, 0.14.1 one registry, one desktop, one
//! drag): a harness, not cases. A fake desktop (`ui::desk::FakeDesk`: displays, window frames and their order, the
//! pointer and its button) and a script of gestures; real mouse events go to the window that got the press, as AppKit
//! sends them (none while macOS moves a window itself). After every step of every scenario the invariants are checked:
//! each piece is in one window; no window is left empty (but the main window without a project); nothing is lost or
//! duplicated; no window moves but the one carried; the bar a carried tab would join is in the front-most window under
//! the pointer.
use crate::core::store::Piece;
use crate::ui::desk::{dpt, drect, DPt, DRect, FakeDesk, Screen};
use crate::ui::shell::Workspace;
use crate::ui::wins::{WinKind, MAIN};
use crate::uitests::{clear_probes, click, db_conn, db_state, drawn, files_state, frame, open, rail_now, state};
use gpui_kit::{point, px, AnyWindowHandle, AppContext, Entity, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, TestAppContext};
use gpui_kit::test::TestWindowExt;
#[allow(unused_imports)] use crate::uihands::Hands;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

// ---------------------------------------------------------------------------------------------- the harness

fn ev(cx: &mut TestAppContext, h: AnyWindowHandle, e: PlatformInput) { cx.update_window(h, |_, window, cx| { window.dispatch_event(e, cx); }).unwrap(); cx.run_until_parked(); }
fn handle(cx: &mut TestAppContext, ws: &Entity<Workspace>, id: u64) -> AnyWindowHandle { cx.read(|cx| ws.read(cx).wins.handle_of(id)).expect("the window is open") }
/// The windows of their own, with what they hold.
fn wins(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<(u64, Vec<Piece>)> { cx.read(|cx| ws.read(cx).wins.list.iter().map(|w| (w.id, w.pieces.clone())).collect()) }
/// Draw every window (each records where its bars and tabs are).
fn frame_all(cx: &mut TestAppContext, ws: &Entity<Workspace>, h: AnyWindowHandle) {
    cx.run_until_parked();
    frame(cx, h);
    let ids: Vec<u64> = wins(cx, ws).into_iter().map(|w| w.0).collect();
    for id in ids { if let Some(wh) = cx.read(|cx| ws.read(cx).wins.handle_of(id)) { let _ = cx.update_window(wh, |_, window, cx| window.checked_frame(cx)); } }
    cx.run_until_parked();
}
/// Draw one window by itself (its probes are the ones read next).
fn frame_win(cx: &mut TestAppContext, ws: &Entity<Workspace>, id: u64) { clear_probes(); let wh = handle(cx, ws, id); cx.update_window(wh, |_, window, cx| window.checked_frame(cx)).unwrap(); cx.run_until_parked(); cx.update_window(wh, |_, window, cx| window.checked_frame(cx)).unwrap(); }

/// The main display (1440×900, its menu bar 25 points) and maybe a second one (1920×1080) on one side of it, in the
/// desktop's points (the main display's top left is 0,0; y down): left of it has negative x, above it negative y.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Side { One, Right, Left, Above }
fn displays(side: Side) -> Vec<Screen> {
    let main = Screen { id: 1, frame: drect(0., 0., 1440., 900.), visible: drect(0., 25., 1440., 800.) };
    let (x, y) = match side { Side::One => return vec![main], Side::Right => (1440., -60.), Side::Left => (-1920., -180.), Side::Above => (-240., -1080.) };
    vec![main, Screen { id: 2, frame: drect(x, y, 1920., 1080.), visible: drect(x, y + 25., 1920., 1055.) }]
}

/// Everything that is a piece now (open tabs of every kind, projects): to tell that nothing is lost or duplicated.
fn all_pieces(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> BTreeSet<(String, String)> {
    cx.read(|cx| { let w = ws.read(cx);
        let mut s: BTreeSet<(String, String)> = BTreeSet::new();
        for p in &w.saved.projects { s.insert(("project".into(), p.id.clone())); for t in crate::core::editx::open_files(p) { s.insert(("file".into(), t)); } for x in &p.sessions { s.insert(("session".into(), x.id.clone())); } }
        for t in &w.db.tabs { s.insert(("db".into(), t.id.clone())); }
        for t in &w.web.tabs { s.insert(("web".into(), t.id.clone())); }
        for t in &w.terms { s.insert(("term".into(), t.id.clone())); }
        s })
}

/// A gesture script runs through this: the fake desktop's pointer and button, the events AppKit would send, the
/// drag's clock, and the invariants after each step.
struct H<'a> { cx: &'a mut TestAppContext, ws: Entity<Workspace>, h: AnyWindowHandle, d: Rc<FakeDesk>, pressed: Option<u64>, pieces: BTreeSet<(String, String)>, frames: BTreeMap<u64, DRect>, carried: Option<u64>, name: String }
impl<'a> H<'a> {
    /// The fake desktop goes in; the main window at the main display's top left (below its menu bar), 1440×800.
    fn new(cx: &'a mut TestAppContext, ws: Entity<Workspace>, h: AnyWindowHandle, side: Side, name: &str) -> H<'a> {
        let d = Rc::new(FakeDesk::new(displays(side)));
        d.set_frame(MAIN, drect(0., 25., 1440., 800.));
        let d2 = d.clone();
        cx.update(|cx| ws.update(cx, |w, _| w.wins.desk = d2));
        frame_all(cx, &ws, h);
        let mut me = H { cx, ws, h, d, pressed: None, pieces: BTreeSet::new(), frames: BTreeMap::new(), carried: None, name: name.into() };
        me.settle();
        me
    }
    fn ws<R>(&mut self, f: impl FnOnce(&mut Workspace, &mut gpui_kit::Context<Workspace>) -> R) -> R { let ws = self.ws.clone(); self.cx.update(|cx| ws.update(cx, f)) }
    fn read<R>(&mut self, f: impl FnOnce(&Workspace) -> R) -> R { let ws = self.ws.clone(); self.cx.read(|cx| f(ws.read(cx))) }
    fn frame_of(&self, id: u64) -> DRect { self.d.frame_of(id).unwrap_or_else(|| panic!("{}: window {id} has no frame", self.name)) }
    /// Where a drawn element of a window is on the desktop (its middle; `left`: a little right of its left edge).
    fn at(&mut self, win: u64, probe: &str, left: bool) -> DPt {
        if win == MAIN { clear_probes(); frame(self.cx, self.h); frame(self.cx, self.h); } else { frame_win(self.cx, &self.ws, win); }
        let b = crate::ui::kit::PROBES.with(|p| p.borrow().get(probe).copied()).unwrap_or_else(|| panic!("{}: {probe} not drawn in window {win}; drawn: {:?}", self.name, crate::ui::kit::PROBES.with(|p| p.borrow().keys().filter(|k| k.contains("tab")).cloned().collect::<Vec<_>>())));
        let o = self.frame_of(win).origin();
        let x = if left { f32::from(b.origin.x) + 6. } else { f32::from(b.origin.x + b.size.width / 2.) };
        dpt(o.x + x, o.y + f32::from(b.origin.y + b.size.height / 2.))
    }
    /// The last steps' state is the base for the next invariants check.
    fn settle(&mut self) {
        frame_all(self.cx, &self.ws, self.h);
        self.pieces = all_pieces(self.cx, &self.ws);
        let ids: Vec<u64> = std::iter::once(MAIN).chain(wins(self.cx, &self.ws).into_iter().map(|w| w.0)).collect();
        self.frames = ids.into_iter().filter_map(|id| self.d.frame_of(id).map(|f| (id, f))).collect();
        self.carried = self.read(|w| w.wins.drag.carried());
    }
    fn tick(&mut self) { for _ in 0..2 { self.cx.executor().advance_clock(std::time::Duration::from_millis(20)); self.cx.run_until_parked(); } }
    /// A press at a desktop point on window `win` (its event in that window).
    fn press(&mut self, win: u64, p: DPt) {
        self.d.press(p);
        let local = p.local_in(self.frame_of(win).origin());
        self.pressed = Some(win);
        let wh = handle(self.cx, &self.ws, win); ev(self.cx, wh, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: local, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }));
        self.check("press");
    }
    /// The pointer moves to a desktop point with the button held: the window that got the press hears it, unless
    /// macOS moves a window now (it keeps those events to itself); the drag's clock runs.
    fn to(&mut self, p: DPt) {
        self.d.point(p);
        if self.d.moving().is_none() {
            let w = self.pressed.expect("pressed");
            let local = p.local_in(self.frame_of(w).origin());
            let wh = handle(self.cx, &self.ws, w); ev(self.cx, wh, PlatformInput::MouseMove(MouseMoveEvent { position: local, pressed_button: Some(MouseButton::Left), modifiers: Modifiers::default() }));
        }
        self.tick();
        self.check("move");
    }
    /// A drag in small steps (as a hand moves), each one checked.
    fn drag(&mut self, from: DPt, to: DPt, steps: usize) { for i in 1..=steps { let t = i as f32 / steps as f32; self.to(dpt(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t)); } }
    /// The button is let go. `heard`: the window that got the press hears it (macOS may keep it after its own move).
    fn release(&mut self, heard: bool) {
        let p = self.d.0.borrow().pointer;
        self.d.release();
        if heard && self.d.moving().is_none() { if let Some(w) = self.pressed.filter(|w| self.read(|x| x.wins.kind(*w).is_some())) {
            let local = p.local_in(self.frame_of(w).origin());
            let wh = handle(self.cx, &self.ws, w); ev(self.cx, wh, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: local, modifiers: Modifiers::default(), click_count: 1 }));
            // (macOS tells where the pointer is after a drag too: what it is over lights up)
            ev(self.cx, wh, PlatformInput::MouseMove(MouseMoveEvent { position: local, pressed_button: None, modifiers: Modifiers::default() }));
        } }
        self.tick();
        self.pressed = None;
        self.check("release");
        assert!(self.read(|w| w.wins.drag.is_idle()), "{}: the drag is over after the release", self.name);
    }
    /// A press on a window drag area (an only tab) and a move past the slop: macOS moves the window from here on.
    /// Returns where the pointer is then (the move counts from there, as a title bar's does).
    fn grab_window(&mut self, win: u64, p: DPt) -> DPt {
        self.press(win, p);
        self.to(dpt(p.x + 1., p.y));
        assert_eq!(self.d.moving(), None, "{}: a wobble is not a move", self.name);
        let q = dpt(p.x + 4., p.y);
        self.to(q);
        assert_eq!(self.d.moving(), Some(win), "{}: macOS moves window {win}", self.name);
        q
    }
    fn esc(&mut self) {
        let w = self.pressed.unwrap_or(MAIN);
        let wh = handle(self.cx, &self.ws, w);
        self.cx.simulate_keystrokes(wh, "escape"); self.cx.run_until_parked();
        self.check("esc");
    }
    /// The invariants, after every step.
    fn check(&mut self, step: &str) {
        frame_all(self.cx, &self.ws, self.h);
        let n = format!("{} ({step})", self.name);
        let list = wins(self.cx, &self.ws);
        // each piece is in one window at most (a whole window shows the rest)
        let mut seen = BTreeSet::new();
        for (_, ps) in &list { for p in ps { assert!(seen.insert((p.kind.clone(), p.id.clone())), "{n}: {} {} is in two windows: {list:?}", p.kind, p.id); } }
        // no window is left empty (a project window made by New Window waits for its first project)
        let empty: Vec<u64> = self.read(|w| w.wins.list.iter().filter(|x| x.pieces.is_empty() && (x.kind == WinKind::Tabs || x.ever)).map(|x| x.id).collect());
        assert!(empty.is_empty(), "{n}: an empty window is left: {empty:?}");
        // nothing is lost or duplicated
        let now = all_pieces(self.cx, &self.ws);
        assert_eq!(now, self.pieces, "{n}: a drag never closes or makes a tab");
        // no window moves but the one carried (before or now)
        let carried_now = self.read(|w| w.wins.drag.carried());
        for (id, f) in self.frames.clone() {
            if Some(id) == self.carried || Some(id) == carried_now { continue }
            if let Some(g) = self.d.frame_of(id) { assert_eq!(g, f, "{n}: window {id} moved though it was not dragged"); }
        }
        // the bar a carried tab would join is in the front-most window under the pointer
        if let Some(h) = self.read(|w| w.wins.hint.clone()) {
            let p = self.d.0.borrow().pointer;
            assert_eq!(self.d.window_at(p, carried_now), Some(h.win), "{n}: the line is in a window that is not the front one under the pointer");
        }
        self.settle();
    }
}

// ---------------------------------------------------------------------------------------------- layouts

/// The kinds of tabs: how to make three of them, the probe of each one's tab in the main window.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind { File, Session, Db, Web, Term, Docker, Agents, Review, Debug }
const KINDS: [Kind; 9] = [Kind::File, Kind::Session, Kind::Db, Kind::Web, Kind::Term, Kind::Docker, Kind::Agents, Kind::Review, Kind::Debug];
struct Setup { h: AnyWindowHandle, ws: Entity<Workspace>, a: Piece, b: Piece, c: Piece }

fn setup(cx: &mut TestAppContext, k: Kind) -> Setup {
    let mut st = match k {
        Kind::File => { let (st, root) = files_state(&format!("wins-{k:?}")); std::fs::write(format!("{root}/third.md"), "3").unwrap(); st }
        Kind::Db => db_state(json!([db_conn("c1", "dev")])),
        _ => state(json!([]), json!({})),
    };
    if k == Kind::Session { let s2 = json!({"id": "s2", "title": "Two", "mode": "acceptEdits", "msgs": [], "status": "done", "usage": {"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"thinking":0}, "cost": 0.0, "turns": 0});
        let mut s3 = s2.clone(); s3["id"] = json!("s3"); s3["title"] = json!("Three");
        st["projects"][0]["sessions"].as_array_mut().unwrap().push(s2); st["projects"][0]["sessions"].as_array_mut().unwrap().push(s3); }
    if k != Kind::Session { st["layout"]["claudeOpen"] = json!(false); }
    let (h, ws) = open(cx, st);
    let pid = cx.read(|cx| ws.read(cx).saved.active_id.clone().unwrap());
    let root = cx.read(|cx| ws.read(cx).project().unwrap().root.clone());
    // (a panel carries no project: it shows the window's)
    let pc = |kind: &str, id: &str| Piece { kind: kind.into(), id: id.into(), pid: if kind == "view" { String::new() } else { pid.clone() } };
    let (a, b, c) = match k {
        Kind::File => {
            let (x, y, z) = (format!("{root}/notes.txt"), format!("{root}/src/app.ts"), format!("{root}/third.md"));
            for f in [&x, &y, &z] { let f = f.clone(); cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&f, window, cx))).unwrap(); }
            (pc("file", &x), pc("file", &y), pc("file", &z))
        }
        Kind::Session => (pc("session", "s"), pc("session", "s2"), pc("session", "s3")),
        Kind::Db => {
            let ids: Vec<String> = (0..3).map(|_| cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_db(cx); w.db_open_console("c1", "shop", None, window, cx) })).unwrap()).collect();
            (pc("db", &ids[0]), pc("db", &ids[1]), pc("db", &ids[2]))
        }
        Kind::Web => {
            let ids: Vec<String> = ["localhost:3001", "localhost:3002", "localhost:3003"].iter().map(|u| cx.update(|cx| ws.update(cx, |w, cx| w.web_open(u, cx)))).collect();
            (pc("web", &ids[0]), pc("web", &ids[1]), pc("web", &ids[2]))
        }
        Kind::Term => {
            let ids: Vec<String> = (0..3).map(|i| cx.update(|cx| ws.update(cx, |w, cx| { let id = format!("tw{i}"); let proj = w.saved.active_id.clone().unwrap(); let root = w.project().unwrap().root.clone();
                // a finished task's tab: no shell is started in a test
                w.terms.push(crate::ui::terminal::TermTab { id: id.clone(), proj, title: format!("T{i}"), cmd: Some("true".into()), cwd: root, surf: crate::ui::termsurface::TermSurface::new(cx), pty: None, run: Some(crate::ui::terminal::RunState::Ok), heavy: false, after: None, env: vec![], url: None });
                w.show_term = true; cx.notify(); id }))).collect();
            (pc("term", &ids[0]), pc("term", &ids[1]), pc("term", &ids[2]))
        }
        Kind::Docker => (pc("view", "docker"), pc("view", "review"), pc("view", "agents")),
        Kind::Agents => (pc("view", "agents"), pc("view", "docker"), pc("view", "review")),
        Kind::Review => (pc("view", "review"), pc("view", "web"), pc("view", "docker")),
        Kind::Debug => (pc("view", "debug"), pc("view", "database"), pc("view", "docker")),
    };
    frame(cx, h);
    Setup { h, ws, a, b, c }
}
/// The probe of a piece's tab in a whole window.
fn main_probe(p: &Piece) -> String {
    match p.kind.as_str() { "file" => format!("tab:{}", p.id), "session" => format!("stab-{}", p.id), "db" => format!("dbtab-{}", p.id), "web" => format!("webtab-{}", p.id), "term" => format!("tt-{}", p.id), "project" => format!("ptab-{}", p.id),
        _ => format!("rail-{}", match p.id.as_str() { "database" => "db", x => x }) }
}
fn win_probe(p: &Piece) -> String { format!("wtab-{}:{}", p.kind, p.id) }
/// The order a whole window shows a kind's tabs in.
fn main_order(h: &mut H, p: &Piece) -> Vec<String> { let b = crate::ui::wins::main_bar(&p.kind); h.read(|w| w.main_bar_items(b)) }
fn holder(h: &mut H, p: &Piece) -> Option<u64> { h.read(|w| w.wins.holder(&p.kind, &p.id)) }
/// Out of a bar: down (a rail: to the right), far enough to leave its margin.
fn away(k: &Piece, from: DPt) -> DPt { if k.kind == "view" { dpt(from.x + 300., from.y + 40.) } else { dpt(from.x + 40., from.y + 260.) } }

// ---------------------------------------------------------------------------------------------- the drag rules, every kind

/// Every drag rule for one kind of tab, as rows of one script (the owner's key test):
/// 1. inside its bar (also wobbling within the margin) a drag reorders, live, and never makes a window;
/// 2. reorder and tear-off in one drag: out of the bar it becomes a window following the pointer; let go: it stays;
/// 3. torn off and back over its own bar in the same drag: a line shows the place; let go: it is there, its window gone;
/// 4. the only tab of a window moves that window (macOS moves it: no new window, no jump); onto another bar it joins;
/// 5. dropped onto another window's bar: it goes there at the place shown;
/// 6. with "Drag tabs out to new windows" off, leaving the bar does nothing; Esc puts a tab back.
fn drag_rules(cx: &mut TestAppContext, k: Kind) {
    let Setup { h, ws, a, b, c } = setup(cx, k);
    let view = a.kind == "view";
    let mut x = H::new(cx, ws, h, Side::One, &format!("{k:?}"));
    // 1. a reorder with a wobble
    let (pa, pb) = (x.at(MAIN, &main_probe(&a), false), x.at(MAIN, &main_probe(&b), false));
    x.press(MAIN, pa); x.to(dpt(pa.x + 3., pa.y + 1.));
    x.to(if view { dpt(pa.x + 20., pa.y) } else { dpt(pa.x, pa.y + 16.) });
    x.drag(pa, dpt(pb.x + 6., pb.y + 1.), 4);
    x.release(true);
    assert!(wins(x.cx, &x.ws).is_empty(), "{k:?}: a drag inside the bar makes no window");
    if !view { let o = main_order(&mut x, &a); assert!(o.iter().position(|i| *i == a.id) > o.iter().position(|i| *i == b.id), "{k:?}: reordered inside the bar: {o:?}"); }
    // 2. reorder, then out: a window under the pointer that follows it
    let (pa, pc) = (x.at(MAIN, &main_probe(&a), false), x.at(MAIN, &main_probe(&c), false));
    x.press(MAIN, pa); x.to(dpt(pa.x + 3., pa.y + 1.)); x.drag(pa, dpt(pc.x + 4., pc.y), 3);
    let out = away(&a, pa);
    x.drag(dpt(pc.x + 4., pc.y), out, 3);
    let w = wins(x.cx, &x.ws); assert_eq!(w.len(), 1, "{k:?}: torn off"); assert_eq!(w[0].1, vec![a.clone()]);
    let t = w[0].0;
    let f0 = x.frame_of(t);
    x.to(dpt(out.x + 50., out.y + 30.));
    let f1 = x.frame_of(t);
    assert!(((f1.x - f0.x) - 50.).abs() < 0.01 && ((f1.y - f0.y) - 30.).abs() < 0.01, "{k:?}: the window follows the pointer: {f0:?} → {f1:?}");
    assert!(f1.contains(dpt(out.x + 50., out.y + 30.)), "{k:?}: under the pointer");
    x.release(true);
    assert_eq!(holder(&mut x, &a), Some(t), "{k:?}: let go away from the bars: it stays a window");
    // 3. its only tab: the window moves (no new window, no jump); back over the main window's bar a line shows where
    // it goes; let go: it is there, before the tab it was let go on the left half of, and its window is gone
    let pw = x.at(t, &win_probe(&a), false);
    let pw = x.grab_window(t, pw);
    let f0 = x.frame_of(t);
    x.drag(pw, dpt(pw.x + 120., pw.y + 80.), 3);
    let f1 = x.frame_of(t);
    assert!(((f1.x - f0.x) - 120.).abs() < 0.01 && ((f1.y - f0.y) - 80.).abs() < 0.01, "{k:?}: macOS moves it with the pointer: {f0:?} → {f1:?}");
    assert_eq!(wins(x.cx, &x.ws).len(), 1, "{k:?}: no new window");
    let onto = x.at(MAIN, &main_probe(&c), true);
    x.drag(dpt(pw.x + 120., pw.y + 80.), onto, 4);
    assert!(x.read(|w| w.wins.hint.as_ref().is_some_and(|h| h.win == MAIN)), "{k:?}: the main window's bar shows where it goes");
    assert!(x.d.0.borrow().see_through.contains(&t), "{k:?}: the carried window is see-through over the bar");
    x.release(false);
    assert!(wins(x.cx, &x.ws).is_empty(), "{k:?}: joined the bar, its window closed");
    if !view { let o = main_order(&mut x, &a); let (ia, ic) = (o.iter().position(|i| *i == a.id), o.iter().position(|i| *i == c.id)); assert_eq!(ia.map(|i| i + 1), ic, "{k:?}: put before {} as the line showed: {o:?}", c.id); }
    // 4. torn off and let go over another window's bar: it goes there, at the place shown
    let w = x.ws(|w, cx| w.move_to_new_window(b.clone(), Some(dpt(900., 400.)), cx));
    x.settle();
    let pa = x.at(MAIN, &main_probe(&a), false);
    let target = x.at(w, &win_probe(&b), true);
    x.press(MAIN, pa); x.to(dpt(pa.x + 3., pa.y + 1.));
    let outside = if view { dpt(pa.x - 60., pa.y) } else { dpt(pa.x, pa.y - 60.) };
    x.drag(pa, outside, 2);
    assert!(x.read(|w| w.wins.drag.carried()).is_some(), "{k:?}: out of the window: a window carries it");
    x.drag(outside, target, 3);
    assert!(x.read(|ws| ws.wins.hint.as_ref().is_some_and(|h| h.win == w && h.index == 0)), "{k:?}: the line is before the other window's tab");
    x.release(true);
    assert_eq!(wins(x.cx, &x.ws).iter().find(|i| i.0 == w).map(|i| i.1.clone()), Some(vec![a.clone(), b.clone()]), "{k:?}: in the other window's bar, before its tab");
    assert_eq!(wins(x.cx, &x.ws).len(), 1, "{k:?}: no window left over");
    // 5. inside that window a drag reorders it
    let (wa, wb) = (x.at(w, &win_probe(&a), false), x.at(w, &win_probe(&b), false));
    x.press(w, wa); x.to(dpt(wa.x + 3., wa.y)); x.drag(wa, dpt(wb.x + 10., wb.y), 3); x.release(true);
    assert_eq!(wins(x.cx, &x.ws).iter().find(|i| i.0 == w).map(|i| i.1.clone()), Some(vec![b.clone(), a.clone()]), "{k:?}: reordered inside the window");
    // 6. Esc: a tab moved along its bar goes back to its place; a carried window stays where it is (macOS moved it)
    x.ws(|w2, cx| w2.move_to_window(a.clone(), MAIN, None, cx));
    x.ws(|w2, cx| w2.move_to_window(b.clone(), MAIN, None, cx));
    x.settle();
    let w = x.ws(|w2, cx| w2.move_to_new_window(c.clone(), Some(dpt(900., 400.)), cx));
    let w2 = x.ws(|w2, cx| { let id = w2.move_to_new_window(b.clone(), Some(dpt(300., 500.)), cx); w2.move_to_window(a.clone(), id, None, cx); id });
    x.settle();
    let (pa, pb) = (x.at(w2, &win_probe(&a), false), x.at(w2, &win_probe(&b), true));
    x.press(w2, pa); x.to(dpt(pa.x + 3., pa.y)); x.drag(pa, pb, 3);
    assert_eq!(wins(x.cx, &x.ws).iter().find(|i| i.0 == w2).map(|i| i.1.clone()), Some(vec![a.clone(), b.clone()]), "{k:?}: moved along its bar, live");
    x.esc(); x.release(true);
    assert_eq!(wins(x.cx, &x.ws).iter().find(|i| i.0 == w2).map(|i| i.1.clone()), Some(vec![b.clone(), a.clone()]), "{k:?}: Esc: back at its place");
    // 7. the switch off: out of the bar it stays in it; the only tab still moves its window
    x.ws(|w, _| w.saved.settings.drag_out = false);
    let pa = x.at(w2, &win_probe(&a), false);
    x.press(w2, pa); x.to(dpt(pa.x + 3., pa.y)); x.drag(pa, dpt(pa.x + 30., pa.y + 300.), 3); x.release(true);
    assert_eq!(holder(&mut x, &a), Some(w2), "{k:?}: off: no window made");
    let pc = x.at(w, &win_probe(&c), false);
    let pc = x.grab_window(w, pc); let f0 = x.frame_of(w);
    x.drag(pc, dpt(pc.x + 50., pc.y + 50.), 2); x.release(false);
    assert!((x.frame_of(w).x - f0.x - 50.).abs() < 0.01, "{k:?}: off: its only tab still moves its window");
}
#[gpui_kit::test] fn file_tabs_follow_the_drag_rules(cx: &mut TestAppContext) { drag_rules(cx, Kind::File) }
#[gpui_kit::test] fn session_tabs_follow_the_drag_rules(cx: &mut TestAppContext) { drag_rules(cx, Kind::Session) }
#[gpui_kit::test] fn database_tabs_follow_the_drag_rules(cx: &mut TestAppContext) { drag_rules(cx, Kind::Db) }
#[gpui_kit::test] fn web_tabs_follow_the_drag_rules(cx: &mut TestAppContext) { drag_rules(cx, Kind::Web) }
#[gpui_kit::test] fn terminal_tabs_follow_the_drag_rules(cx: &mut TestAppContext) { drag_rules(cx, Kind::Term) }
#[gpui_kit::test] fn the_docker_panel_follows_the_drag_rules(cx: &mut TestAppContext) { drag_rules(cx, Kind::Docker) }
#[gpui_kit::test] fn the_agents_panel_follows_the_drag_rules(cx: &mut TestAppContext) { drag_rules(cx, Kind::Agents) }
#[gpui_kit::test] fn the_review_panel_follows_the_drag_rules(cx: &mut TestAppContext) { drag_rules(cx, Kind::Review) }
#[gpui_kit::test] fn the_debug_panel_follows_the_drag_rules(cx: &mut TestAppContext) { drag_rules(cx, Kind::Debug) }
#[allow(dead_code)] const _ALL: [Kind; 9] = KINDS;

// ---------------------------------------------------------------------------------------------- sorting: what is seen

/// (0.14.2, the owner: "when I grab a tab to sort it, nothing shows it is dragged; it seems stuck until I release")
/// The standard, for every bar through the one drawing path (`ui::tablift`): once the drag
/// starts the grabbed tab is lifted and drawn under the pointer at every move, along its bar (never across it) and
/// kept inside it; the others make room live (the order changes during the drag, not at the release); let go, it
/// settles into its place. Rows: file tabs, sessions, terminals (rows) and the rail (a column, its order fixed).
fn sorting_is_seen(cx: &mut TestAppContext, k: Kind) {
    let Setup { h, ws, a, b, c } = setup(cx, k);
    let rail = a.kind == "view";
    let bar = crate::ui::wins::main_bar(&a.kind);
    let key = crate::ui::wins::main_key(bar, &a.id);
    let mut x = H::new(cx, ws, h, Side::One, &format!("seen {k:?}"));
    let rect = |x: &mut H, drawn: bool| x.read(|w| w.wins.geo_on_desk(MAIN, &if drawn { format!("drawn:{key}") } else { key.clone() })).unwrap_or_else(|| panic!("{k:?}: the tab's place is recorded"));
    let along = |p: DPt| if rail { p.y } else { p.x };
    let (pa, pc) = (x.at(MAIN, &main_probe(&a), false), x.at(MAIN, &main_probe(&c), false));
    let r0 = rect(&mut x, false);
    assert_eq!(rect(&mut x, true), r0, "{k:?}: at rest it is drawn in its place");
    x.press(MAIN, pa);
    let start = if rail { dpt(pa.x + 1., pa.y + 3.) } else { dpt(pa.x + 3., pa.y + 1.) };
    x.to(start);
    assert!(x.read(|w| w.wins.lift.is_some()), "{k:?}: the drag started: the tab is lifted");
    // step by step towards the third tab: the tab is drawn under the pointer at every step, in its row (or column)
    let end = if rail { dpt(pa.x, pa.y + 70.) } else { dpt(pc.x + 6., pa.y + 2.) };
    let mut order_changed_during = false;
    let o0 = main_order(&mut x, &a);
    for i in 1..=6 {
        let t = i as f32 / 6.;
        let q = dpt(start.x + (end.x - start.x) * t, start.y + (end.y - start.y) * t);
        x.to(q);
        let (now, laid) = (rect(&mut x, true), rect(&mut x, false));
        let want = along(dpt(r0.x, r0.y)) + (along(q) - along(pa));
        let bar_r = x.read(|w| w.wins.geo_on_desk(MAIN, &format!("bar:{bar}"))).unwrap();
        let (lo, hi) = if rail { (bar_r.y, bar_r.y + bar_r.h - now.h) } else { (bar_r.x, bar_r.x + bar_r.w - now.w) };
        let want = want.max(lo).min(hi);
        let got = if rail { now.y } else { now.x };
        assert!((got - want).abs() < 4., "{k:?} step {i}: drawn under the pointer: at {got}, wanted {want} (pointer {q:?})");
        if rail { assert_eq!(now.x, laid.x, "{k:?}: the rail's button moves up and down only"); } else { assert_eq!(now.y, laid.y, "{k:?}: along the bar only, never across it"); }
        if main_order(&mut x, &a) != o0 { order_changed_during = true; }
    }
    if !rail {
        assert!(order_changed_during, "{k:?}: the others made room during the drag, not at the release");
        let o = main_order(&mut x, &a);
        assert!(o.iter().position(|i| *i == a.id) > o.iter().position(|i| *i == b.id), "{k:?}: live order {o:?}");
    }
    x.release(true);
    assert!(x.read(|w| w.wins.lift.is_none()), "{k:?}: let go: not lifted any more");
    // it settles into its place (tests draw no slide: `tablift::slide_time`; the slide itself: `the_other_tabs_slide_aside`)
    x.settle();
    assert_eq!(rect(&mut x, true), rect(&mut x, false), "{k:?}: settled in its place");
    if !rail {
        // kept inside its bar: with "Drag tabs out to new windows" off, far to the left and down it stays at the bar's start
        x.ws(|w, _| w.saved.settings.drag_out = false);
        let pa = x.at(MAIN, &main_probe(&a), false);
        let r = rect(&mut x, false);
        x.press(MAIN, pa); x.to(dpt(pa.x + 3., pa.y + 1.));
        x.drag(dpt(pa.x + 3., pa.y + 1.), dpt(pa.x - 900., pa.y + 300.), 4);
        let bar_r = x.read(|w| w.wins.geo_on_desk(MAIN, &format!("bar:{bar}"))).unwrap();
        let now = rect(&mut x, true);
        assert!((now.x - bar_r.x).abs() < 1., "{k:?}: kept at the bar's start: {now:?} in {bar_r:?}");
        assert_eq!(now.y, rect(&mut x, false).y, "{k:?}: and in its row");
        let _ = r;
        x.esc();
        x.release(true);
        assert!(wins(x.cx, &x.ws).is_empty(), "{k:?}: nothing torn off");
    }
}
#[gpui_kit::test] fn a_sorted_file_tab_is_seen_moving(cx: &mut TestAppContext) { sorting_is_seen(cx, Kind::File) }
#[gpui_kit::test] fn a_sorted_session_tab_is_seen_moving(cx: &mut TestAppContext) { sorting_is_seen(cx, Kind::Session) }
#[gpui_kit::test] fn a_sorted_terminal_tab_is_seen_moving(cx: &mut TestAppContext) { sorting_is_seen(cx, Kind::Term) }
#[gpui_kit::test] fn a_dragged_rail_button_is_seen_moving(cx: &mut TestAppContext) { sorting_is_seen(cx, Kind::Docker) }
#[gpui_kit::test] fn a_sorted_database_tab_is_seen_moving(cx: &mut TestAppContext) { sorting_is_seen(cx, Kind::Db) }
#[gpui_kit::test] fn a_sorted_page_tab_is_seen_moving(cx: &mut TestAppContext) { sorting_is_seen(cx, Kind::Web) }

/// A rail button pressed with a small shake (GPUI makes it a drag after 2 points) still opens its panel; a tab the
/// same: a click is never lost to the drag that tears tabs off.
#[gpui_kit::test]
fn a_shaky_click_on_a_rail_button_or_a_tab_still_acts(cx: &mut TestAppContext) {
    let Setup { h, ws, a, b, .. } = setup(cx, Kind::Term);
    let mut x = H::new(cx, ws, h, Side::One, "shaky");
    let r = x.at(MAIN, "rail-docker", false);
    x.press(MAIN, r); x.to(dpt(r.x + 3., r.y + 1.)); x.to(dpt(r.x + 4., r.y + 2.)); x.release(true);
    assert_eq!(x.read(|w| w.center), crate::ui::shell::Center::Docker, "Docker opened");
    assert!(wins(x.cx, &x.ws).is_empty());
    x.ws(|w, cx| { w.active_term = Some(b.id.clone()); cx.notify(); });
    let t = x.at(MAIN, &main_probe(&a), false);
    x.press(MAIN, t); x.to(dpt(t.x + 3., t.y)); x.to(dpt(t.x + 4., t.y + 1.)); x.release(true);
    assert_eq!(x.read(|w| w.active_term.clone()), Some(a.id.clone()), "the tab was chosen");
}

// ---------------------------------------------------------------------------------------------- the owner's bugs (0.14.1)

/// Three projects in three temp folders (each with a file), the first one shown.
fn three_projects(tag: &str) -> (serde_json::Value, Vec<String>) {
    let mut st = state(json!([]), json!({}));
    let mut roots = vec![];
    let mut ps = vec![];
    for (i, id) in ["p1", "p2", "p3"].iter().enumerate() {
        let root = std::env::temp_dir().join(format!("tern-pw-{tag}-{}-{id}", std::process::id()));
        let _ = std::fs::create_dir_all(&root); std::fs::write(root.join(format!("f{i}.txt")), format!("{i}")).unwrap();
        let r = root.to_string_lossy().to_string();
        ps.push(json!({"id": id, "name": format!("proj{}", i + 1), "root": r, "color": "#7aa2ff", "tabs": [], "sessions": [], "split": "1", "panes": []}));
        roots.push(r);
    }
    st["projects"] = json!(ps); st["activeId"] = json!("p1"); st["layout"]["claudeOpen"] = json!(false);
    (st, roots)
}
fn proj(id: &str) -> Piece { Piece { kind: "project".into(), id: id.into(), pid: id.into() } }
fn main_projects(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<String> { cx.read(|cx| ws.read(cx).main_bar_items("project")) }
fn full_wins(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<(u64, Vec<String>)> { cx.read(|cx| ws.read(cx).wins.list.iter().filter(|w| w.kind == WinKind::Project).map(|w| (w.id, w.pieces.iter().map(|p| p.id.clone()).collect())).collect()) }

/// One row: the layout (displays, which projects are in project windows and where), the gesture, what must be true.
struct Row { name: &'static str, side: Side, projects: usize, windows: Vec<(&'static str, DPt)>, gesture: fn(&mut H) }
fn run_rows(cx: &mut TestAppContext, rows: Vec<Row>) {
    for r in rows {
        let (mut st, roots) = three_projects(r.name);
        st["projects"] = json!(st["projects"].as_array().unwrap()[..r.projects].to_vec());
        let (h, ws) = open(cx, st);
        let mut x = H::new(cx, ws, h, r.side, r.name);
        for (p, at) in &r.windows { let p = proj(p); let at = *at; x.ws(|w, cx| w.move_to_new_window(p, Some(at), cx)); }
        x.settle();
        (r.gesture)(&mut x);
        drop(x);
        for d in roots { let _ = std::fs::remove_dir_all(d); }
    }
}
fn only_project_window(x: &mut H, pid: &str) -> u64 { x.read(|w| w.wins.project_win(pid)) }
fn moved_by(x: &H, id: u64, f0: DRect, dx: f32, dy: f32) { let f = x.frame_of(id); assert!((f.x - f0.x - dx).abs() < 0.01 && (f.y - f0.y - dy).abs() < 0.01, "{}: window {id} moved by ({}, {}), not ({dx}, {dy})", x.name, f.x - f0.x, f.y - f0.y); }

/// (0.14.1, bugs 2, 3 and 4) The only tab of a window moves the window — macOS moves it, smoothly, never a new
/// window, never an empty one left behind — for every kind of window and display; two project windows that cross
/// never move together and never swap their projects; a window in front hides the bar behind it.
#[gpui_kit::test]
fn the_only_tab_of_a_window_moves_it(cx: &mut TestAppContext) {
    let rows = vec![
        // bug 2: the main window's only project tab
        Row { name: "main-only-project", side: Side::One, projects: 1, windows: vec![], gesture: |x| {
            let p = x.at(MAIN, "ptab-p1", false);
            let p = x.grab_window(MAIN, p); let f0 = x.frame_of(MAIN);
            x.drag(p, dpt(p.x + 200., p.y + 150.), 5);
            moved_by(x, MAIN, f0, 200., 150.);
            x.release(false);
            assert!(wins(x.cx, &x.ws).is_empty(), "no new window, none empty");
            assert_eq!(main_projects(x.cx, &x.ws), vec!["p1".to_string()], "the main window keeps its project");
        } },
        // bug 2 / 3: a project window's only project, its window moves; dropped on the main window's project tabs it joins
        Row { name: "project-window-only", side: Side::One, projects: 2, windows: vec![("p2", dpt(700., 300.))], gesture: |x| {
            let w = only_project_window(x, "p2");
            let p = x.at(w, "ptab-p2", false);
            let p = x.grab_window(w, p); let f0 = x.frame_of(w);
            x.drag(p, dpt(p.x - 100., p.y + 60.), 4);
            moved_by(x, w, f0, -100., 60.);
            assert_eq!(wins(x.cx, &x.ws).len(), 1, "no new window");
            let onto = x.at(MAIN, "ptab-p1", false);
            x.drag(dpt(p.x - 100., p.y + 60.), dpt(onto.x + 30., onto.y), 4);
            x.release(false);
            assert!(full_wins(x.cx, &x.ws).is_empty(), "joined the main window; its window closed");
            assert_eq!(main_projects(x.cx, &x.ws), vec!["p1".to_string(), "p2".to_string()]);
        } },
        // bug 4: two project windows cross; only the grabbed one moves; dropped on the other's body (not a bar): nothing joins
        Row { name: "crossing-project-windows", side: Side::One, projects: 3, windows: vec![("p2", dpt(80., 300.)), ("p3", dpt(700., 300.))], gesture: |x| {
            let (w2, w3) = (only_project_window(x, "p2"), only_project_window(x, "p3"));
            let p = x.at(w2, "ptab-p2", false); let f3 = x.frame_of(w3);
            let p = x.grab_window(w2, p); let f0 = x.frame_of(w2);
            x.drag(p, dpt(p.x + 700., p.y + 200.), 10);
            moved_by(x, w2, f0, 700., 200.);
            assert_eq!(x.frame_of(w3), f3, "the other window never moves");
            assert_eq!(full_wins(x.cx, &x.ws).len(), 2, "both still there");
            x.release(false);
            assert_eq!(full_wins(x.cx, &x.ws).iter().map(|w| w.1.clone()).collect::<Vec<_>>(), vec![vec!["p2".to_string()], vec!["p3".to_string()]], "nothing swapped");
            // and back the other way, the mouse-up heard this time (both ways end the drag)
            let p = x.at(w2, "ptab-p2", false);
            x.press(w2, p); x.drag(p, dpt(p.x - 650., p.y - 150.), 8); x.release(true);
            assert_eq!(x.frame_of(w3), f3);
        } },
        // a window in front hides the bar behind it: the carried window's tab never joins a covered bar
        Row { name: "covered-bar", side: Side::One, projects: 3, windows: vec![("p2", dpt(40., 20.)), ("p3", dpt(500., 500.))], gesture: |x| {
            let (w2, w3) = (only_project_window(x, "p2"), only_project_window(x, "p3"));
            // p2's window is in front of the main window's project tabs
            x.d.to_front(w2);
            let covered = x.at(MAIN, "ptab-p1", false);
            assert_eq!(x.d.window_at(covered, None), Some(w2), "the main window's tabs are covered");
            let p = x.at(w3, "ptab-p3", false);
            x.press(w3, p); x.drag(p, covered, 6);
            assert!(x.read(|w| w.wins.hint.as_ref().is_none_or(|h| h.win != MAIN)), "no line in a bar hidden behind another window");
            x.release(false);
            assert_eq!(main_projects(x.cx, &x.ws), vec!["p1".to_string()], "the main window got nothing");
            // (the front window's own project tabs are under the pointer there: it took it, or it stayed a window)
            assert!(x.read(|w| w.wins.project_win("p3")) != MAIN);
            let _ = w2;
        } },
        // the main window is never carried into another window (it would be left empty)
        Row { name: "main-never-joins", side: Side::One, projects: 2, windows: vec![("p2", dpt(800., 100.))], gesture: |x| {
            let w = only_project_window(x, "p2");
            let p = x.at(MAIN, "ptab-p1", false);
            let onto = x.at(w, "ptab-p2", false);
            x.press(MAIN, p); x.drag(p, dpt(p.x + 30., p.y + 30.), 2);
            let delta = dpt(onto.x - p.x - 30., onto.y - p.y - 30.);
            x.drag(dpt(p.x + 30., p.y + 30.), dpt(p.x + 30. + delta.x, p.y + 30. + delta.y), 4);
            assert!(x.read(|w| w.wins.hint.is_none()), "no line for the main window");
            x.release(false);
            assert_eq!(main_projects(x.cx, &x.ws), vec!["p1".to_string()]);
            assert_eq!(full_wins(x.cx, &x.ws), vec![(w, vec!["p2".to_string()])]);
        } },
    ];
    run_rows(cx, rows);
}

/// (0.13.0, the owner's report on two displays; 0.14.1 on the desktop's points) With the main window on a second
/// display (right of, left of, above the main one): a tab torn off there opens there under the pointer; it follows
/// the pointer across to the other display with the tab where it was taken; dropped on a bar it joins it; a lone
/// tab's window is moved by macOS onto the other display and joins a bar there.
fn two_displays(cx: &mut TestAppContext, side: Side) {
    let Setup { h, ws, a, b, c } = setup(cx, Kind::File);
    let mut x = H::new(cx, ws, h, side, &format!("{side:?}"));
    let second = displays(side)[1];
    let main = displays(side)[0];
    let mo = dpt(second.visible.x + 60., second.visible.y + 40.);
    x.d.set_frame(MAIN, DRect { x: mo.x, y: mo.y, w: 1440., h: 875. });
    x.settle();
    // reorder on the second display
    let (pa, pb) = (x.at(MAIN, &main_probe(&a), false), x.at(MAIN, &main_probe(&b), false));
    x.press(MAIN, pa); x.to(dpt(pa.x + 3., pa.y)); x.drag(pa, dpt(pb.x + 6., pb.y), 3); x.release(true);
    assert!(wins(x.cx, &x.ws).is_empty(), "{side:?}: a reorder makes no window");
    // torn off there: its window opens there, under the pointer
    let pa = x.at(MAIN, &main_probe(&a), false);
    x.press(MAIN, pa); x.to(dpt(pa.x + 3., pa.y));
    let out = dpt(pa.x + 40., pa.y + 260.);
    x.drag(pa, out, 3);
    let t = wins(x.cx, &x.ws)[0].0;
    let f = x.frame_of(t);
    assert!(second.frame.contains(f.origin()) && f.contains(out), "{side:?}: on the second display, under the pointer: {f:?}");
    let opened = x.d.0.borrow().opened.iter().rev().find(|o| o.0 == t).cloned().expect("opened");
    assert_eq!(opened.2, Some(second.id), "{side:?}: opened on the second display");
    let off = out - f.origin();
    assert!(off.y > 0. && off.y < 60., "{side:?}: the pointer is on its tab: {off:?}");
    // across to the main display: the same place under the pointer
    let g = dpt(700., 420.);
    x.drag(out, g, 6);
    let f = x.frame_of(t);
    assert!((f.x - (g.x - off.x)).abs() < 0.01 && (f.y - (g.y - off.y)).abs() < 0.01, "{side:?}: the tab stays under the pointer: {f:?}");
    assert!(main.frame.contains(g));
    x.release(true);
    // its only tab: macOS moves it onto the second display, onto the main window's bar there; it joins
    let pw = x.at(t, &win_probe(&a), false);
    let onto = x.at(MAIN, &main_probe(&c), true);
    x.press(t, pw); x.drag(pw, onto, 8);
    assert!(second.frame.contains(onto));
    x.release(false);
    assert!(wins(x.cx, &x.ws).is_empty(), "{side:?}: joined, its window closed");
    assert_eq!(holder(&mut x, &a), None);
}
#[gpui_kit::test] fn tabs_tear_off_and_join_on_a_display_right_of_the_main_one(cx: &mut TestAppContext) { two_displays(cx, Side::Right) }
#[gpui_kit::test] fn tabs_tear_off_and_join_on_a_display_left_of_the_main_one(cx: &mut TestAppContext) { two_displays(cx, Side::Left) }
#[gpui_kit::test] fn tabs_tear_off_and_join_on_a_display_above_the_main_one(cx: &mut TestAppContext) { two_displays(cx, Side::Above) }

/// (0.13.0) In full screen a torn-off tab opens over the full-screen window, in its Space, and so does Move Tab to New
/// Window; (0.14.1) New Window opens full screen in a Space of its own; once no Tern window is in full screen the
/// ones over it are ordinary windows again; a full-screen window's only tab does not move it (as macOS).
#[gpui_kit::test]
fn full_screen_windows(cx: &mut TestAppContext) {
    let Setup { h, ws, a, c, .. } = setup(cx, Kind::File);
    let mut x = H::new(cx, ws, h, Side::One, "full screen");
    x.d.0.borrow_mut().full.insert(MAIN);
    let pa = x.at(MAIN, &main_probe(&a), false);
    x.press(MAIN, pa); x.to(dpt(pa.x + 3., pa.y)); x.drag(pa, dpt(pa.x + 40., pa.y + 260.), 3); x.release(true);
    let w = wins(x.cx, &x.ws); assert_eq!(w.len(), 1);
    assert!(x.read(|ws| ws.wins.get(w[0].0).unwrap().over_full) && x.d.0.borrow().over_full.contains(&w[0].0), "the torn-off window stays over the full-screen one");
    let hh = x.h;
    let cid = c.id.clone();
    x.cx.update_window(hh, |_, window, cx| x.ws.update(cx, |w, cx| { w.act_in(window, cx); w.open_file(&cid, window, cx); w.run_keymap_action("Tern.MoveTabToNewWindow", window, cx); })).unwrap();
    x.settle();
    assert_eq!(wins(x.cx, &x.ws).len(), 2);
    assert!(x.read(|w| w.wins.list.iter().all(|w| w.over_full)), "Move Tab to New Window in full screen: over it too");
    // File → New Window from a full-screen window: a window of its own, never glued over it
    let nw = x.ws(|w, cx| w.new_project_window(cx)); x.cx.run_until_parked();
    assert!(!x.read(|w| w.wins.get(nw).unwrap().over_full), "New Window is not glued over the full-screen window");
    assert_eq!(crate::ui::wins::Opening::NewWindow.placement(true), crate::ui::wins::Placement::OwnFullScreen);
    x.d.0.borrow_mut().full.clear();
    x.ws(|w, _| w.wins_full_check());
    assert!(x.read(|w| w.wins.list.iter().all(|w| !w.over_full)), "out of full screen: ordinary windows");
}

/// (0.14.1) A drag whose mouse-up never comes (macOS keeps it after moving a window) ends when the button is up; a
/// press while a drag is on ends that drag first.
#[gpui_kit::test]
fn a_drag_ends_when_the_button_is_up(cx: &mut TestAppContext) {
    let Setup { h, ws, a, b, .. } = setup(cx, Kind::File);
    let mut x = H::new(cx, ws, h, Side::One, "button up");
    let t = x.ws(|w, cx| w.move_to_new_window(a.clone(), Some(dpt(600., 300.)), cx));
    x.settle();
    let p = x.at(t, &win_probe(&a), false);
    x.press(t, p); x.drag(p, dpt(p.x + 80., p.y + 40.), 3);
    x.release(false);
    assert!(x.read(|w| w.wins.drag.is_idle()));
    // a tab drag left hanging (its button-up lost): the next press ends it
    let pb = x.at(MAIN, &main_probe(&b), false);
    x.press(MAIN, pb); x.to(dpt(pb.x + 4., pb.y));
    assert!(x.read(|w| !w.wins.drag.is_idle()));
    x.d.0.borrow_mut().down = true;
    x.press(MAIN, pb);
    x.release(true);
    assert!(wins(x.cx, &x.ws).iter().all(|w| w.0 == t), "nothing torn off by a lost button-up");
}

// ---------------------------------------------------------------------------------------------- This Tab / New Tab

/// (0.14.2, the owner's words; 0.14.1's bug 1) Opening a project when the window shows one asks This Tab / New Tab.
/// This Tab: the shown project closes as closing it does (its files saved) and the new one takes its place (the same
/// tab place), in the main window and in a project window; refused while a file needs the user (nothing is replaced).
/// New Tab: a project tab added to the same window, attached (as before 0.13.0); no window is made. A project opened
/// without asking (Claude, the `tern` command) is a New Tab whatever is remembered: nothing of yours closes. "Remember
/// my choice" keeps the answer; an open project is never opened twice; a separate window stays File → New Window.
#[gpui_kit::test]
fn this_tab_replaces_and_new_tab_adds(cx: &mut TestAppContext) {
    let (st, roots) = three_projects("where");
    let (h, ws) = open(cx, st);
    let mut x = H::new(cx, ws, h, Side::One, "where");
    x.d.set_frame(MAIN, drect(40., 60., 1200., 700.)); x.settle();
    let extra: Vec<String> = (4..11).map(|i| { let r = std::env::temp_dir().join(format!("tern-pw-where-{}-x{i}", std::process::id())); let _ = std::fs::create_dir_all(&r); r.to_string_lossy().to_string() }).collect();
    let pid_of = |x: &mut H, r: &str| x.read(|w| w.saved.projects.iter().find(|p| p.root == r).map(|p| p.id.clone()));
    let ask = |x: &mut H, win: u64, r: &str| { let wh = handle(x.cx, &x.ws, win); let r = r.to_string(); x.cx.update_window(wh, |_, window, cx| x.ws.update(cx, |w, cx| { w.act_in(window, cx); w.open_project_asking(&r, cx); })).unwrap(); x.settle(); wh };
    // the question's words are the owner's
    let hh = x.h;
    ask(&mut x, MAIN, &extra[0]);
    assert!(x.read(|w| w.wins.where_ask.is_some()), "This Tab / New Tab is asked");
    frame(x.cx, hh);
    assert!(drawn("where-this") && drawn("where-new") && drawn("where-cancel"));
    assert_eq!((crate::ui::recentui::OpenIn::ThisTab.button(), crate::ui::recentui::OpenIn::NewTab.button()), ("This Tab", "New Tab"));
    click(x.cx, hh, "where-cancel"); x.settle();
    assert!(pid_of(&mut x, &extra[0]).is_none(), "Cancel opens nothing");
    // This Tab: p1 (with an unsaved file) closes, its file saved, and the new project is where p1 was
    let f1 = format!("{}/f0.txt", roots[0]);
    let f1b = f1.clone();
    x.cx.update_window(hh, |_, window, cx| x.ws.update(cx, |w, cx| { w.open_file(&f1b, window, cx); let st = w.editors.docs.get(&f1b).unwrap().state.clone(); st.update(cx, |s, cx| s.set_value("edited", window, cx)); })).unwrap();
    ask(&mut x, MAIN, &extra[0]);
    click(x.cx, hh, "where-this"); x.settle();
    let p4 = pid_of(&mut x, &extra[0]).expect("opened");
    assert_eq!(main_projects(x.cx, &x.ws), vec![p4.clone(), "p2".to_string(), "p3".to_string()], "it took p1's place");
    assert!(!x.read(|w| w.saved.projects.iter().any(|p| p.id == "p1")), "p1 closed");
    assert_eq!(std::fs::read_to_string(&f1).unwrap(), "edited", "its unsaved file was saved, as closing it does");
    assert_eq!(x.read(|w| w.saved.active_id.clone()), Some(p4.clone()), "the window shows it");
    assert!(wins(x.cx, &x.ws).is_empty(), "no window made");
    // New Tab: a project tab added to the same window, after the others, shown; nothing closes, no window
    ask(&mut x, MAIN, &extra[1]);
    click(x.cx, hh, "where-new"); x.settle();
    let p5 = pid_of(&mut x, &extra[1]).expect("opened");
    assert_eq!(main_projects(x.cx, &x.ws), vec![p4.clone(), "p2".to_string(), "p3".to_string(), p5.clone()], "a tab of the same window, added");
    assert_eq!(x.read(|w| w.saved.active_id.clone()), Some(p5.clone()), "and shown");
    assert!(wins(x.cx, &x.ws).is_empty(), "no window made");
    // a project window (File → New Window, the way to a separate window): the first project opens in it unasked;
    // This Tab and New Tab there act in that window, never in the main window
    let nw = x.ws(|w, cx| w.new_project_window(cx)); x.settle();
    ask(&mut x, nw, &extra[2]);
    let p6 = pid_of(&mut x, &extra[2]).expect("opened in the empty project window unasked");
    assert_eq!(full_wins(x.cx, &x.ws), vec![(nw, vec![p6.clone()])]);
    let wh = ask(&mut x, nw, &extra[3]);
    click(x.cx, wh, "where-new"); x.settle();
    let p7 = pid_of(&mut x, &extra[3]).expect("opened");
    assert_eq!(full_wins(x.cx, &x.ws), vec![(nw, vec![p6.clone(), p7.clone()])], "New Tab: a tab of the project window");
    let wh = ask(&mut x, nw, &extra[4]);
    click(x.cx, wh, "where-this"); x.settle();
    let p8 = pid_of(&mut x, &extra[4]).expect("opened");
    assert_eq!(full_wins(x.cx, &x.ws), vec![(nw, vec![p6.clone(), p8.clone()])], "This Tab: in p7's place there");
    assert!(!x.read(|w| w.saved.projects.iter().any(|p| p.id == p7)), "p7 closed");
    assert_eq!(main_projects(x.cx, &x.ws), vec![p4.clone(), "p2".to_string(), "p3".to_string(), p5.clone()], "the main window is untouched");
    // refused: a file with an open question (a file of another machine that changed there) keeps its project open,
    // the reason is said, and nothing is replaced
    let q = "tern://m1/srv/app/x.txt".to_string();
    x.ws(|w, _| { w.switch_project("p2"); let p = w.saved.projects.iter_mut().find(|p| p.id == "p2").unwrap(); p.tabs.push(serde_json::from_value(json!({"path": q, "dirty": false})).unwrap()); w.editors.changed.insert(q.clone()); });
    let n = x.read(|w| w.saved.projects.len());
    let r = extra[5].clone();
    x.cx.update_window(hh, |_, window, cx| x.ws.update(cx, |w, cx| { w.act_in(window, cx); w.open_project_in(&r, crate::ui::recentui::OpenIn::ThisTab, cx); })).unwrap();
    x.settle();
    assert!(x.read(|w| w.saved.projects.iter().any(|p| p.id == "p2")), "p2 stays open");
    assert_eq!(x.read(|w| w.saved.projects.len()), n, "nothing was opened in its place");
    assert!(x.read(|w| w.toast.clone().map(|t| t.to_string()).unwrap_or_default()).contains("stays open: a file there needs you"), "the reason is said");
    x.ws(|w, _| { w.editors.changed.clear(); let p = w.saved.projects.iter_mut().find(|p| p.id == "p2").unwrap(); p.tabs.retain(|t| !t.path.starts_with("tern://")); });
    // remember my choice: kept as New Tab; the next one is not asked and adds a tab
    ask(&mut x, MAIN, &extra[5]);
    click(x.cx, hh, "where-remember"); click(x.cx, hh, "where-new"); x.settle();
    assert_eq!(x.read(|w| w.saved.settings.open_in.clone()), crate::core::store::OPEN_NEW_TAB);
    let n = main_projects(x.cx, &x.ws).len();
    ask(&mut x, MAIN, &extra[6]);
    assert!(x.read(|w| w.wins.where_ask.is_none()), "remembered: not asked");
    assert_eq!(main_projects(x.cx, &x.ws).len(), n + 1, "a tab added");
    // not asked (Claude's tools, the `tern` command): a New Tab of the window in use, nothing closes, even with This
    // Tab remembered
    x.ws(|w, _| w.saved.settings.open_in = crate::core::store::OPEN_THIS_TAB.into());
    let n = x.read(|w| w.saved.projects.len());
    let r9 = std::env::temp_dir().join(format!("tern-pw-where-{}-x99", std::process::id())); let _ = std::fs::create_dir_all(&r9); let r9 = r9.to_string_lossy().to_string();
    let r9b = r9.clone();
    x.cx.update_window(hh, |_, window, cx| x.ws.update(cx, |w, cx| { w.act_in(window, cx); w.open_project_from(&r9b, cx); })).unwrap();
    x.settle();
    assert_eq!(x.read(|w| w.saved.projects.len()), n + 1, "added, nothing closed");
    assert!(main_projects(x.cx, &x.ws).contains(&pid_of(&mut x, &r9).unwrap()), "a tab of the main window");
    // already open in a window: that window shows it, nothing opens twice
    let r6b = extra[2].clone();
    x.cx.update_window(hh, |_, window, cx| x.ws.update(cx, |w, cx| { w.act_in(window, cx); w.open_project_from(&r6b, cx); })).unwrap();
    x.settle();
    assert_eq!(x.read(|w| w.saved.projects.len()), n + 1, "not opened twice");
    assert_eq!(x.read(|w| w.wins.in_use), nw, "its window is in front");
    drop(x);
    for r in roots.into_iter().chain(extra).chain([r9]) { let _ = std::fs::remove_dir_all(r); }
}

/// (0.14.2, the regression review) A project that waits for its machine to connect opens as it was asked for when the
/// machine comes: one Claude or the `tern` command opened is a New Tab (no question, nothing replaced, even with This
/// Tab remembered); one a person opened is asked (or follows the remembered choice).
#[gpui_kit::test]
fn a_project_waiting_for_its_machine_opens_as_it_was_asked(cx: &mut TestAppContext) {
    let (mut st, roots) = three_projects("waitm");
    st["settings"]["openIn"] = json!("this-tab");
    let (h, ws) = open(cx, st);
    let online = crate::core::remote::client::LinkState::Online { host: "m".into(), home: "/".into(), version: "0.14.2".into(), via: "direct".into(), rtt: 5 };
    let mk = |n: &str| { let r = std::env::temp_dir().join(format!("tern-pw-waitm-{}-{n}", std::process::id())); let _ = std::fs::create_dir_all(&r); r.to_string_lossy().to_string() };
    let (r1, r2) = (mk("claude"), mk("person"));
    // Claude's: a New Tab
    let (a, o) = (r1.clone(), online.clone());
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.remote.recent.wait.insert("m1".into(), (a.clone(), std::time::Instant::now(), false)); w.recent_on_state("m1", &o, cx); })).unwrap();
    frame(cx, h);
    let (n, p1, asked) = cx.read(|cx| { let w = ws.read(cx); (w.saved.projects.len(), w.saved.projects.iter().any(|p| p.id == "p1"), w.wins.where_ask.is_some()) });
    assert_eq!((n, p1, asked), (4, true, false), "unasked: added as a tab, nothing replaced, no question");
    // the person's: the remembered This Tab applies
    let shown = cx.read(|cx| ws.read(cx).saved.active_id.clone().unwrap());
    let (b, o) = (r2.clone(), online.clone());
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.remote.recent.wait.insert("m1".into(), (b.clone(), std::time::Instant::now(), true)); w.recent_on_state("m1", &o, cx); })).unwrap();
    frame(cx, h);
    let (n, still) = cx.read(|cx| { let w = ws.read(cx); (w.saved.projects.len(), w.saved.projects.iter().any(|p| p.id == shown)) });
    assert_eq!((n, still), (4, false), "asked for: This Tab took the shown project's place");
    for r in roots.into_iter().chain([r1, r2]) { let _ = std::fs::remove_dir_all(r); }
}

/// (0.14.2) A choice an older Tern remembered reads as it means now: 0.14.1's "This window" is This Tab, its "New
/// window" New Tab (the owner's decision), 0.13's "this" (it added a tab) New Tab; then it is not asked again.
#[gpui_kit::test]
fn a_remembered_window_choice_becomes_a_tab_choice(cx: &mut TestAppContext) {
    for (old, now, replaces) in [("new", crate::core::store::OPEN_NEW_TAB, false), ("replace", crate::core::store::OPEN_THIS_TAB, true), ("this", crate::core::store::OPEN_NEW_TAB, false)] {
        let (mut st, roots) = three_projects(&format!("mig-{old}"));
        st["settings"]["openIn"] = json!(old);
        let (h, ws) = open(cx, st);
        assert_eq!(cx.read(|cx| ws.read(cx).saved.settings.open_in.clone()), now, "{old} reads as {now}");
        let r = std::env::temp_dir().join(format!("tern-pw-mig-{}-{old}", std::process::id())); let _ = std::fs::create_dir_all(&r); let r = r.to_string_lossy().to_string();
        let r2 = r.clone();
        cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.open_project_asking(&r2, cx); })).unwrap();
        frame(cx, h);
        let (asked, n, made, p1) = cx.read(|cx| { let w = ws.read(cx); (w.wins.where_ask.is_some(), w.saved.projects.len(), w.wins.list.len(), w.saved.projects.iter().any(|p| p.id == "p1")) });
        assert!(!asked, "{old}: remembered, not asked");
        assert_eq!(made, 0, "{old}: never a window of its own");
        assert_eq!((n, p1), if replaces { (3, false) } else { (4, true) }, "{old}: {}", if replaces { "replaced the shown project" } else { "added a tab" });
        // the next save writes the new value
        let saved = cx.read(|cx| serde_json::to_value(&ws.read(cx).saved).unwrap());
        assert_eq!(saved["settings"]["openIn"], json!(now));
        let _ = std::fs::remove_dir_all(&r);
        for r in roots { let _ = std::fs::remove_dir_all(r); }
    }
}

/// (0.14.1) Closing a project (its tab's ✕, Close project) closes its files as their tabs would: an unsaved file is
/// saved first (the ✕ dropped the project and left the file unsaved).
#[gpui_kit::test]
fn closing_a_project_saves_its_files_and_never_drops_work(cx: &mut TestAppContext) {
    let (st, roots) = three_projects("close");
    let (h, ws) = open(cx, st);
    let f = format!("{}/f0.txt", roots[0]);
    let f2 = f.clone();
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_file(&f2, window, cx); let st = w.editors.docs.get(&f2).unwrap().state.clone(); st.update(cx, |s, cx| s.set_value("kept", window, cx)); })).unwrap();
    frame(cx, h);
    click(cx, h, "pclose-p1");
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "kept", "saved as closing its tab would");
    assert!(!cx.read(|cx| ws.read(cx).saved.projects.iter().any(|p| p.id == "p1")), "closed");
    // work going on is asked about (Claude working there): Cancel leaves everything as it was, Close Project closes it
    let busy = |pid: &str| { let pid = pid.to_string(); move |w: &mut Workspace, cx: &mut gpui_kit::Context<Workspace>| { w.switch_project(&pid); let p = w.saved.projects.iter_mut().find(|p| p.id == pid).unwrap(); p.sessions.push(serde_json::from_value(json!({"id": format!("busy-{pid}"), "title": "Busy one", "mode": "acceptEdits", "msgs": [], "status": "working", "usage": {"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"thinking":0}, "cost": 0.0, "turns": 0})).unwrap()); cx.notify(); } };
    cx.update(|cx| ws.update(cx, busy("p2")));
    frame(cx, h);
    click(cx, h, "pclose-p2"); frame(cx, h);
    assert!(drawn("close-confirm"), "asked: Close “proj2”?");
    assert!(cx.read(|cx| ws.read(cx).wins.close_ask.as_ref().is_some_and(|a| a.running == [("Busy one".to_string(), "Claude is working".to_string())])));
    click(cx, h, "close-cancel"); frame(cx, h);
    assert!(cx.read(|cx| ws.read(cx).saved.projects.iter().any(|p| p.id == "p2")), "Cancel: it stays open, as it was");
    click(cx, h, "pclose-p2"); frame(cx, h); click(cx, h, "close-confirm"); frame(cx, h);
    assert!(!cx.read(|cx| ws.read(cx).saved.projects.iter().any(|p| p.id == "p2")), "Close Project: closed");
    // This Tab over a project with work going on: asked; Close Project goes on with the opening, in its place
    cx.update(|cx| ws.update(cx, busy("p3")));
    let r = std::env::temp_dir().join(format!("tern-pw-close-{}-new", std::process::id())); let _ = std::fs::create_dir_all(&r); let r = r.to_string_lossy().to_string();
    let r2 = r.clone();
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.open_project_in(&r2, crate::ui::recentui::OpenIn::ThisTab, cx); })).unwrap();
    frame(cx, h);
    assert!(drawn("close-confirm") && cx.read(|cx| ws.read(cx).saved.projects.iter().any(|p| p.id == "p3")), "asked first, nothing replaced yet");
    click(cx, h, "close-confirm"); frame(cx, h);
    assert!(!cx.read(|cx| ws.read(cx).saved.projects.iter().any(|p| p.id == "p3")), "p3 closed");
    assert!(cx.read(|cx| ws.read(cx).saved.projects.iter().any(|p| p.root == r)), "and the new project opened in its place");
    let _ = std::fs::remove_dir_all(&r);
    for r in roots { let _ = std::fs::remove_dir_all(r); }
}
/// (0.18.1) The unsaved file of the split's other group is saved too (only the group in use was), and a file that needs
/// the person keeps the project and everything in it.
#[gpui_kit::test]
fn closing_a_project_saves_the_files_of_every_editor_group(cx: &mut TestAppContext) {
    let (st, roots) = three_projects("closegroups");
    let (h, ws) = open(cx, st);
    let (a, b) = (format!("{}/f0.txt", roots[0]), format!("{}/f1.txt", roots[0]));
    std::fs::write(&b, "1").unwrap();
    for f in [&a, &b] { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_file(f, window, cx); let st = w.editors.docs.get(f).unwrap().state.clone(); st.update(cx, |s, cx| s.set_value("kept", window, cx)); })).unwrap(); frame(cx, h); }
    cx.update(|cx| ws.update(cx, |w, cx| { let p = w.saved.projects.iter_mut().find(|p| p.id == "p1").unwrap(); crate::core::editx::split_open(p, false, &[]).unwrap(); assert_eq!(crate::core::editx::group_count(p), 2); cx.notify(); }));
    frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.editx_focus_group(0, window, cx); w.close_tab(&b, cx); })).unwrap(); frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let st = w.editors.docs.get(&b).expect("the other group shows it").state.clone(); st.update(cx, |s, cx| s.set_value("kept there", window, cx)); })).unwrap();
    click(cx, h, "pclose-p1");
    assert_eq!((std::fs::read_to_string(&a).unwrap().as_str(), std::fs::read_to_string(&b).unwrap().as_str()), ("kept", "kept there"));
    assert!(cx.read(|cx| { let w = ws.read(cx); !w.saved.projects.iter().any(|p| p.id == "p1") && !w.editors.docs.contains_key(&b) }), "closed, and nothing of it is kept");
    for r in roots { let _ = std::fs::remove_dir_all(r); }
}

// ---------------------------------------------------------------------------------------------- commands and windows

/// Move Tab to New Window (the tab's menu and the command), Move to Main Window, Merge All Windows; the main window
/// leaves out what a window of its own shows, and a command in that window acts there (⌘W closes its tab, ⌘S its file).
#[gpui_kit::test]
fn tabs_move_to_windows_of_their_own_and_back(cx: &mut TestAppContext) {
    let Setup { h, ws, a, b, c } = setup(cx, Kind::File);
    clear_probes(); frame(cx, h);
    let pa = crate::ui::kit::PROBES.with(|p| p.borrow().get(&main_probe(&a)).copied()).unwrap(); let pa = point(pa.origin.x + px(6.), pa.origin.y + px(6.));
    ev(cx, h, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Right, position: pa, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }));
    ev(cx, h, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Right, position: pa, modifiers: Modifiers::default(), click_count: 1 }));
    frame(cx, h);
    click(cx, h, "tm-new-window");
    frame_all(cx, &ws, h);
    let w = wins(cx, &ws); assert_eq!(w.len(), 1); assert_eq!(w[0].1, vec![a.clone()]);
    let wid = w[0].0;
    clear_probes(); frame(cx, h);
    assert!(!drawn(&main_probe(&a)) && drawn(&main_probe(&b)), "the main window leaves it out");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_file(&b.id, window, cx); w.run_keymap_action("Tern.MoveTabToNewWindow", window, cx); })).unwrap();
    frame_all(cx, &ws, h);
    assert_eq!(wins(cx, &ws).len(), 2, "a second window");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&a.id, window, cx))).unwrap();
    frame_all(cx, &ws, h);
    assert_eq!(cx.read(|cx| ws.read(cx).wins.in_use), wid, "its window is the one in use");
    assert_ne!(cx.read(|cx| ws.read(cx).project().unwrap().active.clone()), Some(a.id.clone()), "the main window does not show it");
    let wh = handle(cx, &ws, wid);
    cx.update_window(wh, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); let st = w.editors.docs.get(&a.id).unwrap().state.clone(); st.update(cx, |s, cx| s.set_value("changed here", window, cx)); w.run_keymap_action("SaveAll", window, cx); })).unwrap();
    frame_all(cx, &ws, h);
    assert_eq!(std::fs::read_to_string(&a.id).unwrap(), "changed here", "⌘S in a window of its own saves its file");
    assert_eq!(std::fs::read_to_string(&c.id).unwrap(), "3", "and no other");
    cx.update_window(wh, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.run_keymap_action("Tern.MoveToMainWindow", window, cx); })).unwrap();
    frame_all(cx, &ws, h);
    assert_eq!(wins(cx, &ws).len(), 1, "back in the main window; its empty window closed");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("Tern.MergeAllWindows", window, cx))).unwrap();
    frame_all(cx, &ws, h);
    assert!(wins(cx, &ws).is_empty(), "every tab back in the main window");
    let id = cx.update(|cx| ws.update(cx, |w, cx| w.move_to_new_window(c.clone(), None, cx)));
    frame_all(cx, &ws, h);
    let wh = handle(cx, &ws, id);
    cx.update_window(wh, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.run_keymap_action("CloseContent", window, cx); })).unwrap();
    frame_all(cx, &ws, h);
    assert!(wins(cx, &ws).is_empty(), "⌘W closed its tab and the window");
    assert!(!cx.read(|cx| ws.read(cx).project().unwrap().tabs.iter().any(|t| t.path == c.id)), "the file's tab is closed, as ⌘W would");
    assert!(cx.read(|cx| ws.read(cx).project().unwrap().tabs.iter().any(|t| t.path == b.id)), "another file is untouched");
}

/// A Claude session and the Database view side by side in a window of their own (the owner's main case).
#[gpui_kit::test]
fn a_session_and_the_database_share_a_window(cx: &mut TestAppContext) {
    let mut st = db_state(json!([db_conn("c1", "dev")]));
    let s2 = json!({"id": "s2", "title": "Two", "mode": "acceptEdits", "msgs": [], "status": "done", "usage": {"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"thinking":0}, "cost": 0.0, "turns": 0});
    st["projects"][0]["sessions"].as_array_mut().unwrap().push(s2);
    let (h, ws) = open(cx, st);
    let pid = cx.read(|cx| ws.read(cx).saved.active_id.clone().unwrap());
    let sess = Piece { kind: "session".into(), id: "s2".into(), pid: pid.clone() };
    let dbv = Piece { kind: "view".into(), id: "database".into(), pid: pid.clone() };
    let id = cx.update(|cx| ws.update(cx, |w, cx| w.move_to_new_window(sess.clone(), None, cx)));
    cx.update(|cx| ws.update(cx, |w, cx| w.move_to_window(dbv.clone(), id, None, cx)));
    frame_all(cx, &ws, h);
    assert_eq!(wins(cx, &ws)[0].1, vec![sess.clone(), dbv.clone()]);
    frame_win(cx, &ws, id);
    assert!(drawn("db-tabs") || drawn("db-add") || drawn("db-tab-new"), "the Database view is drawn in its window");
    cx.update(|cx| ws.update(cx, |w, cx| { w.center = crate::ui::shell::Center::Database; cx.notify(); }));
    frame_all(cx, &ws, h);
    assert_eq!(cx.read(|cx| ws.read(cx).center), crate::ui::shell::Center::Editor, "asked for in the main window, its window comes to the front instead");
    assert_eq!(cx.read(|cx| ws.read(cx).wins.in_use), id);
    let wh = handle(cx, &ws, id);
    cx.update_window(wh, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); if let Some(x) = w.wins.get_mut(id) { x.active = 0; } cx.notify(); })).unwrap();
    frame_win(cx, &ws, id);
    assert!(drawn("send-s2"), "the chat's message box is drawn in its window");
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().active_session.clone()), Some("s".to_string()), "the main window shows the other session");
    cx.update_window(wh, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.open_overlay("search", window, cx); w.flash("hello there", cx); })).unwrap();
    frame_all(cx, &ws, h);
    assert_eq!(cx.read(|cx| ws.read(cx).wins.layer), id, "popups and messages are drawn in the window in use");
    cx.update(|cx| ws.update(cx, |w, cx| { w.overlay = None; cx.notify(); }));
    let closed = cx.update_window(wh, |_, window, cx| ws.update(cx, |w, cx| w.win_should_close_pub(id, window, cx))).unwrap();
    frame_all(cx, &ws, h);
    assert!(closed, "the window closes");
    assert!(wins(cx, &ws).is_empty());
    assert!(!cx.read(|cx| ws.read(cx).project().unwrap().sessions.iter().any(|s| s.id == "s2")), "its session closed with it");
}

/// Windows are remembered: what each holds and where; restored at the next start; a display that is gone opens them
/// on the main display, inside it; tabs that are gone are left out.
#[gpui_kit::test]
fn windows_are_remembered_and_restored(cx: &mut TestAppContext) {
    let (st, root) = files_state("wins-restore");
    let a = format!("{root}/notes.txt");
    let mut st = st;
    st["projects"][0]["tabs"] = json!([{"path": a, "dirty": false}]); st["projects"][0]["active"] = json!(a);
    let pid = st["projects"][0]["id"].as_str().unwrap().to_string();
    st["windows"] = json!([
        {"pieces": [{"kind": "file", "id": a, "pid": pid}, {"kind": "view", "id": "docker", "pid": pid}], "active": 1, "place": {"display": "gone-display", "x": 4000.0, "y": 3000.0, "w": 700.0, "h": 500.0}},
        {"pieces": [{"kind": "session", "id": "no-such-session", "pid": pid}]}
    ]);
    st["mainWindow"] = json!({"display": "d1", "x": 10.0, "y": 20.0, "w": 1300.0, "h": 800.0});
    let (h, ws) = open(cx, st);
    frame_all(cx, &ws, h);
    let w = wins(cx, &ws);
    assert_eq!(w.len(), 1, "the window whose tab is gone is not opened");
    assert_eq!(w[0].1.len(), 2);
    assert_eq!(cx.read(|cx| ws.read(cx).wins.get(w[0].0).map(|x| x.active)), Some(1), "its shown tab");
    let wh = handle(cx, &ws, w[0].0);
    let b = cx.update_window(wh, |_, window, _| window.bounds()).unwrap();
    let d = cx.update(|cx| cx.primary_display().unwrap().bounds());
    assert!(b.origin.x + b.size.width <= d.origin.x + d.size.width && b.origin.y + b.size.height <= d.origin.y + d.size.height, "inside the main display: {b:?} in {d:?}");
    assert!(!cx.read(|cx| ws.read(cx).saved.windows.is_empty()), "kept in the saved state");
    let saved = cx.read(|cx| serde_json::to_value(&ws.read(cx).saved).unwrap());
    assert_eq!(saved["windows"][0]["pieces"][1]["id"], json!("docker"));
    assert_eq!(saved["mainWindow"]["w"], json!(1300.0));
    let _ = std::fs::remove_dir_all(&root);
}

/// Pieces that close elsewhere leave their window; a window left with none closes by itself.
#[gpui_kit::test]
fn a_window_whose_tabs_close_elsewhere_goes_away(cx: &mut TestAppContext) {
    let Setup { h, ws, a, .. } = setup(cx, Kind::Session);
    cx.update(|cx| ws.update(cx, |w, cx| { w.move_to_new_window(a.clone(), None, cx); }));
    frame_all(cx, &ws, h);
    assert_eq!(wins(cx, &ws).len(), 1);
    cx.update(|cx| ws.update(cx, |w, cx| w.close_session(&a.id, cx)));
    frame_all(cx, &ws, h);
    assert!(wins(cx, &ws).is_empty(), "its only session closed: the window went away");
}

/// Settings → General has "Drag tabs out to new windows" (on by default).
#[gpui_kit::test]
fn settings_has_the_drag_out_switch(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([]), json!({})));
    assert!(cx.read(|cx| ws.read(cx).saved.settings.drag_out), "on by default");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("settings", window, cx))).unwrap();
    frame(cx, h);
    click(cx, h, "seg-dragout-Off");
    assert!(!cx.read(|cx| ws.read(cx).saved.settings.drag_out), "turned off");
}

/// Bug (owner, 2026-12-18): the update card ran past the window's right edge; every card and popup stays inside a
/// narrow window.
#[gpui_kit::test]
fn the_update_card_and_popups_stay_inside_a_narrow_window(cx: &mut TestAppContext) {
    for (w, hh) in [(1440., 900.), (420., 380.)] {
        let (h, ws) = crate::uitests::open_sized(cx, state(json!([]), json!({})), w, hh);
        let long = format!("- {}\n- {}\n- a very long line of release notes that goes on and on about the windows of their own and what they do", "x".repeat(300), "/Users/someone/Projects/a-very-long-folder-name/native/scripts/release-everything-at-once.sh");
        cx.update(|cx| ws.update(cx, |w, cx| { w.upd.st = crate::ui::update::St::Available(crate::core::update::Latest { version: "9.9.9".into(), notes: long.clone(), zip: String::new(), sha256: String::new(), pkg: None, date: None, size: None }); w.upd.card = true; cx.notify(); }));
        clear_probes(); frame(cx, h);
        let vw = cx.update_window(h, |_, window, _| window.viewport_size()).unwrap();
        let inside = |name: &str| { let b = crate::ui::kit::PROBES.with(|p| p.borrow().get(name).copied()).unwrap_or_else(|| panic!("{name} not drawn")); assert!(b.origin.x >= px(0.) && b.origin.x + b.size.width <= vw.width + px(0.5), "{name} at {w}: {b:?} in {vw:?}"); };
        inside("upd-card"); inside("upd-later"); inside("upd-now");
        cx.update(|cx| ws.update(cx, |w, cx| { w.upd.card = false; cx.notify(); }));
        cx.update(|cx| ws.update(cx, |w, cx| { let pid = w.saved.active_id.clone().unwrap(); w.wins.tab_menu = Some((Piece { kind: "view".into(), id: "docker".into(), pid }, point(vw.width - px(10.), px(40.)))); cx.notify(); }));
        clear_probes(); frame(cx, h);
        inside("tm-new-window");
        cx.update(|cx| ws.update(cx, |w, cx| { w.wins.tab_menu = None; cx.notify(); }));
        cx.update(|cx| ws.update(cx, |w, cx| { w.chat.sess_menu = Some(("s".into(), point(vw.width - px(10.), px(40.)))); cx.notify(); }));
        clear_probes(); frame(cx, h);
        inside("sm-new-window");
        cx.update(|cx| ws.update(cx, |w, cx| { w.chat.sess_menu = None; cx.notify(); }));
    }
}

/// ⌘⇧] / ⌘⇧[ in a window of its own switch that window's tabs, round.
#[gpui_kit::test]
fn next_tab_switches_the_tabs_of_a_window_of_its_own(cx: &mut TestAppContext) {
    let Setup { h, ws, a, b, .. } = setup(cx, Kind::Term);
    let id = cx.update(|cx| ws.update(cx, |w, cx| { let id = w.move_to_new_window(a.clone(), None, cx); w.move_to_window(b.clone(), id, None, cx); id }));
    frame_all(cx, &ws, h);
    let wh = handle(cx, &ws, id);
    let active = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).wins.get(id).map(|w| w.active)).unwrap();
    assert_eq!(active(cx), 1);
    cx.update_window(wh, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.run_keymap_action("NextTab", window, cx); })).unwrap();
    assert_eq!(active(cx), 0, "round to the first");
    cx.update_window(wh, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.run_keymap_action("PreviousTab", window, cx); })).unwrap();
    assert_eq!(active(cx), 1);
}

/// A panel in a window of its own shows the project the main window shows.
#[gpui_kit::test]
fn a_panel_window_follows_the_main_windows_project(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({}));
    let mut p2 = st["projects"][0].clone(); p2["id"] = json!("p2"); p2["name"] = json!("second"); p2["sessions"] = json!([]); p2["activeSession"] = json!(null); p2["panes"] = json!([]);
    st["projects"].as_array_mut().unwrap().push(p2);
    let (h, ws) = open(cx, st);
    let id = cx.update(|cx| ws.update(cx, |w, cx| { let id = w.move_to_new_window(Piece { kind: "view".into(), id: "database".into(), pid: String::new() }, None, cx); w.switch_project("p2"); id }));
    frame_all(cx, &ws, h);
    let shown = cx.update(|cx| ws.update(cx, |w, _| { w.ctx_enter(id); let p = w.saved.active_id.clone(); w.ctx_leave(false); p }));
    assert_eq!(shown.as_deref(), Some("p2"), "the Databases window shows the main window's project");
    assert_eq!(cx.read(|cx| ws.read(cx).saved.active_id.clone()).as_deref(), Some("p2"), "and the main window keeps it");
}

/// A file opened from a chat window opens in the main window, which comes to the front.
#[gpui_kit::test]
fn a_file_opened_from_a_chat_window_opens_in_the_main_window(cx: &mut TestAppContext) {
    let Setup { h, ws, a, .. } = setup(cx, Kind::Session);
    let f = format!("{}/a.py", cx.read(|cx| ws.read(cx).project().unwrap().root.clone()));
    let id = cx.update(|cx| ws.update(cx, |w, cx| { w.center = crate::ui::shell::Center::Database; w.move_to_new_window(a.clone(), None, cx) }));
    frame_all(cx, &ws, h);
    let wh = handle(cx, &ws, id);
    let f2 = f.clone();
    cx.update_window(wh, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.open_file(&f2, window, cx); })).unwrap();
    frame_all(cx, &ws, h);
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().active.clone()), Some(f.clone()), "the main window shows the file");
    assert_eq!(cx.read(|cx| ws.read(cx).center), crate::ui::shell::Center::Editor, "in its editor");
    assert_eq!(wins(cx, &ws)[0].1, vec![a.clone()], "the chat window keeps only its chat");
    assert_eq!(cx.read(|cx| ws.read(cx).wins.in_use), MAIN, "the main window comes to the front");
}

/// A window holding a terminal and a database console opens again at the next start.
#[gpui_kit::test]
fn a_window_with_a_terminal_and_a_console_comes_back(cx: &mut TestAppContext) {
    let mut st = db_state(json!([db_conn("c1", "dev")]));
    let root = st["projects"][0]["root"].as_str().unwrap().to_string();
    st["projects"][0]["dbConsoles"] = json!([{"id": "dbq1", "conn": "c1", "db": "shop", "title": "Orders", "sql": "SELECT 1"}]);
    st["terms"] = json!([{"id": "tq1", "proj": "p", "title": "Server", "cwd": root}]);
    st["windows"] = json!([{"pieces": [{"kind": "term", "id": "tq1", "pid": "p"}, {"kind": "db", "id": "dbq1", "pid": "p"}], "active": 1}]);
    let (h, ws) = open(cx, st);
    for _ in 0..6 { frame_all(cx, &ws, h); }
    let w = wins(cx, &ws);
    assert_eq!(w.len(), 1, "the window came back");
    assert_eq!(w[0].1.iter().map(|p| p.id.clone()).collect::<Vec<_>>(), vec!["tq1".to_string(), "dbq1".to_string()], "with its terminal and its console");
    assert_eq!(cx.read(|cx| ws.read(cx).saved.windows.len()), 1, "still saved");
}

// ---------------------------------------------------------------------------------------------- project windows

/// (0.13.0) A project tab follows the tab rules: inside its bar it reorders; out of it the project becomes a
/// project window that follows the pointer; a project window's own tabs tear off and come back to its own bars; its
/// red button closes its projects; a project dragged onto another window's project tabs joins them.
#[gpui_kit::test]
fn a_project_tab_tears_off_into_a_project_window_and_back(cx: &mut TestAppContext) {
    let (st, roots) = three_projects("tear");
    let (h, ws) = open(cx, st);
    let mut x = H::new(cx, ws, h, Side::One, "project tabs");
    // 1. reorder inside the project bar: no window
    let (p1, p2) = (x.at(MAIN, "ptab-p1", false), x.at(MAIN, "ptab-p2", false));
    x.press(MAIN, p1); x.to(dpt(p1.x + 3., p1.y)); x.drag(p1, dpt(p2.x + 20., p2.y), 3); x.release(true);
    assert!(full_wins(x.cx, &x.ws).is_empty(), "a reorder makes no window");
    assert_eq!(main_projects(x.cx, &x.ws), vec!["p2".to_string(), "p1".to_string(), "p3".to_string()], "reordered");
    // 2. out of the bar: a project window that follows the pointer; back over the bar and let go: there again
    let p2 = x.at(MAIN, "ptab-p2", false);
    x.press(MAIN, p2); x.to(dpt(p2.x + 3., p2.y));
    let out = dpt(p2.x + 60., p2.y + 300.);
    x.drag(p2, out, 3);
    let fw = full_wins(x.cx, &x.ws); assert_eq!(fw.len(), 1, "a project window"); assert_eq!(fw[0].1, vec!["p2".to_string()]);
    assert!(!main_projects(x.cx, &x.ws).contains(&"p2".to_string()), "the main window no longer shows it");
    let back = x.at(MAIN, "ptab-p3", true);
    x.drag(out, back, 3);
    x.release(true);
    assert!(full_wins(x.cx, &x.ws).is_empty(), "back in the bar: no project window left");
    assert!(main_projects(x.cx, &x.ws).contains(&"p2".to_string()));
    // 3. torn off and let go: a project window; the main window shows another project
    let p2 = x.at(MAIN, "ptab-p2", false);
    x.press(MAIN, p2); x.to(dpt(p2.x + 3., p2.y)); x.drag(p2, out, 3); x.release(true);
    let w = full_wins(x.cx, &x.ws)[0].0;
    let wh = handle(x.cx, &x.ws, w);
    clear_probes(); frame(x.cx, wh);
    assert!(drawn("ptab-p2") && !drawn("ptab-p1"), "the project window shows its own project tabs only");
    assert_ne!(x.read(|w| w.saved.active_id.clone()), Some("p2".into()), "the main window shows one of its own");
    // 4. a file there tears off and comes back onto ITS window's bar
    let f = format!("{}/f1.txt", roots[1]);
    let f2 = f.clone();
    x.cx.update_window(wh, |_, window, cx| x.ws.update(cx, |w, cx| { w.act_in(window, cx); w.open_file(&f2, window, cx); })).unwrap();
    x.settle();
    let pf = x.at(w, &format!("tab:{f}"), false);
    x.press(w, pf); x.to(dpt(pf.x + 3., pf.y)); x.drag(pf, dpt(pf.x + 30., pf.y + 280.), 3);
    let tw = x.read(|ws| ws.wins.holder("file", &f)).expect("torn off");
    assert_eq!(x.read(|ws| ws.wins.get(tw).map(|x| x.owner)), Some(w), "it belongs to the project window");
    let bar = x.read(|ws| ws.wins.geo_on_desk(w, "bar:file")).expect("the project window's file bar");
    x.drag(dpt(pf.x + 30., pf.y + 280.), dpt(bar.x + 20., bar.y + bar.h / 2.), 3);
    x.release(true);
    assert!(x.read(|ws| ws.wins.holder("file", &f)).is_none() && wins(x.cx, &x.ws).iter().all(|i| i.0 == w), "back in the project window, only it is left");
    // 5. a main window's project dragged onto the project window's project tabs: it joins them
    let target = x.at(w, "ptab-p2", true);
    let p3 = x.at(MAIN, "ptab-p3", false);
    x.press(MAIN, p3); x.to(dpt(p3.x + 3., p3.y)); x.drag(p3, dpt(p3.x + 40., p3.y + 260.), 2); x.drag(dpt(p3.x + 40., p3.y + 260.), target, 4); x.release(true);
    let fw = full_wins(x.cx, &x.ws); assert_eq!(fw.len(), 1, "{fw:?}"); assert_eq!(fw[0].1.len(), 2, "joined the project window: {fw:?}");
    assert_eq!(main_projects(x.cx, &x.ws), vec!["p1".to_string()]);
    let title = x.read(|ws| ws.wins.get(w).map(|x| x.h.title.clone())).unwrap();
    assert!(title.starts_with("proj"), "titled by its project: {title}");
    // 6. its red button closes its projects and the window
    let closed = x.cx.update_window(wh, |_, window, cx| x.ws.update(cx, |w2, cx| w2.win_should_close_pub(w, window, cx))).unwrap();
    x.settle();
    assert!(closed && full_wins(x.cx, &x.ws).is_empty(), "closed");
    assert_eq!(x.read(|ws| ws.saved.projects.iter().map(|p| p.id.clone()).collect::<Vec<_>>()), vec!["p1".to_string()], "its projects closed with it");
    drop(x);
    for r in roots { let _ = std::fs::remove_dir_all(r); }
}

/// (0.13.0) File → New Window opens an empty project window; a folder opened there opens in it without asking.
#[gpui_kit::test]
fn new_window_opens_an_empty_project_window(cx: &mut TestAppContext) {
    let (mut st, roots) = three_projects("newwin");
    st["projects"] = json!([st["projects"][0].clone()]);
    let (h, ws) = open(cx, st);
    let r = std::env::temp_dir().join(format!("tern-pw-newwin-{}-x", std::process::id())); let _ = std::fs::create_dir_all(&r); let r = r.to_string_lossy().to_string();
    let w = cx.update(|cx| ws.update(cx, |w, cx| w.new_project_window(cx)));
    frame_all(cx, &ws, h);
    assert_eq!(full_wins(cx, &ws), vec![(w, vec![])], "an empty project window");
    let wh = handle(cx, &ws, w);
    let r2 = r.clone();
    cx.update_window(wh, |_, window, cx| ws.update(cx, |w2, cx| { w2.act_in(window, cx); w2.open_project_asking(&r2, cx); })).unwrap();
    frame_all(cx, &ws, h);
    let pid = cx.read(|cx| ws.read(cx).saved.projects.iter().find(|p| p.root == r).map(|p| p.id.clone())).expect("opened");
    assert_eq!(full_wins(cx, &ws), vec![(w, vec![pid])], "opened in the new window");
    assert!(cx.read(|cx| ws.read(cx).wins.where_ask.is_none()), "an empty window does not ask");
    for x in roots.into_iter().chain([r]) { let _ = std::fs::remove_dir_all(x); }
}

/// (0.13.0) Project windows come back after a restart; a window of its own torn out of one belongs to it again.
#[gpui_kit::test]
fn project_windows_are_remembered_and_restored(cx: &mut TestAppContext) {
    let (mut st, roots) = three_projects("restore");
    st["windows"] = json!([
        {"pieces": [{"kind": "project", "id": "p2", "pid": "p2"}, {"kind": "project", "id": "p3", "pid": "p3"}], "active": 1, "full": true, "place": {"display": "", "x": 100.0, "y": 80.0, "w": 1200.0, "h": 800.0}},
        {"pieces": [{"kind": "view", "id": "docker", "pid": ""}], "owner": "p3"}
    ]);
    let (h, ws) = open(cx, st);
    frame_all(cx, &ws, h);
    let fw = full_wins(cx, &ws); assert_eq!(fw.len(), 1); assert_eq!(fw[0].1, vec!["p2".to_string(), "p3".to_string()]);
    assert_eq!(main_projects(cx, &ws), vec!["p1".to_string()], "the main window leaves them out");
    let pw = fw[0].0;
    assert_eq!(cx.read(|cx| ws.read(cx).win_active_project(pw)), Some("p3".into()), "the project it showed");
    let panel = cx.read(|cx| ws.read(cx).wins.view_out("docker")).expect("the panel window");
    assert_eq!(cx.read(|cx| ws.read(cx).wins.get(panel).map(|w| w.owner)), Some(pw), "it belongs to the project window again");
    assert_eq!(cx.read(|cx| ws.read(cx).goes_with(panel)), pw, "and goes with it (⌘M, the Dock)");
    cx.update(|cx| ws.update(cx, |w, _| { w.ctx_enter(panel); }));
    assert_eq!(cx.read(|cx| ws.read(cx).saved.active_id.clone()), Some("p3".into()));
    cx.update(|cx| ws.update(cx, |w, _| w.ctx_leave(false)));
    let saved = cx.read(|cx| serde_json::to_value(&ws.read(cx).saved).unwrap());
    assert_eq!(saved["windows"][0]["full"], json!(true));
    assert_eq!(saved["windows"][1]["owner"], json!("p2"), "saved with a project of the window it belongs to");
    for r in roots { let _ = std::fs::remove_dir_all(r); }
}

/// Opening a project that is already open in the project window in use switches to it there.
#[gpui_kit::test]
fn opening_a_project_of_the_window_in_use_shows_it(cx: &mut TestAppContext) {
    let (st, roots) = three_projects("show");
    let (h, ws) = open(cx, st);
    let w = cx.update(|cx| ws.update(cx, |w, cx| w.move_to_new_window(proj("p2"), None, cx)));
    cx.update(|cx| ws.update(cx, |x, cx| x.move_to_window(proj("p3"), w, None, cx)));
    frame_all(cx, &ws, h);
    assert_eq!(cx.read(|cx| ws.read(cx).win_active_project(w)), Some("p3".into()));
    let wh = handle(cx, &ws, w);
    let r2 = roots[1].clone();
    cx.update_window(wh, |_, window, cx| ws.update(cx, |x, cx| { x.act_in(window, cx); x.open_project_asking(&r2, cx); })).unwrap();
    frame_all(cx, &ws, h);
    assert_eq!(cx.read(|cx| ws.read(cx).win_active_project(w)), Some("p2".into()), "the window shows it");
    assert!(cx.read(|cx| ws.read(cx).wins.where_ask.is_none()), "nothing asked: it is open");
    assert_eq!(main_projects(cx, &ws), vec!["p1".to_string()]);
    for r in roots { let _ = std::fs::remove_dir_all(r); }
}

/// (0.14.1) Every place on the desktop is the desktop's: AppKit's places, the pointer and window moves are asked in
/// `ui/desk.rs` only, and GPUI's per-display bounds are turned into desktop points nowhere else (mixing them put a
/// torn-off tab on the wrong display, 0.12.0).
#[test]
fn places_are_asked_of_the_desktop_only() {
    let banned = ["mouseLocation", "pressedMouseButtons", "NSScreen", "setFrameTopLeftPoint", "setFrame(", "performWindowDrag", "start_window_move(", "window_stack(", "cx.displays()", "primary_display()", "window.bounds()", "orderedWindows"];
    let mut bad = vec![];
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) { for e in std::fs::read_dir(dir).unwrap().flatten() { let p = e.path(); if p.is_dir() { walk(&p, out) } else if p.extension().is_some_and(|x| x == "rs") { out.push(p) } } }
    let mut files = vec![]; walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    for f in files {
        let name = f.to_string_lossy().to_string();
        // the desktop itself; the tests (they compare with GPUI's own displays); Finder drags and the certificate
        // card ask AppKit about a drag's modifier keys and a click, not about places
        if name.ends_with("ui/desk.rs") || name.contains("uitests") || name.ends_with("ui/dragout.rs") || name.ends_with("core/webtrust.rs") { continue }
        let text = std::fs::read_to_string(&f).unwrap();
        for (i, l) in text.lines().enumerate() { if l.trim_start().starts_with("//") { continue } for b in banned { if l.contains(b) { bad.push(format!("{name}:{}: {b}", i + 1)); } } }
    }
    assert!(bad.is_empty(), "places asked outside ui/desk.rs:\n{}", bad.join("\n"));
}

// ---------------------------------------------------------------------------------------------- tab bars (0.15.0)

/// The tab bars, one row each: how to fill one with many tabs (`Own`: the tabs of a window of its own).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Bar { Project, File, Session, Term, Db, Web, Own }
const BARS: [Bar; 7] = [Bar::Project, Bar::File, Bar::Session, Bar::Term, Bar::Db, Bar::Web, Bar::Own];
/// A title too long for a tab of any bar.
const LONG: &str = "a-rather-long-title-that-never-fits-in-one-tab";
/// A bar with many tabs, the last one shown, in a window `w` points wide.
struct Many { h: AnyWindowHandle, ws: Entity<Workspace>, win: u64, bar: &'static str, tabs: Vec<String>, titles: Vec<String>, end: Vec<&'static str> }
fn many(cx: &mut TestAppContext, b: Bar, n: usize, w: f32) -> Many {
    let tag = format!("bars-{b:?}-{n}");
    let mut st = match b { Bar::Db => db_state(json!([db_conn("c1", "dev")])), Bar::File => files_state(&tag).0, _ => state(json!([]), json!({})) };
    let root = st["projects"][0]["root"].as_str().unwrap().to_string();
    if b != Bar::Session { st["layout"]["claudeOpen"] = json!(false); }
    let mut titles: Vec<String> = (0..n).map(|i| format!("{LONG}-{i}")).collect();
    match b {
        Bar::Project => {
            let ps: Vec<serde_json::Value> = (0..n).map(|i| { let r = std::env::temp_dir().join(format!("tern-{tag}-{}-{i}", std::process::id())); let _ = std::fs::create_dir_all(&r);
                json!({"id": format!("p{i}"), "name": titles[i], "root": r.to_string_lossy(), "color": "#7aa2ff", "tabs": [], "sessions": [], "split": "1", "panes": []}) }).collect();
            st["projects"] = json!(ps); st["activeId"] = json!(format!("p{}", n - 1));
        }
        Bar::File => {
            let paths: Vec<String> = titles.iter().map(|t| format!("{root}/{t}.txt")).collect();
            for p in &paths { std::fs::write(p, "x").unwrap(); }
            st["projects"][0]["tabs"] = json!(paths.iter().map(|p| json!({"path": p})).collect::<Vec<_>>()); st["projects"][0]["active"] = json!(paths[n - 1]);
            titles = paths.iter().map(|p| p.strip_prefix(&format!("{root}/")).unwrap().to_string()).collect();
        }
        Bar::Session => {
            let ss: Vec<serde_json::Value> = (0..n).map(|i| json!({"id": format!("s{i}"), "title": titles[i], "mode": "acceptEdits", "msgs": [], "status": "done", "usage": {"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"thinking":0}, "cost": 0.0, "turns": 0})).collect();
            st["projects"][0]["sessions"] = json!(ss); st["projects"][0]["activeSession"] = json!(format!("s{}", n - 1)); st["projects"][0]["panes"] = json!([format!("s{}", n - 1)]);
        }
        _ => {}
    }
    let (h, ws) = crate::uitests::open_sized(cx, st, w, 700.);
    let pid = cx.read(|cx| ws.read(cx).saved.active_id.clone().unwrap());
    let term = |w: &mut Workspace, i: usize, title: &str, cx: &mut gpui_kit::Context<Workspace>| { let id = format!("tb{i}"); let root = w.project().unwrap().root.clone();
        w.terms.push(crate::ui::terminal::TermTab { id: id.clone(), proj: w.saved.active_id.clone().unwrap(), title: title.to_string(), cmd: Some("true".into()), cwd: root, surf: crate::ui::termsurface::TermSurface::new(cx), pty: None, run: Some(crate::ui::terminal::RunState::Ok), heavy: false, after: None, env: vec![], url: None }); id };
    let (win, bar, tabs, end): (u64, &'static str, Vec<String>, Vec<&'static str>) = match b {
        Bar::Project => (MAIN, "project", (0..n).map(|i| format!("ptab-p{i}")).collect(), vec!["open-folder", "connect-mac"]),
        Bar::File => { let ps: Vec<String> = cx.read(|cx| ws.read(cx).project().unwrap().tabs.iter().map(|t| format!("tab:{}", t.path)).collect()); (MAIN, "file", ps, vec![]) }
        Bar::Session => (MAIN, "session", (0..n).map(|i| format!("stab-s{i}")).collect(), vec!["new-session", "new-wt"]),
        Bar::Term => { let t2 = titles.clone(); let ids: Vec<String> = cx.update(|cx| ws.update(cx, |w, cx| { let ids: Vec<String> = (0..n).map(|i| term(w, i, &t2[i], cx)).collect(); w.show_term = true; w.active_term = ids.last().cloned(); cx.notify(); ids }));
            (MAIN, "term", ids.iter().map(|i| format!("tt-{i}")).collect(), vec!["new-term"]) }
        Bar::Db => { let t2 = titles.clone(); let ids: Vec<String> = cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_db(cx); let ids: Vec<String> = (0..n).map(|_| w.db_open_console("c1", "shop", None, window, cx)).collect(); for (i, id) in ids.iter().enumerate() { if let Some(t) = w.db.tabs.iter_mut().find(|t| t.id == *id) { t.title = t2[i].clone(); } } ids })).unwrap();
            (MAIN, "db", ids.iter().map(|i| format!("dbtab-{i}")).collect(), vec!["db-tab-new"]) }
        Bar::Web => { let t2 = titles.clone(); let ids: Vec<String> = cx.update(|cx| ws.update(cx, |w, cx| { let ids: Vec<String> = (0..n).map(|i| w.web_open(&format!("localhost:{}", 4000 + i), cx)).collect(); for (i, id) in ids.iter().enumerate() { if let Some(t) = w.web.tabs.iter_mut().find(|t| t.id == *id) { t.title = t2[i].clone(); } } ids }));
            titles = titles.iter().enumerate().map(|(i, t)| format!("{t}\nlocalhost:{}", 4000 + i)).collect();
            let _ = cx.read(|cx| ws.read(cx).web.tabs.iter().map(|t| t.url.clone()).collect::<Vec<_>>());
            (MAIN, "web", ids.iter().map(|i| format!("webtab-{i}")).collect(), vec!["web-newtab"]) }
        Bar::Own => { let t2 = titles.clone(); let (id, ids) = cx.update(|cx| ws.update(cx, |w, cx| { let ids: Vec<String> = (0..n).map(|i| term(w, i, &t2[i], cx)).collect();
                let pc = |x: &String| Piece { kind: "term".into(), id: x.clone(), pid: pid.clone() };
                let id = w.move_to_new_window(pc(&ids[0]), Some(dpt(100., 100.)), cx); for x in &ids[1..] { w.move_to_window(pc(x), id, None, cx); } (id, ids) }));
            (id, "any", ids.iter().map(|i| format!("wtab-term:{i}")).collect(), vec![]) }
    };
    // a page's tooltip says its title and address (the address it was opened at)
    if b == Bar::Web { let urls: Vec<String> = cx.read(|cx| ws.read(cx).web.tabs.iter().map(|t| t.url.clone()).collect()); titles = titles.iter().zip(urls).map(|(t, u)| format!("{}\n{u}", t.split('\n').next().unwrap())).collect(); }
    frame_all(cx, &ws, h);
    Many { h, ws, win, bar, tabs, titles, end }
}
/// Where a probe is drawn in window `win` (window-local), drawn now.
fn probe_in(cx: &mut TestAppContext, ws: &Entity<Workspace>, win: u64, name: &str) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    frame_win(cx, ws, win);
    crate::ui::kit::PROBES.with(|p| p.borrow().get(name).copied()).unwrap_or_else(|| panic!("{name} not drawn in window {win}"))
}

/// (0.15.0, the owner: "the + is pushed out when there are many tabs") Every bar, 40 tabs at a narrow width: its end
/// buttons ("+" and the like) are drawn whole inside the window, after the tabs (never under them); each tab shrank
/// to the smallest tab and no further (then the bar scrolls); the tab shown is scrolled into view, inside the bar.
fn plus_stays(cx: &mut TestAppContext, b: Bar) {
    let m = many(cx, b, 40, 900.);
    let wh = handle(cx, &m.ws, m.win);
    let vw = cx.update_window(wh, |_, window, _| window.viewport_size()).unwrap();
    frame_win(cx, &m.ws, m.win);
    let strip = cx.read(|cx| m.ws.read(cx).wins.geo.borrow().get(&(m.win, format!("bar:{}", m.bar))).copied()).unwrap_or_else(|| panic!("{b:?}: the bar's place is recorded"));
    let right = strip.origin.x + strip.size.width;
    assert!(right <= vw.width, "{b:?}: the bar ends inside the window: {strip:?} in {vw:?}");
    for e in &m.end {
        let r = probe_in(cx, &m.ws, m.win, e);
        assert!(r.origin.x >= right - px(0.5) && r.origin.x + r.size.width <= vw.width + px(0.5), "{b:?}: {e} is whole, after the tabs, inside the window: {r:?}, tabs end at {right:?}, window {vw:?}");
    }
    let (tmin, tmax) = (crate::ui::tablift::TAB_MIN, crate::ui::tablift::TAB_MAX);
    for t in [&m.tabs[0], &m.tabs[20]] { let r = probe_in(cx, &m.ws, m.win, t); assert!(f32::from(r.size.width) >= tmin - 0.5 && f32::from(r.size.width) <= tmax + 0.5, "{b:?}: {t} is {r:?} wide"); }
    let last = probe_in(cx, &m.ws, m.win, m.tabs.last().unwrap());
    assert!(last.origin.x >= strip.origin.x - px(0.5) && last.origin.x + last.size.width <= right + px(0.5), "{b:?}: the tab shown is scrolled into view: {last:?} in {strip:?}");
    let first = probe_in(cx, &m.ws, m.win, &m.tabs[0]);
    assert!(first.origin.x + first.size.width <= strip.origin.x + px(0.5), "{b:?}: 40 tabs do not fit: the bar scrolled ({first:?} left of {strip:?})");
}
#[gpui_kit::test] fn the_plus_stays_with_40_project_tabs(cx: &mut TestAppContext) { plus_stays(cx, Bar::Project) }
#[gpui_kit::test] fn the_bar_scrolls_with_40_file_tabs(cx: &mut TestAppContext) { plus_stays(cx, Bar::File) }
#[gpui_kit::test] fn the_plus_stays_with_40_session_tabs(cx: &mut TestAppContext) { plus_stays(cx, Bar::Session) }
#[gpui_kit::test] fn the_plus_stays_with_40_terminal_tabs(cx: &mut TestAppContext) { plus_stays(cx, Bar::Term) }
#[gpui_kit::test] fn the_plus_stays_with_40_database_tabs(cx: &mut TestAppContext) { plus_stays(cx, Bar::Db) }
#[gpui_kit::test] fn the_plus_stays_with_40_page_tabs(cx: &mut TestAppContext) { plus_stays(cx, Bar::Web) }
#[gpui_kit::test] fn the_bar_scrolls_with_40_tabs_in_a_window_of_its_own(cx: &mut TestAppContext) { plus_stays(cx, Bar::Own) }

/// Which tab tooltip shows now (its text), if any.
fn tip_now(cx: &mut TestAppContext, ws: &Entity<Workspace>, win: u64) -> Option<String> {
    frame_win(cx, ws, win);
    crate::ui::kit::PROBES.with(|p| p.borrow().keys().find_map(|k| k.strip_prefix("tabtip:").map(str::to_string)))
}
/// (0.15.0) A cut-off title is seen whole: on hover the tab's tooltip says its full title (on every tab), and a long press (a finger has no hover) shows the same tooltip under the tab until a moment after
/// the press ends; a short press shows nothing. Every bar, through the one path (`Workspace::bar_tab`).
fn titles_are_seen(cx: &mut TestAppContext, b: Bar) {
    let m = many(cx, b, 6, 900.);
    let (h, ws, win) = (m.h, m.ws.clone(), m.win);
    let i = 4;
    let want = m.titles[i].clone();
    let r = probe_in(cx, &ws, win, &m.tabs[i]);
    let c = point(r.origin.x + r.size.width / 2., r.origin.y + r.size.height / 2.);
    // hover
    let wh = handle(cx, &ws, win);
    ev(cx, wh, PlatformInput::MouseMove(MouseMoveEvent { position: c, pressed_button: None, modifiers: Modifiers::default() }));
    frame_win(cx, &ws, win);
    cx.executor().advance_clock(std::time::Duration::from_millis(800)); cx.run_until_parked();
    let tip = tip_now(cx, &ws, win);
    assert!(tip.as_deref().is_some_and(|t| t.starts_with(&want)), "{b:?}: hover shows the full title {want:?}: {tip:?}");
    // away from it, then a long press (on the desktop: the pointer and its button)
    ev(cx, wh, PlatformInput::MouseMove(MouseMoveEvent { position: point(px(450.), px(600.)), pressed_button: None, modifiers: Modifiers::default() }));
    cx.executor().advance_clock(std::time::Duration::from_millis(800)); cx.run_until_parked();
    let mut x = H::new(cx, ws.clone(), h, Side::One, &format!("tips {b:?}"));
    if win != MAIN { x.d.set_frame(win, drect(100., 100., 900., 600.)); x.d.to_front(win); }
    x.d.set_frame(MAIN, drect(0., 25., 900., 700.));
    x.settle();
    let p = x.at(win, &m.tabs[i], false);
    x.press(win, p);
    x.cx.executor().advance_clock(std::time::Duration::from_millis(200)); x.cx.run_until_parked();
    assert!(x.read(|w| w.wins.held.as_ref().is_some_and(|h| h.view.is_none())), "{b:?}: not yet: a press is not a long press");
    x.cx.executor().advance_clock(std::time::Duration::from_millis(500)); x.cx.run_until_parked();
    let tip = tip_now(x.cx, &ws, win);
    assert!(tip.as_deref().is_some_and(|t| t.starts_with(&want)), "{b:?}: a long press shows the full title {want:?}: {tip:?}");
    x.release(true);
    assert!(tip_now(x.cx, &ws, win).is_some(), "{b:?}: it stays a moment after the press ends");
    x.cx.executor().advance_clock(std::time::Duration::from_millis(1600)); x.cx.run_until_parked();
    assert!(x.read(|w| w.wins.held.is_none()), "{b:?}: then it goes");
    // a short press: nothing
    x.press(win, p);
    x.cx.executor().advance_clock(std::time::Duration::from_millis(100)); x.cx.run_until_parked();
    x.release(true);
    x.cx.executor().advance_clock(std::time::Duration::from_millis(800)); x.cx.run_until_parked();
    assert!(x.read(|w| w.wins.held.is_none()), "{b:?}: a short press shows nothing");
}
#[gpui_kit::test] fn a_project_tabs_full_title_shows(cx: &mut TestAppContext) { titles_are_seen(cx, Bar::Project) }
#[gpui_kit::test] fn a_file_tabs_full_title_shows(cx: &mut TestAppContext) { titles_are_seen(cx, Bar::File) }
#[gpui_kit::test] fn a_session_tabs_full_title_shows(cx: &mut TestAppContext) { titles_are_seen(cx, Bar::Session) }
#[gpui_kit::test] fn a_terminal_tabs_full_title_shows(cx: &mut TestAppContext) { titles_are_seen(cx, Bar::Term) }
#[gpui_kit::test] fn a_database_tabs_full_title_shows(cx: &mut TestAppContext) { titles_are_seen(cx, Bar::Db) }
#[gpui_kit::test] fn a_page_tabs_full_title_shows(cx: &mut TestAppContext) { titles_are_seen(cx, Bar::Web) }
#[gpui_kit::test] fn a_window_tabs_full_title_shows(cx: &mut TestAppContext) { titles_are_seen(cx, Bar::Own) }
#[allow(dead_code)] const _BARS: [Bar; 7] = BARS;

/// (0.15.0, item 4 of the bars; the regression of 0.14.2 "Sorting in a scrolled tab bar stays inside the visible bar")
/// A row of the harness per bar: 15 tabs at a narrow width, scrolled to the tab shown (the last). Sorting there: the
/// grabbed tab is drawn under the pointer inside the bar as it is seen (never where the scrolled canvas starts, far
/// left), the order changes live, and nothing tears off; let go, it stays sorted.
fn sorting_in_a_scrolled_bar(cx: &mut TestAppContext, b: Bar) {
    let m = many(cx, b, 15, 900.);
    let (n, win, bar) = (m.tabs.len(), m.win, m.bar);
    let mut x = H::new(cx, m.ws.clone(), m.h, Side::One, &format!("scrolled {b:?}"));
    x.d.set_frame(MAIN, drect(0., 25., 900., 700.));
    if win != MAIN { x.d.set_frame(win, drect(100., 100., 900., 600.)); x.d.to_front(win); }
    x.settle();
    let seen = |x: &mut H| x.read(|w| w.wins.geo_on_desk(win, &format!("bar:{bar}"))).expect("the bar's place");
    let first = x.at(win, &m.tabs[0], false);
    let strip = seen(&mut x);
    assert!(first.x < strip.x, "{b:?}: the bar is scrolled (its first tab is out of view, left of {strip:?})");
    let items = |x: &mut H| x.read(|w| w.bar_items(win, bar));
    let o0 = items(&mut x);
    let (grab, past) = (x.at(win, &m.tabs[n - 2], false), x.at(win, &m.tabs[n - 1], false));
    assert!(grab.x > strip.x && grab.x < strip.x + strip.w, "{b:?}: the tab grabbed is in view");
    let lifted = |x: &mut H| { let key = x.read(|w| w.wins.lift.as_ref().map(|l| (l.bar.clone(), l.kind.clone(), l.id.clone()))).expect("lifted"); let k = if win == MAIN { crate::ui::wins::main_key(&key.0, &key.2) } else { format!("tab:{}:{}", key.1, key.2) }; x.read(|w| w.wins.geo_on_desk(win, &format!("drawn:{k}"))).expect("drawn") };
    x.press(win, grab); x.to(dpt(grab.x + 3., grab.y + 1.));
    x.drag(dpt(grab.x + 3., grab.y + 1.), dpt(past.x + 12., past.y), 4);
    let r = lifted(&mut x);
    assert!(r.x >= strip.x - 1. && r.x + r.w <= strip.x + strip.w + 1., "{b:?}: drawn inside the bar as seen: {r:?} in {strip:?}");
    assert_ne!(items(&mut x), o0, "{b:?}: the others made room, live");
    // to the bar's visible start: kept there (the scrolled canvas starts far to the left of it)
    x.drag(dpt(past.x + 12., past.y), dpt(strip.x + 2., grab.y), 4);
    let r = lifted(&mut x);
    assert!((r.x - strip.x).abs() < 4., "{b:?}: kept at the start of the bar as seen: {r:?} in {strip:?}");
    x.drag(dpt(strip.x + 2., grab.y), dpt(past.x + 12., past.y), 4);
    x.release(true);
    let o = items(&mut x);
    let id = |p: &str| p.rsplit_once(':').map(|(_, i)| i.to_string()).unwrap_or_default();
    let _ = id;
    assert!(x.read(|w| w.wins.list.iter().all(|w2| w2.id == win || w2.id == MAIN)), "{b:?}: nothing torn off");
    assert_eq!(o.len(), o0.len(), "{b:?}: no tab lost");
    assert_eq!(o.last(), o0.get(n - 2), "{b:?}: let go: it is the last tab now: {o:?}");
}
#[gpui_kit::test] fn sorting_in_a_scrolled_project_bar_stays_in_view(cx: &mut TestAppContext) { sorting_in_a_scrolled_bar(cx, Bar::Project) }
#[gpui_kit::test] fn sorting_in_a_scrolled_file_bar_stays_in_view(cx: &mut TestAppContext) { sorting_in_a_scrolled_bar(cx, Bar::File) }
#[gpui_kit::test] fn sorting_in_a_scrolled_session_bar_stays_in_view(cx: &mut TestAppContext) { sorting_in_a_scrolled_bar(cx, Bar::Session) }
#[gpui_kit::test] fn sorting_in_a_scrolled_terminal_bar_stays_in_view(cx: &mut TestAppContext) { sorting_in_a_scrolled_bar(cx, Bar::Term) }
#[gpui_kit::test] fn sorting_in_a_scrolled_database_bar_stays_in_view(cx: &mut TestAppContext) { sorting_in_a_scrolled_bar(cx, Bar::Db) }
#[gpui_kit::test] fn sorting_in_a_scrolled_page_bar_stays_in_view(cx: &mut TestAppContext) { sorting_in_a_scrolled_bar(cx, Bar::Web) }
#[gpui_kit::test] fn sorting_in_a_scrolled_window_bar_stays_in_view(cx: &mut TestAppContext) { sorting_in_a_scrolled_bar(cx, Bar::Own) }

/// (0.15.0, the owner: "the second group's tabs were never draggable") The tabs of a split editor (View → Split) are
/// bars like every other, through the same drag: sorted inside either group (the lifted tab), moved to the other group, torn off into a window of their own from the second group, joined back onto the first
/// group's bar; a group a drag empties closes when the drag ends.
#[gpui_kit::test]
fn split_editor_tabs_follow_the_drag_rules(cx: &mut TestAppContext) {
    let Setup { h, ws, a, b, c } = setup(cx, Kind::File);
    cx.update(|cx| ws.update(cx, |w, cx| { if let Some(p) = w.project_mut() { crate::core::editx::split_open(p, false, &[]).unwrap(); } w.persist(); cx.notify(); }));
    let mut x = H::new(cx, ws, h, Side::One, "split");
    let group = |x: &mut H, i: usize| x.read(|w| crate::core::editx::group(w.project().unwrap(), i).tabs);
    let g1 = |p: &Piece| format!("tab@1:{}", p.id);
    assert_eq!((group(&mut x, 0), group(&mut x, 1)), (vec![a.id.clone(), b.id.clone()], vec![c.id.clone()]), "split: the open file went right");
    // 1. sorted inside the first group (the one without the keyboard): lifted, live
    let (pa, pb) = (x.at(MAIN, &main_probe(&a), false), x.at(MAIN, &main_probe(&b), false));
    x.press(MAIN, pa); x.to(dpt(pa.x + 3., pa.y + 1.));
    assert!(x.read(|w| w.wins.lift.as_ref().is_some_and(|l| l.bar == "file" && l.id == a.id)), "the tab is lifted in its group's bar");
    x.drag(pa, dpt(pb.x + 8., pb.y), 4); x.release(true);
    assert_eq!(group(&mut x, 0), vec![b.id.clone(), a.id.clone()], "sorted in the first group");
    // 2. to the second group, before its tab: it goes there and that group shows it, with the keyboard
    let (pa, pc) = (x.at(MAIN, &main_probe(&a), false), x.at(MAIN, &g1(&c), true));
    x.press(MAIN, pa); x.to(dpt(pa.x + 3., pa.y + 1.)); x.drag(pa, pc, 6);
    assert!(x.read(|w| w.wins.lift.as_ref().is_some_and(|l| l.bar == "file@1")), "lifted in the second group's bar now");
    x.release(true);
    assert_eq!((group(&mut x, 0), group(&mut x, 1)), (vec![b.id.clone()], vec![a.id.clone(), c.id.clone()]), "moved to the other group");
    assert_eq!(x.read(|w| (w.project().unwrap().active.clone(), w.project().unwrap().editor_split.as_ref().map(|s| s.focus))), (Some(a.id.clone()), Some(1)), "shown there, with the keyboard");
    assert!(wins(x.cx, &x.ws).is_empty(), "no window made");
    // 3. the second group's tabs sort too
    let (pa, pc) = (x.at(MAIN, &g1(&a), false), x.at(MAIN, &g1(&c), false));
    x.press(MAIN, pa); x.to(dpt(pa.x + 3., pa.y + 1.)); x.drag(pa, dpt(pc.x + 8., pc.y), 4); x.release(true);
    assert_eq!(group(&mut x, 1), vec![c.id.clone(), a.id.clone()], "sorted in the second group");
    // 4. torn off from the second group: a window of its own
    let pa = x.at(MAIN, &g1(&a), false);
    x.press(MAIN, pa); x.to(dpt(pa.x + 3., pa.y + 1.)); x.drag(pa, away(&a, pa), 4); x.release(true);
    let t = holder(&mut x, &a).expect("torn off into a window of its own");
    // 5. its window's only tab, onto the first group's bar: it joins that group, before the tab it was let go on
    let pw = x.at(t, &win_probe(&a), false);
    let pw = x.grab_window(t, pw);
    let onto = x.at(MAIN, &main_probe(&b), true);
    x.drag(pw, onto, 5);
    assert!(x.read(|w| w.wins.hint.as_ref().is_some_and(|h| h.win == MAIN && h.bar == "file")), "the first group's bar shows where it goes");
    x.release(false);
    assert!(wins(x.cx, &x.ws).is_empty(), "joined; its window closed");
    assert_eq!(group(&mut x, 0), vec![a.id.clone(), b.id.clone()], "in the first group, before {}", b.id);
    // 6. the second group's last tab moved out: that group closes once the drag is over
    let (pc, pb) = (x.at(MAIN, &g1(&c), false), x.at(MAIN, &main_probe(&b), false));
    x.press(MAIN, pc); x.to(dpt(pc.x + 3., pc.y + 1.)); x.drag(pc, dpt(pb.x + 8., pb.y), 6);
    assert!(x.read(|w| w.project().unwrap().editor_split.is_some()), "an emptied group stays during the drag (the tab may go back)");
    x.release(true);
    assert!(x.read(|w| w.project().unwrap().editor_split.is_none()), "then it closes: one group");
    assert_eq!(x.read(|w| w.project().unwrap().tabs.iter().map(|t| t.path.clone()).collect::<Vec<_>>()), vec![a.id.clone(), b.id.clone(), c.id.clone()]);
}

/// (0.17.1) The rail's views are one group in each window: a view in a window of its own leaves the main window's tree
/// as it is, and a project window's Databases never hides another window's tree.
#[gpui_kit::test]
fn each_window_has_its_own_rail(cx: &mut TestAppContext) {
    let (st, roots) = three_projects("rail");
    let (h, ws) = open(cx, st);
    frame_all(cx, &ws, h);
    let tree = (vec!["rail-project"], vec!["rail-project"]);
    let db = (vec!["rail-db"], vec!["rail-db"]);
    assert_eq!(rail_now(cx, h), tree);
    let id = cx.update(|cx| ws.update(cx, |w, cx| w.move_to_new_window(proj("p2"), None, cx)));
    frame_all(cx, &ws, h);
    let wh = handle(cx, &ws, id);
    assert_eq!(rail_now(cx, wh), tree, "the new window starts as the one it came from");
    clear_probes(); click(cx, wh, "rail-db"); assert_eq!(rail_now(cx, wh), db);
    assert_eq!(rail_now(cx, h), tree, "the main window keeps its tree");
    clear_probes(); click(cx, wh, "rail-db"); assert_eq!(rail_now(cx, wh), (vec![], vec![]), "hidden: nothing comes back there");
    clear_probes(); for _ in 0..2 { click(cx, h, "rail-project"); } // the main window is in use: Docker's window belongs to it
    // Docker in a window of its own: its button brings that window to the front, the tree here stays
    let dk = cx.update(|cx| ws.update(cx, |w, cx| w.move_to_new_window(Piece { kind: "view".into(), id: "docker".into(), pid: String::new() }, None, cx)));
    frame_all(cx, &ws, h);
    assert_eq!(cx.read(|cx| ws.read(cx).full_of(dk)), MAIN);
    clear_probes(); click(cx, h, "rail-docker"); frame_all(cx, &ws, h);
    assert_eq!(cx.read(|cx| ws.read(cx).wins.in_use), dk); assert_eq!(rail_now(cx, h), tree, "Docker is not shown here: the tree stays");
    // brought back while Databases is on: only it is on
    clear_probes(); click(cx, h, "rail-db"); assert_eq!(rail_now(cx, h), db);
    let dh = handle(cx, &ws, dk);
    cx.update_window(dh, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.toggle_tree(cx); })).unwrap();
    assert_eq!(rail_now(cx, h), tree, "the tree's key in the Docker window: the tree of its main window, in place of Databases");
    assert_eq!(rail_now(cx, wh), (vec![], vec![]), "and only there");
    for r in roots { let _ = std::fs::remove_dir_all(r); }
}
