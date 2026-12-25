//! Claude Code not installed, too old or signed out: a card above the message box says so and fixes it
//! (install, update or sign in, run in Tern's terminal), then Tern notices by itself when it is ready.
use crate::core::claude_health::{self, Health};
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::kit::px;
use crate::ui::shell::Workspace;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, FontWeight, SharedString};
use std::time::Duration;

pub const DOCS: &str = "https://docs.claude.com/en/docs/claude-code/setup";

impl Workspace {
    /// At start-up, when Tern comes back to the front while something is wrong, and after a session failed to start.
    pub fn check_claude_health(&mut self, cx: &mut Context<Self>) {
        if std::env::var("TERN_NO_ENGINE").is_ok() { return } // tests set the state themselves
        // each check is numbered: an answer that comes after a newer check started (another project) is dropped
        self.chat.health_gen += 1; let nth = self.chat.health_gen;
        self.chat.health_checking = true; self.redraw(crate::ui::parts::CLAUDE, cx); // ("Checking…")
        // the machine the shown project is on: this Mac, or a server / another Mac (its Claude Code runs the sessions)
        let root = self.project().map(|p| p.root.clone()).filter(|r| crate::core::remote::is_remote(r));
        self.chat.health_on = root.as_ref().map(|r| self.machine_name(r));
        // (0.17.0) its version against the latest, and the mode its sessions start in
        self.claude_look(&root.as_deref().map(crate::ui::claudeup::machine_of).unwrap_or_default(), false, cx);
        let look = self.health_look(root);
        cx.spawn(async move |w, cx| {
            let h = cx.background_executor().spawn(async move { look() }).await.unwrap_or(Health::Ok { version: String::new() });
            let _ = w.update(cx, |w, cx| { if w.chat.health_gen != nth { return } w.chat.health_checking = false; w.set_health(h, cx); });
        }).detach();
    }
    /// Asks the machine of `root` (None: this device) about its Claude Code; blocks. None: the machine did not answer.
    fn health_look(&mut self, root: Option<String>) -> impl FnOnce() -> Option<Health> + Send + use<> {
        use crate::core::{claude_keys, remote};
        // a key of this person's goes to that server (Settings → Remote): its own sign-in is not needed
        if claude_keys::move_old(&mut self.saved.settings) { self.persist(); }
        let id = root.as_ref().and_then(|r| remote::split(r).map(|(i, _)| i.to_string()));
        let keyed = id.as_ref().and_then(|i| self.saved.settings.remote_macs.iter().find(|m| m.id == *i)).is_some_and(|m| claude_keys::effective(&self.saved.settings, m).is_some());
        move || {
            let Some(r) = root else { return Some(claude_health::check()) };
            let h = remote::call(&r, "health", serde_json::json!({})).ok().and_then(|v| Health::from_json(&v))?;
            Some(match h { Health::SignedOut { version } if keyed && id.and_then(|i| remote::link(&i).ok()).is_some_and(|l| l.has("server_team")) => Health::Ok { version }, h => h })
        }
    }
    pub fn set_health(&mut self, h: Health, cx: &mut Context<Self>) {
        let was_bad = self.chat.health.as_ref().is_some_and(|x| !x.ok());
        if h.ok() && was_bad { self.flash("Claude Code is ready", cx); }
        if !h.ok() && self.chat.health.as_ref() != Some(&h) { self.chat.health_hidden = false; }
        self.chat.health = Some(h); cx.notify();
    }

    /// Install / update / sign in: run it in the terminal panel, then check every few seconds until Claude Code is ready.
    pub fn fix_claude(&mut self, what: &str, cx: &mut Context<Self>) {
        // on another machine: its own claude, run in a terminal there (the project's terminal runs on it)
        let remote = self.project().is_some_and(|p| crate::core::remote::is_remote(&p.root));
        let claude = if remote { "claude".to_string() } else { crate::backend::claude_bin() };
        let q = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
        let (title, cmd) = match what {
            "install" => ("Install Claude Code", claude_health::INSTALL.to_string()),
            "update" => ("Update Claude Code", format!("{} update", q(&claude))),
            _ => ("Sign in to Claude Code", format!("{} auth login", q(&claude))),
        };
        if self.project().is_none() { self.flash(&format!("Open a folder first, or run in a terminal: {cmd}"), cx); return }
        self.run_in_terminal(title, &cmd, cx);
        self.show_term = true;
        if self.chat.health_polling { return }
        self.chat.health_polling = true;
        cx.spawn(async move |w, cx| {
            for _ in 0..200 { // up to 10 minutes
                cx.background_executor().timer(Duration::from_secs(3)).await;
                let Ok(look) = w.update(cx, |w, _| { let root = w.project().map(|p| p.root.clone()).filter(|r| crate::core::remote::is_remote(r)); w.health_look(root) }) else { return };
                // (a machine that did not answer: asked again)
                let Some(h) = cx.background_executor().spawn(async move { look() }).await else { continue };
                // ready, or the next step (installed, now sign in: its button waits anew)
                let Ok(done) = w.update(cx, |w, cx| { let moved = w.chat.health.as_ref() != Some(&h); let done = h.ok() || moved; if done { w.set_health(h, cx); } done }) else { return };
                if done { break }
            }
            let _ = w.update(cx, |w, cx| { w.chat.health_polling = false; cx.notify(); });
        }).detach();
    }

