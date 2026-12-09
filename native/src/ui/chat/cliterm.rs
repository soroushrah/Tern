//! A terminal screen drawn natively (vt100 grid → text runs): the CLI screen behind a CLI-engine session (CliDrawer)
//! and the terminal panel's tabs (TerminalPanel.tsx with xterm.js today). Keys go to the process as bytes.
use crate::core::store::Session;
use crate::theme::{Theme, MONO};
use crate::ui::kit::*;
use crate::ui::shell::Workspace;
use gpui_kit::prelude::*;
use gpui_kit::{div, font, AnyElement, Bounds, Context, FocusHandle, Hsla, Keystroke, Pixels, SharedString, StyledText, TextRun, Window};
use crate::ui::kit::px;
use std::cell::Cell;
use std::rc::Rc;

pub const FONT_SIZE: f32 = 13.0;
pub const LINE_H: f32 = 18.0;

/// One terminal surface: its grid, focus and last measured size.
pub struct TermSurface { pub parser: vt100::Parser, pub focus: FocusHandle, pub bounds: Rc<Cell<Option<Bounds<Pixels>>>>, pub size: (u16, u16), pub sel: Option<((u16, u16), (u16, u16))>, pub selecting: bool,
    /// the part of a line a trackpad has scrolled so far (its small steps add up to whole lines)
    pub scroll_acc: f32 }
