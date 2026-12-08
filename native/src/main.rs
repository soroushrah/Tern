mod assets;
mod core;
mod theme;
mod ui;

use gpui_kit::{point, px, size, App, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions};
use std::borrow::Cow;

fn main() {
    let open = std::env::args().nth(1).filter(|a| !a.starts_with('-'));
    gpui_kit::application().with_assets(assets::Assets).run(move |cx: &mut App| {
        gpui_kit::init(cx);
        gpui_component::init(cx);
        ui::shell::bind_keys(cx);
        let _ = cx.text_system().add_fonts(assets::FONTS.iter().map(|b| Cow::Borrowed(*b)).collect());
        let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions { title: Some("Tern".into()), appears_transparent: true, traffic_light_position: Some(point(px(16.), px(16.))) }),
            window_min_size: Some(size(px(800.), px(500.))),
            ..Default::default()
        };
        let task = gpui_kit::open_window(opts, cx, move |window, cx| {
            let ws = cx.new(|cx| ui::shell::Workspace::new(open, cx));
            cx.new(|cx| gpui_component::Root::new(ws, window, cx))
        });
        task.detach();
        cx.activate(true);
    });
}
