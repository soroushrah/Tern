//! (0.14.1) The tab drag: one explicit state machine, a pure function (plans/design-0.14.1-windows.md §3–4).
//!
//! The standard (Chrome's TabDragController, AppKit): one drag at a time with one owner of the gesture at each moment,
//! the pointer read on the desktop, the bar under it found by the windows' real order, the only tab of a window moving
//! that window (macOS moves it: it got the press).
//!
//! - `Pressed`: a press on a window drag area (the empty part of a top bar, or the only tab of a window); its first
//!   move hands the window to macOS (`Effect::NativeMove`).
//! - `InBar`: Tern owns the drag; the tab is live in a bar (its own: reordering; or another window's). GPUI only saw
//!   the 2 pt threshold and its drag is stopped. (0.14.2) It carries the pointer: the grabbed tab is drawn lifted
//!   under it, along its bar (`Drag::lifted`), and the other tabs slide aside as its place changes (Chrome, Safari,
//!   VS Code; drawn by `ui::tablift`, the one path every bar's tabs take).
//! - `Carry`: a window is carried (by macOS when it got the press; else it follows the pointer, as Chrome's Mac move
//!   loop does); over a bar that takes its tab a line shows the place and the window turns see-through; let go there,
//!   the tab joins that bar and the emptied window closes.
//!
//! `step` returns the new state and what to do; the Workspace does it afterwards (nothing re-enters the machine).
use crate::core::store::Piece;
use crate::ui::desk::DPt;
#[cfg(test)] use crate::ui::desk::dpt;

/// Moves shorter than this after a press on a window drag area are a click (GPUI's drag threshold is 2 pt).
pub const SLOP: f32 = 3.;

/// What a drag carries: the piece, the window and bar it came from and its place there, where its tab was on the
/// desktop when taken (its top left), and the pointer then.
#[derive(Clone, Debug, PartialEq)]
pub struct Grab { pub piece: Piece, pub src: u64, pub bar: String, pub home: usize, pub tab: DPt, pub p0: DPt }
impl Grab { pub fn home_slot(&self) -> Slot { Slot { win: self.src, bar: self.bar.clone(), index: self.home } } }
/// A place in a bar: window, bar, before the `index`-th of its other tabs.
#[derive(Clone, Debug, PartialEq)]
pub struct Slot { pub win: u64, pub bar: String, pub index: usize }

/// Who moves a carried window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mover {
    /// macOS (the window got the press: `performWindowDragWithEvent:`)
    Native,
    /// Tern, from the pointer on the desktop: the window made during the drag; `off` is where the pointer is on it
    /// (fixed for the whole drag, so the tab stays under the pointer where it was taken)
    Follow { off: DPt },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Drag {
    #[default]
    Idle,
    Pressed { win: u64, g: Option<Grab>, at: DPt },
    /// `p`: the pointer now (the grabbed tab follows it along its bar)
    InBar { g: Grab, at: Slot, moved: bool, p: DPt },
    Carry { g: Grab, win: u64, by: Mover, over: Option<Slot> },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    /// A press on a window drag area of window `win` (`g`: the only tab there, which may join a bar at the drop).
    Press { win: u64, g: Option<Grab>, at: DPt },
    /// GPUI began a drag on a tab (past its threshold).
    Begin(Grab),
    Move(DPt),
    Release(DPt),
    /// Esc, or Tern went to the back.
    Cancel,
}

