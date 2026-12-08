mod assets;
mod backend;
pub use backend::{claude_bin, extras};
#[path = "../../src-tauri/src/clieng.rs"] #[allow(dead_code)] mod clieng;
#[path = "../../src-tauri/src/tap.rs"] #[allow(dead_code)] mod tap;
#[path = "../../src-tauri/src/publish.rs"] #[allow(dead_code)] mod publish;
mod core;
mod theme;
mod ui;
#[cfg(test)] mod uitests;

use gpui_kit::{point, px, size, App, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions};
use std::borrow::Cow;

fn main() {
    // calls from Claude Code itself (hooks, status line, the publish_artifact MCP server): answer and exit, no window
    if std::env::args().any(|a| a == clieng::HOOK_FLAG) { clieng::hook_main(); return }
    if std::env::args().any(|a| a == clieng::STATUS_FLAG) { clieng::status_main(); return }
    if std::env::args().any(|a| a == publish::FLAG) { publish::mcp_main(); return }
    let open = std::env::args().nth(1).filter(|a| !a.starts_with('-'));
    // folders and files sent by macOS (`tern .`, Finder "Open With", drag onto the Dock icon)
    let (open_tx, open_rx) = futures::channel::mpsc::unbounded::<String>();
    *ui::shell::OPEN_RX.lock().unwrap() = Some(open_rx);
    let app = gpui_kit::application().with_assets(assets::Assets);
    app.on_open_urls(move |urls| { for u in urls { let _ = open_tx.unbounded_send(u); } });
    app.run(move |cx: &mut App| {
        gpui_kit::init(cx);
        gpui_component::init(cx);
        ui::chat::bind_keys(cx); ui::overlays::bind_keys(cx); ui::choice::bind_keys(cx); ui::actions::bind(cx, &core::keymap::load().0);
        let _ = cx.text_system().add_fonts(assets::FONTS.iter().map(|b| Cow::Borrowed(*b)).collect());
        let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions { title: Some("Tern".into()), appears_transparent: true, traffic_light_position: Some(point(px(18.), px(10.))) }),
            window_min_size: Some(size(px(800.), px(500.))),
            ..Default::default()
        };
        let task = gpui_kit::open_window(opts, cx, move |window, cx| {
            let ws = cx.new(|cx| ui::shell::Workspace::new(open, window, cx));
            cx.new(|cx| gpui_component::Root::new(ws, window, cx))
        });
        task.detach();
        cx.activate(true);
    });
}
