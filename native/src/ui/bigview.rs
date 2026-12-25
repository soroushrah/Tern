//! (0.18.2) A very large text file, read only: only the part in view is read from the disk (on its own machine), however large it is.
//! Scroll, Go to Line, search, select and copy, with the keys and the mouse of the editor; new lines of a growing log appear, and a
//! view at the end stays there. What is read, counted and searched, and what a row is: core/bigfile.rs.
use crate::core::bigfile::{self as big, Row, Win, PAGE};
use crate::theme::{Theme, MONO};
use crate::ui::findbar::{self, Go};
use crate::ui::kit::*;
use crate::ui::lspui::Jump;
use crate::ui::parts::{CENTER, STATUS};
use crate::ui::shell::Workspace;
use gpui_base::actions::{SelectDown, SelectLeft, SelectRight, SelectUp};
use gpui_component::input::{self as keys, InputEvent, InputState, MoveDown, MoveEnd, MoveHome, MoveLeft, MovePageDown, MovePageUp, MoveRight, MoveToEnd, MoveToEndOfLine, MoveToNextWord, MoveToPreviousWord, MoveToStart, MoveToStartOfLine, MoveUp, SelectToEnd, SelectToEndOfLine, SelectToNextWordEnd, SelectToPreviousWordStart, SelectToStart, SelectToStartOfLine};
use gpui_kit::prelude::*;
use gpui_kit::{div, font, point, size, AnyElement, App, Bounds, ClipboardItem, Context, Entity, FocusHandle, Pixels, Point, ShapedLine, SharedString, Size, Subscription, TextRun, WeakEntity, Window};
use std::cell::RefCell;
use std::rc::Rc;

/// The most text one copy takes.
const COPY_MAX: u64 = 32 << 20;
/// Pages kept around the one at the top of the view.
const AROUND: u64 = 3;
pub type BigRef = Rc<RefCell<Big>>;

/// Where a place that is asked for comes to stand.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place { Top, Third, Bottom, /** only as far as needed */ Near }
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Move { Up, Down, PageUp, PageDown, Left, Right, WordLeft, WordRight, Home, End, Start, Finish }
struct Find { input: Entity<InputState>, q: String, /** a newer one was asked for */ seq: u64, busy: bool, hits: Option<big::All>, /** they are being counted */ counting: bool, _sub: Subscription }
/// A row as it was drawn: its text, and where each of its characters is in the file (none: one byte is one character).
struct Drawn { row: Row, line: ShapedLine, map: Vec<(u32, u32)>, number: Option<u64> }
impl Drawn {
    fn index(&self, at: u64) -> usize { let d = at.clamp(self.row.at, self.row.end) - self.row.at; if self.map.is_empty() { d as usize } else { let i = self.map.partition_point(|m| (m.0 as u64) < d); self.map[i.min(self.map.len() - 1)].1 as usize } }
    fn at(&self, index: usize) -> u64 { self.row.at + if self.map.is_empty() { index as u64 } else { let i = self.map.partition_point(|m| (m.1 as usize) < index); self.map[i.min(self.map.len() - 1)].0 as u64 } }
}

pub struct Big {
    path: String, pub focus: FocusHandle, /** who searches (one name for each view of each device) */ who: String,
    /** what of the file is here */ win: Win, /** how many lines end before it */ before: Option<u64>, pub lines: Option<u64>, id: String, stamp: String,
    /** the view: the row at its top, and how much of it is above the edge */ top: u64, off: f32,
    /** still to scroll, still to show */ pend: f32, goal: Option<(u64, Place)>,
    /** columns, height, a row's height */ cols: usize, high: f32, lh: f32,
    rows: Vec<Row>, fresh: bool, drawn: Vec<Drawn>, at: Bounds<Pixels>, left: Pixels,
    /** it shows the end of the file */ pub ended: bool,
    /** where the selection began and where the cursor is */ sel: (u64, u64), col: Option<usize>, /** the cursor's line and column */ pub place: Option<(u64, u64)>,
    busy: bool, asked: bool, pub failed: Option<String>, drag: Option<Point<Pixels>>, bar: Option<f32>, find: Option<Find>,
}
/// Some pages of a file as it is now, and what the file is.
struct Got { win: Win, before: Option<u64>, lines: Option<u64>, id: String }
/// The pages `a..=b`; whole ones that are here already (`have`, of the same file) are not read again.
fn read(path: &str, a: u64, b: u64, have: &Win, id: &str) -> Result<Got, String> {
    let first = big::page(path, a)?; let same = first.id == id; let last = b.min(first.size.saturating_sub(1) / PAGE).max(a);
    let here = |k: u64| (same && have.at <= k * PAGE && have.end() >= (k + 1) * PAGE).then(|| have.slice(k * PAGE, (k + 1) * PAGE).to_vec());
    let one = |k: u64| match here(k) { Some(data) => Ok(big::Page { data, size: first.size, id: first.id.clone(), ..Default::default() }), None => big::page(path, k) };
    // (from another machine side by side: one after the other, each would wait for the link)
    let rest: Vec<Result<big::Page, String>> = if crate::core::remote::is_remote(path) { let one = &one; std::thread::scope(|s| { let h: Vec<_> = (a + 1..=last).map(|k| s.spawn(move || one(k))).collect(); h.into_iter().map(|h| h.join().unwrap_or(Err("stopped".into()))).collect() }) } else { (a + 1..=last).map(one).collect() };
    let mut data = first.data.clone(); let (mut size, id) = (first.size, first.id.clone());
    for p in rest { let p = p?; if p.id != id || !(data.len() as u64).is_multiple_of(PAGE) { break } data.extend(p.data); size = size.max(p.size); }
    Ok(Got { win: Win { at: a * PAGE, data, size }, before: first.line, lines: first.lines, id })
}

