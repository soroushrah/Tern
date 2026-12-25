//! "A new version is out": checked at launch and every few hours; a card in the corner offers it,
//! a chip in the status bar keeps offering it after "Later". Updating waits for Claude to finish.
#[allow(unused_imports)] use crate::ui::parts::{BARS, OVER};
use crate::core::update::{self, Latest};
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::kit::px;
use crate::ui::shell::Workspace;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, FontWeight, SharedString};
use std::path::PathBuf;
use std::time::Duration;

#[derive(Clone, Default, Debug, PartialEq)]
pub enum St {
    #[default] Idle,
    Checking,
    UpToDate,
    Available(Latest),
    /// waiting for every Claude session to finish its turn
    Waiting(Latest),
    Downloading(Latest),
    Installing(Latest),
    Failed(Option<Latest>, String),
}

#[derive(Default)]
pub struct Upd { pub st: St, /** how far the download is, as drawn (taken from its thread twice a second) */ pub got: Option<update::Progress>, pub card: bool, /** update as soon as found (asked from another Mac) */ pub auto: bool, /** the first-launch offer of the `tern` command is showing */ pub cli_card: bool }

gpui_kit::actions!(tern, [CheckUpdates, AboutTern, InstallCli, ToggleAwake, NewWindow, NewInstance, MinimizeWindow, ZoomWindow, HelpAsk, HelpNews]);

const EVERY: Duration = Duration::from_secs(4 * 3600);

impl Workspace {
    /// From startup: first check after a few seconds, then every 4 hours.
    pub fn start_update_checks(&mut self, cx: &mut Context<Self>) {
        if cfg!(test) { return } // UI tests drive the card themselves
        let testing = std::env::var("TERN_UPDATE_FEED").is_ok(); // a local feed (manual testing)
        if !testing && (std::env::var("TERN_NO_ENGINE").is_ok() || update::running_app().is_none()) { return } // `cargo run`
        // installed from the disk image, Tern has no `tern` command yet: offer it once
        self.upd.cli_card = offer_cli(self.saved.settings.cli_asked, std::path::Path::new(crate::core::cli::DEST).exists());
        cx.spawn(async move |w, cx| {
            cx.background_executor().timer(Duration::from_secs(if testing { 2 } else { 8 })).await;
            loop {
                if w.update(cx, |w, cx| w.check_updates(false, cx)).is_err() { return }
                cx.background_executor().timer(EVERY).await;
            }
        }).detach();
    }

