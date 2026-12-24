//! A terminal screen drawn natively (vt100 grid → text runs): the terminal panel's tabs. Keys go to the process as bytes.
use crate::theme::{Theme, MONO};
use crate::ui::shell::Workspace;
use gpui_kit::prelude::*;
use gpui_kit::{div, font, AnyElement, Bounds, Context, FocusHandle, Hsla, Keystroke, Pixels, SharedString, StyledText, TextRun, Window};
use crate::ui::kit::px;
use std::cell::Cell;
use std::rc::Rc;

/// (0.11.1) The terminal's font size (Settings → General → Terminal font size; 13 by default) and its line height.
static TERM_FONT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(13);
pub fn set_font_size(n: u32) { TERM_FONT.store(n.clamp(9, 24), std::sync::atomic::Ordering::Relaxed); }
#[allow(non_snake_case)] pub fn FONT_SIZE() -> f32 { TERM_FONT.load(std::sync::atomic::Ordering::Relaxed) as f32 }
#[allow(non_snake_case)] pub fn LINE_H() -> f32 { (FONT_SIZE() * 18.0 / 13.0).round() }

/// One terminal surface: its grid, focus and last measured size.
/// A point in a terminal's text: (line, column). Lines count from the oldest line kept in the scrollback, so a selection
/// stays on its text while the view scrolls (by the wheel, by a drag past an edge, or by new output).
pub type TextPos = (i64, u16);
/// (0.15.0) A terminal's screen, shared with the thread that parses its output (alacritty's parser on its own thread). The window only locks it to draw or read it; it never parses output itself.
pub type Screen = std::sync::Arc<std::sync::Mutex<vt100::Parser>>;
/// What a terminal's parser thread takes, in order: its program's output, then its end (with the exit code).
pub enum Chunk { Out(Vec<u8>), End(Option<u32>) }
/// How output reaches a terminal's parser thread. Bytes not parsed yet are counted: a local terminal's reader waits
/// while there are many (flow control: the program waits, never the window).
#[derive(Clone)]
pub struct Feed { tx: std::sync::mpsc::Sender<Chunk>, pending: std::sync::Arc<std::sync::atomic::AtomicUsize>, /** its parser thread still runs (a reader never waits on one that ended) */ alive: std::sync::Arc<std::sync::atomic::AtomicBool> }
/// Tests: what a terminal's thread tells the window waits here until the test's thread draws (`uitests::frame`), as the
/// remote events do (TEST_PUMP): GPUI's test scheduler takes no wake from another thread while it runs.
#[cfg(test)] pub static TEST_WAKES: std::sync::Mutex<Vec<crate::ui::terminal::TermEv>> = std::sync::Mutex::new(Vec::new());
/// Tests: output taken by the parser threads, and output the window's queue was told of (`caught_up`).
#[cfg(test)] static TEST_TAKEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
#[cfg(test)] static TEST_TOLD: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
#[cfg(test)] static TEST_PUMPED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
#[cfg(test)] pub fn test_pumping() { TEST_PUMPED.store(TEST_TOLD.load(std::sync::atomic::Ordering::SeqCst), std::sync::atomic::Ordering::SeqCst); }
/// No terminal's screen changed since the window last heard from its thread.
#[cfg(test)] pub fn caught_up() -> bool { TEST_TAKEN.load(std::sync::atomic::Ordering::SeqCst) == TEST_PUMPED.load(std::sync::atomic::Ordering::SeqCst) }
fn wake_window(wake: &futures::channel::mpsc::UnboundedSender<crate::ui::terminal::TermEv>, ev: crate::ui::terminal::TermEv) -> bool {
    #[cfg(test)] { let _ = wake; TEST_WAKES.lock().unwrap().push(ev); true }
    #[cfg(not(test))] { wake.unbounded_send(ev).is_ok() }
}
/// Bytes a terminal's parser may be behind before its program waits.
pub const FEED_BEHIND: usize = 4 << 20;
impl Feed {
    pub fn out(&self, b: Vec<u8>) -> bool { self.pending.fetch_add(b.len(), std::sync::atomic::Ordering::Relaxed); self.tx.send(Chunk::Out(b)).is_ok() }
    pub fn end(&self, code: Option<u32>) { let _ = self.tx.send(Chunk::End(code)); }
    /// Wait (the reader's thread) until the parser is less than `limit` bytes behind.
    pub fn wait_below(&self, limit: usize) { while self.pending.load(std::sync::atomic::Ordering::Relaxed) > limit && self.alive.load(std::sync::atomic::Ordering::Relaxed) { std::thread::sleep(std::time::Duration::from_millis(2)); } }
    pub fn behind(&self) -> usize { self.pending.load(std::sync::atomic::Ordering::Relaxed) }
}
pub struct TermSurface { pub parser: Screen, /** the window is waiting for the screen: the parser steps aside before its next piece (macOS' lock is not fair: a flood would starve the window; alacritty's FairMutex does the same) */ pub want: std::sync::Arc<std::sync::atomic::AtomicBool>, /** the parser thread, from the first output */ pub feed: Option<Feed>, /** a redraw was asked and not done yet (one at a time) */ pub dirty: std::sync::Arc<std::sync::atomic::AtomicBool>, pub focus: FocusHandle, pub bounds: Rc<Cell<Option<Bounds<Pixels>>>>, pub size: (u16, u16), pub sel: Option<(TextPos, TextPos)>, pub selecting: bool,
    /// while a drag is past the top (negative) or bottom edge: how far, in lines; the view keeps scrolling that way
    pub drag_out: f32,
    /// the part of a line a trackpad has scrolled so far (its small steps add up to whole lines)
    pub scroll_acc: f32 }