impl Big {
    fn new(path: &str, cx: &mut App) -> Big {
        Big { path: path.into(), focus: cx.focus_handle(), who: crate::core::store::uid(), win: Win::default(), before: None, lines: None, id: String::new(), stamp: String::new(), top: 0, off: 0., pend: 0., goal: None, cols: 80, high: 0., lh: 20., rows: vec![], fresh: false, drawn: vec![], at: Bounds::default(), left: gpui_kit::px(0.), ended: false, sel: (0, 0), col: None, place: Some((1, 1)), busy: false, asked: false, failed: None, drag: None, bar: None, find: None }
    }
    pub fn size(&self) -> u64 { self.win.size }
    /// The cursor's place in the file.
    pub fn cursor(&self) -> u64 { self.sel.1 }
    pub fn selected(&self) -> (u64, u64) { (self.sel.0.min(self.sel.1), self.sel.0.max(self.sel.1)) }
    /// Some of the selected text, when it is in view.
    pub fn said(&self, max: usize) -> String { let (a, b) = self.selected(); String::from_utf8_lossy(self.win.slice(a, b.min(a + max as u64))).into_owned() }
    pub fn same_line(&self, a: u64, b: u64) -> bool { a == b || (self.win.at <= a.min(b) && a.max(b) <= self.win.end() && memchr::memchr(b'\n', self.win.slice(a.min(b), a.max(b))).is_none()) }
    fn note(&mut self) {
        let at = self.sel.1; if at < self.win.at || at > self.win.end() { self.place = None; return }
        let b = self.win.slice(self.win.at, at); let line = memchr::memrchr(b'\n', b).map_or(0, |i| i + 1);
        self.place = self.before.filter(|_| line > 0 || self.win.at == 0).map(|n| (n + memchr::memchr_iter(b'\n', b).count() as u64 + 1, String::from_utf8_lossy(&b[line..]).chars().count() as u64 + 1));
    }
    /// The cursor to a place, and the place into view.
    fn show(&mut self, sel: (u64, u64), how: Place) { self.sel = (sel.0.min(self.size()), sel.1.min(self.size())); self.col = None; self.goal = Some((self.sel.1, how)); self.note(); }
    fn whole(&self) -> usize { ((self.high / self.lh).floor() as usize).max(1) }

    /// What the view shows, from what is here. The page to read when more is needed (what was drawn stays until it is there).
    fn layout(&mut self, cols: usize, high: f32, lh: f32) -> Option<u64> {
        let page = |at: u64| at / PAGE;
        if (high, lh) != (self.high, self.lh) && self.ended && self.high > 0. && self.goal.is_none() { self.goal = Some((self.size(), Place::Bottom)); }
        (self.high, self.lh) = (high, lh);
        if self.id.is_empty() { return Some(self.goal.filter(|g| g.0 != u64::MAX).map_or(0, |g| page(g.0))) }
        self.top = self.top.min(self.size());
        if cols != self.cols {
            if !self.win.covers(self.top) { return Some(page(self.top)) }
            self.top = self.win.row_at(self.top, cols).at; self.cols = cols; if self.ended && self.goal.is_none() { self.goal = Some((self.size(), Place::Bottom)); }
        }
        if let Some((at, how)) = self.goal {
            let at = at.min(self.size()); if !self.win.covers(at) { return Some(page(at)) }
            let row = self.win.row_at(at, cols).at; self.goal = None; let n = self.whole();
            let how = if how != Place::Near { how } else {
                let shown = self.win.covers(self.top).then(|| self.win.down(self.top, cols, n + 1)).unwrap_or_default();
                match shown.iter().position(|r| r.at == row) { Some(0) if self.off > 0. => Place::Top, Some(i) if (i + 1) as f32 * lh - self.off <= high => Place::Near, Some(_) => Place::Bottom, None if self.win.up(self.top, cols, n).0 <= row && row < self.top => Place::Top, None => if shown.last().is_some_and(|l| self.win.down(l.at, cols, n + 1).iter().any(|r| r.at == row)) { Place::Bottom } else { Place::Third } }
            };
            match how {
                Place::Near => {}
                Place::Top => (self.top, self.off) = (row, 0.),
                Place::Third => (self.top, self.off) = (self.win.up(row, cols, n / 3).0, 0.),
                Place::Bottom => { let (t, k) = self.win.up(row, cols, n); (self.top, self.off) = (t, ((k + 1) as f32 * lh - high).max(0.)); while self.off >= lh { let v = self.win.down(self.top, cols, 2); if v.len() < 2 { self.off = 0.; break } self.top = v[1].at; self.off -= lh; } }
            }
        }
        if !self.win.covers(self.top) { return Some(page(self.top)) }
        if self.pend != 0. {
            let d = std::mem::take(&mut self.pend); let left = self.shift(d);
            if left != 0. && !self.win.has(self.top, AROUND) { self.pend = left; return Some(page(self.top)) }
        }
        let want = (high / lh).ceil() as usize + 1; let mut rows = self.win.down(self.top, cols, want);
        let end = |r: &[Row], s: u64| r.last().is_none_or(|r| r.next >= s && r.end == r.next);
        // (the last row is at the bottom, not above it)
        let gap = high - (rows.len() as f32 * lh - self.off); if gap > 0. && end(&rows, self.size()) { self.shift(-gap); rows = self.win.down(self.top, cols, want); }
        self.ended = end(&rows, self.size()) && rows.len() as f32 * lh - self.off <= high + 1.;
        self.rows = rows; self.fresh = true;
        (!self.win.has(self.top, AROUND)).then(|| page(self.top))
    }
    /// Scroll by so much, down when it is more than 0; what could not be, for want of the text.
    fn shift(&mut self, d: f32) -> f32 {
        let mut to = self.off + d; self.off = 0.;
        if to < 0. {
            let n = (-to / self.lh).ceil() as usize; let (at, got) = self.win.up(self.top, self.cols, n); self.top = at; to += got as f32 * self.lh;
            if to < 0. { return if at == 0 { 0. } else { to } } self.off = to; return 0.
        }
        let n = (to / self.lh) as usize; if n == 0 { self.off = to; return 0. }
        let v = self.win.down(self.top, self.cols, n + 1); let got = v.len() - 1; self.top = v[got].at; to -= got as f32 * self.lh;
        if got == n { self.off = to; 0. } else if v[got].next >= self.size() { 0. } else { to }
    }
    /// What was read is here.
    fn got(&mut self, r: Result<Got, String>) {
        self.busy = false;
        let g = match r { Ok(g) => g, Err(e) => { self.failed = Some(e); return } }; self.failed = None;
        // written anew: another text at the same places
        if g.id != self.id && !self.id.is_empty() { self.sel = (self.sel.0.min(g.win.size), self.sel.1.min(g.win.size)); self.sel.0 = self.sel.1; self.top = if self.ended { g.win.size } else { self.top.min(g.win.size) }; self.off = 0.; self.cols = 0; if let Some(f) = self.find.as_mut() { f.hits = None; } }
        let grew = g.win.size != self.win.size; if self.ended && grew && self.goal.is_none() && !self.id.is_empty() { self.goal = Some((g.win.size, Place::Bottom)); }
        (self.win, self.before, self.lines, self.id) = (g.win, g.before, g.lines, g.id); self.note();
    }

