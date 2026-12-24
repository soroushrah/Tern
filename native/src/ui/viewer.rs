//! Tabs for files that are not text: pictures drawn by Tern; everything else (audio, video, archives, fonts,
//! documents, programs) on a card with what a Mac user expects: Quick Look, Open with Default App, Reveal in Finder.
use crate::core::filetypes::{self, Kind};
use crate::theme::Theme;
use crate::ui::editor::View;
use crate::ui::kit::*;
use crate::ui::shell::Workspace;
use gpui_kit::prelude::*;
use gpui_kit::{div, px, rgb, AnyElement, Context, FontWeight, Hsla, ObjectFit, StyledImage};

/// The one Quick Look window (its file and process): closed by the next Space, never left behind.
static QUICK_LOOK: std::sync::Mutex<Option<(String, std::process::Child)>> = std::sync::Mutex::new(None);
/// Commands the card's buttons would run, in tests (no window may open on the Mac running them).
pub static RAN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
fn run(args: &[&str]) -> Option<std::process::Child> {
    if std::env::var("TERN_NO_ENGINE").is_ok() { RAN.lock().unwrap().push(args.join(" ")); return None }
    std::process::Command::new(args[0]).args(&args[1..]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().ok()
}
/// A file's size and change time (a view is read again only when they change).
pub fn stamp(path: &str) -> Option<(u64, u128)> { let m = std::fs::metadata(path).ok()?; Some((m.len(), m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos())) }
fn head(path: &str) -> Option<Vec<u8>> { use std::io::Read; let mut b = vec![0u8; 8192]; let n = std::fs::File::open(path).ok()?.read(&mut b).ok()?; b.truncate(n); Some(b) }
/// Close Quick Look (Tern quits).
pub fn close_quick_look() { if let Some((_, mut c)) = QUICK_LOOK.lock().unwrap().take() { let _ = c.kill(); let _ = c.wait(); } }
/// Drop a picture from the drawing cache (it changed on disk, or its tab closed: its memory is given back).
pub fn forget_picture(path: &str, cx: &mut gpui_kit::App) {
    cx.remove_asset::<gpui_kit::ImgResourceLoader>(&gpui_kit::Resource::Path(std::sync::Arc::from(std::path::Path::new(path))));
}

impl Workspace {
    /// A local file that is not text gets a view (true); text files go to the editor (false).
    pub fn open_view(&mut self, path: &str) -> bool {
        if crate::core::remote::is_remote(path) { return false }
        let kind = filetypes::kind_of_file(path);
        if kind.is_text() { return false }
        let size = std::fs::metadata(path).ok().filter(|m| m.is_file()).map(|m| m.len());
        // a known non-text name whose content is text after all (a .dat of numbers): offered as text too (its first 8 KB)
        let text_ok = size.is_some() && head(path).is_some_and(|b| !filetypes::looks_binary(&b));
        self.editors.views.insert(path.to_string(), View { kind, size, text_ok, why: None, stamp: stamp(path), big: false });
        true
    }
    /// Quick Look, as Space does in Finder: a second Space (or Quick Look of the same file) closes it.
    pub fn quick_look(&mut self, path: &str, cx: &mut Context<Self>) {
        if crate::core::remote::is_remote(path) { self.flash("Quick Look needs the file here: download it first", cx); return }
        let mut g = QUICK_LOOK.lock().unwrap();
        if let Some((p, mut child)) = g.take() {
            let open = matches!(child.try_wait(), Ok(None));
            let _ = child.kill(); let _ = child.wait();
            if open && p == path { return }
        }
        if let Some(child) = run(&["qlmanage", "-p", path]) { *g = Some((path.to_string(), child)); }
    }
    /// Open with Default App (`open`, off the window's thread: Launch Services may take a moment).
    pub fn open_default_app(&mut self, path: &str, cx: &mut Context<Self>) {
        if !std::path::Path::new(path).exists() { self.flash("The file is not there any more", cx); return }
        let p = path.to_string();
        cx.spawn(async move |w, cx| {
            let ok = cx.background_executor().spawn(async move { run(&["open", &p]).map(|mut c| c.wait().is_ok_and(|s| s.success())).unwrap_or(false) }).await;
            if !ok { let _ = w.update(cx, |w, cx| w.flash("No app opens this kind of file", cx)); }
        }).detach();
    }
    pub fn reveal_in_finder(&mut self, path: &str) { if let Some(mut c) = run(&["open", "-R", path]) { std::thread::spawn(move || { let _ = c.wait(); }); } }
    /// "Open as Text Anyway" for a file of another machine: asked for as text (the editor says why if it is not).
    pub fn remote_open_text(&mut self, path: &str, cx: &mut Context<Self>) {
        // the card stays until the text is there (ui/remote.rs: File); if it is not text, it stays with the reason
        if self.remote.opening.insert(path.to_string()) { crate::core::remote::read_async(path); }
        self.flash("Asking the other machine for its text…", cx);
        cx.notify();
    }
    /// A view's file changed or went away on disk: its kind, size and picture are read again (only when its size or
    /// change time differ). Files of another machine are not looked for on this Mac.
    pub fn view_changed(&mut self, path: &str, cx: &mut Context<Self>) {
        if self.editors.big.contains_key(path) { self.big_look(path, cx); return }
        if crate::core::remote::is_remote(path) { return }
        let Some(v) = self.editors.views.get(path) else { return };
        let now = stamp(path);
        if now.is_some() && now == v.stamp { return }
        forget_picture(path, cx);
        if now.is_some() { self.editors.gone.remove(path); let why = v.why.clone(); if why.is_some() { if let Some(x) = self.editors.views.get_mut(path) { x.stamp = now; x.size = now.map(|s| s.0); } } else { self.open_view(path); } } else { self.editors.gone.insert(path.to_string()); }
    }
    /// "Open as Text Anyway": the editor, for a file whose content is text.
    pub fn open_as_text(&mut self, path: &str, window: &mut gpui_kit::Window, cx: &mut Context<Self>) {
        self.editors.views.remove(path);
        if let Err(e) = self.editors.open(path, window, cx, |w: &mut Workspace, p: &str, cx| { if w.saved.settings.auto_save { w.schedule_save(p.to_string(), cx); } w.lsp_changed(p, cx); w.redraw(crate::ui::parts::CENTER, cx); }) {
            if e == crate::core::bigfile::HUGE { self.big_open(path, None, cx); self.big_focus(path, window, cx); } else { self.flash(&e, cx); self.open_view(path); }
        }
        cx.notify();
    }
    pub fn file_view(&self, t: &Theme, path: &str, v: &View, cx: &mut Context<Self>) -> AnyElement {
        if v.big { return self.big_view(t, path, cx) }
        let name = path.rsplit('/').next().unwrap_or(path).to_string();
        let remote = crate::core::remote::is_remote(path);
        let col: Hsla = rgb(v.kind.colour()).into();
        let label = filetypes::of(path).map(|x| x.0).unwrap_or("BIN".into());
        let about = format!("{}{}", v.why.clone().unwrap_or(v.kind.word().to_string()), v.size.map(|n| format!(" · {}", filetypes::size_words(n))).unwrap_or_default());
        let (p1, p2, p3, p4, p5) = (path.to_string(), path.to_string(), path.to_string(), path.to_string(), path.to_string());
        let buttons = div().flex().flex_wrap().justify_center().gap(px(8.))
            .when(!remote, |d| d.child(primary(t).id("fv-ql").relative().child(probe("fv-ql")).child("Quick Look").on_click(cx.listener(move |w, _, _, cx| w.quick_look(&p1, cx))))
                .child(ghost(t).id("fv-open").relative().child(probe("fv-open")).child("Open with Default App").on_click(cx.listener(move |w, _, _, cx| w.open_default_app(&p2, cx))))
                .child(ghost(t).id("fv-reveal").relative().child(probe("fv-reveal")).child("Reveal in Finder").on_click(cx.listener(move |w, _, _, _| w.reveal_in_finder(&p3)))))
            // (0.9.1) as a browser: to the downloads folder of Settings → Files (never over a file there), or asked where
            .when(remote && crate::ui::opener::can_bring(path), |d| { let p7 = path.to_string(); d.child(primary(t).id("fv-download").relative().child(probe("fv-download")).child("Download Here").on_click(cx.listener(move |w, _, _, cx| w.download_here(vec![p4.clone()], cx))))
                .child(ghost(t).id("fv-downloadto").relative().child(probe("fv-downloadto")).child("Download to…").on_click(cx.listener(move |w, _, _, cx| w.download_to(vec![p7.clone()], cx)))) })
            .when(remote, |d| { let p6 = path.to_string(); d.child(ghost(t).id("fv-rtext").relative().child(probe("fv-rtext")).child("Open as Text Anyway").on_click(cx.listener(move |w, _, _, cx| w.remote_open_text(&p6, cx)))) })
            .when(v.text_ok, |d| d.child(ghost(t).id("fv-text").relative().child(probe("fv-text")).child("Open as Text Anyway").on_click(cx.listener(move |w, _, window, cx| w.open_as_text(&p5, window, cx)))));
        let head = div().flex().flex_col().items_center().gap(px(6.))
            .child(div().h(px(34.)).px(px(10.)).rounded(px(8.)).bg(col.opacity(0.15)).text_color(col).text_size(px(15.)).font_weight(FontWeight::BOLD).flex().items_center().child(label))
            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(name))
            .child(div().text_size(px(12.5)).text_color(t.mu).child(if remote { format!("{about} · on the other machine") } else { about }));
        // a picture Tern draws: shown, with the same buttons under it
        if v.kind == Kind::Image && !remote && filetypes::tern_draws(path) && v.size.is_some_and(|n| n <= filetypes::DRAW_MAX) {
            let fa = t.fa;
            return div().id("fv-image").relative().child(probe("fv-image")).flex_1().min_h_0().flex().flex_col().gap(px(10.)).p(px(16.))
                .child(div().flex_1().min_h_0().flex().items_center().justify_center().rounded(px(8.)).bg(t.island2)
                    .child(gpui_kit::img(std::path::PathBuf::from(path)).size_full().object_fit(ObjectFit::Contain)
                        .with_fallback(move || div().id("fv-nodraw").relative().child(probe("fv-nodraw")).text_size(px(13.)).text_color(fa).child("Tern cannot draw this picture (damaged, or a format it does not read): Quick Look or its app can.").into_any_element())))
                .child(div().flex().flex_wrap().items_center().justify_center().gap(px(12.)).child(div().text_size(px(12.5)).text_color(t.mu).child(head)).child(buttons))
                .into_any_element()
        }
        div().id("fv-card").relative().child(probe("fv-card")).flex_1().min_h_0().flex().flex_col().items_center().justify_center().gap(px(16.)).p(px(24.))
            .child(head)
            .child(div().max_w(px(420.)).text_center().text_size(px(12.5)).text_color(t.fa).child(match v.kind {
                Kind::Audio | Kind::Video => "Tern does not play media: Quick Look plays it here, or open it in its app.",
                Kind::Archive => "An archive: Quick Look lists what is inside; Open with Default App unpacks it.",
                _ if remote => "This file is on the other machine and is not text by its name: download it to look at it here, or open it as text if it is.",
                _ if v.why.is_some() => "Its name says text, but the editor cannot open it: Quick Look or another app can.",
                _ => "This file is not text, so the editor does not open it.",
            }))
            .child(buttons)
            .into_any_element()
    }
}
