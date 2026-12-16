//! Screen tour (0.10.0, developer only): the real Workspace drawn by Metal in an off-screen window and saved as PNG
//! pictures, for UX reviews (a newcomer looks at the real screens, not at the code). Built only with the `tour`
//! feature, never in a release:
//!   cargo run --features tour -- --ui-tour /some/dir
//! It runs with a made-up HOME, state and Keychain (TERN_NO_ENGINE keeps secrets in memory): never this Mac's own.
use crate::ui::shell::Workspace;
use gpui_kit::{px, size, AnyWindowHandle, AppContext, Entity, VisualTestAppContext};
use serde_json::json;

pub struct Tour { pub cx: VisualTestAppContext, pub h: AnyWindowHandle, pub ws: Entity<Workspace>, pub dir: std::path::PathBuf, n: usize }

impl Tour {
    /// Draw the window as it is now and save it as `NN-name.png`.
    pub fn shot(&mut self, name: &str) {
        for _ in 0..3 { let _ = self.cx.update_window(self.h, |_, window, cx| window.refresh()); self.cx.run_until_parked(); }
        self.n += 1;
        match self.cx.capture_screenshot(self.h) {
            Ok(img) => { let p = self.dir.join(format!("{:02}-{name}.png", self.n)); if let Err(e) = img.save(&p) { eprintln!("tour: {name}: {e}") } else { println!("tour: {}", p.display()) } }
            Err(e) => eprintln!("tour: {name}: {e}"),
        }
    }
    pub fn ws<R>(&mut self, f: impl FnOnce(&mut Workspace, &mut gpui_kit::Window, &mut gpui_kit::Context<Workspace>) -> R) -> R {
        let ws = self.ws.clone();
        self.cx.update_window(self.h, |_, window, cx| ws.update(cx, |w, cx| f(w, window, cx))).unwrap()
    }
}

fn fixture(home: &std::path::Path) -> serde_json::Value {
    let proj = home.join("Projects/shop"); let _ = std::fs::create_dir_all(proj.join("src"));
    let _ = std::fs::write(proj.join("src/app.py"), "def main():\n    print('hello')\n");
    let _ = std::fs::write(proj.join("README.md"), "# Shop\n");
    json!({"projects": [{"id": "p", "name": "shop", "root": proj.to_string_lossy(), "color": "#7aa2ff", "tabs": [],
        "sessions": [{"id": "s", "title": "Session 1", "mode": "default", "msgs": [], "status": "done", "usage": {"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"thinking":0}, "cost": 0.0, "turns": 0}], "activeSession": "s", "split": "1", "panes": ["s"]}],
        "activeId": "p", "settings": {"theme": "dark", "fontSize": 14, "claudeMode": "default", "claudeEngine": "stream"},
        "layout": {"tree": 264, "claude": 600, "term": 240, "claudeDock": "side", "claudeH": 320, "claudeOpen": true}, "showTree": true})
}

pub fn run(dir: Option<&str>) {
    let dir = dir.map(std::path::PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("tern-tour"));
    let _ = std::fs::create_dir_all(&dir);
    // a made-up person: own HOME, own state, secrets in memory
    let home = std::env::temp_dir().join(format!("tern-tour-home-{}", std::process::id())); let _ = std::fs::remove_dir_all(&home); let _ = std::fs::create_dir_all(home.join(".tern/native"));
    let st = home.join(".tern/native/state.json");
    let fx = fixture(&home);
    if let Err(e) = serde_json::from_value::<crate::core::store::Saved>(fx.clone()) { panic!("tour state does not parse: {e}") }
    std::fs::write(&st, fx.to_string()).unwrap();
    unsafe { std::env::set_var("HOME", &home); std::env::set_var("TERN_NATIVE_STATE", &st); std::env::set_var("TERN_NO_ENGINE", "1");
        std::env::set_var("TERN_PASTEBOARD", "tern-tour"); std::env::set_var("TERN_TRASH_DIR", home.join(".Trash")); }
    let mut cx = VisualTestAppContext::with_asset_source(gpui_kit::platform::current_platform(false), std::sync::Arc::new(crate::assets::Assets));
    cx.update(|cx| { gpui_kit::init(cx); gpui_component::init(cx); crate::ui::shell::bind_keys(cx); crate::ui::chat::bind_keys(cx); crate::ui::overlays::bind_keys(cx); crate::ui::choice::bind_keys(cx); crate::ui::webpanel::bind_keys(cx); crate::ui::actions::bind(cx, &crate::core::keymap::load().0);
        let _ = cx.text_system().add_fonts(crate::assets::FONTS.iter().map(|b| std::borrow::Cow::Borrowed(*b)).collect()); });
    let mut ws: Option<Entity<Workspace>> = None;
    let h = cx.open_offscreen_window(size(px(1440.), px(900.)), |window, cx| { let w = cx.new(|cx| Workspace::new(None, window, cx)); ws = Some(w.clone()); cx.new(|cx| gpui_component::Root::new(w, window, cx)) }).unwrap();
    cx.run_until_parked();
    let mut t = Tour { cx, h: h.into(), ws: ws.unwrap(), dir, n: 0 };
    steps(&mut t);
    let _ = std::fs::remove_dir_all(&home);
}

fn steps(t: &mut Tour) {
    t.shot("start");
}