    /// The cursor (`extend`: the selection's end) goes on. False: the place is not here yet, it is shown first.
    fn go(&mut self, m: Move, extend: bool) -> bool {
        let (a, b) = self.selected(); let at = self.sel.1; let n = self.whole();
        let to = match m {
            Move::Start => 0, Move::Finish => self.size(),
            Move::Left if !extend && a < b => a, Move::Right if !extend && a < b => b,
            _ => {
                if !self.win.covers(at) { self.goal = Some((at, Place::Third)); return false }
                let row = self.win.row_at(at, self.cols); let w = &self.win; let byte = |i: u64| w.slice(i, i + 1).first().copied();
                let left = |i: u64| { let mut i = i; if i == 0 { return 0 } i -= 1; if byte(i) == Some(b'\n') { if i > 0 && byte(i - 1) == Some(b'\r') { i -= 1; } } else { while i > w.at && byte(i).is_some_and(|c| c & 0xc0 == 0x80) { i -= 1; } } i };
                let right = |i: u64| { let Some(c) = byte(i) else { return i }; let mut i = i + 1; if c == b'\r' && byte(i) == Some(b'\n') { return i + 1 } if c != b'\n' { while byte(i).is_some_and(|c| c & 0xc0 == 0x80) { i += 1; } } i };
                let word = |i: u64| byte(i).map_or(0, |c| if c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80 { 2 } else if c.is_ascii_whitespace() { 0 } else { 1 });
                match m {
                    Move::Home => row.at, Move::End => row.end, Move::Left => left(at), Move::Right => right(at),
                    Move::WordLeft => { let mut i = at; while i > w.at && word(left(i)) == 0 { i = left(i); } if i > w.at { let k = word(left(i)); while i > w.at && word(left(i)) == k { i = left(i); } } i }
                    Move::WordRight => { let mut i = at; while i < w.end() && word(i) == 0 { i = right(i); } let k = word(i); while i < w.end() && k != 0 && word(i) == k { i = right(i); } i }
                    _ => {
                        let col = self.col.unwrap_or_else(|| { let mut c = 0; self.each(&row, |i, _, _, x, _| if row.at + (i as u64) < at { c = x }); c }); let up = matches!(m, Move::Up | Move::PageUp); let k = if matches!(m, Move::Up | Move::Down) { 1 } else { n.saturating_sub(1).max(1) };
                        let r = if up { self.win.row_at(self.win.up(row.at, self.cols, k).0, self.cols) } else { *self.win.down(row.at, self.cols, k + 1).last().unwrap() };
                        // (a page: the view goes along)
                        if k > 1 { self.pend += if up { -(k as f32) } else { k as f32 } * self.lh; }
                        let to = if r == row { if up { row.at } else { row.end } } else { let mut to = r.at; self.each(&r, |i, n, _, x, _| if x <= col { to = r.at + (i + n) as u64 }); if to == r.end && r.end == r.next && r.end < self.size() { left(to) } else { to } };
                        self.sel = (if extend { self.sel.0 } else { to }, to); self.col = Some(col); if k == 1 { self.goal = Some((to, Place::Near)); } self.note(); return true
                    }
                }
            }
        };
        self.show((if extend { self.sel.0 } else { to }, to), Place::Near); true
    }
    /// The characters of a row: where, how many bytes, the character, the column after it, the column before it.
    fn each(&self, r: &Row, mut f: impl FnMut(usize, usize, char, usize, usize)) { let mut col = 0; big::cells(self.win.slice(r.at, r.end), |i, n, c| { let was = col; col += big::width(c, col); f(i, n, c, col, was); }); }
    /// The place under a point of the window.
    fn hit(&self, p: Point<Pixels>) -> u64 {
        let y = f32::from(p.y - self.at.origin.y) + self.off; let i = ((y / self.lh).floor().max(0.) as usize).min(self.drawn.len().saturating_sub(1)); let Some(d) = self.drawn.get(i) else { return 0 };
        if y < 0. { return d.row.at } let at = d.at(d.line.closest_index_for_x(p.x - self.left)); if at == d.row.end && d.row.end == d.row.next && d.row.next < self.size() { d.row.end.saturating_sub(1).max(d.row.at) } else { at }
    }
    fn word_at(&self, at: u64) -> (u64, u64) {
        let is = |i: u64| self.win.slice(i, i + 1).first().is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c >= 0x80); let (mut a, mut b) = (at, at);
        while a > self.win.at && is(a - 1) { a -= 1; } while is(b) { b += 1; } (a, b.max(a))
    }
    fn line_at(&self, at: u64) -> (u64, u64) { let a = memchr::memrchr(b'\n', self.win.slice(self.win.at, at)).map_or(self.win.at, |i| self.win.at + i as u64 + 1); (a, memchr::memchr(b'\n', self.win.slice(at, self.win.end())).map_or(self.win.end(), |i| at + i as u64 + 1)) }
    fn press(&mut self, p: Point<Pixels>, clicks: usize, extend: bool) { let o = self.hit(p); self.sel = match clicks { 1 => (if extend { self.sel.0 } else { o }, o), 2 => self.word_at(o), _ => self.line_at(o) }; self.col = None; self.drag = (clicks == 1).then_some(p); self.note(); }
    /// How far a selecting pointer is past the edge, in pixels.
    fn past(&self, p: Point<Pixels>) -> f32 { let (a, b) = (self.at.origin.y, self.at.origin.y + self.at.size.height); if p.y < a { f32::from(p.y - a) } else if p.y > b { f32::from(p.y - b) } else { 0. } }
    /// How high the whole text would be, for the bar on the side (an estimate from the rows in view; the same while it is dragged).
    fn tall(&self) -> f32 {
        if let Some(t) = self.bar { return t } if self.ended && self.top == 0 { return self.high }
        let bytes: u64 = self.rows.iter().map(|r| r.next - r.at).sum(); let row = (bytes as f64 / self.rows.len().max(1) as f64).max(1.); (self.size() as f64 / row * self.lh as f64).clamp(self.high as f64 * 1.05 + 1., 2e6) as f32
    }
}
/// The bar on the side.
#[derive(Clone)]
pub struct Side(BigRef);
#[cfg(test)] pub fn side(b: &BigRef) -> Side { Side(b.clone()) }
impl gpui_base::ScrollbarHandle for Side {
    fn viewport_bounds(&self) -> Bounds<Pixels> { self.0.borrow().at }
    fn offset(&self) -> Point<Pixels> { let b = self.0.borrow(); let room = b.tall() - b.high; let y = if b.ended { room } else { (b.top as f64 / b.size().max(1) as f64) as f32 * room }; point(gpui_kit::px(0.), gpui_kit::px(-y)) }
    fn set_offset(&self, o: Point<Pixels>) { let mut b = self.0.borrow_mut(); let room = b.tall() - b.high; if room <= 0. { return } let part = (-f32::from(o.y) / room).clamp(0., 1.) as f64; let size = b.size(); b.pend = 0.; b.goal = Some(if part > 0.9995 { (size, Place::Bottom) } else { ((size as f64 * part) as u64, Place::Top) }); }
    fn content_size(&self) -> Size<Pixels> { let b = self.0.borrow(); size(b.at.size.width, gpui_kit::px(b.tall())) }
    fn start_drag(&self) { let t = self.0.borrow().tall(); self.0.borrow_mut().bar = Some(t); }
    fn end_drag(&self) { self.0.borrow_mut().bar = None; }
}