    /// The card above the message box (None when Claude Code is ready, or after "Not now").
    pub fn health_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let h = self.chat.health.as_ref().filter(|h| !h.ok())?;
        if self.chat.health_hidden && !h.blocks_sending() { return None }
        // this project's Claude runs with a key or token (Settings → Claude, or its own settings): this device's sign-in is not needed
        if matches!(h, Health::SignedOut { .. }) && self.project().is_some_and(|p| !crate::core::remote::is_remote(&p.root) && (self.acct_auth(p) != crate::core::usage::Auth::Other || crate::core::accounts::project_sets_own(&p.root).is_some())) { return None }
        let btn = |id: &str, label: &str, main: bool| div().id(SharedString::from(id.to_string())).relative().child(probe(id.to_string())).h(px(30.)).px(px(13.)).flex().items_center().rounded(px(8.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD)
            .when(main, |d| d.bg(t.clay).text_color(t.on_clay)).when(!main, |d| d.bg(t.chip).text_color(t.tx).hover(|s| s.bg(t.hover))).child(label.to_string());
        let again = btn("hc-again", if self.chat.health_checking { "Checking…" } else { "Check again" }, false).on_click(cx.listener(|w, _, _, cx| w.check_claude_health(cx)));
        // on a server or another Mac: said so (its Claude Code runs the sessions of projects there)
        let on = self.chat.health_on.clone();
        let at = |t: &str| match &on { Some(m) => format!("{t} on {m}"), None => t.to_string() };
        let (title, body, main): (String, String, AnyElement) = match h {
            Health::Missing => (at("Claude Code isn't installed"),
                "Tern's chat runs Claude Code, Anthropic's coding agent. Install it once (about a minute); Tern notices when it's ready.".into(),
                btn("hc-install", "Install Claude Code", true).on_click(cx.listener(|w, _, _, cx| w.fix_claude("install", cx))).into_any_element()),
            Health::Old { version } => (at(&format!("Claude Code {version} is too old for Tern")),
                format!("Tern needs Claude Code {} or newer. Updating keeps your sessions and settings.", claude_health::MIN_VERSION),
                btn("hc-update", "Update Claude Code", true).on_click(cx.listener(|w, _, _, cx| w.fix_claude("update", cx))).into_any_element()),
            Health::SignedOut { .. } => (at("Sign in to Claude Code"),
                if on.is_some() { "Claude Code is installed there but not signed in, so sessions there can't answer yet. Sign in runs its sign-in in a terminal of that machine: open the link it shows here, approve, and paste the code back.".into() } else { "Claude Code is installed but not signed in, so Claude can't answer yet. Signing in opens your browser.".into() },
                btn("hc-signin", "Sign in", true).on_click(cx.listener(|w, _, _, cx| w.fix_claude("signin", cx))).into_any_element()),
            Health::Ok { .. } => return None,
        };
        let polling = self.chat.health_polling;
        Some(div().flex().flex_col().gap(px(8.)).px(px(14.)).py(px(12.)).rounded(px(12.)).border_1().border_color(t.amber).bg(t.amber.opacity(0.08))
            .child(div().flex().items_center().gap(px(8.)).child(icon("help", 15., t.amber)).child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(title)))
            .child(div().text_size(px(13.)).text_color(t.mu).child(body))
            .when(polling, |d| d.child(div().flex().items_center().gap(px(8.)).text_size(px(12.5)).text_color(t.mu).child(spin(12., t.clay)).child("Waiting for it to finish in the terminal below…")))
            .child(div().flex().flex_wrap().gap(px(8.)).child(main).child(again)
                .child(btn("hc-docs", "Instructions", false).on_click(cx.listener(|_, _, _, cx| crate::ui::opener::open_out(DOCS, cx))))
                .when(!h.blocks_sending(), |d| d.child(btn("hc-hide", "Not now", false).on_click(cx.listener(|w, _, _, cx| { w.chat.health_hidden = true; cx.notify(); })))))
            .into_any_element())
    }
}