    /// `by_user`: from Settings → say "up to date" / show errors. Automatic checks stay silent unless there is news.
    pub fn check_updates(&mut self, by_user: bool, cx: &mut Context<Self>) {
        if matches!(self.upd.st, St::Checking | St::Downloading(_) | St::Installing(_) | St::Waiting(_)) { return }
        let was = self.upd.st.clone();
        if by_user { self.upd.st = St::Checking; cx.notify(); }
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async { update::check() }).await;
            let _ = w.update(cx, |w, cx| w.update_checked(r, was, by_user, cx));
        }).detach();
    }
    /// The answer of a check; `was`: the state it was asked in. One that comes late, when an update already runs (or the
    /// person's own check does), changes nothing.
    pub(crate) fn update_checked(&mut self, r: Result<Option<Latest>, String>, was: St, by_user: bool, cx: &mut Context<Self>) {
        if matches!(self.upd.st, St::Downloading(_) | St::Installing(_) | St::Waiting(_)) || !by_user && matches!(self.upd.st, St::Checking) { return }
        match r {
            Ok(Some(l)) => {
                let new = !matches!(&was, St::Available(x) if x.version == l.version);
                if new || by_user { self.upd.card = true; }
                self.upd.st = St::Available(l);
                if std::env::var("TERN_AUTO_UPDATE").is_ok() || std::mem::take(&mut self.upd.auto) { self.update_now(cx); } // a test hook, or asked from another Mac
            }
            Ok(None) => { self.upd.st = if by_user { St::UpToDate } else { St::Idle }; if by_user { self.flash(&format!("Tern {} is the latest version", update::current()), cx); } }
            Err(e) => if by_user { self.upd.st = St::Failed(None, e); self.upd.card = true; },
        }
        cx.notify();
    }

    fn any_claude_busy(&self) -> usize {
        // also Claude working here for another Mac (remote access)
        self.claude_busy_here() + crate::core::remote::host_busy() as usize
    }
    fn claude_busy_here(&self) -> usize { self.saved.projects.iter().flat_map(|p| p.sessions.iter()).filter(|s| crate::ui::chat::logic::is_busy(s)).count() }

    /// "Restart & update": wait for Claude, download, check, swap after quitting, reopen.
    pub fn update_now(&mut self, cx: &mut Context<Self>) {
        let l = match &self.upd.st { St::Available(l) | St::Failed(Some(l), _) | St::Waiting(l) => l.clone(), _ => return };
        if self.any_claude_busy() > 0 {
            self.upd.st = St::Waiting(l); cx.notify();
            cx.spawn(async move |w, cx| loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let go = match w.read_with(cx, |w, _| (matches!(w.upd.st, St::Waiting(_)), w.any_claude_busy())) { Ok((true, 0)) => true, Ok((true, _)) => false, _ => return };
                if go { let _ = w.update(cx, |w, cx| { if let St::Waiting(l) = w.upd.st.clone() { w.upd.st = St::Available(l); w.update_now(cx); } }); return }
            }).detach();
            return;
        }
        let Some(app) = update::running_app() else { self.upd.st = St::Failed(Some(l), "Tern is not running from an installed app (a development build)".into()); cx.notify(); return };
        self.upd.st = St::Downloading(l.clone()); self.upd.got = None; self.upd.card = true; cx.notify();
        // the card and the chip show the progress while it downloads
        cx.spawn(async move |w, cx| loop {
            cx.background_executor().timer(Duration::from_millis(500)).await;
            match w.update(cx, |w, cx| { let on = matches!(w.upd.st, St::Downloading(_)); if on { w.upd.got = *update::PROGRESS.lock().unwrap(); w.redraw(OVER.and(BARS), cx); } on }) { Ok(true) => {} _ => return }
        }).detach();
        cx.spawn(async move |w, cx| {
            let l2 = l.clone(); let app2 = app.clone();
            let r: Result<PathBuf, String> = cx.background_executor().spawn(async move {
                let new = update::download(&l2)?;
                if !update::writable(&app2) { update::take_ownership(&app2)?; }
                if !update::writable(&app2) { return Err("Tern cannot replace itself in this folder".into()) }
                Ok(new)
            }).await;
            // (0.18.1) everything saved first, also on other machines: files that could not be make it wait for the person
            let unsaved = match &r { Ok(_) => match w.update(cx, |w, cx| { w.upd.st = St::Installing(l.clone()); cx.notify(); w.saves_answered(cx) }) { Ok(t) => t.await, Err(_) => return }, Err(_) => 0 };
            let _ = w.update(cx, |w, cx| match r {
                Ok(new) => {
                    // (typed while it waited)
                    w.flush_saves(cx);
                    let n = unsaved.max(w.editors.dirty_here(cx).len() + w.remote_unsaved(cx));
                    if n > 0 { w.upd.st = St::Failed(Some(l), format!("{n} file{} not saved, here or on another machine. Save or discard the changes, or quit Tern, then try again.", if n == 1 { " is" } else { "s are" })); cx.notify(); return }
                    if let Err(e) = update::swap_after_exit(&new, &app) { w.upd.st = St::Failed(Some(l), e); cx.notify(); return }
                    // everything to disk, then quit: the swap script waits for this process, replaces the app and opens it
                    w.save_now();
                    // sessions on another machine go on there (other devices may show them): only this Mac's end
                    for sid in w.saved.projects.iter().flat_map(|p| p.sessions.iter().map(|s| s.id.clone())).filter(|sid| !crate::core::remote::is_remote(&w.cwd_for(sid))).collect::<Vec<_>>() { w.kill(&sid); }
                    cx.quit();
                }
                Err(e) => { w.upd.st = St::Failed(Some(l), e); cx.notify(); }
            });
        }).detach();
    }

    /// Every file is saved, and the machines that have the others answered (one that is away says so within the link's
    /// 20 s). How many files are not saved then.
    pub fn saves_answered(&mut self, cx: &mut Context<Self>) -> gpui_kit::Task<usize> {
        self.flush_saves(cx);
        cx.spawn(async move |w, cx| {
            let mut n = 0;
            for _ in 0..300 {
                let Ok((left, waits)) = w.read_with(cx, |w, cx| (w.editors.dirty_here(cx).len() + w.remote_unsaved(cx), crate::core::remote::saves_on_their_way())) else { return 0 };
                n = left; if n == 0 || !waits { break }
                cx.background_executor().timer(Duration::from_millis(100)).await;
            }
            n
        })
    }
    /// The status bar's reminder (after "Later").
    pub fn update_chip(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let label = match &self.upd.st { St::Available(l) => format!("Update to {}", l.version), St::Waiting(_) => "Update waiting for Claude".into(), St::Downloading(_) => match self.upd.got { Some(update::Progress { got, total: Some(t), .. }) if t > 0 => format!("Downloading update {}%", got * 100 / t), _ => "Downloading update…".into() }, _ => return None };
        Some(div().id("st-update").relative().child(probe("st-update")).flex().items_center().gap(px(6.)).text_color(t.clay).hover(|s| s.text_color(t.tx)).child(icon("up", 12., t.clay)).child(label)
            .on_click(cx.listener(|w, _, _, cx| { w.upd.card = true; cx.notify(); })).into_any_element())
    }

    pub fn cli_later(&mut self) { self.upd.cli_card = false; self.saved.settings.cli_asked = true; self.persist(); }
    pub fn update_later(&mut self) { self.upd.card = false; if matches!(self.upd.st, St::Failed(None, _) | St::UpToDate) { self.upd.st = St::Idle; } }
    /// The card in the corner.
    pub fn update_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.upd.card { return None }
        let btn = |id: &str, label: &str, primary_btn: bool| div().id(SharedString::from(id.to_string())).relative().child(probe(id.to_string())).h(px(30.)).px(px(14.)).flex().items_center().rounded(px(8.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD)
            .when(primary_btn, |d| d.bg(t.clay).text_color(t.on_clay)).when(!primary_btn, |d| d.bg(t.chip).text_color(t.tx).hover(|s| s.bg(t.hover))).child(label.to_string());
        let later = btn("upd-later", "Later", false).on_click(cx.listener(|w, _, _, cx| { w.update_later(); cx.notify(); }));
        let (title, body, actions): (String, Vec<AnyElement>, Vec<AnyElement>) = match &self.upd.st {
            St::Available(l) => {
                let busy = self.claude_busy_here() + crate::core::remote::told().host_busy as usize;
                let bg = self.chat.live.iter().filter(|sid| self.bg_work(sid)).count();
                let mut body = notes(t, l);
                if bg > 0 { body.push(line(t, &format!("Claude has background work running in {bg} session{}; it stops when Tern restarts. Update when it is done.", if bg == 1 { "" } else { "s" }))); }
                (format!("Tern {} is available", l.version), body,
                 vec![later.into_any_element(), btn("upd-now", if busy > 0 { "Update when Claude finishes" } else { "Restart & update" }, true).on_click(cx.listener(|w, _, _, cx| w.update_now(cx))).into_any_element()])
            }
            St::Waiting(l) => (format!("Tern {} is ready to install", l.version), vec![line(t, "Waiting for Claude to finish its turn — then Tern restarts by itself. Your sessions stay.")],
                vec![btn("upd-cancel", "Cancel", false).on_click(cx.listener(|w, _, _, cx| { if let St::Waiting(l) = w.upd.st.clone() { w.upd.st = St::Available(l); } cx.notify(); })).into_any_element()]),
            St::Downloading(l) => (format!("Downloading Tern {}…", l.version), vec![progress_view(t, self.upd.got)],
                vec![btn("upd-cancel-dl", "Cancel", false).on_click(cx.listener(|w, _, _, cx| { update::cancel(); if let St::Downloading(l) = w.upd.st.clone() { w.upd.st = St::Available(l); } cx.notify(); })).into_any_element()]),
            St::Installing(l) => (format!("Installing Tern {}…", l.version), vec![line(t, "Tern restarts in a moment.")], vec![]),
            St::Failed(l, e) => ("Update failed".into(), vec![line(t, e), line(t, "You can download it from the releases page instead.")],
                vec![later.into_any_element(), btn("upd-page", "Releases page", false).on_click(cx.listener(|_, _, _, cx| crate::ui::opener::open_out(update::PAGE, cx))).into_any_element()]
                    .into_iter().chain(l.is_some().then(|| btn("upd-retry", "Try again", true).on_click(cx.listener(|w, _, _, cx| w.update_now(cx))).into_any_element())).collect()),
            St::Checking => ("Checking for updates…".into(), vec![div().flex().items_center().gap(px(8.)).text_color(t.mu).child(spin(13., t.clay)).child("Asking GitHub for the latest release").into_any_element()], vec![]),
            St::UpToDate | St::Idle => return None,
        };
        // (0.12.0) never wider than the window (a window of its own can be narrow), every line wraps inside it
        Some(div().absolute().occlude().right(px(16.)).bottom(px(40.)).w(fit_w(380.)).overflow_hidden().child(probe("upd-card")).p(px(16.)).flex().flex_col().gap(px(10.)).rounded(px(14.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg()
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().flex().items_center().gap(px(10.)).child(div().size(px(28.)).flex_none().rounded(px(8.)).bg(t.clay.opacity(0.15)).flex().items_center().justify_center().child(icon("up", 15., t.clay)))
                .child(div().flex_1().min_w_0().flex().flex_col().child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(14.)).text_color(t.tx).child(title)).child(div().text_size(px(12.)).text_color(t.fa).child(format!("You have {}", update::current())))))
            .children(body)
            .when(!actions.is_empty(), |d| d.child(div().flex().justify_end().gap(px(8.)).pt(px(4.)).children(actions)))
            .into_any_element())
    }
}