fn redraw(ws: &WeakEntity<Workspace>, cx: &mut gpui_kit::AsyncApp) { let _ = ws.update(cx, |w, cx| w.redraw(CENTER.and(STATUS), cx)); }
/// Read around page `k` in the background; one at a time.
fn ask(b: &BigRef, ws: &WeakEntity<Workspace>, k: u64, cx: &mut App) {
    let (path, have, id) = { let mut s = b.borrow_mut(); if s.busy || s.failed.is_some() { return } s.busy = true; (s.path.clone(), s.win.clone(), s.id.clone()) }; let (b, ws) = (Rc::downgrade(b), ws.clone());
    cx.spawn(async move |cx| {
        let r = cx.background_executor().spawn(async move { read(&path, k.saturating_sub(AROUND), k + AROUND, &have, &id) }).await;
        if let Some(b) = b.upgrade() { b.borrow_mut().got(r); redraw(&ws, cx); count_hits(&b, &ws, cx); }
    }).detach();
}
/// All matches are counted, once at a time: of a file that grew only the new part, of one written anew again.
fn count_hits(b: &BigRef, ws: &WeakEntity<Workspace>, cx: &mut gpui_kit::AsyncApp) {
    let (path, who, q, had) = { let mut s = b.borrow_mut(); let (path, who, size) = (s.path.clone(), s.who.clone(), s.size()); let Some(f) = s.find.as_mut().filter(|f| !f.busy && !f.counting && !f.q.is_empty() && f.hits.as_ref().is_none_or(|h| !h.more && h.size < size)) else { return }; f.counting = true; (path, who, f.q.clone(), f.hits.clone().unwrap_or_default()) };
    let (b, ws, id, q2) = (Rc::downgrade(b), ws.clone(), b.borrow().id.clone(), q.clone());
    cx.spawn(async move |cx| {
        let all = cx.background_executor().spawn(async move { big::all(&path, &q, &who, had) }).await; let Some(b) = b.upgrade() else { return };
        // (another text was typed, or the file was written anew meanwhile: counted again)
        let again = { let mut s = b.borrow_mut(); let same = s.id == id; let Some(f) = s.find.as_mut() else { return }; f.counting = false; let same = same && f.q == q2; if let (Ok(v), true) = (&all, same) { f.hits = Some(v.clone()); } !same };
        redraw(&ws, cx); if again { count_hits(&b, &ws, cx); }
    }).detach();
}
/// The lines are still being counted: asked again soon.
fn count_on(b: &BigRef, ws: &WeakEntity<Workspace>, cx: &mut App) {
    { let mut s = b.borrow_mut(); if s.asked || s.lines.is_some() && s.before.is_some() || s.id.is_empty() || s.failed.is_some() { return } s.asked = true; } let (b, ws) = (Rc::downgrade(b), ws.clone()); let far = b.upgrade().is_some_and(|b| crate::core::remote::is_remote(&b.borrow().path));
    cx.spawn(async move |cx| {
        cx.background_executor().timer(std::time::Duration::from_millis(if far { 1000 } else { 200 })).await; let Some(b) = b.upgrade() else { return }; let k = { let mut s = b.borrow_mut(); s.asked = false; s.top / PAGE }; let _ = ws.update(cx, |w, cx| { let me = cx.weak_entity(); let _ = w; ask(&b, &me, k, cx); });
    }).detach();
}