/// What the Workspace knows for an input (computed before the step).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// the bar under the point that takes the tab (front-most window under it, the carried one skipped)
    pub target: Option<Slot>,
    /// the point is on the tab where it was taken (a click that wobbled)
    pub on_own_tab: bool,
    /// Settings → General → "Drag tabs out to new windows"
    pub drag_out: bool,
    /// the carried window can join another bar (a main window is never carried into another)
    pub can_join: bool,
    /// the piece and the windows of the drag are still there
    pub alive: bool,
    /// the id a window made now gets
    pub next_id: u64,
    /// where a window made now for the tab puts its top left (the tab under the pointer where it was taken)
    pub tear_at: DPt,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// The piece goes into slot `to` now (its own bar: a reorder), out of slot `from` (None: out of the window carried).
    /// (0.15.0) `from` says which bar it leaves when a window has several of its kind (the groups of a split editor).
    Put { piece: Piece, from: Option<Slot>, to: Slot },
    /// A new window `id` holding the piece, its top left at `at` (on the pointer's display).
    TearOff { id: u64, piece: Piece, at: DPt },
    /// macOS moves this window from now on (it got the press; the event is the current one).
    NativeMove(u64),
    /// A carried window's top left.
    Place(u64, DPt),
    SeeThrough(u64, bool),
    /// The line in a bar where a carried window's tab would go.
    Hint(Option<Slot>),
    /// A press that only wobbled: a click on the tab, where it is (its window and bar).
    Click(Piece, Slot),
    Front(u64),
    /// The drag is over: what changed is saved.
    Done,
}

/// One input. Each state has one owner of the gesture; there is no Option to keep in step.
pub fn step(d: Drag, i: Input, f: &Facts) -> (Drag, Vec<Effect>) {
    use Effect as E;
    // the piece or a window of the drag is gone (closed by something else): the drag ends where it is
    if !f.alive && d != Drag::Idle { return (Drag::Idle, end_effects(&d, vec![E::Hint(None), E::Done])) }
    match (d, i) {
        // a press while another drag is on (its button-up never came): that drag ends first
        (d @ (Drag::InBar { .. } | Drag::Carry { .. } | Drag::Pressed { .. }), i @ (Input::Press { .. } | Input::Begin(_))) => {
            let at = match &i { Input::Press { at, .. } => *at, Input::Begin(g) => g.p0, _ => unreachable!() };
            let (_, mut e) = step(d, Input::Release(at), f);
            let (d, e2) = step(Drag::Idle, i, f);
            e.extend(e2);
            (d, e)
        }
        (Drag::Idle, Input::Press { win, g, at }) => (Drag::Pressed { win, g, at }, vec![]),
        (Drag::Idle, Input::Begin(g)) => { let (at, p) = (g.home_slot(), g.p0); (Drag::InBar { g, at, moved: false, p }, vec![]) }
        (Drag::Pressed { win, g, at }, Input::Move(p)) => {
            if p.dist(at) < SLOP { return (Drag::Pressed { win, g, at }, vec![]) }
            match g {
                Some(g) => (Drag::Carry { g, win, by: Mover::Native, over: None }, vec![E::NativeMove(win)]),
                // the empty part of a bar: only a window move, nothing to drop
                None => (Drag::Idle, vec![E::NativeMove(win)]),
            }
        }
        (Drag::Pressed { .. }, Input::Release(_) | Input::Cancel) => (Drag::Idle, vec![]),
        // (every move redraws the grabbed tab under the pointer: `p` is part of the state)
        (Drag::InBar { g, at, moved, .. }, Input::Move(p)) => match f.target.clone() {
            Some(t) if t == at => (Drag::InBar { g, at, moved, p }, vec![]),
            // another bar of its own window (0.15.0: an editor group next to its own); another window's bar only when tabs
            // may leave their window
            Some(t) if t.win == g.src || f.drag_out => { let e = vec![E::Put { piece: g.piece.clone(), from: Some(at), to: t.clone() }]; (Drag::InBar { g, at: t, moved: true, p }, e) }
            Some(_) => (Drag::InBar { g, at, moved, p }, vec![]),
            None if !f.drag_out => (Drag::InBar { g, at, moved, p }, vec![]),
            None => {
                let (id, at) = (f.next_id, f.tear_at);
                let e = vec![E::TearOff { id, piece: g.piece.clone(), at }];
                (Drag::Carry { g, win: id, by: Mover::Follow { off: p - at }, over: None }, e)
            }
        },
        (Drag::InBar { g, at, moved, .. }, Input::Release(_)) => {
            if !moved && at.win == g.src && f.on_own_tab { return (Drag::Idle, vec![E::Click(g.piece.clone(), at), E::Done]) }
            let mut e = vec![E::Hint(None)];
            if at.win != g.src { e.push(E::Front(at.win)); }
            e.push(E::Done);
            (Drag::Idle, e)
        }
        // Esc: back where it came from
        (Drag::InBar { g, at, .. }, Input::Cancel) => {
            let mut e = vec![];
            if at != g.home_slot() { e.push(E::Put { piece: g.piece.clone(), from: Some(at), to: g.home_slot() }); }
            e.push(E::Done);
            (Drag::Idle, e)
        }
        (Drag::Carry { g, win, by, over }, Input::Move(p)) => {
            let mut e = vec![];
            if let Mover::Follow { off } = by { e.push(E::Place(win, p - off)); }
            let now = f.target.clone().filter(|_| f.drag_out && f.can_join);
            if now != over { e.push(E::Hint(now.clone())); if now.is_some() != over.is_some() { e.push(E::SeeThrough(win, now.is_some())); } }
            (Drag::Carry { g, win, by, over: now }, e)
        }
        (Drag::Carry { g, win, over, .. }, Input::Release(_)) => {
            let mut e = vec![E::Hint(None), E::SeeThrough(win, false)];
            match over.filter(|_| f.drag_out && f.can_join) {
                Some(s) => { let to = s.win; e.push(E::Put { piece: g.piece.clone(), from: None, to: s }); e.push(E::Front(to)); }
                None => e.push(E::Front(win)),
            }
            e.push(E::Done);
            (Drag::Idle, e)
        }
        // Esc while carried: macOS already moved it; it stays there, joins nothing
        (Drag::Carry { win, .. }, Input::Cancel) => (Drag::Idle, vec![E::Hint(None), E::SeeThrough(win, false), E::Front(win), E::Done]),
        (d, _) => (d, vec![]),
    }
}
fn end_effects(d: &Drag, mut e: Vec<Effect>) -> Vec<Effect> { if let Drag::Carry { win, .. } = d { e.insert(0, Effect::SeeThrough(*win, false)); } e }

