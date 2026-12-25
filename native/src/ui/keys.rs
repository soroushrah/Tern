//! Your editor's keys (0.8.2): the keymap preset (VS Code, JetBrains, Sublime Text, Zed, Tern classic), "Where do
//! you come from?" with the editors found on this Mac and an import of your own shortcuts from them, Settings →
//! Shortcuts (preset, search by name or by pressing keys, rebind, reset, conflicts), chords (⌘K ⌘S, with a hint while
//! Tern waits for the second key), double ⌥ (hold) + ↑ / ↓ to add cursors in the JetBrains preset, ⌥ keys that type a
//! character on this keyboard (@ [ { | on German or French layouts) typing it in text instead of running a shortcut,
//! the web view keeping its own keys (⌘T ⌘L ⌘R ⌘[ ⌘] ⌘D), and ⌘-click adding a cursor for Sublime Text people.
#[allow(unused_imports)] use crate::ui::parts::{OVER};
use crate::core::{keyimport, keymap};
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::shell::{Center, Workspace};
use crate::ui::webpanel::WebCmd;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::Sizable;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, FontWeight, SharedString, Window};
use std::cell::Cell;

/// The window's part of it (Workspace.keys).
#[derive(Default)]
pub struct KeysUi {
    /// "Where do you come from?" is open (first launch of a new install, or from Settings → Shortcuts)
    pub welcome: bool,
    /// the editors found on this Mac (looked at when the card opens)
    pub found: Vec<keyimport::Found>,
    /// picked in the card: its second step (import your own shortcuts)
    pub chosen: Option<&'static str>,
    /// what the last import did (shown in the card and in Settings)
    pub result: Option<Result<keyimport::Imported, String>>,
    /// a chord's first keys were pressed: Tern waits for the next one ("⌘K")
    pub pending: Option<String>,
    /// Settings → Shortcuts: only the actions with this key (found by pressing it)
    pub by_key: Option<String>,
    /// recording a chord: its first key (⌘K), waiting for the second
    pub rec_first: Option<String>,
    /// Settings → Shortcuts: the editors on this Mac, looked at (off the window's thread) when the section opens
    pub sc_found: Option<Vec<keyimport::Found>>,
    pub sc_detecting: bool,
    /// the keys of the current preset without your changes (what each row compares with), made once per preset
    pub preset_map: Option<(&'static str, Vec<keymap::Action>)>,
    /// an import of your own shortcuts runs (off the window's thread)
    pub importing: bool,
}

/// The id that records "search by pressing a key" instead of an action's new keys.
pub const BY_KEY: &str = "__search_by_key__";
/// The web view's own keys: while a page shows, they act on it even when a preset gives them to an action.
const WEB_KEYS: [(&str, WebCmd); 6] = [("meta+t", WebCmd::NewTab), ("meta+l", WebCmd::OpenLocation), ("meta+r", WebCmd::Reload), ("meta+[", WebCmd::Back), ("meta+]", WebCmd::Forward), ("meta+d", WebCmd::Bookmark)];

/// (0.9.1) What a key held by one of Tern's shortcuts does while a web page shows: the browser's command for the web
/// view's own keys (⌘T new tab, ⌘L address bar, ⌘R reload, ⌘[ / ⌘] back / forward, ⌘D bookmark), in
/// every preset (VS Code's ⌘T is Go to Symbol, JetBrains' ⌘[ is Back: not while a page shows). The editor's own
/// commands (Go to Line, Replace) never reach it there: they act only in a code editor, and the web view's binding
/// (webpanel::bind_keys) takes the key. None: the shortcut runs.
pub fn web_key(combo: &str, action: &str, page_shown: bool) -> Option<WebCmd> {
    if !page_shown || crate::ui::actions::of_editor(action) { return None }
    WEB_KEYS.iter().find(|w| w.0 == combo).map(|w| w.1.clone())
}

thread_local! {
    /// The key being handled types a character in the text box that has the keyboard (⌥ + a key on this layout).
    static TYPES: Cell<bool> = const { Cell::new(false) };
    /// The key being handled is one of the web view's (its index in WEB_KEYS).
    static WEB: Cell<Option<usize>> = const { Cell::new(None) };
    /// Double ⌥: (when the last clean tap ended, ms; ⌥ is down with nothing else; armed: second press held).
    static ALT: Cell<(u64, bool, bool)> = const { Cell::new((0, false, false)) };
    /// Settings → Shortcuts → ⌘-click adds a cursor (the editor's view reads it while drawing).
    static CMD_CLICK_CURSOR: Cell<bool> = const { Cell::new(false) };
    /// (0.9.1) the JetBrains preset: ⌥⇧-click adds a cursor (⌥-click and ⌥-drag stay the editor's)
    static ALT_SHIFT_CURSOR: Cell<bool> = const { Cell::new(false) };
}

/// A GPUI keystroke in Tern's form ("meta+shift+o").
pub fn combo_of(k: &gpui_kit::Keystroke) -> String {
    let m = &k.modifiers; let mut p = vec![];
    if m.control { p.push("ctrl") } if m.platform { p.push("meta") } if m.alt { p.push("alt") } if m.shift { p.push("shift") }
    let key = k.key.to_lowercase(); p.push(&key); keymap::canon(&p.join("+"))
}

/// The two JetBrains presets (double ⌥ and ⌥⇧-click add cursors in both).
fn jetbrains_keys(preset: &str) -> bool { preset.starts_with("jetbrains") }

impl Workspace {
    /// Set up the key handling of the window (from Workspace::new).
    pub fn keys_install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        CMD_CLICK_CURSOR.with(|c| c.set(self.saved.settings.cmd_click_cursor));
        ALT_SHIFT_CURSOR.with(|c| c.set(jetbrains_keys(self.saved.settings.preset())));
        if self.saved.settings.keymap_welcome { self.keys.welcome = true; self.keys.found = keyimport::detect(&keyimport::editors_home()); }
        // a chord's first key: say that Tern waits for the next one
        cx.observe_pending_input(window, |w: &mut Workspace, window, cx| {
            let p = window.pending_input_keystrokes().filter(|k| !k.is_empty()).map(|ks| ks.iter().map(|k| keymap::label(&combo_of(k))).collect::<Vec<_>>().join(" "));
            if p != w.keys.pending { w.keys.pending = p; cx.notify(); }
        }).detach();
        let weak = cx.weak_entity();
        cx.intercept_keystrokes(move |ev, window, cx| {
            crate::ui::kit::key_pressed();
            let Some(ws) = weak.upgrade() else { return };
            let k = &ev.keystroke; let m = &k.modifiers;
            if ["shift", "control", "alt", "platform", "function"].contains(&k.key.as_str()) { return }
            let c = combo_of(k);
            // ⌥ + a key that types a character here (@ [ { | … on German, French and other layouts): in a text box the
            // character wins over a shortcut with that key (on a US layout ⌥ keys type symbols like ƒ: the shortcut runs)
            let types = m.alt && !m.control && !m.platform && !m.function && k.key_char.as_ref().is_some_and(|ch| !ch.is_empty() && ch.chars().all(|x| x.is_ascii_graphic()))
                && ev.context_stack.iter().any(|x| x.contains("Input"));
            let ours = types && ws.read(cx).keymap.iter().any(|a| a.keys.iter().any(|x| *x == c || x.starts_with(&format!("{c} "))));
            let web = WEB_KEYS.iter().position(|(w, _)| *w == c);
            TYPES.with(|t| t.set(ours)); WEB.with(|w| w.set(web));
            // (only for this key: cleared once it is handled)
            if ours || web.is_some() { window.defer(cx, |_, _| { TYPES.with(|t| t.set(false)); WEB.with(|w| w.set(None)); }); }
            // double ⌥ held, then ↑ / ↓: a cursor above / below (in the JetBrains preset)
            let (tap, clean, armed) = ALT.with(|a| a.get());
            let arrow = m.alt && !m.control && !m.platform && !m.shift && (k.key == "up" || k.key == "down");
            if armed && arrow && jetbrains_keys(ws.read(cx).saved.settings.preset()) && ev.context_stack.iter().any(|x| x.contains("Input")) {
                if let Ok(a) = cx.build_action(if k.key == "up" { "input::AddCursorAbove" } else { "input::AddCursorBelow" }, None) { window.dispatch_action(a, cx); }
                cx.stop_propagation(); return
            }
            if tap > 0 || clean || armed { ALT.with(|a| a.set((0, false, false))); }
        }).detach();
    }
    /// The ⌥ key alone went down or up (double ⌥ for add cursor).
    pub fn keys_modifiers(&mut self, m: &gpui_kit::Modifiers) {
        let only_alt = m.alt && !m.shift && !m.control && !m.platform && !m.function;
        let none = !m.alt && !m.shift && !m.control && !m.platform && !m.function;
        let (tap, clean, armed) = ALT.with(|a| a.get()); let now = crate::core::claude::now_ms();
        let next = if only_alt { (tap, true, tap > 0 && now.saturating_sub(tap) < 400) } else if none { (if clean && !armed { now } else { 0 }, false, false) } else { (0, false, false) };
        ALT.with(|a| a.set(next));
    }
    /// Before a shortcut runs: true when the key should do something else (type its character, or act on the web
    /// view); the caller then stops.
    pub fn keys_intercepted(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if TYPES.with(|t| t.get()) { cx.propagate(); return true }
        if let Some(i) = WEB.with(|w| w.get()) {
            if let Some(cmd) = web_key(WEB_KEYS[i].0, id, self.center == Center::Web && self.web_shown().is_some()) { self.web_menu(&cmd, window, cx); return true }
        }
        false
    }