impl TermSurface {
    pub fn new(cx: &mut gpui_kit::App) -> Self { TermSurface { parser: vt100::Parser::new(30, 100, 5000), focus: cx.focus_handle(), bounds: Rc::new(Cell::new(None)), size: (30, 100), sel: None, selecting: false, scroll_acc: 0. } }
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
pub fn grid(t: &Theme, p: &vt100::Parser, show_cursor: bool, sel: Option<((u16, u16), (u16, u16))>) -> AnyElement {
    let sc = p.screen(); let sel = sel.map(|(a, b)| if a <= b { (a, b) } else { (b, a) }); let (rows, cols) = sc.size(); let (cr, cc) = sc.cursor_position();
    let mono = font(MONO); let mut bold = font(MONO); bold.weight = gpui_kit::FontWeight::BOLD;
    let lines = (0..rows).map(|r| {
        let mut text = String::new(); let mut runs: Vec<TextRun> = vec![];
        for c in 0..cols {
            let cell = sc.cell(r, c);
            let (s, mut fg, mut bg, b) = match cell { Some(x) => { if x.is_wide_continuation() { continue } let s = x.contents(); (if s.is_empty() { " ".to_string() } else { s.to_string() }, ansi(t, x.fgcolor(), true).unwrap_or(t.tx), ansi(t, x.bgcolor(), false), x.bold()) } None => (" ".into(), t.tx, None, false) };
            if cell.is_some_and(|x| x.inverse()) { let f2 = bg.unwrap_or(t.island); bg = Some(fg); fg = f2; }
            if show_cursor && sc.scrollback() == 0 && r == cr && c == cc && !sc.hide_cursor() { bg = Some(t.clay); fg = t.on_clay; }
            if let Some((a, b)) = sel { if (r, c) >= a && (r, c) <= b { bg = Some(t.sel); } }
            let len = s.len(); text.push_str(&s);
            match runs.last_mut() { Some(l) if l.color == fg && l.background_color == bg && (l.font.weight == gpui_kit::FontWeight::BOLD) == b => l.len += len,
                _ => runs.push(TextRun { len, font: if b { bold.clone() } else { mono.clone() }, color: fg, background_color: bg, underline: None, strikethrough: None }) }
        }
        div().h(px(LINE_H)).whitespace_nowrap().child(StyledText::new(text).with_runs(runs))
    });
    div().font_family(MONO).text_size(px(FONT_SIZE)).line_height(px(LINE_H)).flex().flex_col().children(lines).into_any_element()
}

/// The bytes a key sends to a terminal program.
pub fn key_bytes(k: &Keystroke) -> Option<String> {
    let m = &k.modifiers;
    if m.platform { return None }
    let s = match k.key.as_str() {
        "enter" => if m.shift || m.alt { "\x1b\r".into() } else { "\r".into() }, "backspace" => if m.alt { "\x1b\x7f".into() } else { "\x7f".into() }, "tab" => if m.shift { "\x1b[Z".into() } else { "\t".into() }, "escape" => "\x1b".into(),
        "up" => "\x1b[A".into(), "down" => "\x1b[B".into(), "right" => if m.alt { "\x1bf".into() } else { "\x1b[C".into() }, "left" => if m.alt { "\x1bb".into() } else { "\x1b[D".into() },
        "home" => "\x1b[H".into(), "end" => "\x1b[F".into(), "pageup" => "\x1b[5~".into(), "pagedown" => "\x1b[6~".into(), "delete" => "\x1b[3~".into(), "space" => if m.control { "\0".into() } else { " ".into() },
        k2 if m.control && k2.len() == 1 => { let c = k2.chars().next()?.to_ascii_lowercase(); if c.is_ascii_lowercase() { ((c as u8 - b'a' + 1) as char).to_string() } else { return None } }
        _ => { let ch = k.key_char.clone()?; if m.alt { format!("\x1b{ch}") } else { ch } }
    };
    Some(s)
}

/// Measure the surface and resize the grid (and the process) to fill it.
pub fn fit(surf: &mut TermSurface, window: &mut Window) -> Option<(u16, u16)> {
    let b = surf.bounds.get()?;
    if f32::from(b.size.width) < 50. { return None }
    let fid = window.text_system().resolve_font(&font(MONO));
    let cw = window.text_system().advance(fid, px(FONT_SIZE), 'm').map(|s| f32::from(s.width)).unwrap_or(7.8);
    let cols = ((f32::from(b.size.width) / cw).floor() as u16).max(20); let rows = ((f32::from(b.size.height) / (LINE_H * crate::ui::kit::zoom())).floor() as u16).max(5);
    if (rows, cols) != surf.size { surf.size = (rows, cols); surf.parser.set_size(rows, cols); return Some((rows, cols)) }
    None
}
/// The cell under a window point (row, col).
pub fn cell_at(surf: &TermSurface, pos: gpui_kit::Point<Pixels>, window: &mut Window) -> Option<(u16, u16)> {
    let b = surf.bounds.get()?;
    let fid = window.text_system().resolve_font(&font(MONO));
    let cw = window.text_system().advance(fid, px(FONT_SIZE), 'm').map(|s| f32::from(s.width)).unwrap_or(7.8);
    let lh = LINE_H * crate::ui::kit::zoom();
    let x = (f32::from(pos.x) - f32::from(b.origin.x)).max(0.); let y = (f32::from(pos.y) - f32::from(b.origin.y)).max(0.);
    Some(((y / lh) as u16, (x / cw) as u16))
}
/// The selected text, line by line.
pub fn selected_text(p: &vt100::Parser, sel: ((u16, u16), (u16, u16))) -> String {
    let (a, b) = if sel.0 <= sel.1 { sel } else { (sel.1, sel.0) };
    p.screen().contents_between(a.0, a.1, b.0, b.1 + 1)
}
/// Mouse and keyboard on a terminal surface: wheel scrolls back, drag selects (copied when copy-on-select is on),
/// ⌘C copies, ⌘V pastes. `parser_of` finds the grid, `write` sends bytes to the process.
pub fn mouse_and_paste<E: gpui_kit::InteractiveElement + gpui_kit::StatefulInteractiveElement>(el: E, key: String, cx: &mut Context<Workspace>) -> E {
    let (k1, k2, k3, k4) = (key.clone(), key.clone(), key.clone(), key.clone());
    el.on_scroll_wheel(cx.listener(move |w, e: &gpui_kit::ScrollWheelEvent, window, cx| {
            let lines = match e.delta { gpui_kit::ScrollDelta::Lines(p) => p.y * 3., gpui_kit::ScrollDelta::Pixels(p) => f32::from(p.y) / (LINE_H * crate::ui::kit::zoom()) };
            let whole = w.term_surface(&k1).map(|s| scroll_steps(&mut s.scroll_acc, lines)).unwrap_or(lines as i64);
            if whole != 0 {
                // a program that asked for the mouse (Claude Code's full-screen view) scrolls itself, like in iTerm
                let at = w.term_surface(&k1).and_then(|s| cell_at(s, e.position, window)).unwrap_or((0, 0));
                let to_app = w.term_parser(&k1).and_then(|p| wheel_bytes(p.screen(), whole, at));
                match to_app { Some(b) => w.term_send(&k1, &b), None => if let Some(p) = w.term_parser(&k1) { let cur = p.screen().scrollback() as i64; p.set_scrollback((cur + whole).max(0) as usize); } }
            }
            cx.notify(); }))
        .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(move |w, e: &gpui_kit::MouseDownEvent, window, cx| { let at = w.term_surface(&k2).and_then(|s| cell_at(s, e.position, window)); if let (Some(s), Some(c)) = (w.term_surface(&k2), at) { s.sel = Some((c, c)); s.selecting = true; } cx.notify(); }))
        .on_mouse_move(cx.listener(move |w, e: &gpui_kit::MouseMoveEvent, window, cx| { if e.pressed_button != Some(gpui_kit::MouseButton::Left) { return } let at = w.term_surface(&k3).filter(|s| s.selecting).and_then(|s| cell_at(s, e.position, window)); if let (Some(s), Some(c)) = (w.term_surface(&k3), at) { if let Some(sel) = s.sel.as_mut() { sel.1 = c; } cx.notify(); } }))
        .on_mouse_up(gpui_kit::MouseButton::Left, cx.listener(move |w, _, _, cx| {
            let copy = w.saved.settings.copy_on_select;
            let text = { let Some(s) = w.term_surface(&k4) else { return }; s.selecting = false; match s.sel { Some((a, b)) if a != b => Some((a, b)), _ => { s.sel = None; None } } };
            if let (Some(sel), true) = (text, copy) { if let Some(p) = w.term_parser(&k4) { let t = selected_text(p, sel); if !t.trim().is_empty() { cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(t)); w.flash("Copied", cx); } } }
            cx.notify(); }))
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
    gpui_kit::canvas(move |b, _, _| { bounds.set(Some(b)); }, |_, _, _, _| {}).absolute().inset_0()
}