impl Drag {
    pub fn is_idle(&self) -> bool { *self == Drag::Idle }
    /// The drag that GPUI began must be stopped: Tern owns it from here (GPUI's drop must never fire elsewhere).
    pub fn owns_tab(&self) -> bool { matches!(self, Drag::InBar { .. } | Drag::Carry { .. }) }
    /// The piece carried, and the window it came from.
    pub fn grab(&self) -> Option<&Grab> { match self { Drag::InBar { g, .. } | Drag::Carry { g, .. } => Some(g), Drag::Pressed { g, .. } => g.as_ref(), Drag::Idle => None } }
    /// The window carried now (skipped when finding the bar under the pointer).
    pub fn carried(&self) -> Option<u64> { match self { Drag::Carry { win, .. } => Some(*win), _ => None } }
    /// (0.14.2) The tab lifted in a bar now, and where its top left goes on the desktop: under the pointer, held where
    /// it was taken (the bar's drawing keeps it along the bar and inside it).
    pub fn lifted(&self) -> Option<(&Slot, &Piece, DPt)> {
        match self { Drag::InBar { g, at, p, .. } => Some((at, &g.piece, *p - (g.p0 - g.tab))), _ => None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(x: f32, y: f32) -> DPt { dpt(x, y) }
    fn piece() -> Piece { Piece { kind: "file".into(), id: "/a".into(), pid: "p".into() } }
    fn g(src: u64) -> Grab { Grab { piece: piece(), src, bar: "file".into(), home: 0, tab: p(100., 10.), p0: p(110., 20.) } }
    fn slot(win: u64, bar: &str, i: usize) -> Slot { Slot { win, bar: bar.into(), index: i } }
    fn facts() -> Facts { Facts { drag_out: true, can_join: true, alive: true, next_id: 7, tear_at: p(90., 300.), ..Default::default() } }

    /// The transition table, row by row (the design's table).
    #[test]
    fn the_drag_table() {
        let f = facts();
        // a tab: inside its bar it reorders, live
        let (d, e) = step(Drag::Idle, Input::Begin(g(0)), &f);
        assert_eq!(d, Drag::InBar { g: g(0), at: slot(0, "file", 0), moved: false, p: p(110., 20.) }); assert!(e.is_empty());
        assert_eq!(d.lifted().map(|l| l.2), Some(p(100., 10.)), "lifted where it was");
        // (0.14.2) a move within its slot: the tab follows the pointer (taken 10 right of its left edge)
        let (d, e) = step(d, Input::Move(p(130., 22.)), &Facts { target: Some(slot(0, "file", 0)), ..f.clone() });
        assert!(e.is_empty()); assert_eq!(d.lifted().map(|l| (l.0.index, l.2)), Some((0, p(120., 12.))));
        let (d, e) = step(d, Input::Move(p(200., 20.)), &Facts { target: Some(slot(0, "file", 2)), ..f.clone() });
        assert_eq!(e, vec![Effect::Put { piece: piece(), from: Some(slot(0, "file", 0)), to: slot(0, "file", 2) }]);
        assert_eq!(d.lifted().map(|l| (l.0.index, l.2)), Some((2, p(190., 10.))), "in its new place, still under the pointer");
        // over another window's bar: it joins it, live
        let (d, e) = step(d, Input::Move(p(900., 20.)), &Facts { target: Some(slot(3, "any", 1)), ..f.clone() });
        assert_eq!(e, vec![Effect::Put { piece: piece(), from: Some(slot(0, "file", 2)), to: slot(3, "any", 1) }]);
        // away from every bar: a window of its own, following the pointer
        let (d, e) = step(d, Input::Move(p(500., 400.)), &f);
        assert_eq!(e, vec![Effect::TearOff { id: 7, piece: piece(), at: p(90., 300.) }]);
        assert!(matches!(d, Drag::Carry { win: 7, by: Mover::Follow { .. }, over: None, .. }));
        // it follows: the pointer stays where it is on the window (torn at 500,400 with its top left at 90,300)
        let (d, e) = step(d, Input::Move(p(530., 460.)), &f);
        assert_eq!(e, vec![Effect::Place(7, p(120., 360.))]);
        // over a bar: a line there, the window see-through; once carried it stays a window until the drop
        let (d, e) = step(d, Input::Move(p(30., 20.)), &Facts { target: Some(slot(0, "file", 0)), ..f.clone() });
        assert_eq!(e, vec![Effect::Place(7, p(-380., -80.)), Effect::Hint(Some(slot(0, "file", 0))), Effect::SeeThrough(7, true)]);
        // let go there: it joins that bar, the window it leaves closes (emptied)
        let (d, e) = step(d, Input::Release(p(30., 20.)), &f);
        assert_eq!(d, Drag::Idle);
        assert_eq!(e, vec![Effect::Hint(None), Effect::SeeThrough(7, false), Effect::Put { piece: piece(), from: None, to: slot(0, "file", 0) }, Effect::Front(0), Effect::Done]);
    }
    /// The only tab of a window: its first move hands the window to macOS; let go over a bar, it joins it.
    #[test]
    fn the_only_tab_moves_its_window() {
        let f = facts();
        let (d, e) = step(Drag::Idle, Input::Press { win: 4, g: Some(g(4)), at: p(110., 20.) }, &f);
        assert!(e.is_empty());
        let (d, e) = step(d, Input::Move(p(111., 21.)), &f);
        assert!(e.is_empty() && matches!(d, Drag::Pressed { .. }), "a wobble is a click");
        let (d, e) = step(d, Input::Move(p(140., 40.)), &f);
        assert_eq!(e, vec![Effect::NativeMove(4)]);
        assert!(matches!(d, Drag::Carry { win: 4, by: Mover::Native, .. }));
        // macOS moves it: Tern places nothing
        let (d, e) = step(d, Input::Move(p(600., 400.)), &f);
        assert!(e.is_empty());
        let (_, e) = step(d, Input::Release(p(600., 400.)), &f);
        assert_eq!(e, vec![Effect::Hint(None), Effect::SeeThrough(4, false), Effect::Front(4), Effect::Done], "let go away from a bar: it stays there");
        // a main window never joins another
        let (d, _) = step(Drag::Idle, Input::Press { win: 0, g: Some(g(0)), at: p(110., 20.) }, &f);
        let (d, _) = step(d, Input::Move(p(140., 40.)), &f);
        let nj = Facts { target: Some(slot(5, "project", 0)), can_join: false, ..f.clone() };
        let (d, e) = step(d, Input::Move(p(900., 20.)), &nj);
        assert!(e.is_empty());
        let (_, e) = step(d, Input::Release(p(900., 20.)), &nj);
        assert!(!e.iter().any(|x| matches!(x, Effect::Put { .. })));
        // the empty part of a bar: only a move
        let (d, _) = step(Drag::Idle, Input::Press { win: 2, g: None, at: p(500., 10.) }, &f);
        let (d, e) = step(d, Input::Move(p(520., 10.)), &f);
        assert_eq!((d, e), (Drag::Idle, vec![Effect::NativeMove(2)]));
    }
    /// A wobble on its own tab is a click; drag-out off keeps the tab in its bar; Esc puts it back; a piece that is
    /// gone ends the drag; a press while a drag is on ends that drag first.
    #[test]
    fn clicks_switch_esc_and_the_unexpected() {
        let f = facts();
        let (d, _) = step(Drag::Idle, Input::Begin(g(0)), &f);
        let (_, e) = step(d.clone(), Input::Release(p(112., 20.)), &Facts { on_own_tab: true, ..f.clone() });
        assert_eq!(e, vec![Effect::Click(piece(), slot(0, "file", 0)), Effect::Done]);
        let off = Facts { drag_out: false, ..f.clone() };
        let (d2, e) = step(d.clone(), Input::Move(p(500., 500.)), &off);
        assert!(e.is_empty() && matches!(d2, Drag::InBar { .. }), "off: it stays in its bar");
        let (d2, e) = step(d2, Input::Move(p(900., 20.)), &Facts { target: Some(slot(3, "any", 0)), ..off.clone() });
        assert!(e.is_empty() && matches!(d2, Drag::InBar { at: Slot { win: 0, .. }, .. }), "off: no other window's bar");
        let (d3, _) = step(d.clone(), Input::Move(p(900., 20.)), &Facts { target: Some(slot(3, "any", 1)), ..f.clone() });
        let (d4, e) = step(d3, Input::Cancel, &f);
        assert_eq!((d4, e), (Drag::Idle, vec![Effect::Put { piece: piece(), from: Some(slot(3, "any", 1)), to: slot(0, "file", 0) }, Effect::Done]), "Esc: back home");
        let (d5, _) = step(d.clone(), Input::Move(p(500., 400.)), &f);
        let (d6, e) = step(d5, Input::Move(p(510., 400.)), &Facts { alive: false, ..f.clone() });
        assert_eq!(d6, Drag::Idle); assert!(e.contains(&Effect::SeeThrough(7, false)) && e.contains(&Effect::Done));
        // (0.15.0) another bar of its own window (the next editor group): it goes there, also with drag-out off, and
        // says which bar it leaves; Esc takes it back
        let (d8, e) = step(d.clone(), Input::Move(p(700., 20.)), &Facts { target: Some(slot(0, "file@1", 0)), ..off.clone() });
        assert_eq!(e, vec![Effect::Put { piece: piece(), from: Some(slot(0, "file", 0)), to: slot(0, "file@1", 0) }]);
        let (_, e) = step(d8, Input::Cancel, &off);
        assert_eq!(e, vec![Effect::Put { piece: piece(), from: Some(slot(0, "file@1", 0)), to: slot(0, "file", 0) }, Effect::Done]);
        let (d7, e) = step(d, Input::Press { win: 2, g: None, at: p(5., 5.) }, &f);
        assert!(matches!(d7, Drag::Pressed { win: 2, .. })); assert!(e.contains(&Effect::Done), "the old drag ended, the new press counts");
    }
}