impl TermSurface {
    /// Its screen, to draw or read (held only as long as that takes).
    pub fn screen(&self) -> std::sync::MutexGuard<'_, vt100::Parser> {
        use std::sync::atomic::Ordering;
        self.want.store(true, Ordering::Release);
        let g = self.parser.lock().unwrap_or_else(|e| e.into_inner());
        self.want.store(false, Ordering::Release);
        g
    }
    /// Where its output goes: its parser thread (started here the first time). The window is woken once per change it
    /// has not drawn yet (`dirty`), with a local address the output printed (a dev server's), and at the end.
    pub fn feed(&mut self, id: &str, wake: futures::channel::mpsc::UnboundedSender<crate::ui::terminal::TermEv>) -> Feed {
        use std::sync::atomic::Ordering;
        if let Some(f) = &self.feed { return f.clone() }
        let (tx, rx) = std::sync::mpsc::channel::<Chunk>();
        let feed = Feed { tx, pending: Default::default(), alive: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)) };
        struct Ended(std::sync::Arc<std::sync::atomic::AtomicBool>);
        impl Drop for Ended { fn drop(&mut self) { self.0.store(false, std::sync::atomic::Ordering::Relaxed); } }
        let ended = Ended(feed.alive.clone());
        let (screen, pending, dirty, want, id) = (self.parser.clone(), feed.pending.clone(), self.dirty.clone(), self.want.clone(), id.to_string());
        // (an unnamed thread, as the reader's always was: GPUI's test scheduler treats named threads as its own)
        std::thread::spawn(move || {
            let _ended = ended;
            while let Ok(first) = rx.recv() {
                #[cfg(test)] TEST_TAKEN.fetch_add(1, Ordering::SeqCst);
                // everything already waiting is parsed together, then the window is woken once
                let (mut url, mut end) = (None, None);
                let mut next = Some(first);
                while let Some(c) = next.take() {
                    match c {
                        Chunk::Out(b) => {
                            for part in b.chunks(16 << 10) {
                                // the window first: it holds the screen only to draw it (well under a frame)
                                let t0 = std::time::Instant::now();
                                while want.load(Ordering::Acquire) && t0.elapsed() < std::time::Duration::from_millis(50) { std::thread::yield_now(); }
                                screen.lock().unwrap_or_else(|e| e.into_inner()).process(part);
                            }
                            if let Some(u) = crate::ui::terminal::dev_url(&b) { url = Some(u); }
                            pending.fetch_sub(b.len(), Ordering::Relaxed);
                        }
                        Chunk::End(code) => { end = Some(code); break }
                    }
                    next = rx.try_recv().ok();
                }
                if url.is_some() || !dirty.swap(true, Ordering::AcqRel) { if !wake_window(&wake, crate::ui::terminal::TermEv::Changed(id.clone(), url)) { return } }
                #[cfg(test)] if end.is_none() { TEST_TOLD.fetch_add(1, Ordering::SeqCst); }
                if let Some(code) = end { wake_window(&wake, crate::ui::terminal::TermEv::Exit(id.clone(), code)); #[cfg(test)] TEST_TOLD.fetch_add(1, Ordering::SeqCst); return }
            }
        });
        self.feed = Some(feed.clone());
        feed
    }
    pub fn new(cx: &mut gpui_kit::App) -> Self { TermSurface { parser: std::sync::Arc::new(std::sync::Mutex::new(vt100::Parser::new(30, 100, crate::core::termtext::scrollback()))), want: Default::default(), feed: None, dirty: Default::default(), focus: cx.focus_handle(), bounds: Rc::new(Cell::new(None)), size: (30, 100), sel: None, selecting: false, drag_out: 0., scroll_acc: 0. } }
}

fn ansi(t: &Theme, c: vt100::Color, fg: bool) -> Option<Hsla> {
    use gpui_kit::rgb;
    const BASE: [u32; 16] = [0x14171c, 0xff8a98, 0x8fd19e, 0xf2b66d, 0x7aa2ff, 0xb794f6, 0x5fd3d0, 0xd0d5e0, 0x5c6370, 0xff8a98, 0x8fd19e, 0xf2b66d, 0x7aa2ff, 0xb794f6, 0x5fd3d0, 0xeceef3];
    match c {
        vt100::Color::Default => if fg { Some(t.tx) } else { None },
        vt100::Color::Idx(i) if i < 16 => Some(rgb(BASE[i as usize]).into()),
        vt100::Color::Idx(i) if i >= 232 => { let v = 8 + (i as u32 - 232) * 10; Some(rgb((v << 16) | (v << 8) | v).into()) }
        vt100::Color::Idx(i) => { let i = i as u32 - 16; let f = |x: u32| if x == 0 { 0 } else { 55 + x * 40 }; Some(rgb((f(i / 36) << 16) | (f((i / 6) % 6) << 8) | f(i % 6)).into()) }
        vt100::Color::Rgb(r, g, b) => Some(rgb(((r as u32) << 16) | ((g as u32) << 8) | b as u32).into()),
    }
}