impl Workspace {
    /// The real CLI behind a CLI-engine session: its own dialogs, menus and start screens, with the keyboard.
    pub fn cli_drawer(&mut self, t: &Theme, s: &Session, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let sid = s.id.clone();
        if !self.cli_surfaces.contains_key(&sid) {
            let surf = TermSurface::new(cx);
            window.focus(&surf.focus, cx);
            self.cli_surfaces.insert(sid.clone(), surf);
            let _ = self.engines.keys(&sid, "\x0c"); // the CLI redraws its screen
        }
        let surf = self.cli_surfaces.get_mut(&sid).unwrap();
        if let Some((r, c)) = fit(surf, window) { self.engines.resize(&sid, c, r); if let Some(p) = self.chat.screens.get_mut(&sid) { p.set_size(r, c); } }
        let surf = &self.cli_surfaces[&sid];
        let why = if s.cli_term.as_deref() == Some("auto") { Some(s.cli_why.clone().unwrap_or_default()) } else { None };
        let src = self.chat.screens.get(&sid);
        let csel = self.cli_surfaces.get(&sid).and_then(|x| x.sel);
        let body = match src { Some(p) => grid(t, p, true, csel), None => div().text_color(t.fa).child("Starting the CLI…").into_any_element() };
        let (s1, s2, s3) = (sid.clone(), sid.clone(), sid.clone());
        let focus = surf.focus.clone(); let bounds = surf.bounds.clone();
        div().absolute().occlude().inset_0().bg(t.island).flex().flex_col()
            .child(div().flex().items_center().gap(px(8.)).px(px(10.)).py(px(6.)).text_size(px(12.5)).text_color(t.mu)
                .child(chip(t).id("cli-back").child("← Back to chat").on_click(cx.listener(move |w, _, _, cx| { w.close_cli(&s1, cx); })))
                .child(icon("term", 13., t.mu)).child(div().font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(t.tx).child("Claude CLI"))
                .child(div().text_color(t.fa).overflow_hidden().whitespace_nowrap().text_ellipsis().child(match why { Some(w) => format!("{} — answer here; this closes by itself when Claude goes on", if w.is_empty() { "It is asking something the chat cannot show".to_string() } else { w }), None => "the real CLI behind this chat".into() }))
                .child(div().flex_1())
                .child(iconbtn(t).id("cli-x").hover(|s| s.bg(t.hover)).child(icon("x", 14., t.mu)).on_click(cx.listener(move |w, _, _, cx| { w.close_cli(&s2, cx); }))))
            .child(mouse_and_paste(div().id(SharedString::from(format!("cliterm-{sid}"))), format!("cli:{sid}"), cx).track_focus(&focus).flex_1().min_h_0().px(px(8.)).pt(px(2.)).pb(px(6.)).relative().overflow_hidden()
                .on_key_down(cx.listener(move |w, e: &gpui_kit::KeyDownEvent, _, cx| { if let Some(b) = w.term_key(&format!("cli:{s3}"), &e.keystroke, cx) { let _ = w.engines.keys(&s3, &b); cx.stop_propagation(); } }))
                .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(move |_, _, window, cx| { window.focus(&focus, cx); }))
                .child(measure(bounds)).child(body))
            .into_any_element()
    }
    pub fn term_surface(&mut self, key: &str) -> Option<&mut TermSurface> {
        match key.strip_prefix("cli:") { Some(sid) => self.cli_surfaces.get_mut(sid), None => self.terms.iter_mut().find(|t| t.id == key).map(|t| &mut t.surf) }
    }
    /// Bytes to the program in a terminal surface.
    pub fn term_send(&mut self, key: &str, b: &str) {
        match key.strip_prefix("cli:") {
            Some(sid) => { let _ = self.engines.keys(sid, b); }
            None => if let Some(p) = self.terms.iter_mut().find(|t| t.id == key).and_then(|x| x.pty.as_mut()) { let _ = p.writer.write_all(b.as_bytes()); let _ = p.writer.flush(); }
        }
    }
    pub fn term_parser(&mut self, key: &str) -> Option<&mut vt100::Parser> {
        match key.strip_prefix("cli:") { Some(sid) => self.chat.screens.get_mut(sid), None => self.terms.iter_mut().find(|t| t.id == key).map(|t| &mut t.surf.parser) }
    }
    /// Bytes for a key in a terminal; ⌘C copies the selection, ⌘V pastes (bracketed when the program asked).
    pub fn term_key(&mut self, key: &str, k: &Keystroke, cx: &mut Context<Self>) -> Option<String> {
        if k.modifiers.platform && k.key == "c" { let sel = self.term_surface(key).and_then(|s| s.sel); if let (Some(sel), Some(p)) = (sel, self.term_parser(key)) { let t = selected_text(p, sel); cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(t)); } return None }
        if k.modifiers.platform && k.key == "v" { let t = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default(); if t.is_empty() { return None } let br = self.term_parser(key).is_some_and(|p| p.screen().bracketed_paste()); return Some(if br { format!("\x1b[200~{t}\x1b[201~") } else { t }) }
        let b = key_bytes(k)?;
        if let Some(s) = self.term_surface(key) { s.sel = None; }
        if let Some(p) = self.term_parser(key) { p.set_scrollback(0); }
        Some(b)
    }
    pub fn close_cli(&mut self, sid: &str, cx: &mut Context<Self>) {
        self.cli_surfaces.remove(sid); self.show_cli_term(sid, false, cx);
        if let Some(u) = self.panes_ui.get(sid) { let f = u.input.clone(); self.focus_later = Some(f); }
        cx.notify();
    }
}
#[allow(dead_code)] fn _u(_: SharedString) {}

#[cfg(test)]
mod tests {
    use super::wheel_bytes;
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
        assert_eq!(super::selected_text(&p, ((0, 0), (1, 5))), "third\nfourth");
        assert_eq!(super::selected_text(&p, ((1, 5), (0, 0))), "third\nfourth", "dragging upwards selects the same");
        p.set_scrollback(2);
        let t = super::selected_text(&p, ((0, 0), (0, 10)));
        assert!(t.starts_with("first line"), "scrolled back: {t:?}");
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
