//! (0.8.5) Packages and runtimes in the window: the "Install dependencies" bar above the editor, the ▶ row of a
//! package.json's or composer.json's scripts, the Add / Remove package dialog, Check for outdated packages, the
//! Runtimes section of Settings, and the card that asks before a big language-helper download. What they show is
//! read where the project is (core/packages.rs, core/runtimes.rs; another machine's through its link), in the
//! background; every command runs in a terminal tab the user watches, on that machine.
use crate::core::packages::Manager;
use crate::core::runtimes::{self, Report};
use crate::theme::{Theme, MONO};
use crate::ui::kit::*;
use crate::ui::shell::Workspace;
use gpui_component::input::Input;
use gpui_component::Sizable;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, FontWeight, SharedString, Window};
use crate::ui::kit::px;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct PkgUi {
    /// each project's package managers as last read (when), and those being read
    pub managers: HashMap<String, (std::time::Instant, Vec<Manager>)>,
    pub pending: HashSet<String>,
    /// each project's runtimes (Settings → Runtimes), and those being read
    pub rt: HashMap<String, Result<Report, String>>,
    pub rt_pending: HashSet<String>,
    /// the Add / Remove package dialog: the manager picked and "Dev dependency"
    pub dlg_mgr: String,
    pub dlg_dev: bool,
    /// a runtime's path typed in Settings, chosen at the next frame
    pub later: Option<(&'static str, Option<String>)>,
    /// (0.9.1) the Add Package dialog's search: the lookup's number (an older answer is dropped), what was looked
    /// up and its answer, a lookup on its way, the name just chosen (not looked up again)
    pub sgen: u64,
    pub sres: Option<(String, Result<Vec<crate::core::pkgsearch::Found>, String>)>,
    pub searching: bool,
    pub chosen: String,
    /// (0.9.1) each project's runtimes in a few words for the status bar ("JDK 21 · Node 20"), and whether one is
    /// missing: made when they are read
    pub rt_label: HashMap<String, (String, bool)>,
    /// Settings → Runtimes reads them again each time it is opened (a choice made meanwhile by Claude or another
    /// device shows): the popup it was read for, and a project to read again once the reading on its way is done
    pub rt_view_for: Option<gpui_kit::FocusHandle>,
    pub rt_again: HashSet<String>,
}

/// The name in what is typed for a package (its version left out: `lodash@^4`, `symfony/console:^6`, `requests>=2`).
pub fn name_part(word: &str) -> &str {
    let cut = word.char_indices().find(|(i, c)| ":<>=~!; ".contains(*c) || (*c == '@' && *i > 0)).map(|x| x.0).unwrap_or(word.len());
    &word[..cut]
}

impl Workspace {
    /// Every frame: the active project's package managers are read again when older than 30 s (a minute on another
    /// machine), in the background; an open package.json / composer.json gets its scripts (Run tasks).
    pub fn pkg_tick(&mut self, cx: &mut Context<Self>) {
        self.rt_apply_later(cx);
        let Some(p) = self.project() else { return };
        // (0.9.1) the status bar's Runtimes button: the project's runtimes read once, in the background
        if !self.pkg.rt.contains_key(&p.root) && !self.pkg.rt_pending.contains(&p.root) { self.rt_load(cx); }
        let Some(p) = self.project().cloned() else { return };
        let remote = crate::core::remote::is_remote(&p.root);
        let old = self.pkg.managers.get(&p.root).is_none_or(|(t, _)| t.elapsed() > std::time::Duration::from_secs(if remote { 60 } else { 30 }));
        if old && !self.pkg.pending.contains(&p.root) { self.pkg_load(&p.root, cx); }
        if p.active.as_deref().is_some_and(|a| is_scripts_file(&p.root, a)) && !self.run_info.contains_key(&p.root) && !self.pkg.pending.contains(&format!("run:{}", p.root)) {
            self.pkg.pending.insert(format!("run:{}", p.root)); self.load_run_info(cx);
        }
    }
    pub fn pkg_load(&mut self, root: &str, cx: &mut Context<Self>) {
        let root = root.to_string(); self.pkg.pending.insert(root.clone());
        cx.spawn(async move |w, cx| {
            let r2 = root.clone();
            let got = cx.background_executor().spawn(async move { crate::core::packages::detect_any(&r2) }).await;
            let _ = w.update(cx, |w, cx| { w.pkg.pending.remove(&root);
                // (another machine away: tried again at the next look, nothing shown meanwhile)
                w.pkg.managers.insert(root, (std::time::Instant::now(), got.unwrap_or_default())); cx.notify(); });
        }).detach();
    }
    fn pkg_list(&self) -> Option<Vec<Manager>> { let p = self.project()?; self.pkg.managers.get(&p.root).map(|x| x.1.clone()) }
    /// A command of the project's package managers in a terminal tab (the project's runtimes set up there).
    pub fn pkg_run(&mut self, title: &str, cmd: &str, cx: &mut Context<Self>) {
        self.run_in_terminal(title, cmd, cx);
        // looked at again when it ends (on_term) and now
        if let Some(r) = self.project().map(|p| p.root.clone()) { self.pkg.managers.remove(&r); }
    }
    /// Install dependencies: each manager whose packages are missing or out of date; none: the first that can.
    pub fn pkg_install_all(&mut self, cx: &mut Context<Self>) {
        let Some(ms) = self.pkg_list() else { self.flash("Looking at the project's packages… try again in a moment", cx); return };
        let mut todo: Vec<Manager> = ms.iter().filter(|m| m.needs_install()).cloned().collect();
        if todo.is_empty() { todo = ms.iter().find(|m| !m.install.is_empty()).cloned().into_iter().collect(); }
        if todo.is_empty() { self.flash("No package manager found in this project", cx); return }
        for m in todo { self.pkg_run(&format!("Install dependencies ({})", m.name), &m.install, cx); }
    }
    pub fn pkg_outdated(&mut self, cx: &mut Context<Self>) {
        let Some(ms) = self.pkg_list() else { self.flash("Looking at the project's packages… try again in a moment", cx); return };
        let todo: Vec<Manager> = ms.into_iter().filter(|m| !m.outdated.is_empty()).collect();
        if todo.is_empty() { self.flash("None of this project's package managers can list outdated packages", cx); return }
        for m in todo { self.pkg_run(&format!("Outdated packages ({})", m.name), &m.outdated, cx); }
    }

    /// The bar above the editor: a manager's packages are missing or older than its lockfile.
    pub fn deps_bar(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.project()?;
        let ms = self.pkg.managers.get(&p.root)?.1.clone();
        let m = ms.into_iter().find(|m| m.needs_install() && m.sig != p.deps_dismissed)?;
        let (id, sig) = (m.id.clone(), m.sig.clone());
        // (the top of the file tree, or above the editor when the tree is hidden: narrow, so the words wrap)
        Some(div().id("deps-bar").relative().child(probe("deps-bar")).flex_none().flex().flex_col().gap(px(6.)).px(px(12.)).py(px(8.)).text_size(px(12.5)).border_b_1().border_color(t.bd).bg(t.amber.opacity(0.10))
            .child(div().flex().items_start().gap(px(8.)).child(div().pt(px(2.)).child(icon("box", 13., t.amber))).child(div().flex_1().min_w_0().text_color(t.tx).child(format!("{} dependencies are not installed: {}", m.name, m.why))))
            .child(div().flex().flex_wrap().items_center().gap(px(8.))
                .child(primary(t).id("deps-install").relative().child(probe("deps-install")).flex().items_center().child("Install dependencies")
                    .tooltip({ let c = m.install.clone(); move |window, cx| gpui_component::tooltip::Tooltip::new(format!("Runs {c} in a terminal tab")).build(window, cx) })
                    .on_click(cx.listener(move |w, _, _, cx| { if let Some(m) = w.pkg_list().and_then(|ms| ms.into_iter().find(|x| x.id == id)) { w.pkg_run(&format!("Install dependencies ({})", m.name), &m.install, cx); } })))
                .child(ghost(t).id("deps-dismiss").relative().child(probe("deps-dismiss")).flex().items_center().child("Dismiss")
                    .on_click(cx.listener(move |w, _, _, cx| { if let Some(p) = w.project_mut() { p.deps_dismissed = sig.clone(); } w.persist(); cx.notify(); })))
                .child(div().font_family(MONO).text_color(t.fa).child(m.install.clone())))
            .into_any_element())
    }

    /// Above a project's package.json / composer.json: its scripts, each with ▶ (as Run Tasks runs them).
    pub fn scripts_row(&self, t: &Theme, path: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.project()?;
        if !is_scripts_file(&p.root, path) { return None }
        let composer = path.ends_with("/composer.json");
        let tasks: Vec<crate::core::tasks::RunTask> = self.run_tasks().into_iter().filter(|x| if composer { x.cmd.starts_with("composer run ") } else { x.id.starts_with("script:") }).collect();
        if tasks.is_empty() { return None }
        Some(div().id("scripts-row").relative().child(probe("scripts-row")).flex_none().flex().flex_wrap().items_center().gap(px(6.)).px(px(16.)).py(px(5.)).text_size(px(12.5)).border_b_1().border_color(t.bd)
            .child(div().text_color(t.fa).mr(px(4.)).child("Scripts"))
            .children(tasks.into_iter().map(|task| { let name = task.cmd.rsplit(' ').next().unwrap_or("").to_string(); let pid = format!("script-run:{name}");
                div().id(SharedString::from(pid.clone())).relative().child(probe(pid)).cursor_pointer().h(px(24.)).px(px(8.)).flex().items_center().gap(px(5.)).rounded(px(6.)).bg(t.chip).text_color(t.tx).hover(|s| s.bg(t.hover))
                    .child(icon("play", 10., t.green)).child(div().font_family(MONO).child(name.clone()))
                    .tooltip({ let c = task.cmd.clone(); move |window, cx| gpui_component::tooltip::Tooltip::new(format!("Run {c}")).build(window, cx) })
                    .on_click({ let task = task.clone(); cx.listener(move |w, _, _, cx| w.pick_run(task.clone(), cx)) })
                    .into_any_element() }))
            .into_any_element())
    }

    // ------------------------------------------------------------------------------------------- Add / Remove package
    /// The managers that can add (or remove) packages.
    fn pkg_dialog_managers(&self) -> Vec<Manager> { self.pkg_list().unwrap_or_default().into_iter().filter(|m| !m.add.is_empty()).collect() }
    pub fn pkg_dialog_open(&mut self, remove: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(r) = self.project().map(|p| p.root.clone()) { if !self.pkg.managers.contains_key(&r) && !self.pkg.pending.contains(&r) { self.pkg_load(&r, cx); } }
        self.pkg.dlg_dev = false; self.pkg.dlg_mgr = self.pkg_dialog_managers().first().map(|m| m.id.clone()).unwrap_or_default();
        self.pkg.sgen += 1; self.pkg.sres = None; self.pkg.searching = false; self.pkg.chosen.clear();
        self.open_overlay(if remove { "pkgremove" } else { "pkgadd" }, window, cx);
    }
    /// The registry the dialog's manager looks names up in (None: Maven, Gradle, Bundler: only typing).
    fn pkg_registry(&self) -> Option<&'static str> {
        let ms = self.pkg_dialog_managers();
        let m = ms.iter().find(|m| m.id == self.pkg.dlg_mgr).or(ms.first())?;
        crate::core::pkgsearch::registry_of(&m.id)
    }
    /// What the search looks up: the last name typed (several can be added at once).
    fn pkg_query(&self, cx: &gpui_kit::App) -> String {
        let v = self.overlay.as_ref().and_then(|o| o.input.as_ref()).map(|i| i.read(cx).value().to_string()).unwrap_or_default();
        if v.ends_with(char::is_whitespace) { return String::new() }
        name_part(v.split_whitespace().last().unwrap_or("")).to_string()
    }
    /// The name box changed (or the manager): looked up a moment later, where the project is, in the background; a
    /// newer key press takes its place (its answer is the one shown).
    pub fn pkg_search_changed(&mut self, cx: &mut Context<Self>) {
        self.pkg.sgen += 1; let g = self.pkg.sgen;
        let q = self.pkg_query(cx);
        let (Some(reg), Some(root)) = (self.pkg_registry(), self.project().map(|p| p.root.clone())) else { self.pkg.sres = None; self.pkg.searching = false; cx.notify(); return };
        if q.is_empty() || q == self.pkg.chosen { self.pkg.searching = false; if q.is_empty() { self.pkg.sres = None; } cx.notify(); return }
        self.pkg.searching = true;
        cx.notify();
        cx.spawn(async move |w, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(300)).await;
            if w.update(cx, |w, _| w.pkg.sgen != g).unwrap_or(true) { return }
            let r = { let (root, q) = (root.clone(), q.clone()); cx.background_executor().spawn(async move { crate::core::pkgsearch::search_any(&root, reg, &q) }).await };
            let _ = w.update(cx, |w, cx| { if w.pkg.sgen != g { return } w.pkg.searching = false; w.pkg.sres = Some((q, r)); if let Some(o) = w.overlay.as_mut() { o.sel = 0; } cx.notify(); });
        }).detach();
    }
    pub fn pkg_results_len(&self) -> usize { match &self.pkg.sres { Some((_, Ok(v))) if !self.pkg.searching => v.len(), _ => 0 } }
    /// A package chosen from the search: its name in the box, in place of the name being typed.
    pub fn pkg_choose(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.pkg.sres.as_ref().and_then(|r| r.1.as_ref().ok()).and_then(|v| v.get(i)).map(|f| f.name.clone()) else { return };
        let Some(inp) = self.overlay.as_ref().and_then(|o| o.input.clone()) else { return };
        let v = inp.read(cx).value().to_string();
        let mut words: Vec<&str> = v.split_whitespace().collect();
        if !v.ends_with(char::is_whitespace) { words.pop(); }
        let text = words.into_iter().chain(std::iter::once(name.as_str())).collect::<Vec<_>>().join(" ");
        self.pkg.chosen = name;
        self.pkg.sres = None;
        inp.update(cx, |s, cx| { s.set_value(text.clone(), window, cx); let e = s.value().len(); s.set_selected_range(e..e, cx); s.focus(window, cx); });
        cx.notify();
    }
    /// Enter: the package picked with the arrow keys, or Add.
    pub fn pkg_dialog_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pick = self.overlay.as_ref().filter(|o| o.kind == "pkgadd" && o.sr.picked).map(|o| o.sel);
        match pick { Some(i) if i < self.pkg_results_len() => { if let Some(o) = self.overlay.as_mut() { o.sr.picked = false; } self.pkg_choose(i, window, cx) } _ => self.pkg_dialog_go(cx) }
    }
    pub fn pkg_dialog_go(&mut self, cx: &mut Context<Self>) {
        let Some(o) = self.overlay.as_ref() else { return };
        let remove = o.kind == "pkgremove";
        let names = o.input.as_ref().map(|i| i.read(cx).value().trim().to_string()).unwrap_or_default();
        if names.is_empty() { self.flash("Type a package name", cx); return }
        let ms = self.pkg_dialog_managers();
        let Some(m) = ms.iter().find(|m| m.id == self.pkg.dlg_mgr).or(ms.first()).cloned() else { self.flash("No package manager here can add packages", cx); return };
        let cmd = if remove { m.remove_cmd(&names) } else { m.add_cmd(&names, self.pkg.dlg_dev) };
        let Some(cmd) = cmd else { return };
        self.overlay = None;
        self.pkg_run(&format!("{} {names}", if remove { "Remove" } else { "Add" }), &cmd, cx);
        cx.notify();
    }
    pub fn pkg_dialog_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(o) = self.overlay.as_ref() else { return div().into_any_element() };
        let remove = o.kind == "pkgremove"; let inp = o.input.clone().unwrap();
        let loading = self.pkg_list().is_none();
        let ms = self.pkg_dialog_managers();
        let cur = ms.iter().find(|m| m.id == self.pkg.dlg_mgr).or(ms.first()).cloned();
        let names = inp.read(cx).value().trim().to_string();
        let preview = cur.as_ref().and_then(|m| if remove { m.remove_cmd(if names.is_empty() { "<name>" } else { &names }) } else { m.add_cmd(if names.is_empty() { "<name>" } else { &names }, self.pkg.dlg_dev) });
        let other = self.pkg_list().unwrap_or_default().into_iter().filter(|m| m.add.is_empty()).map(|m| m.name).collect::<Vec<_>>();
        div().w(fit_w(520.)).bg(t.modal).border_1().border_color(t.bd2).rounded(px(16.)).shadow_lg().flex().flex_col().overflow_hidden()
            .child(div().h(px(48.)).flex().items_center().px(px(16.)).border_b_1().border_color(t.bd).font_weight(FontWeight::SEMIBOLD).child(if remove { "Remove Package" } else { "Add Package" }))
            .child(div().p(px(16.)).flex().flex_col().gap(px(10.))
                .child(Input::new(&inp))
                .when(ms.len() > 1, |d| d.child(div().flex().flex_wrap().items_center().gap(px(6.)).child(div().text_size(px(12.5)).text_color(t.fa).child("With"))
                    .children(ms.iter().map(|m| { let on = cur.as_ref().is_some_and(|c| c.id == m.id); let id = m.id.clone(); let pid = format!("pkg-mgr-{}", m.id);
                        div().id(SharedString::from(pid.clone())).relative().child(probe(pid)).cursor_pointer().h(px(24.)).px(px(10.)).flex().items_center().rounded(px(7.)).text_size(px(12.5)).when(on, |d| d.bg(t.sel).text_color(t.tx)).when(!on, |d| d.bg(t.chip).text_color(t.mu))
                            .child(m.name.clone()).on_click(cx.listener(move |w, _, _, cx| { w.pkg.dlg_mgr = id.clone(); w.pkg_search_changed(cx); cx.notify(); })) }))))
                .when(!remove, |d| d.children(self.pkg_search_view(t, cx)))
                .when(!remove && cur.as_ref().is_some_and(|m| !m.add_dev.is_empty()), |d| { let on = self.pkg.dlg_dev;
                    d.child(div().id("pkg-dev").relative().child(probe("pkg-dev")).cursor_pointer().flex().items_center().gap(px(8.)).text_size(px(13.))
                        .child(div().size(px(16.)).rounded(px(4.)).border_1().border_color(if on { t.clay } else { t.bd2 }).when(on, |d| d.bg(t.clay)).flex().items_center().justify_center().when(on, |d| d.child(icon("check", 11., t.on_clay))))
                        .child("Dev dependency").on_click(cx.listener(|w, _, _, cx| { w.pkg.dlg_dev = !w.pkg.dlg_dev; cx.notify(); }))) })
                .child(div().text_size(px(12.5)).text_color(t.fa).font_family(MONO).child(match (&preview, loading) { (_, true) => "Looking at the project's packages…".to_string(), (Some(c), _) => format!("Runs: {c}"), (None, _) => format!("No package manager here can {} packages{}", if remove { "remove" } else { "add" }, if other.is_empty() { String::new() } else { format!(" ({}: edit its build file)", other.join(", ")) }) }))
                .child(div().flex().justify_end().gap(px(8.)).child(ghost(t).id("pkg-cancel").relative().child(probe("pkg-cancel")).flex().items_center().child("Cancel").on_click(cx.listener(|w, _, _, cx| { w.overlay = None; cx.notify(); })))
                    .child(primary(t).id("pkg-go").relative().child(probe("pkg-go")).flex().items_center().child(if remove { "Remove" } else { "Add" }).on_click(cx.listener(|w, _, _, cx| w.pkg_dialog_go(cx))))))
            .into_any_element()
    }

    /// Under the name box: what the registry has for the name being typed (a tap puts it in the box), or why not.
    fn pkg_search_view(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let reg = self.pkg_registry()?;
        let rname = crate::core::pkgsearch::registry_name(reg);
        let q = self.pkg_query(cx);
        let sel = self.overlay.as_ref().filter(|o| o.sr.picked).map(|o| o.sel);
        let note = |text: String, c| div().id("pkg-search-note").relative().child(probe("pkg-search-note")).text_size(px(12.5)).text_color(c).child(text).into_any_element();
        if self.pkg.searching { return Some(div().flex().items_center().gap(px(8.)).text_size(px(12.5)).text_color(t.mu).child(spin(11., t.mu)).child(format!("Looking up {q} on {rname}…")).into_any_element()) }
        let Some((asked, r)) = self.pkg.sres.as_ref().filter(|r| r.0 == q) else {
            // (the name just chosen from the list: nothing more to say)
            return (q.is_empty() || q != self.pkg.chosen).then(|| note(if crate::core::pkgsearch::exact_only(reg) { format!("Type a package's whole name: it is looked up on {rname} (it has no search)") } else { format!("Type to search {rname}") }, t.fa))
        };
        Some(match r {
            Err(e) => note(e.clone(), t.red),
            Ok(v) if v.is_empty() => note(if crate::core::pkgsearch::exact_only(reg) { format!("No package named {asked} on {rname}: Add uses the name as typed") } else { format!("Nothing found on {rname}: Add uses the name as typed") }, t.mu),
            Ok(v) => div().id("pkg-results").flex().flex_col().max_h(px(260.)).overflow_y_scroll().rounded(px(10.)).border_1().border_color(t.bd)
                .children(v.iter().enumerate().map(|(i, f)| { let pid = format!("pkg-res-{i}"); let on = sel == Some(i);
                    div().id(SharedString::from(pid.clone())).relative().child(probe(pid)).flex_none().cursor_pointer().flex().flex_col().gap(px(2.)).px(px(10.)).py(px(6.)).when(on, |d| d.bg(t.sel)).hover(|s| s.bg(t.hover))
                        .child(div().flex().items_center().gap(px(8.)).child(div().font_weight(FontWeight::SEMIBOLD).font_family(MONO).text_size(px(13.)).child(f.name.clone())).when(!f.version.is_empty(), |d| d.child(div().text_size(px(12.)).text_color(t.fa).font_family(MONO).child(f.version.clone()))))
                        .when(!f.description.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(t.mu).overflow_hidden().whitespace_nowrap().text_ellipsis().child(f.description.clone())))
                        .on_click(cx.listener(move |w, _, window, cx| w.pkg_choose(i, window, cx)))
                        .into_any_element() }))
                .into_any_element(),
        })
    }

    // ------------------------------------------------------------------------------------------- runtimes
    /// The active project's runtimes, read where it is (an older project's JDK / SDK path moves into them there).
    pub fn rt_load(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.project().cloned() else { return };
        if self.pkg.rt_pending.contains(&p.root) { return }
        self.pkg.rt_pending.insert(p.root.clone());
        let remote = crate::core::remote::is_remote(&p.root);
        let global = if remote { (String::new(), String::new()) } else { (self.saved.settings.java_home.clone(), self.saved.settings.android_home.clone()) };
        let legacy = (p.java_home.clone(), p.android_home.clone());
        let root = p.root.clone();
        cx.spawn(async move |w, cx| {
            let (r2, l2) = (root.clone(), legacy.clone());
            let got = cx.background_executor().spawn(async move { runtimes::report_any(&r2, (&global.0, &global.1), (l2.0.as_deref(), l2.1.as_deref())) }).await;
            let _ = w.update(cx, |w, cx| { w.pkg.rt_pending.remove(&root);
                let again = w.pkg.rt_again.remove(&root);
                // moved into the runtimes there: no longer kept with the project
                if got.as_ref().is_ok_and(|r| r.moved) && (legacy.0.is_some() || legacy.1.is_some()) { if let Some(p) = w.saved.projects.iter_mut().find(|p| p.root == root) { p.java_home = None; p.android_home = None; } w.persist(); }
                // the status bar's words for them, made once here (never while drawing)
                match got.as_ref().ok().and_then(runtimes::summary) { Some(l) => { w.pkg.rt_label.insert(root.clone(), l); } None => { w.pkg.rt_label.remove(&root); } }
                w.pkg.rt.insert(root, got); cx.notify();
                // (Settings → Runtimes opened while this was being read: read again for it)
                if again { w.rt_load(cx); } });
        }).detach();
    }
    /// The status bar's Runtimes button: what the project uses ("JDK 21 · Node 20"); a tap opens Settings → Runtimes.
    pub fn runtimes_chip(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.project()?;
        let (label, missing) = self.pkg.rt_label.get(&p.root)?.clone();
        Some(div().id("st-runtimes").relative().child(probe("st-runtimes")).cursor_pointer().flex().items_center().gap(px(6.)).px(px(6.)).h(px(22.)).rounded(px(6.)).hover(|s| s.bg(t.hover).text_color(t.tx))
            .when(missing, |d| d.text_color(t.amber)).child(icon("box", 12., if missing { t.amber } else { t.mu })).child(label)
            .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(if missing { "A runtime this project needs is missing: open Settings → Runtimes to fix it" } else { "This project's runtimes: open Settings → Runtimes" }).build(window, cx))
            .on_click(cx.listener(|w, _, window, cx| { w.open_overlay("settings", window, cx); if let Some(o) = w.overlay.as_mut() { o.tab = "runtimes".into(); } cx.notify(); }))
            .into_any_element())
    }
    /// Choose a runtime for the project (None: automatic), where the project is.
    pub fn set_runtime(&mut self, kind: &str, path: Option<String>, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let k = kind.to_string();
        cx.spawn(async move |w, cx| {
            let (r2, k2, p2) = (root.clone(), k.clone(), path.clone());
            let res = cx.background_executor().spawn(async move { runtimes::set_any(&r2, &k2, p2.as_deref()) }).await;
            let _ = w.update(cx, |w, cx| {
                match res { Ok(()) => w.flash(&format!("{} of this project: {} — new terminals, Run tasks and package commands use it", runtimes::name_of(&k), path.as_deref().unwrap_or("automatic")), cx), Err(e) => w.flash(&e, cx) }
                // the toolchain chips of Run tasks and the list: read again
                w.run_info.remove(&root); w.rt_load(cx);
            });
        }).detach();
    }
    /// Settings → Runtimes: the project's list (each runtime, its version, the choice, a fix when missing).
    pub fn runtimes_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(p) = self.project().cloned() else { return vec![div().text_color(t.mu).child("Open a project to see its runtimes").into_any_element()] };
        let opened = self.overlay.as_ref().map(|o| o.focus.clone());
        if !self.pkg.rt.contains_key(&p.root) || opened != self.pkg.rt_view_for {
            self.pkg.rt_view_for = opened;
            if self.pkg.rt_pending.contains(&p.root) { self.pkg.rt_again.insert(p.root.clone()); } else { self.rt_load(cx); }
        }
        let remote = crate::core::remote::is_remote(&p.root);
        let mut out: Vec<AnyElement> = vec![];
        out.push(div().mt(px(6.)).mb(px(4.)).flex().items_center().gap(px(10.)).text_size(px(13.)).text_color(t.mu)
            .child(div().flex_1().child(format!("This project: {}{}. Each runtime is found {} with its version; Auto uses the one found first. Terminals, Run tasks, Claude, package commands and language helpers of the project use the one chosen here.", p.name, if remote { " (on another machine: found and run there)" } else { "" }, if remote { "on that machine" } else { "on this Mac" })))
            .child(ghost(t).id("rt-refresh").relative().child(probe("rt-refresh")).flex().items_center().child(if self.pkg.rt_pending.contains(&p.root) { "Looking…" } else { "Look again" }).on_click(cx.listener(|w, _, _, cx| { if let Some(r) = w.project().map(|p| p.root.clone()) { w.pkg.rt.remove(&r); } w.rt_load(cx); cx.notify(); })))
            .into_any_element());
        let rep = match self.pkg.rt.get(&p.root).cloned() {
            None => { out.push(div().py(px(10.)).text_color(t.mu).child("Looking for runtimes…").into_any_element()); return out }
            Some(Err(e)) => { out.push(div().py(px(10.)).text_color(t.red).child(format!("Could not read them: {e}")).into_any_element()); return out }
            Some(Ok(r)) => r,
        };
        let mut list: Vec<runtimes::Runtime> = rep.runtimes.iter().filter(|x| x.used || !x.options.is_empty() || !x.chosen.is_empty()).cloned().collect();
        list.sort_by_key(|x| !x.used);
        let absent: Vec<String> = rep.runtimes.iter().filter(|x| !x.used && x.options.is_empty() && x.chosen.is_empty()).map(|x| x.name.clone()).collect();
        for x in list {
            let kind = x.kind.clone();
            let label = format!("{}{}", x.name, if x.used { " · used by this project" } else { "" });
            let hint = match &x.current {
                Some(c) => format!("{}{} · {}{}", if c.version.is_empty() { String::new() } else { format!("{} · ", c.version) }, c.path, if x.chosen.is_empty() { format!("Auto ({})", c.from) } else { "chosen for this project".into() }, if x.wants.is_empty() { String::new() } else { format!(" · the project asks for {} ({})", x.wants, x.wants_from) }),
                None if !x.chosen.is_empty() => format!("The chosen {} is not there any more: {}", x.name, x.chosen),
                None => format!("Not found {}{}", if remote { "on that machine" } else { "on this Mac" }, if x.wants.is_empty() { String::new() } else { format!(" · the project asks for {} ({})", x.wants, x.wants_from) }),
            };
            let auto_on = x.chosen.is_empty();
            let mut chips = div().flex().flex_wrap().items_center().gap(px(4.)).p(px(2.)).rounded(px(9.)).bg(t.island2);
            let chip = |pid: String, text: String, on: bool| div().id(SharedString::from(pid.clone())).relative().child(probe(pid)).cursor_pointer().h(px(26.)).px(px(10.)).flex().items_center().rounded(px(7.)).text_size(px(12.5)).font_weight(FontWeight::MEDIUM).when(on, |d| d.bg(t.island).text_color(t.tx).shadow_sm()).when(!on, |d| d.text_color(t.mu)).child(text);
            { let k = kind.clone(); chips = chips.child(chip(format!("rt-{kind}-auto"), "Auto".into(), auto_on).on_click(cx.listener(move |w, _, _, cx| w.set_runtime(&k, None, cx)))); }
            for (i, o) in x.options.iter().enumerate().take(8) {
                let (k, path) = (kind.clone(), o.path.clone()); let on = x.chosen == o.path;
                chips = chips.child(chip(format!("rt-{kind}-{i}"), format!("{}{}", if o.version.is_empty() { o.path.rsplit('/').next().unwrap_or("").to_string() } else { o.version.clone() }, if o.from.is_empty() { String::new() } else { format!(" · {}", o.from) }), on)
                    .tooltip({ let p = o.path.clone(); move |window, cx| gpui_component::tooltip::Tooltip::new(p.clone()).build(window, cx) })
                    .on_click(cx.listener(move |w, _, _, cx| w.set_runtime(&k, Some(path.clone()), cx))));
            }
            let path_in = self.rt_path_input(&kind, &x.chosen, window, cx);
            let ctl = div().flex().flex_col().items_end().gap(px(6.)).max_w_full().child(chips).when_some(path_in, |d, i| d.child(div().w(px(300.)).max_w_full().child(Input::new(&i).small())));
            out.push(div().id(SharedString::from(format!("rt-row-{kind}"))).relative().child(probe(format!("rt-row-{kind}"))).flex().flex_col().gap(px(3.)).border_b_1().border_color(t.bd).py(px(8.))
                .child(div().min_h(px(30.)).flex().flex_wrap().items_center().gap_x(px(14.)).gap_y(px(6.)).child(div().flex_1().min_w(px(160.)).child(label.clone())).child(div().relative().child(probe(format!("set-ctl:{label}"))).max_w_full().child(ctl)))
                .child(div().relative().child(probe(format!("set-hint:{label}"))).text_size(px(12.5)).text_color(if x.current.is_none() && x.used { t.amber } else { t.fa }).child(hint))
                // (0.9.1) why the project's own virtualenv is not its terminals' (broken, or the user's own kept)
                .when(!x.note.is_empty(), |d| d.child(div().relative().child(probe(format!("rt-note-{kind}"))).text_size(px(12.5)).text_color(t.amber).child(x.note.clone())))
                .when_some(x.suggest.clone(), |d, s| { let (k, path) = (kind.clone(), s.path.clone()); d.child(div().flex().items_center().gap(px(8.)).text_size(px(12.5)).text_color(t.amber).child(format!("The project asks for {} ({}): {} is here", x.wants, x.wants_from, s.version))
                    .child(ghost(t).id(SharedString::from(format!("rt-suggest-{kind}"))).relative().child(probe(format!("rt-suggest-{kind}"))).flex().items_center().child(format!("Use {}", s.version)).on_click(cx.listener(move |w, _, _, cx| w.set_runtime(&k, Some(path.clone()), cx))))) })
                .when_some(x.fix.clone(), |d, f| { let pid = format!("rt-fix-{kind}"); let (label, cmd, url) = (f.label.clone(), f.cmd.clone(), f.url.clone());
                    d.child(div().flex().flex_wrap().items_center().gap(px(8.)).text_size(px(12.5)).text_color(t.amber)
                        .child(if cmd.is_empty() { format!("{}: download it from {url}", f.label) } else { format!("Runs in a terminal tab{}: {cmd}", if remote { " on that machine" } else { "" }) })
                        .child(primary(t).id(SharedString::from(pid.clone())).relative().child(probe(pid)).flex().items_center().child(if cmd.is_empty() { format!("Download {}", x.name) } else { label.clone() })
                            .on_click(cx.listener(move |w, _, _, cx| { if cmd.is_empty() { cx.open_url(&url); } else { w.overlay = None; w.pkg_run(&label, &cmd, cx); if let Some(r) = w.project().map(|p| p.root.clone()) { w.pkg.rt.remove(&r); } } })))) })
                .into_any_element());
        }
        if !absent.is_empty() { out.push(div().py(px(8.)).text_size(px(12.5)).text_color(t.fa).child(format!("Not used by this project and not found {}: {}", if remote { "on that machine" } else { "on this Mac" }, absent.join(", "))).into_any_element()); }
        out
    }
    /// The path box of a runtime (Enter or leaving it saves; empty: Auto). One function per kind: Settings' boxes
    /// save through a plain function.
    fn rt_path_input(&mut self, kind: &str, cur: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui_kit::Entity<gpui_component::input::InputState>> {
        let save: fn(&mut Workspace, String) = match kind {
            "jdk" => |w, v| w.rt_set_later("jdk", v), "node" => |w, v| w.rt_set_later("node", v), "php" => |w, v| w.rt_set_later("php", v), "python" => |w, v| w.rt_set_later("python", v),
            "go" => |w, v| w.rt_set_later("go", v), "rust" => |w, v| w.rt_set_later("rust", v), "ruby" => |w, v| w.rt_set_later("ruby", v), "dotnet" => |w, v| w.rt_set_later("dotnet", v),
            "android" => |w, v| w.rt_set_later("android", v), "xcode" => |w, v| w.rt_set_later("xcode", v), _ => return None,
        };
        Some(self.setting_input(&format!("rtp-{kind}"), "or a path", cur.to_string(), save, window, cx))
    }
    /// (a path box saves without a Context: the choice is made at the next frame)
    fn rt_set_later(&mut self, kind: &'static str, path: String) { self.pkg.later = Some((kind, Some(path).filter(|p| !p.is_empty()))); }
    pub fn rt_apply_later(&mut self, cx: &mut Context<Self>) { if let Some((k, p)) = self.pkg.later.take() { self.set_runtime(k, p, cx); } }

    // ------------------------------------------------------------------------------------------- big helpers
    /// "Set up C/C++ support? Downloads clangd (about 100 MB)": a helper whose set-up is big is never downloaded by
    /// itself; this card asks (Not now: not again for that language until set up from Settings → Language servers).
    pub fn helper_card(&self, t: &Theme, path: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.project()?;
        let li = crate::core::lsp::lang_info(path)?;
        let what = crate::core::lsp_recipes::big_download(li.group)?;
        let st = self.lsp_status.get(&format!("{}::{}", p.root, li.group))?;
        if !matches!(st.1, crate::core::lsp::Status::Missing(_)) || self.saved.settings.lsp_not_now.iter().any(|g| g == li.group) || self.saved.settings.lsp_off.iter().any(|g| g == li.group) { return None }
        let lang = crate::core::lsp_recipes::recipe(li.group).map(|r| r.language).unwrap_or(li.label);
        let (g1, g2) = (li.group.to_string(), li.group.to_string());
        Some(div().id("lh-big").relative().child(probe("lh-big")).flex_none().flex().flex_wrap().items_center().gap(px(10.)).px(px(16.)).py(px(6.)).text_size(px(12.5)).border_b_1().border_color(t.bd).bg(t.clay.opacity(0.08))
            .child(div().flex_1().min_w(px(160.)).text_color(t.tx).child(format!("Set up {lang} support? Downloads {what}{}", if crate::core::remote::is_remote(&p.root) { ", on the other machine" } else { "" })))
            .child(primary(t).id("lh-big-setup").relative().child(probe("lh-big-setup")).flex().items_center().child("Set up").on_click(cx.listener(move |w, _, _, cx| w.install_helper(&g1, cx))))
            .child(ghost(t).id("lh-big-notnow").relative().child(probe("lh-big-notnow")).flex().items_center().child("Not now").on_click(cx.listener(move |w, _, _, cx| { if !w.saved.settings.lsp_not_now.contains(&g2) { w.saved.settings.lsp_not_now.push(g2.clone()); } w.persist(); cx.notify(); })))
            .into_any_element())
    }
}

/// A project's own package.json or composer.json (the files Run tasks reads scripts from).
pub fn is_scripts_file(root: &str, path: &str) -> bool { path == format!("{root}/package.json") || path == format!("{root}/composer.json") }