/// The grid as lines of styled text, with the cursor.
/// Lines in the scrollback (vt100 only tells by moving the view, which is put back).
pub fn history(p: &mut vt100::Parser) -> usize { crate::core::termtext::history(p) }
/// The text line shown on view row `row`, and back.
pub fn line_of(p: &mut vt100::Parser, row: u16) -> i64 { history(p) as i64 - p.screen().scrollback() as i64 + row as i64 }
/// A selection in view rows (which may lie above or below the view), for drawing.
pub fn view_sel(p: &mut vt100::Parser, sel: Option<(TextPos, TextPos)>) -> Option<(TextPos, TextPos)> {
    let (a, b) = sel?; let top = line_of(p, 0); Some(((a.0 - top, a.1), (b.0 - top, b.1)))
}
pub fn grid(t: &Theme, p: &vt100::Parser, show_cursor: bool, sel: Option<(TextPos, TextPos)>, link: Option<(TextPos, TextPos)>) -> AnyElement {
    let sc = p.screen(); let sel = sel.map(|(a, b)| if a <= b { (a, b) } else { (b, a) }); let (rows, cols) = sc.size(); let (cr, cc) = sc.cursor_position();
    let mono = font(MONO); let mut bold = font(MONO); bold.weight = gpui_kit::FontWeight::BOLD;
    let lines = (0..rows).map(|r| {
        let mut text = String::new(); let mut runs: Vec<TextRun> = vec![];
        for c in 0..cols {
            let cell = sc.cell(r, c);
            let (s, mut fg, mut bg, b) = match cell { Some(x) => { if x.is_wide_continuation() { continue } let s = x.contents(); (if s.is_empty() { " ".to_string() } else { s.to_string() }, ansi(t, x.fgcolor(), true).unwrap_or(t.tx), ansi(t, x.bgcolor(), false), x.bold()) } None => (" ".into(), t.tx, None, false) };
            if cell.is_some_and(|x| x.inverse()) { let f2 = bg.unwrap_or(t.island); bg = Some(fg); fg = f2; }
            if show_cursor && sc.scrollback() == 0 && r == cr && c == cc && !sc.hide_cursor() { bg = Some(t.clay); fg = t.on_clay; }
            if let Some((a, b)) = sel { if (r as i64, c) >= a && (r as i64, c) <= b { bg = Some(t.sel); } }
            // (0.18.0) the link under the pointer while ⌘ is held
            let under = link.filter(|(a, b)| (r as i64, c) >= *a && (r as i64, c) <= *b).map(|_| gpui_kit::UnderlineStyle { thickness: px(1.), color: Some(fg), wavy: false });
            let len = s.len(); text.push_str(&s);
            match runs.last_mut() { Some(l) if l.color == fg && l.background_color == bg && (l.font.weight == gpui_kit::FontWeight::BOLD) == b && l.underline == under => l.len += len,
                _ => runs.push(TextRun { len, font: if b { bold.clone() } else { mono.clone() }, color: fg, background_color: bg, underline: under, strikethrough: None }) }
        }
        div().h(px(LINE_H())).whitespace_nowrap().child(StyledText::new(text).with_runs(runs))
    });
    div().font_family(MONO).text_size(px(FONT_SIZE())).line_height(px(LINE_H())).flex().flex_col().children(lines).into_any_element()
}

/// The bytes a key sends to a terminal program.
pub fn key_bytes(k: &Keystroke) -> Option<String> {
    let m = &k.modifiers;
    if m.platform { return None }
    let s = match k.key.as_str() {
        "enter" => if m.shift || m.alt { "\x1b\r".into() } else { "\r".into() }, "backspace" => if m.alt { "\x1b\x7f".into() } else { "\x7f".into() }, "tab" => if m.shift { "\x1b[Z".into() } else { "\t".into() }, "escape" => "\x1b".into(),
        "up" => "\x1b[A".into(), "down" => "\x1b[B".into(), "right" => if m.alt { "\x1bf".into() } else { "\x1b[C".into() }, "left" => if m.alt { "\x1bb".into() } else { "\x1b[D".into() },
        "home" => "\x1b[H".into(), "end" => "\x1b[F".into(), "pageup" => "\x1b[5~".into(), "pagedown" => "\x1b[6~".into(), "delete" => "\x1b[3~".into(),
        "f1" => "\x1bOP".into(), "f2" => "\x1bOQ".into(), "f3" => "\x1bOR".into(), "f4" => "\x1bOS".into(), "f5" => "\x1b[15~".into(), "f6" => "\x1b[17~".into(),
        "f7" => "\x1b[18~".into(), "f8" => "\x1b[19~".into(), "f9" => "\x1b[20~".into(), "f10" => "\x1b[21~".into(), "f11" => "\x1b[23~".into(), "f12" => "\x1b[24~".into(), "space" => if m.control { "\0".into() } else { " ".into() },
        k2 if m.control && k2.len() == 1 => { let c = k2.chars().next()?.to_ascii_lowercase(); if c.is_ascii_lowercase() { ((c as u8 - b'a' + 1) as char).to_string() } else { return None } }
        _ => { let ch = k.key_char.clone()?; if m.alt { format!("\x1b{ch}") } else { ch } }
    };
    Some(s)
}

/// The arrow, Home and End keys in application cursor mode.
pub fn app_cursor(b: &str) -> String {
    match b { "\x1b[A" | "\x1b[B" | "\x1b[C" | "\x1b[D" | "\x1b[H" | "\x1b[F" => format!("\x1bO{}", &b[2..]), _ => b.to_string() }
}

