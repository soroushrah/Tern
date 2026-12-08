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
pub struct TermSurface { pub parser: vt100::Parser, pub focus: FocusHandle, pub bounds: Rc<Cell<Option<Bounds<Pixels>>>>, pub size: (u16, u16) }
impl TermSurface {
    pub fn new(cx: &mut gpui_kit::App) -> Self { TermSurface { parser: vt100::Parser::new(30, 100, 5000), focus: cx.focus_handle(), bounds: Rc::new(Cell::new(None)), size: (30, 100) } }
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
pub fn grid(t: &Theme, p: &vt100::Parser, show_cursor: bool) -> AnyElement {
    let sc = p.screen(); let (rows, cols) = sc.size(); let (cr, cc) = sc.cursor_position();
    let mono = font(MONO); let mut bold = font(MONO); bold.weight = gpui_kit::FontWeight::BOLD;
    let lines = (0..rows).map(|r| {
        let mut text = String::new(); let mut runs: Vec<TextRun> = vec![];
        for c in 0..cols {
            let cell = sc.cell(r, c);
            let (s, mut fg, mut bg, b) = match cell { Some(x) => { if x.is_wide_continuation() { continue } let s = x.contents(); (if s.is_empty() { " ".to_string() } else { s.to_string() }, ansi(t, x.fgcolor(), true).unwrap_or(t.tx), ansi(t, x.bgcolor(), false), x.bold()) } None => (" ".into(), t.tx, None, false) };
            if cell.is_some_and(|x| x.inverse()) { let f2 = bg.unwrap_or(t.island); bg = Some(fg); fg = f2; }
            if show_cursor && r == cr && c == cc && !sc.hide_cursor() { bg = Some(t.clay); fg = t.on_clay; }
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
        let body = match src { Some(p) => grid(t, p, true), None => div().text_color(t.fa).child("Starting the CLI…").into_any_element() };
        let (s1, s2, s3) = (sid.clone(), sid.clone(), sid.clone());
        let focus = surf.focus.clone(); let bounds = surf.bounds.clone();
        div().absolute().inset_0().bg(t.island).flex().flex_col()
            .child(div().flex().items_center().gap(px(8.)).px(px(10.)).py(px(6.)).text_size(px(12.5)).text_color(t.mu)
                .child(chip(t).id("cli-back").child("← Back to chat").on_click(cx.listener(move |w, _, _, cx| { w.close_cli(&s1, cx); })))
                .child(icon("term", 13., t.mu)).child(div().font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(t.tx).child("Claude CLI"))
                .child(div().text_color(t.fa).overflow_hidden().whitespace_nowrap().text_ellipsis().child(match why { Some(w) => format!("{} — answer here; this closes by itself when Claude goes on", if w.is_empty() { "It is asking something the chat cannot show".to_string() } else { w }), None => "the real CLI behind this chat".into() }))
                .child(div().flex_1())
                .child(iconbtn(t).id("cli-x").hover(|s| s.bg(t.hover)).child(icon("x", 14., t.mu)).on_click(cx.listener(move |w, _, _, cx| { w.close_cli(&s2, cx); }))))
            .child(div().id(SharedString::from(format!("cliterm-{sid}"))).track_focus(&focus).flex_1().min_h_0().px(px(8.)).pt(px(2.)).pb(px(6.)).relative().overflow_hidden()
                .on_key_down(cx.listener(move |w, e: &gpui_kit::KeyDownEvent, _, cx| { if let Some(b) = key_bytes(&e.keystroke) { let _ = w.engines.keys(&s3, &b); cx.stop_propagation(); } }))
                .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(move |_, _, window, cx| { window.focus(&focus, cx); }))
                .child(measure(bounds)).child(body))
            .into_any_element()
    }
    pub fn close_cli(&mut self, sid: &str, cx: &mut Context<Self>) {
        self.cli_surfaces.remove(sid); self.show_cli_term(sid, false, cx);
        if let Some(u) = self.panes_ui.get(sid) { let f = u.input.clone(); self.focus_later = Some(f); }
        cx.notify();
    }
}
#[allow(dead_code)] fn _u(_: SharedString) {}