impl Workspace {
    /// The read-only view a file has.
    pub fn big(&self, path: &str) -> Option<BigRef> { self.editors.big.get(path).cloned() }
    /// The one in front.
    pub fn active_big(&self) -> Option<(String, BigRef)> { let p = self.project()?.active.clone()?; let b = self.big(&p)?; Some((p, b)) }
    /// A file larger than the editor takes gets its tab's view (from its start, or where `at` says).
    pub fn big_open(&mut self, path: &str, at: Option<Jump>, cx: &mut Context<Self>) {
        let kind = crate::core::filetypes::of(path).map(|x| x.1).unwrap_or_default();
        self.editors.big.entry(path.to_string()).or_insert_with(|| Rc::new(RefCell::new(Big::new(path, cx))));
        self.editors.views.insert(path.to_string(), crate::ui::editor::View { kind, big: true, ..Default::default() }); self.big_look(path, cx);
        if let Some(j) = at { self.big_jump(path, j, cx); }
    }
    pub fn big_focus(&self, path: &str, window: &mut Window, cx: &mut Context<Self>) { if let Some(b) = self.big(path) { let f = b.borrow().focus.clone(); window.focus(&f, cx); } }
    /// Files of the editor that grew past what it takes go on in this view, where the person was (at the end of a log: at its end).
    pub fn big_instead(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for p in std::mem::take(&mut self.editors.outgrew) {
            let Some(st) = self.editors.docs.get(&p).map(|d| d.state.clone()) else { continue }; let had = gpui_kit::Focusable::focus_handle(st.read(cx), cx).is_focused(window);
            let (at, end) = { use gpui_component::input::RopeExt; let s = st.read(cx); let rows = s.text().lines_len(); (s.cursor(), s.visible_row_range().is_some_and(|r| r.end >= rows)) };
            self.editors.close(&p); self.big_open(&p, Some(Jump::Offset(at)), cx); if end && let Some(b) = self.big(&p) { let mut b = b.borrow_mut(); b.goal = Some((u64::MAX, Place::Bottom)); } if had { self.big_focus(&p, window, cx); }
        }
    }
    /// Its file may have changed: looked at, and read again when it did.
    pub fn big_look(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(b) = self.big(path) else { return }; let (p, weak) = (path.to_string(), Rc::downgrade(&b));
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move { big::look(&p) }).await; let Some(b) = weak.upgrade() else { return };
            let _ = w.update(cx, |w, cx| {
                let k = { let mut s = b.borrow_mut(); match r {
                    Ok((size, stamp)) => { if s.failed.is_none() && stamp == s.stamp { return } s.failed = None; s.stamp = stamp; w.editors.gone.remove(&s.path); if s.ended { size / PAGE } else { s.top / PAGE } }
                    // (a machine that is away: what is here stays)
                    Err(e) => { if !crate::core::remote::is_remote(&s.path) && !std::path::Path::new(&s.path).exists() { let p = s.path.clone(); w.editors.gone.insert(p); } if s.id.is_empty() { s.failed = Some(e); } drop(s); w.redraw(CENTER, cx); return }
                } };
                // (one is being read: again after it)
                if b.borrow().busy { b.borrow_mut().stamp.clear(); } let me = cx.weak_entity(); ask(&b, &me, k, cx);
            });
        }).detach();
    }
    /// The large files in view are looked at every 2 seconds: a log grows also where no project is watched.
    pub fn big_tick(&mut self, cx: &mut Context<Self>) { if self.editors.big.is_empty() { return } for p in self.files_in_view() { if self.editors.big.contains_key(&p) { self.big_look(&p, cx); } } }
    /// A line (`file:12`, a search hit, Go to Line) or a place of one.
    pub fn big_jump(&mut self, path: &str, j: Jump, cx: &mut Context<Self>) {
        let Some(b) = self.big(path) else { return }; let (l, c) = match j { Jump::Offset(o) => { { let mut s = b.borrow_mut(); let o = o as u64; s.goal = Some((o, Place::Third)); s.sel = (o, o); s.note(); } self.redraw(CENTER.and(STATUS), cx); return } Jump::At(l, c) => (l as u64, c as u64) };
        let p = path.to_string();
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move {
                let at = big::line(&p, l)?; if c == 0 { return Ok::<u64, String>(at) }
                let t = big::bytes(&p, at, at + (c * 4).min(4 << 20))?; let mut n = 0; let mut to = at; big::cells(&t, |i, k, ch| if n < c && t.get(i) != Some(&b'\n') && (i == 0 || !t[..i].ends_with(b"\n")) && to == at + i as u64 { n += ch.len_utf16() as u64; to += k as u64; }); Ok(to)
            }).await;
            let _ = w.update(cx, |w, cx| { match r { Ok(o) => b.borrow_mut().show_soon(o), Err(e) => w.flash(&e, cx) } w.redraw(CENTER.and(STATUS), cx); });
        }).detach();
    }
    fn big_go(&mut self, b: &BigRef, m: Move, extend: bool, cx: &mut Context<Self>) { b.borrow_mut().go(m, extend); self.redraw(CENTER.and(STATUS), cx); }
    /// The selected text, read from the file, to the clipboard.
    pub fn big_copy(&mut self, b: &BigRef, cx: &mut Context<Self>) {
        let (path, (from, to)) = { let s = b.borrow(); (s.path.clone(), s.selected()) }; if from == to { return } if to - from > COPY_MAX { self.flash("Too much to copy: 32 MB at once", cx); return }
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move { big::bytes(&path, from, to).map(|b| String::from_utf8(b).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())) }).await;
            let _ = w.update(cx, |w, cx| match r { Ok(t) => { cx.write_to_clipboard(ClipboardItem::new_string(t)); w.flash("Copied", cx); } Err(e) => w.flash(&format!("Not copied: {e}"), cx) });
        }).detach();
    }
    /// The selection follows a pointer that is held down, also past the edges (where the view scrolls along).
    fn big_drag(&mut self, b: &BigRef, p: Point<Pixels>, cx: &mut Context<Self>) {
        let start = { let mut s = b.borrow_mut(); let Some(was) = s.drag.replace(p) else { return }; let idle = s.past(was) == 0.; let o = s.hit(p); s.sel.1 = o; s.note(); idle && s.past(p) != 0. }; self.redraw(CENTER.and(STATUS), cx); if !start { return } let weak = Rc::downgrade(b);
        cx.spawn(async move |w, cx| loop {
            cx.background_executor().timer(std::time::Duration::from_millis(40)).await; let Some(b) = weak.upgrade() else { break };
            { let mut s = b.borrow_mut(); let Some(p) = s.drag else { break }; let d = s.past(p); if d == 0. { break } s.pend += d.clamp(-400., 400.); s.sel.1 = s.hit(p); s.note(); }
            if w.update(cx, |w, cx| w.redraw(CENTER.and(STATUS), cx)).is_err() { break }
        }).detach();
    }

    // ---------------------------------------------------------------- search
    pub fn big_open_find(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = self.big(path) else { return }; let chosen = Some(b.borrow().said(200)).filter(|s| !s.trim().is_empty() && !s.contains('\n'));
        if b.borrow().find.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search")); let b2 = Rc::downgrade(&b);
            let _sub = cx.subscribe(&input, move |w: &mut Workspace, _, e: &InputEvent, cx| if let (InputEvent::Change, Some(b)) = (e, b2.upgrade()) { let from = b.borrow().selected().0; w.big_find(&b, from, false, cx) });
            b.borrow_mut().find = Some(Find { input, q: String::new(), seq: 0, busy: false, hits: None, counting: false, _sub });
        }
        let input = b.borrow().find.as_ref().unwrap().input.clone(); input.update(cx, |s, cx| { if let Some(q) = chosen { s.set_value(q, window, cx); } s.focus(window, cx); let n = s.value().len(); s.set_selected_range(0..n, cx); });
        let from = b.borrow().selected().0; self.big_find(&b, from, false, cx); self.redraw(CENTER, cx);
    }
    /// The next match from `from` on (`back`: the one before it) is chosen and shown; all of them are counted after it.
    fn big_find(&mut self, b: &BigRef, from: u64, back: bool, cx: &mut Context<Self>) {
        let (path, who, q, seq, (id, size)) = { let mut s = b.borrow_mut(); let (path, who) = (s.path.clone(), s.who.clone()); let Some(f) = s.find.as_mut() else { return }; let q = f.input.read(cx).value().to_string(); f.seq += 1; if f.q != q { f.hits = None; } f.q = q.clone(); f.busy = !q.is_empty(); let seq = f.seq; (path, who, q, seq, (s.id.clone(), s.size())) };
        if q.is_empty() { big::stop(&who); self.redraw(CENTER, cx); return } let b = b.clone();
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move { big::find(&path, &q, from, back, &who) }).await;
            { let mut s = b.borrow_mut(); let same = s.id == id; let Some(f) = s.find.as_mut().filter(|f| f.seq == seq) else { return }; f.busy = false; /* (none in the whole file: counted too) */ if same && let Ok(None) = r { f.hits = Some(big::All { size, ..Default::default() }); } if let Ok(Some((at, len))) = r { s.show((at, at + len), Place::Third); let v = s.win.covers(at) && s.rows.iter().any(|r| r.at <= at && at < r.next); if v { s.goal = Some((at, Place::Near)); } } }
            let _ = w.update(cx, |w, cx| { if let Err(e) = &r && e != "stopped" { w.flash(e, cx); } w.redraw(CENTER.and(STATUS), cx) }); count_hits(&b, &w, cx);
        }).detach();
        self.redraw(CENTER, cx);
    }
    fn big_find_go(&mut self, b: &BigRef, g: Go, window: &mut Window, cx: &mut Context<Self>) {
        let ((from, to), who, focus) = { let s = b.borrow(); (s.selected(), s.who.clone(), s.focus.clone()) };
        match g { Go::Close => { big::stop(&who); b.borrow_mut().find = None; window.focus(&focus, cx); self.redraw(CENTER, cx); } Go::Next => self.big_find(b, if to > from { from + 1 } else { from }, false, cx), Go::Back => self.big_find(b, from, true, cx) }
    }

    /// The right-click menu (a long press on a touch screen).
    fn big_menu(b: &BigRef, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
        let (focus, any) = { let s = b.borrow(); (s.focus.clone(), s.sel.0 != s.sel.1) }; window.focus(&focus, cx); let mut m = gpui_component::native_menu::NativeMenu::new(); if any { m = m.menu("Copy", Box::new(keys::Copy)); }
        let run = |id: &str| Box::new(crate::ui::actions::RunAction { id: id.into() }); m = m.menu("Select All", Box::new(keys::SelectAll)).separator().menu("Find", run("Find")).menu("Go to Line…", run("GotoLine"));
        if std::env::var("TERN_NO_ENGINE").is_err() { m.show(at, window, cx); }
    }
    pub(crate) fn big_view(&self, t: &Theme, path: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(b) = self.big(path) else { return div().into_any_element() }; let me = cx.weak_entity(); let fs = px(self.saved.settings.font_size); let t = *t;
        let bar = { let s = b.borrow(); s.find.as_ref().map(|f| (f.input.clone(), match &f.hits { _ if f.q.is_empty() => String::new(), None => "…".into(), Some(h) if h.at.is_empty() => "No results".into(), Some(big::All { at: v, more, .. }) => { let i = v.partition_point(|x| *x < s.selected().0); let plus = if *more { "+" } else { "" }; if i < v.len() { format!("{} of {}{plus}", i + 1, v.len()) } else { format!("{}{plus}", v.len()) } } })) };
        let bar = bar.map(|(input, said)| { let b2 = b.clone(); findbar::bar(&t, "big-find", &input, said, None, move |w, g, window, cx| w.big_find_go(&b2, g, window, cx), cx) });
        let (focus, failed) = { let s = b.borrow(); (s.focus.clone(), s.failed.clone().filter(|_| s.id.is_empty())) };
        let mut d = div().id("big-view").relative().child(probe("big-view")).flex_1().min_h_0().min_w_0().overflow_hidden().track_focus(&focus).key_context("Input mode=editor").cursor_text();
        macro_rules! on { ($($a:ident $m:ident $e:literal),*) => { $( { let b = b.clone(); d = d.on_action(cx.listener(move |w, _: &$a, _, cx| w.big_go(&b, Move::$m, $e, cx))); } )* } }
        on!(MoveUp Up false, MoveDown Down false, MovePageUp PageUp false, MovePageDown PageDown false, MoveLeft Left false, MoveRight Right false, MoveHome Home false, MoveEnd End false, MoveToStartOfLine Home false, MoveToEndOfLine End false, MoveToStart Start false, MoveToEnd Finish false, MoveToPreviousWord WordLeft false, MoveToNextWord WordRight false,
            SelectUp Up true, SelectDown Down true, SelectLeft Left true, SelectRight Right true, SelectToStartOfLine Home true, SelectToEndOfLine End true, SelectToStart Start true, SelectToEnd Finish true, SelectToPreviousWordStart WordLeft true, SelectToNextWordEnd WordRight true);
        let (b1, b2, b3, b4, b5, b6) = (b.clone(), b.clone(), b.clone(), b.clone(), b.clone(), b.clone()); let p2 = path.to_string();
        d = d.on_action(cx.listener(move |w, _: &keys::SelectAll, _, cx| { { let mut s = b1.borrow_mut(); s.sel = (0, s.size()); s.note(); } w.redraw(CENTER.and(STATUS), cx); }))
            .on_action(cx.listener(move |w, _: &keys::Copy, _, cx| w.big_copy(&b2, cx)))
            .on_action(cx.listener(move |w, _: &keys::Search, window, cx| w.big_open_find(&p2, window, cx)))
            .on_action(cx.listener(move |w, _: &keys::Escape, window, cx| if b3.borrow().find.is_some() { w.big_find_go(&b3, Go::Close, window, cx) } else { cx.propagate() }))
            .on_scroll(cx.listener(move |w, e: &gpui_kit::ScrollEvent, _, cx| { { let mut s = b4.borrow_mut(); let lh = gpui_kit::px(s.lh); s.pend -= f32::from(e.delta.pixel_delta(lh).y); s.goal = None; } cx.stop_propagation(); w.redraw(CENTER, cx); }))
            .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(move |w, e: &gpui_kit::MouseDownEvent, window, cx| { let f = b5.borrow().focus.clone(); window.focus(&f, cx); b5.borrow_mut().press(e.position, e.click_count, e.modifiers.shift); w.redraw(CENTER.and(STATUS), cx); }))
            .on_mouse_down(gpui_kit::MouseButton::Right, cx.listener(move |w, e: &gpui_kit::MouseDownEvent, window, cx| { { let mut s = b6.borrow_mut(); let (a, z) = s.selected(); let o = s.hit(e.position); if !(a..z).contains(&o) { s.sel = (o, o); s.note(); } } w.redraw(CENTER.and(STATUS), cx); Workspace::big_menu(&b6, e.position, window, cx); }));
        if let Some(e) = failed { return div().id("big-none").relative().child(probe("big-none")).flex_1().flex().items_center().justify_center().text_color(t.fa).child(e).into_any_element() }
        let (b7, b8, me2) = (b.clone(), b.clone(), me.clone()); let side = Side(b.clone());
        let text = gpui_kit::canvas(move |at, window, cx| prepare(&b7, &me, at, fs, &t, window, cx), move |at, _, window, cx| paint(&b8, &me2, at, fs, &t, window, cx)).absolute().inset_0();
        div().flex_1().min_h_0().min_w_0().flex().flex_col().children(bar).child(d.child(text).child(gpui_component::scroll::Scrollbar::vertical(&side).id("big-bar"))).into_any_element()
    }
}
impl Big {
    /// A place found meanwhile (its line was looked up).
    fn show_soon(&mut self, at: u64) { self.sel = (at, at); self.col = None; self.goal = Some((at, Place::Third)); self.note(); }
}