/// Whether to offer the `tern` command: not answered before, and not there (the installer adds it).
pub fn offer_cli(asked: bool, installed: bool) -> bool { !asked && !installed }

impl Workspace {
    /// The first-launch offer of the `tern` command, in the corner (after any update card).
    pub fn cli_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.upd.cli_card || self.upd.card { return None }
        let btn = |id: &str, label: &str, primary_btn: bool| div().id(SharedString::from(id.to_string())).relative().child(probe(id.to_string())).h(px(30.)).px(px(14.)).flex().items_center().rounded(px(8.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD)
            .when(primary_btn, |d| d.bg(t.clay).text_color(t.on_clay)).when(!primary_btn, |d| d.bg(t.chip).text_color(t.tx).hover(|s| s.bg(t.hover))).child(label.to_string());
        let done = |w: &mut Workspace, cx: &mut Context<Workspace>| { w.cli_later(); cx.notify(); };
        Some(div().absolute().occlude().right(px(16.)).bottom(px(40.)).w(fit_w(380.)).overflow_hidden().p(px(16.)).flex().flex_col().gap(px(10.)).rounded(px(14.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg()
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().flex().items_center().gap(px(10.)).child(div().size(px(28.)).rounded(px(8.)).bg(t.clay.opacity(0.15)).flex().items_center().justify_center().child(icon("term", 15., t.clay)))
                .child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(14.)).text_color(t.tx).child("Open folders from Terminal")))
            .child(line(t, "Add the tern command: type  tern .  in any folder to open it in Tern. macOS asks for your password once."))
            .child(div().flex().justify_end().gap(px(8.)).pt(px(4.))
                .child(btn("cli-later", "Not now", false).on_click(cx.listener(move |w, _, _, cx| done(w, cx))))
                .child(btn("cli-add", "Add command", true).on_click(cx.listener(move |w, _, _, cx| {
                    done(w, cx);
                    cx.spawn(async move |w, cx| {
                        let r = cx.background_executor().spawn(async { crate::core::cli::install() }).await;
                        let _ = w.update(cx, |w, cx| w.flash(&match r { Ok(p) => format!("Installed: type  tern .  in any folder ({p})"), Err(e) => e }, cx));
                    }).detach();
                }))))
            .into_any_element())
    }
}