/// Measure the surface and resize the grid (and the process) to fill it.
pub fn fit(surf: &mut TermSurface, window: &mut Window) -> Option<(u16, u16)> {
    let b = surf.bounds.get()?;
    if f32::from(b.size.width) < 50. { return None }
    let fid = window.text_system().resolve_font(&font(MONO));
    let cw = window.text_system().advance(fid, px(FONT_SIZE()), 'm').map(|s| f32::from(s.width)).unwrap_or(7.8);
    let cols = ((f32::from(b.size.width) / cw).floor() as u16).max(20); let rows = ((f32::from(b.size.height) / (LINE_H() * crate::ui::kit::zoom())).floor() as u16).max(5);
    if (rows, cols) != surf.size { surf.size = (rows, cols); surf.screen().set_size(rows, cols); return Some((rows, cols)) }
    None
}
/// The cell under a window point (row, col).
pub fn cell_at(surf: &TermSurface, pos: gpui_kit::Point<Pixels>, window: &mut Window) -> Option<(u16, u16)> {
    let b = surf.bounds.get()?;
    let fid = window.text_system().resolve_font(&font(MONO));
    let cw = window.text_system().advance(fid, px(FONT_SIZE()), 'm').map(|s| f32::from(s.width)).unwrap_or(7.8);
    let lh = LINE_H() * crate::ui::kit::zoom();
    let x = (f32::from(pos.x) - f32::from(b.origin.x)).max(0.); let y = (f32::from(pos.y) - f32::from(b.origin.y)).max(0.);
    Some((((y / lh) as u16).min(surf.size.0.saturating_sub(1)), (x / cw) as u16))
}
/// (0.18.0) The address or path at a cell of the view: read from the whole line, also when it goes on in the next rows.
/// Only looked for while ⌘ is held or on a right-click (never while drawing).
pub fn link_at(p: &mut vt100::Parser, row: u16, col: u16) -> Option<((TextPos, TextPos), String)> {
    let top = line_of(p, 0); let sc = p.screen(); let (rows, cols) = sc.size();
    if row >= rows { return None }
    let (mut a, mut b) = (row, row);
    // a line goes on in the next row when the terminal wrapped it, or when text fills it to the edge and the next one
    // starts with text (a resize forgets the first; full-screen programs wrap by themselves)
    let text_at = |r: u16, c: u16| sc.cell(r, c).is_some_and(|x| x.is_wide_continuation() || !x.contents().trim().is_empty());
    let on = |r: u16| sc.row_wrapped(r) || (text_at(r, cols - 1) && text_at(r + 1, 0));
    while a > 0 && row - a < 40 && on(a - 1) { a -= 1; }
    while b + 1 < rows && b - row < 40 && on(b) { b += 1; }
    let mut text = String::new(); let mut cells: Vec<(usize, u16, u16)> = vec![]; let mut at = None;
    for r in a..=b { for c in 0..cols {
        let Some(x) = sc.cell(r, c) else { continue }; if x.is_wide_continuation() { if (r, c) == (row, col) { at = cells.last().map(|x| x.0); } continue }
        if (r, c) == (row, col) { at = Some(text.len()); }
        cells.push((text.len(), r, c)); let s = x.contents(); text.push_str(if s.is_empty() { " " } else { &s });
    } }
    let (range, target) = crate::core::opener::links_at(&text, at?, false).into_iter().next()?;
    let mut has = cells.iter().filter(|x| range.contains(&x.0)); let first = has.next()?; let last = has.last().unwrap_or(first);
    Some((((top + first.1 as i64, first.2), (top + last.1 as i64, last.2)), target))
}
/// How far a point is past the top (negative) or bottom (positive) edge of the surface, in lines; 0 inside.
pub fn past_edge(surf: &TermSurface, pos: gpui_kit::Point<Pixels>) -> f32 {
    let Some(b) = surf.bounds.get() else { return 0. };
    let lh = LINE_H() * crate::ui::kit::zoom(); let (y, top, bottom) = (f32::from(pos.y), f32::from(b.origin.y), f32::from(b.origin.y + b.size.height));
    if y < top { (y - top) / lh - 1. } else if y > bottom { (y - bottom) / lh + 1. } else { 0. }
}
/// The selected text, line by line.
/// The selected text, also the lines scrolled out of view: each line is read where it can be seen (the view is put back).
pub fn selected_text(p: &mut vt100::Parser, sel: (TextPos, TextPos)) -> String {
    let (a, b) = if sel.0 <= sel.1 { sel } else { (sel.1, sel.0) };
    let (keep, hist) = (p.screen().scrollback(), history(p) as i64); let cols = p.screen().size().1;
    let mut out = String::new();
    for line in a.0.max(0)..=b.0 {
        let back = (hist - line).clamp(0, hist); p.set_scrollback(back as usize);
        let row = line - (hist - back); if row < 0 || row >= p.screen().size().0 as i64 { continue }
        let (c0, c1) = (if line == a.0 { a.1 } else { 0 }, if line == b.0 { b.1 + 1 } else { cols });
        out.push_str(&p.screen().contents_between(row as u16, c0, row as u16, c1));
        if line != b.0 && !p.screen().row_wrapped(row as u16) { out.push('\n'); }
    }
    p.set_scrollback(keep);
    out
}
/// Scroll the view back (`lines` > 0) or forward, within the scrollback.
fn scroll_view(p: &mut vt100::Parser, lines: i64) { let cur = p.screen().scrollback() as i64; p.set_scrollback((cur + lines).max(0) as usize); }
/// Mouse and keyboard on a terminal surface: wheel scrolls back, drag selects (copied when copy-on-select is on),
/// ⌘C copies, ⌘V pastes. `parser_of` finds the grid, `write` sends bytes to the process.
/// A key the terminal takes before the IDE: Tab (else it moves the focus), Escape, the control keys, and every one of
/// the IDE's own shortcuts without ⌘ (⌃R, ⌃G, ⌥↑ …): in a terminal they belong to the shell.
#[derive(Clone, PartialEq, Debug, gpui_kit::Action)]
#[action(namespace = tern, no_json)]
pub struct TermKey(pub &'static str);

/// Keys that stay with the IDE in a terminal.
const IDE_KEYS: [&str; 1] = ["alt-f12"];
/// Bind TermKey in the "Terminal" context for the fixed keys and for `shortcuts` (the keymap's), so they reach the
/// program instead of the IDE.
pub fn bind_keys(cx: &mut gpui_kit::App, shortcuts: &[&'static str]) {
    let mut keys: Vec<&'static str> = vec!["tab", "shift-tab", "escape", "ctrl-space", "alt-up", "alt-down", "alt-left", "alt-right", "alt-backspace", "shift-enter", "alt-enter"];
    for c in 'a'..='z' { keys.push(Box::leak(format!("ctrl-{c}").into_boxed_str())); }
    keys.extend(shortcuts.iter().copied().filter(|k| !k.contains("cmd") && !IDE_KEYS.contains(k)));
    keys.sort(); keys.dedup();
    let b: Vec<_> = keys.into_iter().filter(|k| Keystroke::parse(k).ok().and_then(|ks| key_bytes(&ks)).is_some())
        .map(|k| gpui_kit::KeyBinding::new(k, TermKey(k), Some("Terminal"))).collect();
    cx.bind_keys(b);
}

pub fn mouse_and_paste<E: gpui_kit::InteractiveElement + gpui_kit::StatefulInteractiveElement>(el: E, key: String, cx: &mut Context<Workspace>) -> E {
    let (k1, k2, k3) = (key.clone(), key.clone(), key.clone());
    el.key_context("Terminal")
        .on_action(cx.listener(move |w, a: &TermKey, _, cx| {
            let Ok(ks) = Keystroke::parse(a.0) else { return };
            if let Some(b) = w.term_key(&k3, &ks, cx) { w.term_send(&k3, &b); }
            w.redraw(crate::ui::parts::TERM, cx); }))
        .on_scroll_wheel(cx.listener(move |w, e: &gpui_kit::ScrollWheelEvent, window, cx| {
            let lines = match e.delta { gpui_kit::ScrollDelta::Lines(p) => p.y * 3., gpui_kit::ScrollDelta::Pixels(p) => f32::from(p.y) / (LINE_H() * crate::ui::kit::zoom()) };
            let whole = w.term_surface(&k1).map(|s| scroll_steps(&mut s.scroll_acc, lines)).unwrap_or(lines as i64);
            if whole != 0 {
                // a program that asked for the mouse (Claude Code's full-screen view) scrolls itself
                let at = w.term_surface(&k1).and_then(|s| cell_at(s, e.position, window)).unwrap_or((0, 0));
                let to_app = w.term_parser(&k1).and_then(|p| wheel_bytes(p.screen(), whole, at));
                match to_app { Some(b) => w.term_send(&k1, &b), None => if let Some(mut p) = w.term_parser(&k1) { scroll_view(&mut p, whole); } }
            }
            w.redraw(crate::ui::parts::TERM, cx); }))
        // (0.18.0) ⌘ over an address or a path underlines it, ⌘-click opens it, a right-click (a finger held: `touch_hold`)
        // has its menu
        .hover_listener_mode(gpui_kit::HoverListenerMode::InputModalityIndependent)
        .on_hover(cx.listener(|w, on: &bool, _, cx| if !on { w.link_left(cx); }))
        .on_mouse_move(cx.listener({ let k = key.clone(); move |w, e: &gpui_kit::MouseMoveEvent, window, cx| { let l = if e.modifiers.platform && e.pressed_button.is_none() { w.term_link_at(&k, e.position, window) } else { None }; w.term_link_set(l, e.position, window, cx); } }))
        .on_mouse_down(gpui_kit::MouseButton::Right, cx.listener({ let k = key.clone(); move |w, e: &gpui_kit::MouseDownEvent, window, cx| if let Some(l) = w.term_link_at(&k, e.position, window) { cx.stop_propagation(); w.link_menu(&l.target, crate::ui::opener::Source::Term(l.tid.clone()), e.position, window, cx); } }))
        .on_mouse_up(gpui_kit::MouseButton::Left, cx.listener({ let k = key.clone(); move |w, e: &gpui_kit::MouseUpEvent, window, cx| if let Some(l) = w.opener.term_press.take() && w.term_link_at(&k, e.position, window) == Some(l.clone()) { w.term_link_set(None, e.position, window, cx); w.open_target(&l.target, crate::ui::opener::Source::Term(l.tid), e.position, window, cx); } }))
        // press: a new selection; with shift, the current one grows to here, keeping its far end (like every macOS text view)
        .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(move |w, e: &gpui_kit::MouseDownEvent, window, cx| {
            w.opener.term_press = if e.modifiers.platform { w.term_link_at(&k2, e.position, window) } else { None };
            if w.opener.term_press.is_some() { return }
            let Some(c) = w.term_surface(&k2).and_then(|s| cell_at(s, e.position, window)) else { return };
            let Some(line) = w.term_parser(&k2).map(|mut p| line_of(&mut p, c.0)) else { return };
            if let Some(s) = w.term_surface(&k2) { let at = (line, c.1); s.sel = Some(match s.sel { Some((a, b)) if e.modifiers.shift => { let (lo, hi) = if a <= b { (a, b) } else { (b, a) }; if at >= lo { (lo, at) } else { (hi, at) } } _ => (at, at) }); s.selecting = true; s.drag_out = 0.; }
            w.redraw(crate::ui::parts::TERM, cx); }))
        // the drag and the release are followed by the window (term_drag_move, term_drag_end): the pointer leaves the
        // surface when it goes past an edge to scroll
}

/// What a wheel step of `lines` (positive: back in time) at cell `at` (row, column) sends to the program, when it
/// wants it: mouse wheel reports if it turned the mouse on, arrow keys on an alternate screen without the mouse
/// (as xterm does), and nothing for a plain shell, whose scrollback the view moves instead.
pub fn wheel_bytes(sc: &vt100::Screen, lines: i64, at: (u16, u16)) -> Option<String> {
    if lines == 0 { return None }
    let up = lines > 0; let n = lines.unsigned_abs().min(50) as usize;
    let (row, col) = (at.0 as u32 + 1, at.1 as u32 + 1);
    if sc.mouse_protocol_mode() != vt100::MouseProtocolMode::None {
        let b = if up { 64 } else { 65 };
        let one = match sc.mouse_protocol_encoding() {
            vt100::MouseProtocolEncoding::Sgr => format!("\x1b[<{b};{col};{row}M"),
            _ => { let c = |v: u32| char::from_u32(32 + v.min(223)).unwrap_or(' '); format!("\x1b[M{}{}{}", c(b), c(col), c(row)) }
        };
        return Some(one.repeat(n))
    }
    if sc.alternate_screen() { return Some((if up { "\x1b[A" } else { "\x1b[B" }).repeat(n)) }
    None
}

/// Whole lines to scroll for a wheel or trackpad step of `lines` (fractions are kept in `acc` for the next step;
/// rounding each small trackpad step down to a whole line made it never move).
pub fn scroll_steps(acc: &mut f32, lines: f32) -> i64 {
    *acc += lines;
    let whole = acc.trunc();
    *acc -= whole;
    whole as i64
}

pub fn measure(bounds: Rc<Cell<Option<Bounds<Pixels>>>>) -> impl IntoElement {
    // its size is known once it is drawn: with another size it is drawn again (its program starts, or is told its size)
    gpui_kit::canvas(move |b, window, _| { if bounds.replace(Some(b)).map(|x| x.size) != Some(b.size) { let v = window.current_view(); window.on_next_frame(move |_, cx| cx.notify(v)); } }, |_, _, _, _| {}).absolute().inset_0()
}

/// Follows a selection drag over the whole window while a terminal surface is drawn: past the surface's edges (where it
/// scrolls), over other panels, and the release wherever it happens.
pub fn drag_follow(ws: gpui_kit::WeakEntity<Workspace>) -> impl IntoElement {
    gpui_kit::canvas(|_, _, _| {}, move |_, _, window, _| {
        let w1 = ws.clone();
        window.on_mouse_event(move |e: &gpui_kit::MouseMoveEvent, phase, window, cx| { if phase == gpui_kit::DispatchPhase::Capture { let _ = w1.update(cx, |w, cx| w.term_drag_move(e, window, cx)); } });
        let w2 = ws.clone();
        window.on_mouse_event(move |e: &gpui_kit::MouseUpEvent, phase, _, cx| { if phase == gpui_kit::DispatchPhase::Capture && e.button == gpui_kit::MouseButton::Left { let _ = w2.update(cx, |w, cx| w.term_drag_end(cx)); } });
    }).absolute().size_0()
}

/// A finger held on a link of terminal `id` opens its menu. The system's own long press: a mouse press never is one, so
/// pressing, waiting and then dragging still selects text.
pub fn touch_hold(ws: gpui_kit::WeakEntity<Workspace>, id: String) -> impl IntoElement {
    gpui_kit::canvas(|_, _, _| {}, move |_, _, window, _| {
        window.on_mouse_event(move |e: &gpui_kit::LongPressEvent, phase, window, cx| {
            if phase != gpui_kit::DispatchPhase::Bubble || e.phase != gpui_kit::TouchPhase::Started || window.default_prevented() { return }
            if ws.update(cx, |w, cx| w.term_touch_hold(&id, e.start_position, window, cx)).unwrap_or(false) { window.prevent_default(); cx.stop_propagation(); }
        });
    }).absolute().size_0()
}

impl Workspace {
    /// The terminal surface a drag is selecting in, if any.
    fn selecting_term(&self) -> Option<String> {
        self.terms.iter().find(|t| t.surf.selecting).map(|t| t.id.clone())
    }
    /// The pointer moved anywhere in the window while a terminal selection is dragged: the selection follows it; past an
    /// edge of the surface the view scrolls that way and keeps selecting.
    pub fn term_drag_move(&mut self, e: &gpui_kit::MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(k) = self.selecting_term() else { return false };
        if e.pressed_button != Some(gpui_kit::MouseButton::Left) { return self.term_drag_end(cx) }
        let out = self.term_surface(&k).map(|s| past_edge(s, e.position)).unwrap_or(0.);
        let start = out != 0. && self.term_surface(&k).is_some_and(|s| s.drag_out == 0.);
        if let Some(s) = self.term_surface(&k) { s.drag_out = out; }
        self.extend_term_sel(&k, e.position, window);
        if start { self.drag_scroll(k, cx); }
        self.redraw(crate::ui::parts::TERM, cx); true
    }
    /// The button went up (wherever the pointer is): the selection is done, and copied when copy-on-select is on.
    pub fn term_drag_end(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(k) = self.selecting_term() else { return false };
        let copy = self.saved.settings.copy_on_select;
        let sel = { let Some(s) = self.term_surface(&k) else { return false }; s.selecting = false; s.drag_out = 0.; match s.sel { Some((a, b)) if a != b => Some((a, b)), _ => { s.sel = None; None } } };
        if sel.is_some() { self.term_just_selected = Some(k.clone()); }
        if let (Some(sel), true) = (sel, copy) { let t = self.term_parser(&k).map(|mut p| selected_text(&mut p, sel)); if let Some(t) = t { if !t.trim().is_empty() { cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(t)); self.flash("Copied", cx); } } }
        self.redraw(crate::ui::parts::TERM, cx); true
    }
    /// The selection's moving end goes to the text under `pos` (the first or last visible line when past an edge).
    fn extend_term_sel(&mut self, key: &str, pos: gpui_kit::Point<Pixels>, window: &mut Window) {
        let Some(c) = self.term_surface(key).and_then(|s| cell_at(s, pos, window)) else { return };
        let out = self.term_surface(key).map(|s| s.drag_out).unwrap_or(0.);
        let Some((line, cols)) = self.term_parser(key).map(|mut p| (line_of(&mut p, c.0), p.screen().size().1)) else { return };
        let col = if out < 0. { 0 } else if out > 0. { cols.saturating_sub(1) } else { c.1 };
        if let Some(sel) = self.term_surface(key).and_then(|s| s.sel.as_mut()) { sel.1 = (line, col); }
    }
    /// While a drag stays past an edge, scroll that way (faster the farther out), about 30 times a second.
    fn drag_scroll(&mut self, key: String, cx: &mut Context<Self>) {
        cx.spawn(async move |w, cx| loop {
            cx.background_executor().timer(std::time::Duration::from_millis(33)).await;
            let go = w.update(cx, |w, cx| {
                let Some(out) = w.term_surface(&key).filter(|s| s.selecting).map(|s| s.drag_out).filter(|o| *o != 0.) else { return false };
                let lines = -(out.signum() * out.abs().min(12.).ceil()) as i64; // back in time is up
                if let Some(mut p) = w.term_parser(&key) { scroll_view(&mut p, lines); }
                let Some((top, last, cols)) = w.term_parser(&key).map(|mut p| { let (r, c) = p.screen().size(); (line_of(&mut p, 0), line_of(&mut p, r - 1), c) }) else { return false };
                if let Some(sel) = w.term_surface(&key).and_then(|s| s.sel.as_mut()) { sel.1 = if out < 0. { (top, 0) } else { (last, cols.saturating_sub(1)) }; }
                w.redraw(crate::ui::parts::TERM, cx); true
            }).unwrap_or(false);
            if !go { break }
        }).detach();
    }
    pub fn term_surface(&mut self, key: &str) -> Option<&mut TermSurface> {
        self.terms.iter_mut().find(|t| t.id == key).map(|t| &mut t.surf)
    }
    /// Bytes to the program in a terminal surface.
    /// Keys a screen without a keyboard needs (a tablet; the on-screen keyboard has no Esc, Tab, Ctrl or arrows), and
    /// Paste, Copy and paging back: a row of buttons under a terminal (as tablet terminals do).
    pub fn term_keys_row(&self, t: &Theme, key: String, cx: &mut Context<Self>) -> AnyElement {
        let keys: [(&str, &str, &str); 15] = [("Esc", "\x1b", "esc"), ("Tab", "\t", "tab"), ("⇧Tab", "\x1b[Z", "stab"), ("^C", "\x03", "ctrlc"), ("←", "\x1b[D", "left"), ("↑", "\x1b[A", "up"), ("↓", "\x1b[B", "down"), ("→", "\x1b[C", "right"), ("⏎", "\r", "enter"), ("Home", "\x1b[H", "home"), ("End", "\x1b[F", "end"), ("^R", "\x12", "ctrlr"), ("^Z", "\x1a", "ctrlz"), ("^L", "\x0c", "ctrll"), ("^D", "\x04", "ctrld")];
        let b = |id: String, label: &str| div().id(SharedString::from(id.clone())).relative().child(crate::ui::kit::probe(id)).cursor_pointer().h(px(26.)).min_w(px(30.)).px(px(8.)).flex().items_center().justify_center().rounded(px(6.)).bg(t.chip).text_size(px(12.5)).text_color(t.tx).child(label.to_string());
        let mut row = div().flex_none().flex().flex_wrap().gap(px(4.)).px(px(8.)).py(px(5.)).border_t_1().border_color(t.bd);
        for (label, bytes, id) in keys {
            let (k, by) = (key.clone(), bytes.to_string());
            // (arrows, Home and End as the program asked: application cursor mode for vim, less, zsh's line editor)
            row = row.child(b(format!("tk-{id}"), label).when(id == "ctrld", |d| d.ml(px(10.))).on_click(cx.listener(move |w, _, _, _| { let mut by = by.clone(); if let Some(mut p) = w.term_parser(&k) { p.set_scrollback(0); if p.screen().application_cursor() { by = app_cursor(&by); } } w.term_send(&k, &by); })));
        }
        let (k1, k2, k3, k4) = (key.clone(), key.clone(), key.clone(), key.clone());
        row.child(div().w(px(8.)))
            .child(b("tk-paste".into(), "Paste").on_click(cx.listener(move |w, _, _, cx| { let t = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default(); if !t.is_empty() { w.term_type(&k1, &t); } })))
            .child(b("tk-copy".into(), "Copy").on_click(cx.listener(move |w, _, _, cx| { let sel = w.term_surface(&k2).and_then(|s| s.sel); let t = sel.and_then(|sel| w.term_parser(&k2).map(|mut p| selected_text(&mut p, sel))); match t { Some(t) => { cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(t)); w.flash("Copied", cx); } _ => w.flash("Select text in the terminal first (drag over it)", cx) } })))
            // a full-screen program (less, vim, man) gets Page Up / Page Down; the shell's own scrollback moves otherwise
            .child(b("tk-pgup".into(), "⇞").on_click(cx.listener(move |w, _, _, cx| { let alt = w.term_parser(&k3).is_some_and(|p| p.screen().alternate_screen()); if alt { w.term_send(&k3, "\x1b[5~"); } else if let Some(mut p) = w.term_parser(&k3) { let rows = p.screen().size().0 as i64; scroll_view(&mut p, rows - 2); } w.redraw(crate::ui::parts::TERM, cx); })))
            .child(b("tk-pgdn".into(), "⇟").on_click(cx.listener(move |w, _, _, cx| { let alt = w.term_parser(&k4).is_some_and(|p| p.screen().alternate_screen()); if alt { w.term_send(&k4, "\x1b[6~"); } else if let Some(mut p) = w.term_parser(&k4) { let rows = p.screen().size().0 as i64; scroll_view(&mut p, -(rows - 2)); } w.redraw(crate::ui::parts::TERM, cx); })))
            .into_any_element()
    }
    /// Text put at the terminal's prompt as if typed or pasted, never run: marked as pasted when the program asked for that.
    pub fn term_type(&mut self, key: &str, text: &str) {
        let br = { let Some(mut p) = self.term_parser(key) else { return }; p.set_scrollback(0); p.screen().bracketed_paste() };
        self.term_send(key, &if br { format!("\x1b[200~{text}\x1b[201~") } else { text.to_string() });
    }
    pub fn term_send(&mut self, key: &str, b: &str) {
        let Some(t) = self.terms.iter_mut().find(|t| t.id == key) else { return };
        match t.pty.as_mut() {
            Some(p) => { let _ = p.writer.write_all(b.as_bytes()); let _ = p.writer.flush(); }
            // UI tests start no shell: the bytes a program would get are noted, as Claude's lines are
            None => if std::env::var("TERN_NO_ENGINE").is_ok() { self.chat.test_sent.push(format!("keys:{b}")); },
        }
    }
    pub fn term_parser(&self, key: &str) -> Option<std::sync::MutexGuard<'_, vt100::Parser>> {
        self.terms.iter().find(|t| t.id == key).map(|t| t.surf.screen())
    }
    /// Bytes for a key in a terminal; ⌘C copies the selection, ⌘V pastes (bracketed when the program asked).
    pub fn term_key(&mut self, key: &str, k: &Keystroke, cx: &mut Context<Self>) -> Option<String> {
        if k.modifiers.platform && k.key == "c" { let sel = self.term_surface(key).and_then(|s| s.sel); if let (Some(sel), Some(mut p)) = (sel, self.term_parser(key)) { let t = selected_text(&mut p, sel); cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(t)); } return None }
        if k.modifiers.platform && k.key == "v" { let t = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default(); if t.is_empty() { return None } let br = self.term_parser(key).is_some_and(|p| p.screen().bracketed_paste()); return Some(if br { format!("\x1b[200~{t}\x1b[201~") } else { t }) }
        let mut b = key_bytes(k)?;
        // a program that asked for application cursor keys (zsh's line editor, vim, less) gets ESC O A, as in Terminal
        if self.term_parser(key).is_some_and(|p| p.screen().application_cursor()) { b = app_cursor(&b); }
        if let Some(s) = self.term_surface(key) { s.sel = None; }
        if let Some(mut p) = self.term_parser(key) { p.set_scrollback(0); }
        Some(b)
    }
}
#[allow(dead_code)] fn _u(_: SharedString) {}

