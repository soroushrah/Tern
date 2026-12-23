//! Tern's palette for the component library (inputs, editor, menus, scrollbars) and Tern's syntax colours
//! (src/lib/editor.ts ternTheme + ternHighlight), so the editor looks exactly like today's.
use crate::theme::{Theme, MONO, SANS};
use gpui_component::highlighter::HighlightTheme;
use gpui_component::{Theme as CTheme, ThemeMode};
use gpui_kit::{App, Hsla, Rgba};
use crate::ui::kit::px;
use std::sync::Arc;

fn hexa(c: Hsla) -> String { let r: Rgba = c.into(); format!("#{:02x}{:02x}{:02x}{:02x}", (r.r * 255.).round() as u8, (r.g * 255.).round() as u8, (r.b * 255.).round() as u8, (r.a * 255.).round() as u8) }

pub fn apply(t: &Theme, cx: &mut App) {
    let s = |c: Hsla| serde_json::json!({ "color": hexa(c) });
    let it = |c: Hsla| serde_json::json!({ "color": hexa(c), "font_style": "italic" });
    let bold = |c: Hsla| serde_json::json!({ "color": hexa(c), "font_weight": 600 });
    let hl = serde_json::json!({
        "name": if t.dark { "Tern Dark" } else { "Tern Light" }, "appearance": if t.dark { "dark" } else { "light" },
        "style": {
            "editor.background": hexa(t.island), "editor.foreground": hexa(t.tx), "editor.active_line.background": hexa(t.hover),
            "editor.line_number": hexa(t.fa), "editor.active_line_number": hexa(t.tx), "editor.gutter.background": hexa(t.island),
            "syntax": {
                "keyword": s(t.syn_kw), "string": s(t.syn_str), "string.special": s(t.syn_str), "string.regex": s(t.syn_str), "string.escape": s(t.syn_str),
                "number": s(t.syn_num), "boolean": s(t.syn_num), "constant": s(t.syn_num),
                "function": s(t.syn_fn), "constructor": s(t.syn_type), "type": s(t.syn_type), "enum": s(t.syn_type),
                "property": s(t.syn_prop), "attribute": s(t.syn_prop), "variable": s(t.tx), "variable.special": s(t.syn_kw),
                "comment": it(t.syn_cmt), "comment.doc": it(t.syn_cmt), "tag": s(t.syn_tag), "tag.doctype": s(t.syn_tag),
                "preproc": s(t.syn_meta), "embedded": s(t.syn_meta), "operator": s(t.syn_op), "punctuation": s(t.syn_op),
                "punctuation.bracket": s(t.syn_op), "punctuation.delimiter": s(t.syn_op), "punctuation.special": s(t.syn_op),
                "title": bold(t.syn_fn), "link_text": s(t.syn_fn), "link_uri": s(t.syn_fn), "label": s(t.syn_meta)
            }
        }
    });
    let highlight: Option<HighlightTheme> = serde_json::from_value(hl).ok();
    CTheme::change(if t.dark { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
    let th = CTheme::global_mut(cx);
    if let Some(h) = highlight { th.highlight_theme = Arc::new(h); }
    th.font_family = SANS.into(); th.font_size = px(14.); th.mono_font_family = MONO.into(); th.mono_font_size = px(14.);
    let c = &mut th.colors;
    c.background = t.island; c.foreground = t.tx; c.border = t.bd; c.input = t.bd2; c.ring = t.clay; c.caret = t.blue; c.selection = t.sel;
    c.muted = t.chip; c.muted_foreground = t.mu; c.popover = t.island2; c.popover_foreground = t.tx; c.accent = t.hover; c.accent_foreground = t.tx;
    c.primary = t.clay; c.primary_foreground = t.on_clay; c.primary_hover = t.clay; c.primary_active = t.clay;
    c.list_hover = t.hover; c.list_active = t.sel; c.list_active_border = t.sel;
    c.scrollbar = gpui_kit::transparent_black(); c.scrollbar_thumb = t.bd2; c.scrollbar_thumb_hover = t.fa;
    // tables in a reply or a Markdown preview
    c.table = t.island; c.table_even = t.island; c.table_head = t.chip; c.table_head_foreground = t.mu; c.table_hover = t.hover; c.table_row_border = t.bd;
    c.link = t.blue; c.link_hover = t.blue; c.link_active = t.blue; c.red = t.red; c.green = t.green; c.blue = t.blue; c.yellow = t.amber; c.danger = t.red; c.warning = t.amber; c.success = t.green; c.info = t.blue;
    // texts (replies, previews) and scrollbars draw with a copy of the colours, taken in `change` above: made again
    CTheme::sync_base(cx);
}
