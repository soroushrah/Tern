//! Tern's own icons (the same drawings as src/components/ui.tsx) and fonts, plus the component library's assets.
use gpui_kit::{AssetSource, Result, SharedString};
use std::borrow::Cow;

macro_rules! icons { ($($n:literal),*) => { &[$(($n, include_bytes!(concat!("../assets/icons/", $n, ".svg")) as &[u8])),*] } }
const ICONS: &[(&str, &[u8])] = icons!("star", "starfill", "branch", "files", "globe", "database", "table", "box", "web", "back", "fwd", "reload", "ext", "chat", "check", "chev", "chevd", "diff", "dockbottom", "dockside", "expand", "folder", "gear", "help", "list", "lock", "eye", "moon", "pencil", "play", "plus", "search", "shrink", "spark", "stop", "term", "up", "x", "spin", "dot", "sp1", "sp2c", "sp2r", "sp3", "sp4",
    // (0.9.1) debugging: the rail button, breakpoints (plain, conditional, logpoint, off), the stopped line, steps
    "dbg-bug", "dbg-bp", "dbg-bpcond", "dbg-bplog", "dbg-bpoff", "dbg-at", "dbg-over", "dbg-into", "dbg-out", "dbg-pause",
    // (0.9.1) the ▶ of a test or program in the gutter, and after it ran: passed, failed
    "run", "run-ok", "run-fail");

pub const FONTS: &[&[u8]] = &[include_bytes!("../assets/fonts/Inter-Regular.ttf"), include_bytes!("../assets/fonts/Inter-Medium.ttf"), include_bytes!("../assets/fonts/Inter-SemiBold.ttf"), include_bytes!("../assets/fonts/Inter-Bold.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"), include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf")];

pub struct Assets;
impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(n) = path.strip_prefix("tern/").and_then(|p| p.strip_suffix(".svg")) {
            return Ok(ICONS.iter().find(|(k, _)| *k == n).map(|(_, b)| Cow::Borrowed(*b)));
        }
        gpui_kit::assets::Assets.load(path)
    }
    fn list(&self, path: &str) -> Result<Vec<SharedString>> { gpui_kit::assets::Assets.list(path) }
}