fn run(len: usize, c: gpui_kit::Hsla) -> TextRun { TextRun { len, font: font(MONO), color: c, background_color: None, underline: None, strikethrough: None } }
/// Lay the view out in its place, and have read what it needs.
fn prepare(b: &BigRef, ws: &WeakEntity<Workspace>, at: Bounds<Pixels>, fs: Pixels, t: &Theme, window: &mut Window, cx: &mut App) {
    let fid = window.text_system().resolve_font(&font(MONO)); let cw = window.text_system().advance(fid, fs, 'm').map_or(8., |s| f32::from(s.width)).max(1.); let lh = (f32::from(fs) * 1.5).round();
    let need = {
        let mut s = b.borrow_mut(); let lines = s.lines.unwrap_or(0).max(s.size() / 40).max(9_999); let digits = lines.to_string().len() as f32; let left = gpui_kit::px((digits + 4.) * cw); s.at = at; s.left = at.origin.x + left;
        let cols = ((f32::from(at.size.width - left) - 16.) / cw).floor().max(8.) as usize; let need = s.layout(cols, f32::from(at.size.height), lh);
        if std::mem::take(&mut s.fresh) {
            // (the line each row begins, counted from what is here)
            let mut n = s.before; let mut from = s.win.at; let mut drawn = Vec::with_capacity(s.rows.len());
            for r in &s.rows {
                if let Some(n) = n.as_mut() { *n += memchr::memchr_iter(b'\n', s.win.slice(from, r.at)).count() as u64; from = r.at; }
                let b = s.win.slice(r.at, r.end); let b = b.strip_suffix(b"\r").unwrap_or(b); let mut map = vec![]; let text = if b.is_ascii() && !b.iter().any(|c| c.is_ascii_control()) { String::from_utf8_lossy(b).into_owned() } else { let mut text = String::with_capacity(b.len()); let mut col = 0; big::cells(b, |i, _, c| { map.push((i as u32, text.len() as u32)); let w = big::width(c, col); col += w; if c == '\t' { text.extend(std::iter::repeat_n(' ', w)); } else { text.push(c); } }); map.push((b.len() as u32, text.len() as u32)); text };
                let run = run(text.len(), t.tx); let line = window.text_system().shape_line(SharedString::from(text), fs, &[run], None); drawn.push(Drawn { row: *r, line, map, number: n.filter(|_| r.first).map(|n| n + 1) });
            }
            s.drawn = drawn;
        }
        need
    };
    if let Some(k) = need { ask(b, ws, k, cx); } count_on(b, ws, cx);
}
fn paint(b: &BigRef, ws: &WeakEntity<Workspace>, at: Bounds<Pixels>, fs: Pixels, t: &Theme, window: &mut Window, cx: &mut App) {
    // a selection is dragged: followed over the whole window
    if b.borrow().drag.is_some() {
        let (b1, b2, w1) = (b.clone(), b.clone(), ws.clone());
        window.on_mouse_event(move |e: &gpui_kit::MouseMoveEvent, phase, _, cx| if phase == gpui_kit::DispatchPhase::Capture { if e.pressed_button == Some(gpui_kit::MouseButton::Left) { let _ = w1.update(cx, |w, cx| w.big_drag(&b1, e.position, cx)); } else { b1.borrow_mut().drag = None; } });
        window.on_mouse_event(move |_: &gpui_kit::MouseUpEvent, phase, _, _| if phase == gpui_kit::DispatchPhase::Capture { b2.borrow_mut().drag = None; });
    }
    let b3 = b.clone(); window.on_mouse_event(move |e: &gpui_kit::LongPressEvent, phase, window, cx| if phase == gpui_kit::DispatchPhase::Bubble && e.phase == gpui_kit::TouchPhase::Started && !window.default_prevented() && at.contains(&e.start_position) { window.prevent_default(); cx.stop_propagation(); Workspace::big_menu(&b3, e.start_position, window, cx); });
    let s = b.borrow(); let lh = gpui_kit::px(s.lh); let (a, z) = s.selected(); let left = s.left;
    // what is searched, in the part in view
    let hits: Vec<(u64, u64)> = match (&s.find, s.rows.first(), s.rows.last()) { (Some(f), Some(r), Some(l)) if !f.q.is_empty() => { let from = r.at.saturating_sub(f.q.len() as u64 * 4).max(s.win.at); big::hits_in(s.win.slice(from, l.end + f.q.len() as u64 * 4), &f.q).into_iter().map(|(x, y)| (from + x as u64, from + y as u64)).collect() } _ => vec![] };
    window.with_content_mask(Some(gpui_kit::ContentMask { bounds: at, ..Default::default() }), |window| {
        for (i, d) in s.drawn.iter().enumerate() {
            let y = at.origin.y + lh * i as f32 - gpui_kit::px(s.off); let r = &d.row;
            let mark = |x: u64, y2: u64, c: gpui_kit::Hsla, on: bool, window: &mut Window| { let (x0, x1) = (d.line.x_for_index(d.index(x)), d.line.x_for_index(d.index(y2)) + if on { gpui_kit::px(f32::from(fs) * 0.4) } else { gpui_kit::px(0.) }); if x1 > x0 { window.paint_quad(gpui_kit::fill(Bounds::new(point(left + x0, y), size(x1 - x0, lh)), c)); } };
            for (x, y2) in hits.iter().filter(|h| h.0 < r.end && h.1 > r.at) { mark(*x, *y2, t.amber.opacity(if (*x, *y2) == (a, z) { 0.7 } else { 0.28 }), false, window); }
            // (a line end that is chosen shows as a little more)
            if a < z && a < r.next.max(r.end) && z > r.at && !hits.contains(&(a, z)) { mark(a, z, t.sel, z > r.end && r.next > r.end, window); }
            if let Some(n) = d.number { let n = n.to_string(); let run = run(n.len(), t.fa); let l = window.text_system().shape_line(n.into(), fs, &[run], None); let w = l.width; let _ = l.paint(point(left - gpui_kit::px(f32::from(fs)) - w, y), lh, gpui_kit::TextAlign::Left, None, window, cx); }
            let _ = d.line.paint(point(left, y), lh, gpui_kit::TextAlign::Left, None, window, cx);
            if s.focus.is_focused(window) && s.sel.1 >= r.at && (s.sel.1 < r.next || (r.next == r.end && s.sel.1 == r.end && r.next >= s.size())) { let x = d.line.x_for_index(d.index(s.sel.1)); window.paint_quad(gpui_kit::fill(Bounds::new(point(left + x, y + gpui_kit::px(2.)), size(gpui_kit::px(2.), lh - gpui_kit::px(4.))), t.blue)); }
        }
    });
}

/// (tests) What is in view: each row's text, and the number of the lines that begin.
#[cfg(test)] impl Big { pub fn shown(&self) -> Vec<(Option<u64>, String)> { self.drawn.iter().map(|d| (d.number, d.line.text.to_string())).collect() } pub fn found(&self) -> Option<(usize, bool)> { self.find.as_ref()?.hits.as_ref().map(|h| (h.at.len(), h.more)) } pub fn kept(&self) -> usize { self.win.data.len() } pub fn busy(&self) -> bool { self.busy || self.find.as_ref().is_some_and(|f| f.busy || (!f.q.is_empty() && f.hits.is_none())) } }
