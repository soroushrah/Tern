//! Tern's colours, copied from src/styles.css (:root and :root[data-theme="light"]), so the native app looks the same.
use gpui_kit::{rgb, rgba, Hsla};

#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub bg: Hsla, pub island: Hsla, pub island2: Hsla, pub bd: Hsla, pub bd2: Hsla,
    pub tx: Hsla, pub mu: Hsla, pub fa: Hsla, pub blue: Hsla, pub clay: Hsla, pub green: Hsla, pub red: Hsla, pub amber: Hsla,
    pub hover: Hsla, pub sel: Hsla, pub sel_soft: Hsla, pub amber_soft: Hsla,
    pub bubble: Hsla, pub tree_tx: Hsla, pub ai_tx: Hsla, pub modal: Hsla, pub on_clay: Hsla, pub scrim: Hsla, pub chip: Hsla,
    pub add_bg: Hsla, pub del_bg: Hsla, pub add_text: Hsla, pub term_black: Hsla,
    pub syn_kw: Hsla, pub syn_str: Hsla, pub syn_num: Hsla, pub syn_fn: Hsla, pub syn_type: Hsla, pub syn_prop: Hsla, pub syn_cmt: Hsla, pub syn_tag: Hsla, pub syn_meta: Hsla, pub syn_op: Hsla,
}

fn h(x: u32) -> Hsla { rgb(x).into() }
/// rgba(r,g,b,a) from CSS
fn a(r: u8, g: u8, b: u8, al: f32) -> Hsla { rgba(((r as u32) << 24) | ((g as u32) << 16) | ((b as u32) << 8) | ((al * 255.0).round() as u32)).into() }

impl Theme {
    pub fn dark() -> Self {
        Theme { dark: true,
            bg: h(0x0c0e12), island: h(0x14171c), island2: h(0x1a1e25), bd: a(255, 255, 255, 0.06), bd2: a(255, 255, 255, 0.1),
            tx: h(0xeceef3), mu: h(0xaab2c2), fa: h(0x98a1b3), blue: h(0x7aa2ff), clay: h(0xe08a63), green: h(0x8fd19e), red: h(0xff8a98), amber: h(0xf2b66d),
            hover: a(255, 255, 255, 0.045), sel: a(122, 162, 255, 0.28), sel_soft: a(122, 162, 255, 0.18), amber_soft: a(242, 182, 109, 0.25),
            bubble: h(0x232833), tree_tx: h(0xd0d5e0), ai_tx: h(0xe4e7ee), modal: h(0x171b21), on_clay: h(0x1a0f0a), scrim: a(6, 7, 10, 0.55), chip: a(255, 255, 255, 0.06),
            add_bg: a(143, 209, 158, 0.12), del_bg: a(255, 138, 152, 0.12), add_text: a(143, 209, 158, 0.3), term_black: h(0x14171c),
            syn_kw: h(0xb794f6), syn_str: h(0x8fd19e), syn_num: h(0xf2b66d), syn_fn: h(0x7aa2ff), syn_type: h(0x5fd3d0), syn_prop: h(0xf2b66d), syn_cmt: h(0x8f99ac), syn_tag: h(0xf08aa0), syn_meta: h(0xe08a63), syn_op: h(0x98a0b0),
        }
    }
    pub fn light() -> Self {
        Theme { dark: false,
            bg: h(0xe9ecf1), island: h(0xffffff), island2: h(0xeef0f5), bd: a(0, 0, 0, 0.08), bd2: a(0, 0, 0, 0.14),
            tx: h(0x1c1f26), mu: h(0x505a6c), fa: h(0x586274), blue: h(0x2f5fd0), clay: h(0xb8532b), green: h(0x23753f), red: h(0xc0283c), amber: h(0x8f5600),
            hover: a(0, 0, 0, 0.045), sel: a(47, 95, 208, 0.2), sel_soft: a(47, 95, 208, 0.12), amber_soft: a(180, 110, 0, 0.25),
            bubble: h(0xe3e8f3), tree_tx: h(0x313844), ai_tx: h(0x2b313c), modal: h(0xffffff), on_clay: h(0xffffff), scrim: a(20, 24, 32, 0.35), chip: a(0, 0, 0, 0.06),
            add_bg: a(35, 117, 63, 0.12), del_bg: a(192, 40, 60, 0.1), add_text: a(35, 117, 63, 0.28), term_black: h(0x1c1f26),
            syn_kw: h(0x7233d6), syn_str: h(0x23753f), syn_num: h(0xa15a00), syn_fn: h(0x2f5fd0), syn_type: h(0x0b6f6e), syn_prop: h(0x8f5600), syn_cmt: h(0x667085), syn_tag: h(0xb3274d), syn_meta: h(0xb8532b), syn_op: h(0x505a6c),
        }
    }
}

pub const SANS: &str = "Inter";
pub const MONO: &str = "JetBrains Mono";