#[cfg(test)]
mod tests {
    use super::wheel_bytes;
    /// A terminal scrolled back further than it has rows (a short panel) reads the right lines and never panics
    /// (vt100 0.15's row arithmetic overflowed there in debug builds: Cargo.toml's [profile.dev.package.vt100]).
    #[test]
    fn a_short_terminal_scrolled_far_back_reads_the_right_lines() {
        let mut p = vt100::Parser::new(4, 20, 1000);
        for i in 0..100 { p.process(format!("line {i}\r\n").as_bytes()); }
        p.set_scrollback(50);
        let row = |p: &vt100::Parser, r: u16| (0..8).filter_map(|c| p.screen().cell(r, c).map(|x| x.contents().to_string())).collect::<String>();
        assert_eq!((row(&p, 0).trim(), row(&p, 3).trim()), ("line 47", "line 50"));
    }
    #[test]
    fn the_wheel_goes_to_claude_codes_full_screen_view() {
        // what Claude Code 2.1.340 sends when it resumes a session: alternate screen, mouse tracking, SGR reports
        let mut p = vt100::Parser::new(20, 80, 1000);
        p.process(b"\x1b[?1049h\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h");
        assert_eq!(wheel_bytes(p.screen(), 2, (4, 9)).as_deref(), Some("\x1b[<64;10;5M\x1b[<64;10;5M"), "two wheel-up reports at the pointer");
        assert_eq!(wheel_bytes(p.screen(), -1, (0, 0)).as_deref(), Some("\x1b[<65;1;1M"), "wheel down");
        assert_eq!(wheel_bytes(p.screen(), 0, (0, 0)), None);
        // the older encoding
        let mut p = vt100::Parser::new(20, 80, 1000); p.process(b"\x1b[?1000h");
        assert_eq!(wheel_bytes(p.screen(), 1, (1, 2)).as_deref(), Some("\x1b[M`#\""));
        // a full-screen program without the mouse (less, man): arrow keys
        let mut p = vt100::Parser::new(20, 80, 1000); p.process(b"\x1b[?1049h");
        assert_eq!(wheel_bytes(p.screen(), -2, (0, 0)).as_deref(), Some("\x1b[B\x1b[B"));
        // a plain shell: the view's own scrollback moves
        let p = vt100::Parser::new(20, 80, 1000);
        assert_eq!(wheel_bytes(p.screen(), 3, (0, 0)), None);
        // and when Claude Code leaves full screen, the wheel scrolls back again
        let mut p = vt100::Parser::new(20, 80, 1000); p.process(b"\x1b[?1049h\x1b[?1000h\x1b[?1006h\x1b[?1000l\x1b[?1049l");
        assert_eq!(wheel_bytes(p.screen(), 3, (0, 0)), None);
    }
    #[test]
    fn a_selection_copies_the_text_across_lines_and_scrollback_moves_the_view() {
        let mut p = vt100::Parser::new(4, 20, 100);
        p.process(b"first line\r\nsecond line\r\nthird\r\nfourth\r\nfifth\r\nsixth");
        // lines count from the oldest kept: "first line" is 0, the screen shows 2..=5
        assert_eq!(super::line_of(&mut p, 0), 2);
        assert_eq!(super::selected_text(&mut p, ((2, 0), (3, 5))), "third\nfourth");
        assert_eq!(super::selected_text(&mut p, ((3, 5), (2, 0))), "third\nfourth", "dragging upwards selects the same");
        // a selection reaching into the scrollback copies the lines out of view too, and the view stays where it was
        assert_eq!(super::selected_text(&mut p, ((0, 0), (3, 5))), "first line\nsecond line\nthird\nfourth");
        assert_eq!(p.screen().scrollback(), 0);
        // scrolled back, the same text is the same lines: a selection stays on its text
        p.set_scrollback(2);
        assert_eq!(super::line_of(&mut p, 0), 0);
        assert_eq!(super::view_sel(&mut p, Some(((2, 0), (3, 5)))), Some(((2, 0), (3, 5))), "drawn two rows lower");
        assert_eq!(super::selected_text(&mut p, ((0, 0), (0, 10))), "first line");
    }
}

#[cfg(test)]
mod trackpad {
    /// A trackpad sends many steps smaller than a line: they add up, in both directions.
    #[test]
    fn small_trackpad_steps_add_up_to_lines() {
        let mut acc = 0.;
        let moved: i64 = (0..20).map(|_| super::scroll_steps(&mut acc, 0.25)).sum();
        assert_eq!(moved, 5, "20 steps of a quarter line scroll 5 lines (each alone would round to 0)");
        let back: i64 = (0..20).map(|_| super::scroll_steps(&mut acc, -0.25)).sum();
        assert_eq!(back, -5, "and back down");
        assert_eq!(super::scroll_steps(&mut 0., 3.0), 3, "a mouse wheel's whole lines move at once");
    }
}