fn mb(n: u64) -> String { format!("{:.1} MB", n as f64 / 1_048_576.0) }
/// "6.5 of 17.3 MB · 12 KB/s · about 14 min left", with a bar.
fn progress_view(t: &Theme, got: Option<update::Progress>) -> AnyElement {
    let p = got.unwrap_or_default();
    let frac = p.total.filter(|t| *t > 0).map(|t| (p.got as f64 / t as f64).min(1.0));
    let mut text = match p.total { Some(tot) => format!("{} of {}", mb(p.got), mb(tot)), None => format!("{} so far", mb(p.got)) };
    if p.rate > 1.0 {
        text.push_str(&if p.rate >= 1_048_576.0 { format!(" · {:.1} MB/s", p.rate / 1_048_576.0) } else { format!(" · {:.0} KB/s", p.rate / 1024.0) });
        if let Some(tot) = p.total { let left = tot.saturating_sub(p.got) as f64 / p.rate; text.push_str(&if left < 60.0 { " · less than a minute left".to_string() } else { format!(" · about {} min left", (left / 60.0).ceil() as u64) }); }
    } else if p.got == 0 { text = "Connecting…".into(); }
    let slow = p.rate > 1.0 && p.rate < 100.0 * 1024.0;
    div().relative().child(probe("upd-progress")).flex().flex_col().gap(px(6.))
        .child(div().h(px(6.)).w_full().rounded(px(3.)).bg(t.chip).child(div().h_full().rounded(px(3.)).bg(t.clay).w(gpui_kit::relative(frac.unwrap_or(0.05) as f32))))
        .child(div().text_size(px(12.5)).text_color(t.mu).child(text))
        .when(slow, |d| d.child(div().text_size(px(12.)).text_color(t.fa).child("The connection is slow. You can keep working; if you close Tern, the download continues next time.")))
        .into_any_element()
}
fn line(t: &Theme, s: &str) -> AnyElement { div().min_w_0().text_size(px(13.)).text_color(t.mu).child(s.to_string()).into_any_element() }
/// What changed: the release notes, a few lines.
fn notes(t: &Theme, l: &Latest) -> Vec<AnyElement> {
    let lines: Vec<String> = l.notes.lines().map(|x| x.trim()).filter(|x| !x.is_empty() && !x.starts_with('#')).map(|x| x.trim_start_matches(['-', '*', '•']).trim().to_string()).take(6).collect();
    if lines.is_empty() { return vec![line(t, "A new version of Tern.")] }
    vec![div().flex().flex_col().gap(px(3.)).children(lines.into_iter().map(|x| div().flex().gap(px(7.)).text_size(px(13.)).text_color(t.mu).child(div().flex_none().text_color(t.clay).child("•")).child(div().flex_1().min_w_0().child(x)))).into_any_element()]
}