    /// Settings → Shortcuts, opened on its own (Keyboard Shortcuts, ⌘K ⌘S in the VS Code and Zed presets).
    pub fn open_keymap_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_overlay("settings", window, cx);
        if let Some(o) = self.overlay.as_mut() { o.tab = "keymap".into(); }
        cx.notify();
    }
    /// Use the keys of a preset (your own changes stay on top of it).
    pub fn set_preset(&mut self, id: &'static str, cx: &mut Context<Self>) {
        self.saved.settings.keymap_preset = Some(id.to_string());
        ALT_SHIFT_CURSOR.with(|c| c.set(jetbrains_keys(id)));
        self.apply_shortcuts(cx);
        self.flash(&format!("{} keys", keymap::preset_name(id)), cx);
    }
    pub fn set_cmd_click_cursor(&mut self, on: bool, cx: &mut Context<Self>) {
        self.saved.settings.cmd_click_cursor = on; CMD_CLICK_CURSOR.with(|c| c.set(on)); self.persist(); cx.notify();
    }
    /// "Where do you come from?": open it (from Settings → Shortcuts), with the editors on this Mac looked at again.
    pub fn open_welcome(&mut self, cx: &mut Context<Self>) {
        self.overlay = None;
        self.keys.welcome = true; self.keys.chosen = None; self.keys.result = None; self.keys.found = keyimport::detect(&keyimport::editors_home()); cx.notify();
    }
    pub fn close_welcome(&mut self, cx: &mut Context<Self>) {
        self.keys.welcome = false; self.keys.chosen = None; self.saved.settings.keymap_welcome = false; self.persist(); cx.notify();
    }
    /// Your own shortcuts of the editor of the current preset, as changes on top of it; what had no Tern action is listed.
    /// (It reads the editor's files, and a JetBrains IDE's bundled keymaps from its jars: off the window's thread.)
    pub fn import_shortcuts(&mut self, cx: &mut Context<Self>) {
        if self.keys.importing { return }
        self.keys.importing = true; cx.notify();
        let (preset, home, current) = (self.saved.settings.preset(), keyimport::editors_home(), self.keymap.clone());
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move { keyimport::import(preset, &home, &current) }).await;
            let _ = w.update(cx, |w, cx| {
                w.keys.importing = false;
                // (another preset was picked meanwhile: these keys were for the old one)
                if w.saved.settings.preset() != preset { cx.notify(); return }
                if let Ok(r) = &r {
                    // (a keymap built on the other of the two presets: that one, and what an earlier import had to list one by one is in it)
                    if let Some(p) = r.preset { w.set_preset(p, cx); if w.keys.chosen.is_some() { w.keys.chosen = Some(p); } }
                    let set = keymap::build_for(w.saved.settings.preset(), &Default::default()); w.saved.settings.shortcuts.retain(|id, ks| !set.iter().any(|a| a.id == id && a.keys == *ks));
                    for (id, ks) in &r.overrides { w.saved.settings.shortcuts.insert(id.clone(), ks.clone()); }
                    w.apply_shortcuts(cx);
                    w.flash(&format!("Imported {} shortcut{} from {}", r.mapped, if r.mapped == 1 { "" } else { "s" }, r.from), cx);
                }
                w.keys.result = Some(r); cx.notify();
            });
        }).detach();
    }

    /// Recording keys in Settings → Shortcuts (from the window's first key handler): true when the key was taken.
    pub fn keys_record(&mut self, k: &gpui_kit::Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.key_rec.clone() else { return false };
        let m = &k.modifiers;
        if k.key == "escape" && !m.platform && !m.control && !m.alt { self.key_rec = None; self.keys.rec_first = None; cx.notify(); return true }
        match keymap::from_keystroke(m.control, m.platform, m.alt, m.shift, &k.key) {
            None => false,
            Some(Ok(c)) if id == BY_KEY => { self.key_rec = None; self.keys.by_key = Some(match self.keys.rec_first.take() { Some(f) => format!("{f} {c}"), None => c }); cx.notify(); true }
            // ⌘K starts a chord: the next key finishes it
            Some(Ok(c)) if c == "meta+k" && self.keys.rec_first.is_none() => { self.keys.rec_first = Some(c); cx.notify(); true }
            Some(Ok(c)) => { let c = match self.keys.rec_first.take() { Some(f) => format!("{f} {c}"), None => c }; self.set_shortcut(&id, Some(c), cx);
                // ⌥ + a key that types a character on this keyboard: in text it keeps typing it
                if m.alt && !m.platform && !m.control && k.key_char.as_ref().is_some_and(|x| x.chars().all(|y| y.is_ascii_graphic()) && !x.is_empty()) { self.flash(&format!("{} types “{}” on this keyboard: in text boxes it keeps typing it, elsewhere it runs the shortcut", keymap::label(&combo_of(k)), k.key_char.clone().unwrap_or_default()), cx); }
                true }
            Some(Err(e)) => { self.flash(&e, cx); true }
        }
    }

    /// The hint while a chord waits for its next key.
    pub fn chord_hint(&self, t: &Theme) -> Option<AnyElement> {
        let p = self.keys.pending.clone()?;
        Some(div().absolute().bottom(px(44.)).left_0().right_0().flex().justify_center()
            .child(div().relative().child(probe("chord-hint")).px(px(14.)).py(px(8.)).rounded(px(10.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg().text_size(px(13.)).text_color(t.mu)
                .child(format!("{p} was pressed: waiting for the next key… (Esc cancels)"))).into_any_element())
    }

    /// "Where do you come from?" (first launch of a new install; also from Settings → Shortcuts).
    pub fn keys_card(&mut self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.keys.welcome { return None }
        let cur = self.saved.settings.preset();
        let found = self.keys.found.clone();
        let mut body = div().flex().flex_col().gap(px(6.));
        match self.keys.chosen {
            None => {
                for (id, name, _) in keymap::PRESETS {
                    let f = found.iter().find(|f| f.preset == *id);
                    let map = keymap::build_for(id, &Default::default());
                    let k = |a: &str| map.iter().find(|x| x.id == a).and_then(|x| x.keys.first()).map(|x| keymap::label(x)).unwrap_or("—".into());
                    let sample = if *id == "classic" { format!("Tern's keys before 0.8.2: {} files · {} declaration", k("GotoFile"), k("GotoDeclaration")) } else { format!("{} files · {} find in files · {} definition", k("GotoFile"), k("FindInPath"), k("GotoDeclaration")) };
                    let pid: &'static str = id;
                    body = body.child(div().id(SharedString::from(format!("kw-pick-{id}"))).relative().child(probe(format!("kw-pick-{id}"))).cursor_pointer().p(px(10.)).rounded(px(10.)).border_1().border_color(if cur == *id { t.clay } else { t.bd2 }).hover(|s| s.bg(t.hover)).flex().flex_col().gap(px(2.))
                        .child(div().flex().items_center().gap(px(8.)).child(div().font_weight(FontWeight::SEMIBOLD).child(name.to_string()))
                            .when(f.is_some_and(|f| f.installed), |d| d.child(div().relative().child(probe(format!("kw-installed-{id}"))).px(px(6.)).rounded(px(6.)).bg(t.chip).text_size(px(11.5)).text_color(t.green).child("installed"))))
                        .child(div().text_size(px(12.5)).text_color(t.mu).child(sample))
                        .on_click(cx.listener(move |w, _, _, cx| { w.set_preset(pid, cx); w.keys.chosen = Some(pid); w.keys.result = None; w.saved.settings.keymap_welcome = false; w.persist(); cx.notify(); })));
                }
                body = body.child(div().flex().justify_end().pt(px(4.)).child(div().id("kw-later").relative().child(probe("kw-later")).child(ghost(t).child(format!("Not now (keep {})", keymap::preset_name(cur)))).on_click(cx.listener(|w, _, _, cx| w.close_welcome(cx)))));
            }
            Some(p) => {
                let own = found.iter().find(|f| f.preset == p).and_then(|f| f.own.clone().map(|_| f.from.clone()));
                body = body.child(div().text_size(px(13.)).child(format!("{}'s keys are on. Your own changes in Settings → Shortcuts stay on top of them.", keymap::preset_name(p))));
                if let Some(from) = own.clone().filter(|_| self.keys.result.is_none()) {
                    body = body.child(div().text_size(px(13.)).text_color(t.mu).child(format!("Your own shortcuts from {from} can come along (Tern only reads them).")));
                }
                if own.is_none() && p != "classic" { body = body.child(div().text_size(px(12.5)).text_color(t.fa).child(format!("No shortcuts of your own were found for {}.", keymap::preset_name(p)))); }
                body = body.children(self.import_result(t));
                body = body.child(div().flex().justify_end().gap(px(8.)).pt(px(4.))
                    .when(own.is_some() && self.keys.result.is_none(), |d| d.child(div().id("kw-import").relative().child(probe("kw-import")).child(primary(t).child("Import my own shortcuts")).on_click(cx.listener(|w, _, _, cx| w.import_shortcuts(cx)))))
                    .child(div().id("kw-done").relative().child(probe("kw-done")).child(ghost(t).child("Done")).on_click(cx.listener(|w, _, _, cx| w.close_welcome(cx)))));
            }
        }
        Some(div().absolute().occlude().inset_0().bg(t.scrim).flex().items_center().justify_center().key_context("Overlay")
            .child(div().id("kw-card").relative().child(probe("kw-card")).w(px(520.)).max_w(gpui_kit::relative(0.92)).max_h(gpui_kit::relative(0.9)).overflow_y_scroll().p(px(18.)).rounded(px(14.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg().flex().flex_col().gap(px(10.))
                .child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(16.)).child("Where do you come from?"))
                .child(div().text_size(px(13.)).text_color(t.mu).child("Tern uses the keys you already know. Change it any time in Settings → Shortcuts."))
                .child(body)).into_any_element())
    }
    fn import_result(&self, t: &Theme) -> Option<AnyElement> {
        let r = self.keys.result.as_ref()?;
        Some(match r {
            Err(e) => div().relative().child(probe("kw-import-err")).text_size(px(13.)).text_color(t.amber).child(e.clone()).into_any_element(),
            Ok(r) => div().flex().flex_col().gap(px(4.)).text_size(px(13.))
                .child(div().relative().child(probe("kw-imported")).child(r.preset.map(|p| format!("{} is on. ", keymap::preset_name(p))).unwrap_or_default() + &format!("Imported {} shortcut{} from {}.", r.mapped, if r.mapped == 1 { "" } else { "s" }, r.from)))
                .when(!r.skipped.is_empty(), |d| d.child(div().relative().child(probe("kw-skipped")).text_color(t.mu).child(format!("Could not map (no Tern action yet): {}", r.skipped.join(", ")))))
                .into_any_element(),
        })
    }

    /// Settings → Shortcuts: the preset, "Where do you come from?", ⌘-click, search (by name or by pressing keys),
    /// and every action with its keys: Change (press the new keys; ⌘K then a key for a chord), Clear, Reset, Reset all,
    /// with what conflicts.
    pub fn shortcuts_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let preset = self.saved.settings.preset();
        let search: Entity<InputState> = match self.overlay.as_ref().and_then(|o| o.inputs.get("keysearch")).cloned() {
            Some(i) => i,
            None => { let i = cx.new(|cx| InputState::new(window, cx).placeholder("Search by name"));
                let sub = cx.subscribe(&i, |w: &mut Workspace, _, ev: &InputEvent, cx| { if matches!(ev, InputEvent::Change) { w.redraw(OVER, cx); } });
                if let Some(o) = self.overlay.as_mut() { o.inputs.insert("keysearch".into(), i.clone()); o._subs.push(sub); } i }
        };
        let q = search.read(cx).value().to_string().to_lowercase();
        let changed = self.saved.settings.shortcuts.clone();
        let rec = self.key_rec.clone();
        let b = |id: String, label: &str| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().h(px(24.)).px(px(9.)).flex().items_center().rounded(px(7.)).bg(t.chip).text_size(px(12.)).text_color(t.tx).hover(|s| s.bg(t.hover)).child(label.to_string());
        let seg_btn = |id: String, label: &str, on: bool| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().h(px(26.)).px(px(11.)).flex().items_center().rounded(px(7.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM).when(on, |d| d.bg(t.island).text_color(t.tx).shadow_sm()).when(!on, |d| d.text_color(t.mu)).child(label.to_string());
        // the editors on this Mac: looked at once when the section opens, in the background (not at every redraw)
        if self.keys.sc_found.is_none() && !self.keys.sc_detecting {
            self.keys.sc_detecting = true; let home = keyimport::editors_home();
            cx.spawn(async move |w, cx| { let f = cx.background_executor().spawn(async move { keyimport::detect(&home) }).await; let _ = w.update(cx, |w, cx| { w.keys.sc_found = Some(f); w.keys.sc_detecting = false; w.redraw(OVER, cx); }); }).detach();
        }
        let own = self.keys.sc_found.as_ref().and_then(|v| v.iter().find(|f| f.preset == preset).and_then(|f| f.own.as_ref().map(|_| f.from.clone())));
        // the preset's own keys, made once per preset (each row compares with them)
        if self.keys.preset_map.as_ref().is_none_or(|m| m.0 != preset) { self.keys.preset_map = Some((preset, keymap::build_for(preset, &Default::default()))); }
        let preset_map = self.keys.preset_map.as_ref().map(|m| m.1.clone()).unwrap_or_default();
        let presets = self.dropdown(t, "kp-set", preset, keymap::PRESETS.iter().map(|(id, name, _)| crate::ui::dropdown::item(*id, *name)).collect(), "", cx, |w, v, cx| w.set_preset(keymap::preset_id(Some(&v)), cx));
        let cmd_cursor = self.saved.settings.cmd_click_cursor;
        let by_key = self.keys.by_key.clone();
        let mut col = div().flex().flex_col()
            .child(div().flex().flex_col().gap(px(8.)).pb(px(10.)).border_b_1().border_color(t.bd)
                .child(div().flex().flex_wrap().items_center().gap(px(10.)).child(div().min_w(px(120.)).child("Keys of")).child(presets))
                .child(div().text_size(px(12.5)).text_color(t.fa).child("The keys of the editor you come from; your own changes below stay on top of them."))
                .child(div().flex().flex_wrap().gap(px(6.))
                    .child(b("kp-where".into(), "Where do you come from?…").on_click(cx.listener(|w, _, _, cx| w.open_welcome(cx))))
                    .when_some(own, |d, from| d.child(b("kp-import".into(), &if self.keys.importing { "Importing…".to_string() } else { format!("Import my shortcuts from {from}") }).on_click(cx.listener(|w, _, _, cx| w.import_shortcuts(cx))))))
                .children(self.import_result(t))
                .child(div().flex().flex_wrap().items_center().gap(px(10.)).child(div().min_w(px(120.)).child("⌘-click in code"))
                    .child(div().flex().items_center().p(px(2.)).rounded(px(9.)).bg(t.island2)
                        .child(seg_btn("kp-cmdclick-def".into(), "Go to definition", !cmd_cursor).on_click(cx.listener(|w, _, _, cx| w.set_cmd_click_cursor(false, cx))))
                        .child(seg_btn("kp-cmdclick-cursor".into(), "Add a cursor (Sublime Text)", cmd_cursor).on_click(cx.listener(|w, _, _, cx| w.set_cmd_click_cursor(true, cx)))))
                    .child(div().text_size(px(12.)).text_color(t.fa).child(if cmd_cursor { "⌘-click and ⌥-click add a cursor; Go → Go to Definition (or its key) goes to the definition" } else { "⌥-click adds a cursor" })))
                .child(div().flex().flex_wrap().items_center().gap(px(8.))
                    .child(div().w(px(240.)).max_w_full().child(Input::new(&search).small()))
                    .child(b("sc-bykey".into(), if rec.as_deref() == Some(BY_KEY) { "Press the keys…" } else { "Find by pressing keys" }).on_click(cx.listener(|w, _, _, cx| { w.keys.rec_first = None; w.key_rec = if w.key_rec.as_deref() == Some(BY_KEY) { None } else { Some(BY_KEY.into()) }; w.redraw(OVER, cx); })))
                    .when_some(by_key.clone(), |d, k| d.child(b("sc-bykey-clear".into(), &format!("{} ✕", keymap::label(&k))).on_click(cx.listener(|w, _, _, cx| { w.keys.by_key = None; w.redraw(OVER, cx); })))))
                .child(div().flex().flex_wrap().items_center().gap(px(10.))
                    .child(div().flex_1().min_w(px(200.)).text_size(px(12.5)).text_color(t.fa).child("Click Change, then press the new keys (⌘, ⌃ or ⌥ with a key, or an F-key; ⌘K then a key makes a chord). Esc cancels. Every F-key shortcut also has a second key, for keyboards whose F-keys set brightness and sound."))
                    .when(!changed.is_empty(), |d| d.child(b("sc-reset-all".into(), &format!("Reset all ({})", changed.len())).on_click(cx.listener(|w, _, _, cx| w.reset_shortcut(None, cx)))))));
        if rec.is_some() && self.keys.rec_first.is_some() { col = col.child(div().py(px(6.)).text_size(px(12.5)).text_color(t.clay).child("⌘K… now the chord's second key")); }
        let mut shown = 0;
        for (i, a) in self.keymap.iter().enumerate() {
            if !q.is_empty() && !a.title.to_lowercase().contains(&q) && !a.id.to_lowercase().contains(&q) { continue }
            if let Some(k) = &by_key { if !a.keys.iter().any(|x| x == k || x.starts_with(&format!("{k} "))) { continue } }
            shown += 1;
            let is_changed = changed.contains_key(a.id);
            let recording = rec.as_deref() == Some(a.id);
            let (id1, id2, id3) = (a.id.to_string(), a.id.to_string(), a.id.to_string());
            // what else these keys meet: the preset's key now another action's, the web view's own key, ⌃Space's input sources
            let mut notes: Vec<String> = vec![];
            for k in preset_map.iter().find(|p| p.id == a.id).map(|p| p.keys.clone()).unwrap_or_default() {
                if !a.keys.contains(&k) { if let Some(o) = self.keymap.iter().find(|o| o.keys.contains(&k)) { notes.push(format!("{}'s {} is now “{}”'s", keymap::preset_name(preset), keymap::label(&k), o.title)); } }
            }
            for k in &a.keys {
                if WEB_KEYS.iter().any(|(w, _)| w == k) && !crate::ui::actions::of_editor(a.id) { notes.push(format!("{} in the web view stays the browser's", keymap::label(k))); }
                if k == "ctrl+space" { notes.push("⌃Space also switches keyboard layouts when there are two of them (System Settings → Keyboard → Shortcuts → Input Sources)".into()); }
                if keymap::reserved(k).is_some() { notes.push(format!("{} is also macOS's", keymap::label(k))); }
            }
            // F-keys set brightness and sound on a Mac unless fn is held: the second key is the one without
            let alias: Vec<String> = a.keys.iter().filter(|k| !keymap::is_fkey(k)).map(|k| keymap::label(k)).collect();
            let fkey_hint = a.keys.iter().any(|k| keymap::is_fkey(k)).then(|| if alias.is_empty() { "F-keys often need fn: give it a second key".to_string() } else { format!("without F-keys: {}", alias.join(" or ")) });
            col = col.child(div().min_h(px(38.)).flex().flex_col().py(px(4.)).border_b_1().border_color(t.bd).text_size(px(13.))
                .child(div().flex().flex_wrap().items_center().gap_x(px(10.)).gap_y(px(4.))
                    .child(div().flex_1().min_w(px(180.)).flex().items_center().gap(px(6.)).child(a.title).when(is_changed, |d| d.child(div().size(px(6.)).rounded(px(3.)).bg(t.clay))))
                    .child(div().relative().child(probe(format!("sc-keys-{i}"))).flex().flex_wrap().gap(px(4.)).items_center()
                        .when(recording, |d| d.child(div().px(px(8.)).h(px(22.)).flex().items_center().rounded(px(6.)).border_1().border_color(t.clay).text_color(t.clay).text_size(px(12.)).child("Press the new keys…")))
                        .when(!recording && a.keys.is_empty(), |d| d.child(div().text_size(px(12.)).text_color(t.fa).child("none")))
                        .when(!recording, |d| d.children(a.keys.iter().map(|k| kbd(t, keymap::label(k))))))
                    .child(div().flex().gap(px(4.))
                        .child(b(format!("sc-change-{i}"), if recording { "Cancel" } else { "Change" }).on_click(cx.listener(move |w, _, _, cx| { w.keys.rec_first = None; w.key_rec = if w.key_rec.as_deref() == Some(id1.as_str()) { None } else { Some(id1.clone()) }; w.redraw(OVER, cx); })))
                        .when(!a.keys.is_empty() && !recording, |d| d.child(b(format!("sc-clear-{i}"), "Clear").on_click(cx.listener(move |w, _, _, cx| w.set_shortcut(&id2, None, cx)))))
                        .when(is_changed && !recording, |d| d.child(b(format!("sc-reset-{i}"), "Reset").on_click(cx.listener(move |w, _, _, cx| w.reset_shortcut(Some(&id3), cx)))))))
                .when_some(fkey_hint, |d, h| d.child(div().relative().child(probe(format!("sc-fkey-{i}"))).text_size(px(12.)).text_color(t.fa).child(h)))
                .when(!notes.is_empty(), |d| d.child(div().relative().child(probe(format!("sc-note-{i}"))).text_size(px(12.)).text_color(t.amber).child(notes.join(" · ")))));
        }
        if shown == 0 { col = col.child(div().py(px(10.)).text_size(px(13.)).text_color(t.mu).child("No action matches")); }
        col.into_any_element()
    }
}

/// The editor's view: ⌘-click adds a cursor when Settings → Shortcuts says so; otherwise the
/// editor's own ⌘-click (go to the definition) stays.
pub fn cmd_click<E: InteractiveElement>(el: E) -> E {
    el.capture_any_mouse_down(|e, window, cx| {
        let left = e.button == gpui_kit::MouseButton::Left;
        let cmd = CMD_CLICK_CURSOR.with(|c| c.get()) && left && e.modifiers.platform && !e.modifiers.alt;
        let alt_shift = ALT_SHIFT_CURSOR.with(|c| c.get()) && left && e.modifiers.alt && e.modifiers.shift && !e.modifiers.platform;
        if !cmd && !alt_shift { return }
        cx.stop_propagation();
        // the editor's own ⌥-click (add a cursor) with the same press
        let mut ev = e.clone(); ev.modifiers.platform = false; ev.modifiers.alt = true; if alt_shift { ev.modifiers.shift = false; }
        let up = gpui_kit::MouseUpEvent { button: ev.button, position: ev.position, modifiers: ev.modifiers, click_count: ev.click_count };
        window.defer(cx, move |window, cx| { window.dispatch_event(gpui_kit::PlatformInput::MouseDown(ev), cx); window.dispatch_event(gpui_kit::PlatformInput::MouseUp(up), cx); });
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    /// 0.9.1 (REGRESSIONS #...: the web view's keys): while a page shows, ⌘T ⌘L ⌘R ⌘[ ⌘] (and ⌘D) stay the browser's
    /// in every preset: a shortcut of Tern's on one of them (VS Code's ⌘T Go to Symbol, JetBrains' ⌘[ / ⌘] Back /
    /// Forward) gives it to the page; an editor command on one (Tern classic's ⌘L Go to Line, ⌘R Replace) acts only in
    /// a code editor, and the web view's own binding takes the key. Without a page the shortcut runs as always.
    #[test]
    fn the_web_view_keeps_its_keys_in_every_preset() {
        for (p, name, _) in keymap::PRESETS {
            let m = keymap::build_for(p, &Default::default());
            for (combo, cmd) in WEB_KEYS.iter() {
                let holder = m.iter().find(|a| a.keys.iter().any(|k| k == combo));
                match holder {
                    Some(a) if !crate::ui::actions::of_editor(a.id) => {
                        assert_eq!(web_key(combo, a.id, true), Some(cmd.clone()), "{name}: {combo} ({}) in the web view", a.id);
                        assert_eq!(web_key(combo, a.id, false), None, "{name}: {combo} without a page is {}", a.id);
                    }
                    _ => {
                        if let Some(a) = holder { assert_eq!(web_key(combo, a.id, true), None, "{name}: {combo} is the editor's {} in a code editor", a.id); }
                        let k = keymap::to_gpui(combo).unwrap();
                        assert!(crate::ui::webpanel::KEYS.contains(&k.as_str()), "{name}: the web view binds {k} itself");
                    }
                }
            }
        }
        assert_eq!(web_key("meta+t", "GotoSymbol", true), Some(WebCmd::NewTab), "VS Code's ⌘T");
        assert_eq!(web_key("meta+[", "Back", true), Some(WebCmd::Back), "JetBrains' ⌘[");
        assert_eq!(web_key("meta+]", "Forward", true), Some(WebCmd::Forward));
        assert_eq!(web_key("meta+l", "GotoLine", true), None, "classic's ⌘L: the editor's, the page's binding takes it");
        for k in ["meta+t", "meta+l", "meta+r", "meta+[", "meta+]"] { assert!(WEB_KEYS.iter().any(|w| w.0 == k)); }
    }
}
