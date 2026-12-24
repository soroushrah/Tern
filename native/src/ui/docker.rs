//! The Docker view: places on the left (this Mac, the other Mac of a remote project, servers over SSH) with their
//! containers grouped by compose project; on the right the place's overview (containers, images, volumes, networks) or a
//! container's details and actions (Logs and Shell open terminals, Run command…, Restart, Stop / Start, Remove, Ask
//! Claude), with its overview, recent logs and inspect. A place is read every few seconds while it is shown.
#[allow(unused_imports)] use crate::ui::parts::{OVER, VIEW};
use crate::core::docker::{Container, DockerOp, DockerServer, Snapshot};
use crate::theme::{Theme, MONO};
use crate::ui::kit::*;
use crate::ui::shell::Workspace;
use gpui_component::input::{Input, InputState};
use gpui_component::Sizable;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, FontWeight, SharedString, Window};
use crate::ui::kit::px;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct DockerState {
    /// the place shown: "here", "m:<id>" (a connected machine: the remote project's, or any other) or a server's id
    pub place: Option<String>,
    /// (0.11.1) Docker's own contexts on this device that reach another machine (read when the view opens)
    pub contexts: Vec<(String, String)>, pub contexts_at: Option<std::time::Instant>,
    pub snaps: HashMap<String, Result<Snapshot, String>>,
    pub loading: HashSet<String>,
    pub asked: HashMap<String, std::time::Instant>,
    /// the container shown (by name) in the place shown
    pub sel: Option<String>,
    /// the place overview's tab, the container's tab
    pub view: &'static str,
    pub detail: &'static str,
    pub logs: HashMap<String, Result<String, String>>,
    pub inspect: HashMap<String, Result<Value, String>>,
    pub search: Option<Entity<InputState>>,
    pub collapsed: HashSet<String>,
    /// "Run command…" in a container: its command box
    pub run: Option<(String, Entity<InputState>)>,
    /// a question before something that cannot be undone: (title, body, place, action, target)
    pub confirm: Option<(String, String, String, String, String)>,
    pub dlg: Option<ServerDlg>,
    /// actions running: target → what
    pub busy: HashMap<String, String>,
}
pub struct ServerDlg { pub editing: Option<String>, pub name: Entity<InputState>, pub host: Entity<InputState>, pub user: Entity<InputState>, pub port: Entity<InputState>, pub key: Entity<InputState>, pub pass: Entity<InputState>, pub test: Option<Result<String, String>>, pub testing: bool }

fn state_color(t: &Theme, s: &str) -> gpui_kit::Hsla { match s { "running" => t.green, "paused" | "restarting" => t.amber, "exited" | "dead" => t.fa, _ => t.mu } }

/// A row of the panel: a place, a group of containers that belong together, a container.
enum PanelRow { Place { pi: usize, key: String, name: String, sub: String, on: bool }, None, Group { gi: usize, name: String, key: String, up: usize, all: usize, closed: bool }, One { c: Container, /** in no group */ alone: bool } }
/// A cell of the overview's tables.
fn cell(x: String, w: f32) -> gpui_kit::Div { div().w(px(w)).flex_none().overflow_hidden().whitespace_nowrap().text_ellipsis().child(x) }

impl Workspace {
    /// The servers: Tern's, then (0.11.1) Docker's own contexts that none of them is
    fn dk_servers(&self) -> Vec<DockerServer> {
        let mut v = self.db.store.docker.clone();
        for (n, e) in &self.docker.contexts { if !v.iter().any(|s| &s.context == n) { v.push(DockerServer { id: format!("ctx:{n}"), name: n.clone(), host: e.clone(), context: n.clone(), ..Default::default() }); } }
        v
    }
    fn dk_remote_mac(&self) -> Option<String> { self.project().and_then(|p| crate::core::remote::split(&p.root).map(|x| x.0.to_string())) }
    /// The places, in order: this device, the machines (the active project's first, then every connected one: no
    /// project of it needs to be open, 0.13.0), servers.
    pub fn dk_places(&self) -> Vec<(String, String, String)> {
        let mut v = vec![("here".to_string(), "This device".to_string(), "Colima, OrbStack or Docker Desktop".to_string())];
        if let Some(mac) = self.dk_remote_mac() { let name = match self.remote.states.get(&mac) { Some(crate::core::remote::client::LinkState::Online { host, .. }) => host.clone(), _ => self.machine_label(&mac) }; v.push((format!("m:{mac}"), name, "this project's machine".into())); }
        for (id, name) in self.machines_online() { if self.dk_remote_mac().as_deref() != Some(id.as_str()) && !crate::core::remote::localengine::is_engine(&id) { v.push((format!("m:{id}"), name, "connected machine".into())); } }
        for s in self.dk_servers() { let sub = if s.id.starts_with("ctx:") { format!("context · {}", s.host) } else { format!("ssh {}{}{}", if s.user.is_empty() { String::new() } else { format!("{}@", s.user) }, s.host, if s.context.is_empty() { String::new() } else { format!(" · context {}", s.context) }) }; v.push((s.id.clone(), s.name.clone(), sub)); }
        v
    }
    fn dk_place(&self) -> String { self.docker.place.clone().filter(|p| self.dk_places().iter().any(|x| &x.0 == p)).unwrap_or_else(|| match self.dk_remote_mac() { Some(m) => format!("m:{m}"), None => "here".into() }) }
    /// Ask a place (on a background thread; the answer comes as tag `dk…`).
    pub fn dk_req(&mut self, tag: String, place: &str, op: DockerOp) {
        let server = self.dk_servers().into_iter().find(|s| s.id == place);
        let mac = place.strip_prefix("m:").map(str::to_string);
        std::thread::spawn(move || {
            let r = match (mac, server) {
                (Some(m), _) => crate::core::remote::call(&crate::core::remote::join(&m, "/"), "docker", serde_json::json!({"req": op})),
                (None, s) => crate::core::docker::exec(s.as_ref(), op),
            };
            crate::core::remote::emit_db(format!("dk\u{1}{tag}"), r);
        });
    }
    /// Read the place shown again (every few seconds while Docker is shown; `force`: now).
    pub fn dk_refresh(&mut self, force: bool) {
        // (0.11.1) Docker's own contexts, read at most once a minute (in the background)
        if std::env::var("TERN_NO_ENGINE").is_err() && self.docker.contexts_at.is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(60)) {
            self.docker.contexts_at = Some(std::time::Instant::now());
            std::thread::spawn(|| { let c = crate::core::docker::contexts(); crate::core::remote::emit_db("dk\u{1}contexts".into(), Ok(serde_json::json!(c))); });
        }
        let p = self.dk_place();
        if self.docker.loading.contains(&p) { return }
        if !force && self.docker.asked.get(&p).is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(3)) { return }
        self.docker.asked.insert(p.clone(), std::time::Instant::now());
        self.docker.loading.insert(p.clone());
        self.dk_req(format!("snap\u{1}{p}"), &p, DockerOp::Snapshot { stats: true });
        // the container shown: its logs too
        if let (Some(c), "logs") = (self.docker.sel.clone(), self.docker.detail) { self.dk_req(format!("logs\u{1}{p}\u{1}{c}"), &p, DockerOp::Logs { container: c, tail: 300 }); }
    }
    pub fn on_docker(&mut self, parts: &[&str], r: Result<Value, String>, cx: &mut Context<Self>) {
        match parts {
            ["contexts"] => { if let Ok(v) = r { self.docker.contexts = serde_json::from_value(v).unwrap_or_default(); } }
            ["snap", place] => { self.docker.loading.remove(*place); self.docker.snaps.insert(place.to_string(), r.and_then(|v| serde_json::from_value(v).map_err(|e| e.to_string()))); }
            ["logs", place, c] => { self.docker.logs.insert(format!("{place}\u{1}{c}"), r.map(|v| v.as_str().unwrap_or("").to_string())); }
            ["inspect", place, c] => { self.docker.inspect.insert(format!("{place}\u{1}{c}"), r); }
            ["act", place, target, what] => { self.docker.busy.remove(*target); match r { Ok(_) => self.flash(&format!("{what}: {target}"), cx), Err(e) => self.flash(&e, cx) } let _ = place; self.dk_refresh(true); }
            ["test"] => { if let Some(d) = self.docker.dlg.as_mut() { d.testing = false; d.test = Some(r.and_then(|v| serde_json::from_value::<Snapshot>(v).map_err(|e| e.to_string())).map(|s| format!("Docker {} · {} containers", s.version, s.containers.len()))); } }
            _ => {}
        }
        self.redraw(VIEW, cx);
    }
    fn dk_action(&mut self, place: &str, action: &str, target: &str, cx: &mut Context<Self>) {
        let what = match action { "start" => "Started", "stop" => "Stopped", "restart" => "Restarted", "rm" => "Removed", "rmi" => "Image removed", "volume_rm" => "Volume removed", x => x };
        self.docker.busy.insert(target.to_string(), action.to_string());
        if action == "rm" && self.docker.sel.as_deref() == Some(target) { self.docker.sel = None; }
        self.dk_req(format!("act\u{1}{place}\u{1}{target}\u{1}{what}"), place, DockerOp::Action { action: action.into(), target: target.into() });
        self.redraw(VIEW, cx);
    }
    /// A terminal running docker for that place: here (this Mac), on the other Mac, or here talking to a server over SSH.
    fn dk_terminal(&mut self, place: &str, title: &str, args: &str, cx: &mut Context<Self>) {
        let home = std::env::var("HOME").unwrap_or_default();
        match place {
            m if m.starts_with("m:") => { let id = &m[2..]; let cmd = format!("docker {args}");
                // the active project's machine: with its terminals; another machine: a tab in its home folder
                if self.dk_remote_mac().as_deref() == Some(id) { self.run_in_terminal(title, &cmd, cx); }
                else if let Some(crate::core::remote::client::LinkState::Online { home, .. }) = self.remote.states.get(id).cloned() { self.run_in_terminal_at(title, &cmd, &crate::core::remote::join(id, &home), cx); }
                else { self.flash("That machine is not connected", cx); } }
            "here" => { let cmd = crate::core::docker::terminal_cmd(None, args); self.run_in_terminal_at(title, &cmd, &home, cx); }
            id => { let s = self.dk_servers().into_iter().find(|s| s.id == id); let cmd = crate::core::docker::terminal_cmd(s.as_ref(), args); self.run_in_terminal_at(title, &cmd, &home, cx); }
        }
        cx.notify();
    }
    /// Ask Claude about a container, with its recent logs.
    fn dk_ask_claude(&mut self, place: &str, c: &Container, window: &mut Window, cx: &mut Context<Self>) {
        let pname = self.dk_places().into_iter().find(|p| p.0 == place).map(|p| p.1).unwrap_or_default();
        let logs = self.docker.logs.get(&format!("{place}\u{1}{}", c.name)).and_then(|r| r.as_ref().ok()).map(|l| l.lines().rev().take(60).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n")).unwrap_or_default();
        let text = format!("Look at the Docker container {} on {} (image {}, {}). {}Use Tern's Docker tools to read more (docker_logs, docker_inspect) and tell me what is wrong or what to do.", c.name, pname, c.image, c.status, if logs.is_empty() { String::new() } else { format!("Its last log lines:\n```\n{logs}\n```\n") });
        self.ask_claude(text, window, cx);
    }

    // ---------------------------------------------------------------- the view
    pub fn docker_panel(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.docker.search.is_none() { self.docker.search = Some(cx.new(|cx| InputState::new(window, cx).placeholder("Search containers"))); }
        self.dk_refresh(false);
        let place = self.dk_place();
        let q = self.docker.search.as_ref().map(|s| s.read(cx).value().to_lowercase()).unwrap_or_default();
        let mut rows: Vec<PanelRow> = vec![];
        for (pi, (key, name, sub)) in self.dk_places().into_iter().enumerate() {
            let on = key == place;
            rows.push(PanelRow::Place { pi, key: key.clone(), name, sub, on });
            // (0.10.0) "not reached" is under its name; why and what to do: once, in the view beside it
            let Some(Ok(s)) = self.docker.snaps.get(&key).filter(|_| on) else { continue };
            let mut groups: Vec<(String, Vec<&Container>)> = vec![];
            for c in s.containers.iter().filter(|c| q.is_empty() || c.name.to_lowercase().contains(&q) || c.image.to_lowercase().contains(&q)) {
                match groups.iter_mut().find(|g| g.0 == c.project) { Some(g) => g.1.push(c), None => groups.push((c.project.clone(), vec![c])) }
            }
            if s.containers.is_empty() { rows.push(PanelRow::None); }
            for (gi, (proj, cs)) in groups.into_iter().enumerate() {
                let gkey = format!("{key}\u{1}{proj}"); let closed = self.docker.collapsed.contains(&gkey); let alone = proj.is_empty();
                if !alone { rows.push(PanelRow::Group { gi, name: proj, key: gkey, up: cs.iter().filter(|c| c.state == "running").count(), all: cs.len(), closed }); }
                if !closed { rows.extend(cs.into_iter().map(|c| PanelRow::One { c: c.clone(), alone })); }
            }
        }
        let tt = *t;
        let list = long_rows("dk-list", rows, 29., move |w, _, r, _, cx| div().w_full().pb(px(1.)).child(w.dk_panel_row(&tt, r, cx)).into_any_element(), window, cx).size_full().p(px(6.));
        let allow = self.dk_allow_now();
        let seg3 = |id: &'static str, cur: u8, v: u8, l: &str| div().id(SharedString::from(format!("{id}-{v}"))).relative().child(probe(format!("{id}-{v}"))).cursor_pointer().h(px(22.)).px(px(8.)).flex().items_center().rounded(px(6.)).text_size(px(11.5)).when(cur == v, |d| d.bg(t.island).text_color(t.tx).shadow_sm()).when(cur != v, |d| d.text_color(t.mu)).child(l.to_string())
            .on_click(cx.listener(move |w, _, _, cx| { let mut a = w.dk_allow_now(); a.change = v; w.dk_allow(a); w.redraw(VIEW, cx); }));
        div().w(px(self.saved.layout.db)).flex_none().min_h_0().flex().flex_col().rounded(px(14.)).bg(t.island).border_1().border_color(t.bd).overflow_hidden()
            .child(div().h(px(44.)).flex_none().flex().items_center().gap(px(8.)).px(px(12.)).border_b_1().border_color(t.bd).child(icon("box", 15., t.blue)).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().font_weight(FontWeight::SEMIBOLD).child("Docker"))
                .child(div().id("dk-refresh").relative().child(probe("dk-refresh")).flex_none().cursor_pointer().size(px(26.)).flex().items_center().justify_center().rounded(px(7.)).hover(|s| s.bg(t.hover)).child(icon("reload", 13., t.mu)).on_click(cx.listener(|w, _, _, cx| { w.dk_refresh(true); w.redraw(VIEW, cx); })))
                .child(div().id("dk-add").relative().child(probe("dk-add")).flex_none().cursor_pointer().h(px(26.)).px(px(9.)).flex().items_center().gap(px(4.)).rounded(px(7.)).bg(t.chip).text_size(px(12.5)).hover(|s| s.bg(t.hover)).child(icon("plus", 12., t.mu)).child("Server")
                    .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Add a server whose Docker you reach over SSH").build(window, cx))
                    .on_click(cx.listener(|w, _, window, cx| w.dk_open_dialog(None, window, cx)))))
            .when_some(self.docker.search.clone(), |d, s| d.child(div().px(px(10.)).py(px(8.)).border_b_1().border_color(t.bd).child(Input::new(&s).small())))
            .child(div().flex_1().min_h_0().child(list))
            // what Claude may do with Docker
            .child(div().flex_none().border_t_1().border_color(t.bd).px(px(12.)).py(px(8.)).flex().flex_col().gap(px(6.)).text_size(px(12.))
                .child(div().flex().items_center().gap(px(8.)).child(div().flex_1().min_w_0().text_color(t.fa).child("Claude may see containers and logs"))
                    .child(div().id("dk-read").relative().child(probe("dk-read")).cursor_pointer().w(px(30.)).h(px(18.)).rounded(px(9.)).bg(if allow.read { t.green } else { t.bd2 }).flex().items_center().px(px(2.)).when(allow.read, |d| d.justify_end()).child(div().size(px(14.)).rounded(px(7.)).bg(gpui_kit::white()))
                        .on_click(cx.listener(|w, _, _, cx| { let mut a = w.dk_allow_now(); a.read = !a.read; w.dk_allow(a); w.redraw(VIEW, cx); }))))
                .child(div().flex().flex_wrap().items_center().gap(px(8.)).child(div().flex_1().min_w(px(120.)).text_color(t.fa).child("Claude may run commands, start, stop"))
                    .child(div().flex().flex_none().p(px(2.)).rounded(px(7.)).bg(t.island2).child(seg3("dk-change", allow.change, 0, "Off")).child(seg3("dk-change", allow.change, 1, "Ask")).child(seg3("dk-change", allow.change, 2, "Auto")))))
            .into_any_element()
    }
    fn dk_panel_row(&self, t: &Theme, r: &PanelRow, cx: &mut Context<Self>) -> AnyElement {
        let row = |id: String| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().min_h(px(28.)).px(px(8.)).flex().items_center().gap(px(6.)).rounded(px(7.)).text_size(px(13.)).hover(|s| s.bg(t.hover));
        match r {
            PanelRow::None => div().pl(px(26.)).py(px(4.)).text_size(px(12.5)).text_color(t.mu).child("No containers").into_any_element(),
            PanelRow::Place { pi, key, name, sub, on } => { let (pi, on) = (*pi, *on);
                let snap = self.docker.snaps.get(key);
                let running = match snap { Some(Ok(s)) => format!("{} running", s.containers.iter().filter(|c| c.state == "running").count()), Some(Err(_)) => "not reached".into(), None => String::new() };
                let k1 = key.clone(); let k2 = key.clone();
                row(format!("dkp-{pi}")).when(on, |d| d.bg(t.island2)).child(icon(if on { "chevd" } else { "chev" }, 12., t.fa)).child(icon("box", 14., if matches!(snap, Some(Ok(_))) { t.blue } else { t.fa }))
                    .child(div().flex_1().min_w_0().flex().flex_col().child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().font_weight(FontWeight::MEDIUM).child(name.clone())).child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(11.5)).text_color(t.fa).child(if running.is_empty() { sub.clone() } else { format!("{running} · {sub}") })))
                    .when(self.docker.loading.contains(key) && snap.is_none(), |d| d.child(spin(12., t.mu)))
                    // (Docker's own contexts are changed with `docker context`, not here)
                    .when(key != "here" && !key.starts_with("m:") && !key.starts_with("ctx:"), |d| d.child(div().id(SharedString::from(format!("dkp-edit-{pi}"))).relative().child(probe(format!("dkp-edit-{pi}"))).flex_none().cursor_pointer().px(px(4.)).text_color(t.fa).hover(|s| s.text_color(t.tx)).child("⋯").on_click(cx.listener(move |w, _, window, cx| { cx.stop_propagation(); w.dk_open_dialog(Some(k2.clone()), window, cx); }))))
                    .on_click(cx.listener(move |w, _, _, cx| { w.docker.place = Some(k1.clone()); w.docker.sel = None; w.dk_refresh(true); w.redraw(VIEW, cx); })).into_any_element()
            }
            PanelRow::Group { gi, name, key, up, all, closed } => { let g2 = key.clone();
                row(format!("dkg-{gi}")).pl(px(22.)).child(icon(if *closed { "chev" } else { "chevd" }, 11., t.fa)).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(t.mu).font_weight(FontWeight::SEMIBOLD).text_size(px(12.)).child(name.clone()))
                    .child(div().flex_none().text_size(px(11.)).text_color(t.fa).child(format!("{up}/{all}")))
                    .on_click(cx.listener(move |w, _, _, cx| { if !w.docker.collapsed.remove(&g2) { w.docker.collapsed.insert(g2.clone()); } w.redraw(VIEW, cx); })).into_any_element()
            }
            PanelRow::One { c, alone } => { let sel = self.docker.sel.as_deref() == Some(c.name.as_str()); let n = c.name.clone();
                row(format!("dkc-{}", c.name)).pl(px(if *alone { 26. } else { 38. })).when(sel, |d| d.bg(t.hover))
                    .child(div().size(px(8.)).flex_none().rounded(px(4.)).bg(state_color(t, &c.state)))
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(if c.service.is_empty() { c.name.clone() } else { c.service.clone() }))
                    .when(!c.cpu.is_empty() && c.state == "running", |d| d.child(div().flex_none().text_size(px(11.)).text_color(t.fa).child(c.cpu.clone())))
                    .when(self.docker.busy.contains_key(&c.name), |d| d.child(spin(11., t.mu)))
                    .on_click(cx.listener(move |w, _, _, cx| { w.docker.sel = Some(n.clone()); w.docker.detail = "overview"; w.dk_refresh(true); w.redraw(VIEW, cx); })).into_any_element()
            }
        }
    }
    /// What Claude may do with Docker, from the Mac Claude runs on (a remote project's Claude reads the other Mac's).
    pub(crate) fn dk_allow_now(&self) -> crate::core::db::store::DockerAllow { self.dk_allow_at(&self.project().map(|p| p.root.clone()).unwrap_or_default()) }
    /// (0.10.0) The Docker switch of the machine a folder is on (a session's: its own, not the project in view).
    pub(crate) fn dk_allow_at(&self, path: &str) -> crate::core::db::store::DockerAllow {
        match crate::core::remote::split(path).map(|x| x.0.to_string()) {
            Some(mac) => self.db.remote_store.get(&mac).map(|s| s.docker_allow).unwrap_or_default(),
            None => self.db.store.docker_allow,
        }
    }
    fn dk_allow(&mut self, a: crate::core::db::store::DockerAllow) {
        let remote = self.project().is_some_and(|p| crate::core::remote::is_remote(&p.root));
        if remote { self.db_store_edit(true, serde_json::json!({"op": "dk_allow", "allow": a})); }
        else { let _ = crate::core::db::store::update_at(&self.db.store_path, |s| s.docker_allow = a); self.db_refresh_store(); }
    }

    /// The right side: a container's details, or the place's overview.
    pub fn docker_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let place = self.dk_place();
        let snap = self.docker.snaps.get(&place).cloned();
        let body: AnyElement = match (&snap, self.docker.sel.clone()) {
            (None, _) => div().flex_1().flex().items_center().justify_center().gap(px(8.)).text_color(t.mu).child(spin(14., t.clay)).child("Reading Docker…").into_any_element(),
            // (0.10.0) not running: said in three words, with what starts it here (what is installed), and Try again
            (Some(Err(e)), _) => { let here = place == "here";
                let apps: Vec<(&str, &str)> = if here { [("dk-start-orb", "/Applications/OrbStack.app"), ("dk-start-desk", "/Applications/Docker.app")].into_iter().filter(|(_, a)| std::path::Path::new(a).exists()).collect() } else { vec![] };
                let colima = if here { ["/opt/homebrew/bin/colima", "/usr/local/bin/colima"].into_iter().find(|p| std::path::Path::new(p).exists()) } else { None };
                let nothing = here && apps.is_empty() && colima.is_none();
                let mut acts = div().flex().flex_wrap().justify_center().gap(px(8.));
                for (id, app) in apps { let a2 = app.to_string(); acts = acts.child(primary(t).id(id).relative().child(probe(id)).child(if id == "dk-start-orb" { "Open OrbStack" } else { "Open Docker Desktop" })
                    .on_click(cx.listener(move |w, _, _, cx| { let _ = std::process::Command::new("/usr/bin/open").arg(&a2).spawn(); w.flash("Starting… then Try again", cx); }))); }
                if let Some(c) = colima { let c2 = c.to_string(); acts = acts.child(primary(t).id("dk-start-colima").relative().child(probe("dk-start-colima")).child("Start Colima")
                    .on_click(cx.listener(move |w, _, _, cx| { let home = crate::backend::extras::home(); w.run_in_terminal_at("Start Colima", &format!("'{c2}' start"), &home, cx); w.show_term = true; cx.notify(); }))); }
                acts = acts.child(ghost(t).id("dk-retry").relative().child(probe("dk-retry")).child("Try again").on_click(cx.listener(|w, _, _, cx| { w.dk_refresh(true); w.redraw(VIEW, cx); })));
                div().flex_1().flex().flex_col().items_center().justify_center().gap(px(12.)).p(px(24.)).text_color(t.mu).text_size(px(13.5))
                    .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(if here { "Docker isn't running" } else { "Docker isn't reachable there" }))
                    .when(nothing, |d| d.child(div().text_color(t.fa).child("Install OrbStack, Colima or Docker Desktop")))
                    .child(acts)
                    .when(!e.trim().is_empty(), |d| d.child(div().max_w(px(460.)).text_center().text_size(px(12.)).text_color(t.fa).child(e.clone())))
                    .into_any_element() }
            (Some(Ok(s)), Some(name)) => match s.containers.iter().find(|c| c.name == name) {
                Some(c) => self.dk_container(t, &place, &c.clone(), window, cx),
                None => self.dk_overview(t, &place, s, window, cx),
            },
            (Some(Ok(s)), None) => self.dk_overview(t, &place, s, window, cx),
        };
        div().flex_1().min_w_0().min_h_0().flex().flex_col().rounded(px(14.)).bg(t.island).border_1().border_color(t.bd).overflow_hidden().child(body).into_any_element()
    }

    fn dk_overview(&mut self, t: &Theme, place: &str, s: &Snapshot, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let view = if self.docker.view.is_empty() { "containers" } else { self.docker.view };
        let seg = |v: &'static str, l: String| { let on = view == v; div().id(SharedString::from(format!("dkv-{v}"))).relative().child(probe(format!("dkv-{v}"))).cursor_pointer().h(px(24.)).px(px(10.)).flex().items_center().rounded(px(6.)).text_size(px(12.5)).when(on, |d| d.bg(t.island).text_color(t.tx).shadow_sm()).when(!on, |d| d.text_color(t.mu)).child(l)
            .on_click(cx.listener(move |w, _, _, cx| { w.docker.view = v; w.redraw(VIEW, cx); })) };
        let head = div().flex_none().flex().flex_wrap().items_center().gap(px(8.)).px(px(12.)).py(px(8.)).border_b_1().border_color(t.bd)
            .child(div().flex().p(px(2.)).rounded(px(8.)).bg(t.island2).child(seg("containers", format!("Containers {}", s.containers.len()))).child(seg("images", format!("Images {}", s.images.len()))).child(seg("volumes", format!("Volumes {}", s.volumes.len()))).child(seg("networks", format!("Networks {}", s.networks.len()))))
            .child(div().flex_1()).child(div().text_size(px(12.)).text_color(t.fa).child(format!("Docker {}", s.version)));
        let hdr = |cols: &[(&str, f32)]| div().flex().gap(px(10.)).w_full().px(px(12.)).py(px(6.)).text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).border_b_1().border_color(t.bd).children(cols.iter().map(|(n, w)| cell(n.to_string(), *w)));
        let (tt, place_s) = (*t, place.to_string());
        // (the names of the columns stay while the rows scroll)
        let (cols, wide, list) = match view {
            "images" => (hdr(&[("REPOSITORY", 260.), ("TAG", 120.), ("SIZE", 90.), ("CREATED", 130.), ("USED BY", 80.)]), 830.,
                long_rows("dk-images", s.images.clone(), 33., move |_, i, im, _, cx| { let t = &tt; let (p, idn) = (place_s.clone(), im.id.clone()); let label = format!("{}:{}", im.repo, im.tag);
                    div().w_full().flex().items_center().gap(px(10.)).px(px(12.)).py(px(5.)).text_size(px(12.5)).border_b_1().border_color(t.bd).child(cell(im.repo.clone(), 260.).font_weight(FontWeight::MEDIUM)).child(cell(im.tag.clone(), 120.).font_family(MONO)).child(cell(im.size.clone(), 90.)).child(cell(im.created.clone(), 130.).text_color(t.mu)).child(cell(if im.used > 0 { format!("{} container{}", im.used, if im.used == 1 { "" } else { "s" }) } else { "—".into() }, 80.).text_color(t.mu))
                        .child(div().id(SharedString::from(format!("dk-rmi-{i}"))).relative().child(probe(format!("dk-rmi-{i}"))).cursor_pointer().px(px(8.)).h(px(22.)).flex().items_center().rounded(px(6.)).text_size(px(12.)).text_color(t.fa).hover(|s| s.text_color(t.red).bg(t.hover)).child("Remove")
                            .on_click(cx.listener(move |w, _, _, cx| { w.docker.confirm = Some((format!("Remove image {label}?"), "Containers using it must be removed first. It can be pulled again later.".into(), p.clone(), "rmi".into(), idn.clone())); w.redraw(OVER, cx); }))).into_any_element() }, window, cx)),
            "volumes" => (hdr(&[("NAME", 360.), ("DRIVER", 120.)]), 590.,
                long_rows("dk-volumes", s.volumes.clone(), 33., move |_, i, v, _, cx| { let t = &tt; let (p, n) = (place_s.clone(), v.name.clone());
                    div().w_full().flex().items_center().gap(px(10.)).px(px(12.)).py(px(5.)).text_size(px(12.5)).border_b_1().border_color(t.bd).child(cell(v.name.clone(), 360.).font_family(MONO)).child(cell(v.driver.clone(), 120.).text_color(t.mu))
                        .child(div().id(SharedString::from(format!("dk-rmv-{i}"))).relative().child(probe(format!("dk-rmv-{i}"))).cursor_pointer().px(px(8.)).h(px(22.)).flex().items_center().rounded(px(6.)).text_size(px(12.)).text_color(t.fa).hover(|s| s.text_color(t.red).bg(t.hover)).child("Remove")
                            .on_click(cx.listener(move |w, _, _, cx| { w.docker.confirm = Some((format!("Remove volume {n}?"), "Its data is deleted for good.".into(), p.clone(), "volume_rm".into(), n.clone())); w.redraw(OVER, cx); }))).into_any_element() }, window, cx)),
            "networks" => (hdr(&[("NAME", 300.), ("DRIVER", 120.), ("ID", 140.)]), 604.,
                long_rows("dk-networks", s.networks.clone(), 30., move |_, _, n, _, _| { let t = &tt; div().w_full().flex().gap(px(10.)).px(px(12.)).py(px(5.)).text_size(px(12.5)).border_b_1().border_color(t.bd).child(cell(n.name.clone(), 300.)).child(cell(n.driver.clone(), 120.).text_color(t.mu)).child(cell(n.id.clone(), 140.).font_family(MONO).text_color(t.fa)).into_any_element() }, window, cx)),
            _ => (hdr(&[("", 10.), ("NAME", 220.), ("IMAGE", 220.), ("STATUS", 150.), ("PORTS", 170.), ("CPU", 60.), ("MEMORY", 150.)]), 1064.,
                long_rows("dk-containers", s.containers.clone(), 33., move |_, _, c, _, cx| { let t = &tt; let n = c.name.clone();
                    div().w_full().id(SharedString::from(format!("dkr-{}", c.name))).relative().child(probe(format!("dkr-{}", c.name))).cursor_pointer().flex().items_center().gap(px(10.)).px(px(12.)).py(px(6.)).text_size(px(12.5)).border_b_1().border_color(t.bd).hover(|s| s.bg(t.hover))
                        .child(div().w(px(10.)).flex_none().child(div().size(px(8.)).rounded(px(4.)).bg(state_color(t, &c.state))))
                        .child(cell(c.name.clone(), 220.).font_weight(FontWeight::MEDIUM)).child(cell(c.image.clone(), 220.).text_color(t.mu)).child(cell(c.status.clone(), 150.).text_color(t.mu))
                        .child(cell(c.ports.iter().map(|p| format!("{}→{}", p.host, p.container)).collect::<Vec<_>>().join(", "), 170.).font_family(MONO).text_size(px(11.5)))
                        .child(cell(c.cpu.clone(), 60.)).child(cell(c.mem.split(" / ").next().unwrap_or("").to_string(), 150.).text_color(t.mu))
                        .on_click(cx.listener(move |w, _, _, cx| { w.docker.sel = Some(n.clone()); w.docker.detail = "overview"; w.redraw(VIEW, cx); })).into_any_element() }, window, cx)),
        };
        div().flex_1().min_h_0().flex().flex_col().child(head).child(crate::ui::kit::wide_box("dk-rows", wide, div().size_full().flex().flex_col().child(cols.flex_none()).child(div().flex_1().min_h_0().child(list.size_full())))).into_any_element()
    }

    fn dk_container(&mut self, t: &Theme, place: &str, c: &Container, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let _ = window;
        let b = |idn: &str, label: &str| div().id(SharedString::from(idn.to_string())).relative().child(probe(idn.to_string())).flex_none().cursor_pointer().h(px(28.)).px(px(10.)).flex().items_center().gap(px(5.)).rounded(px(7.)).bg(t.chip).text_size(px(12.5)).text_color(t.tx).hover(|s| s.bg(t.hover)).child(label.to_string());
        let running = c.state == "running";
        let (p, n) = (place.to_string(), c.name.clone());
        let busy = self.docker.busy.get(&c.name).cloned();
        let key = format!("{place}\u{1}{}", c.name);
        let detail = if self.docker.detail.is_empty() { "overview" } else { self.docker.detail };
        let head = div().flex_none().flex().items_center().gap(px(10.)).px(px(14.)).py(px(10.)).border_b_1().border_color(t.bd)
            .child(div().id("dk-back").relative().child(probe("dk-back")).cursor_pointer().size(px(26.)).flex().items_center().justify_center().rounded(px(7.)).hover(|s| s.bg(t.hover)).child(icon("back", 14., t.mu)).on_click(cx.listener(|w, _, _, cx| { w.docker.sel = None; w.redraw(VIEW, cx); })))
            .child(div().size(px(10.)).flex_none().rounded(px(5.)).bg(state_color(t, &c.state)))
            .child(div().flex_1().min_w_0().flex().flex_col().child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).child(c.name.clone())).child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(12.)).text_color(t.mu).child(format!("{} · {}{}", c.image, c.status, if c.health.is_empty() { String::new() } else { format!(" · {}", c.health) }))))
            .when_some(busy, |d, a| d.child(div().flex().items_center().gap(px(6.)).text_size(px(12.)).text_color(t.mu).child(spin(12., t.mu)).child(format!("{a}…"))));
        let (p1, n1, p2, n2, p3, n3, p4, n4, p5, n5, p6, n6) = (p.clone(), n.clone(), p.clone(), n.clone(), p.clone(), n.clone(), p.clone(), n.clone(), p.clone(), n.clone(), p.clone(), n.clone());
        let c2 = c.clone();
        let actions = div().flex_none().flex().flex_wrap().items_center().gap(px(8.)).px(px(14.)).py(px(8.)).border_b_1().border_color(t.bd)
            .child(b("dk-logs", "Logs").child(icon("term", 11., t.mu)).tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Follow its logs in a terminal").build(window, cx)).on_click(cx.listener(move |w, _, _, cx| { let a = format!("logs -f --tail 200 '{}'", n1.replace('\'', "")); w.dk_terminal(&p1, &format!("logs · {n1}"), &a, cx); })))
            .when(running, |d| d.child(b("dk-shell", "Shell").child(icon("term", 11., t.mu)).tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("A shell inside it, in a terminal").build(window, cx)).on_click(cx.listener(move |w, _, _, cx| { let a = crate::core::docker::shell_args(&n2); w.dk_terminal(&p2, &format!("shell · {n2}"), &a, cx); })))
                .child(b("dk-run", "Run command…").on_click(cx.listener(move |w, _, window, cx| { let inp = cx.new(|cx| InputState::new(window, cx).placeholder("A command to run inside, then Enter")); inp.update(cx, |s, cx| s.focus(window, cx)); w.docker.run = Some((n3.clone(), inp)); let _ = &p3; w.redraw(VIEW, cx); }))))
            .child(b("dk-restart", "Restart").on_click(cx.listener(move |w, _, _, cx| w.dk_action(&p4, "restart", &n4, cx))))
            .child(if running { b("dk-stop", "Stop").on_click(cx.listener(move |w, _, _, cx| w.dk_action(&p5, "stop", &n5, cx))) } else { b("dk-start", "Start").on_click(cx.listener(move |w, _, _, cx| w.dk_action(&p5, "start", &n5, cx))) })
            .child(b("dk-rm", "Remove").text_color(t.red).on_click(cx.listener(move |w, _, _, cx| { w.docker.confirm = Some((format!("Remove {n6}?"), "The container is stopped and deleted (its image and named volumes stay).".into(), p6.clone(), "rm".into(), n6.clone())); w.redraw(OVER, cx); })))
            .child(div().flex_1())
            .child(div().id("dk-ask").relative().child(probe("dk-ask")).flex_none().cursor_pointer().h(px(28.)).px(px(12.)).flex().items_center().gap(px(6.)).rounded(px(7.)).bg(t.clay).text_color(t.on_clay).text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).child(icon("spark", 12., t.on_clay)).child("Ask Claude")
                .on_click(cx.listener(move |w, _, window, cx| { let p = w.dk_place(); w.dk_ask_claude(&p, &c2, window, cx); })));
        // Run command…: its box, and where its output goes (a terminal, so it can be read and stopped)
        let runbox = self.docker.run.clone().filter(|(r, _)| *r == c.name).map(|(_, inp)| { let (pr, nr) = (p.clone(), n.clone());
            div().flex_none().flex().items_center().gap(px(8.)).px(px(14.)).py(px(8.)).border_b_1().border_color(t.bd).bg(t.island2)
                .child(div().text_size(px(12.5)).text_color(t.mu).child("Run in it:"))
                .child(div().flex_1().on_key_down(cx.listener(move |w, e: &gpui_kit::KeyDownEvent, _, cx| {
                    if e.keystroke.key == "escape" { w.docker.run = None; w.redraw(VIEW, cx); }
                    if e.keystroke.key == "enter" { let cmd = w.docker.run.as_ref().map(|x| x.1.read(cx).value().to_string()).unwrap_or_default(); if cmd.trim().is_empty() { return }
                        let a = format!("exec -it '{}' sh -c '{}'", nr.replace('\'', ""), cmd.replace('\'', "'\\''")); w.docker.run = None; w.dk_terminal(&pr, &format!("{} · {}", nr, cmd.chars().take(24).collect::<String>()), &a, cx); }
                })).child(Input::new(&inp).small()))
                .child(div().text_size(px(11.5)).text_color(t.fa).child("opens in a terminal"))
                // ✕ leaves it (Esc as well): by a tap too
                .child(div().id("dk-run-no").relative().child(probe("dk-run-no")).cursor_pointer().px(px(6.)).h(px(22.)).flex().items_center().rounded(px(5.)).bg(t.chip).text_color(t.mu).child("✕").on_click(cx.listener(|w, _, _, cx| { w.docker.run = None; w.redraw(VIEW, cx); }))) });
        let seg = |v: &'static str, l: &str| { let on = detail == v; div().id(SharedString::from(format!("dkd-{v}"))).relative().child(probe(format!("dkd-{v}"))).cursor_pointer().h(px(24.)).px(px(10.)).flex().items_center().rounded(px(6.)).text_size(px(12.5)).when(on, |d| d.bg(t.island).text_color(t.tx).shadow_sm()).when(!on, |d| d.text_color(t.mu)).child(l.to_string())
            .on_click(cx.listener(move |w, _, _, cx| { w.docker.detail = v; w.dk_refresh(true); if v == "inspect" { let (p, n) = (w.dk_place(), w.docker.sel.clone().unwrap_or_default()); w.dk_req(format!("inspect\u{1}{p}\u{1}{n}"), &p, DockerOp::Inspect { container: n.clone() }); } w.redraw(VIEW, cx); })) };
        let tabs = div().flex_none().flex().items_center().gap(px(8.)).px(px(14.)).py(px(6.)).border_b_1().border_color(t.bd).child(div().flex().p(px(2.)).rounded(px(8.)).bg(t.island2).child(seg("overview", "Overview")).child(seg("logs", "Logs")).child(seg("inspect", "Inspect")));
        // Copy the logs or the details (no drag-selecting needed: touch)
        let copy_text: Option<String> = match detail { "logs" => self.docker.logs.get(&key).and_then(|r| r.as_ref().ok()).cloned(), "inspect" => self.docker.inspect.get(&key).and_then(|r| r.as_ref().ok()).map(|v| serde_json::to_string_pretty(v).unwrap_or_default()), _ => None };
        let tabs = match copy_text { Some(txt) => tabs.child(div().flex_1()).child(div().id("dk-copy").relative().child(probe("dk-copy")).cursor_pointer().px(px(8.)).h(px(24.)).flex().items_center().rounded(px(6.)).bg(t.chip).text_size(px(12.)).child("Copy")
            .on_click(cx.listener(move |w, _, _, cx| { cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(txt.clone())); w.flash("Copied", cx); }))), None => tabs };
        let content: AnyElement = match detail {
            "logs" => match self.docker.logs.get(&key) {
                Some(Ok(l)) => div().id("dk-logtext").flex_1().min_h_0().overflow_scroll().p(px(12.)).font_family(MONO).text_size(px(12.)).child(gpui_base::SelectableText::new("dk-logsel", if l.trim().is_empty() { "(no output)".to_string() } else { l.clone() })).into_any_element(),
                Some(Err(e)) => div().p(px(14.)).text_color(t.red).text_size(px(13.)).child(e.clone()).into_any_element(),
                None => div().p(px(14.)).text_color(t.mu).child("Reading its logs…").into_any_element(),
            },
            "inspect" => match self.docker.inspect.get(&key) {
                Some(Ok(v)) => div().id("dk-insp").flex_1().min_h_0().overflow_scroll().p(px(12.)).font_family(MONO).text_size(px(12.)).child(gpui_base::SelectableText::new("dk-inspsel", serde_json::to_string_pretty(v).unwrap_or_default())).into_any_element(),
                Some(Err(e)) => div().p(px(14.)).text_color(t.red).child(e.clone()).into_any_element(),
                None => div().p(px(14.)).text_color(t.mu).child("Reading…").into_any_element(),
            },
            _ => {
                let line = |k: &str, v: AnyElement| div().flex().items_start().gap(px(12.)).py(px(5.)).border_b_1().border_color(t.bd).child(div().w(px(120.)).flex_none().text_color(t.mu).child(k.to_string())).child(div().flex_1().min_w_0().child(v));
                let txt = |s: String| div().overflow_hidden().text_ellipsis().child(s).into_any_element();
                let ports = div().flex().flex_wrap().gap(px(6.)).children(c.ports.iter().enumerate().map(|(i, pt)| { let url = format!("http://localhost:{}", pt.host); let pl = p.clone();
                    div().id(SharedString::from(format!("dk-port-{i}"))).relative().child(probe(format!("dk-port-{i}"))).cursor_pointer().h(px(24.)).px(px(8.)).flex().items_center().gap(px(5.)).rounded(px(6.)).bg(t.chip).font_family(MONO).text_size(px(12.)).text_color(t.blue).hover(|s| s.bg(t.hover)).child(format!("{}:{} → {}", if pt.ip.is_empty() || pt.ip == "0.0.0.0" || pt.ip == "::" { "localhost".to_string() } else { pt.ip.clone() }, pt.host, pt.container)).child(icon("web", 11., t.blue))
                        .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Open in Tern's web panel").build(window, cx))
                        .on_click(cx.listener(move |w, _, window, cx| w.web_open_for_place(&pl, &url, window, cx))) }));
                div().id("dk-over").flex_1().min_h_0().overflow_y_scroll().px(px(16.)).py(px(8.)).text_size(px(13.)).flex().flex_col()
                    .child(line("State", txt(format!("{}{}", c.status, if c.health.is_empty() { String::new() } else { format!(" · health: {}", c.health) }))))
                    .child(line("Image", txt(c.image.clone())))
                    .when(!c.project.is_empty(), |d| d.child(line("Compose", txt(format!("{} · service {}", c.project, c.service)))))
                    .child(line("Ports", if c.ports.is_empty() { txt("none published".into()) } else { ports.into_any_element() }))
                    .child(line("CPU · memory", txt(if c.cpu.is_empty() { "—".into() } else { format!("{} · {}", c.cpu, c.mem) })))
                    .child(line("Networks", txt(c.networks.clone())))
                    .child(line("Created", txt(c.created.clone())))
                    .child(line("ID", txt(c.id.clone())))
                    .into_any_element()
            }
        };
        div().flex_1().min_h_0().flex().flex_col().child(head).child(actions).children(runbox).child(tabs).child(content).into_any_element()
    }

    /// The question before removing something.
    pub fn docker_overlays(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some((title, body, _, _, _)) = self.docker.confirm.clone() else { return vec![] };
        vec![div().absolute().occlude().inset_0().bg(t.scrim).flex().items_center().justify_center()
            .child(div().w(px(440.)).max_w(gpui_kit::relative(0.9)).p(px(18.)).rounded(px(14.)).bg(t.modal).border_1().border_color(t.red).shadow_lg().flex().flex_col().gap(px(10.))
                .child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).child(title)).child(div().text_size(px(13.)).text_color(t.mu).child(body))
                .child(div().flex().justify_end().gap(px(8.))
                    .child(div().id("dkq-cancel").relative().child(probe("dkq-cancel")).child(ghost(t).child("Cancel")).on_click(cx.listener(|w, _, _, cx| { w.docker.confirm = None; w.redraw(OVER, cx); })))
                    .child(div().id("dkq-yes").relative().child(probe("dkq-yes")).child(div().h(px(28.)).px(px(12.)).flex().items_center().rounded(px(8.)).cursor_pointer().bg(t.red).text_color(gpui_kit::white()).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child("Remove"))
                        .on_click(cx.listener(|w, _, _, cx| { if let Some((_, _, p, a, tg)) = w.docker.confirm.take() { w.dk_action(&p, &a, &tg, cx); } })))))
            .into_any_element()]
    }

    // ---------------------------------------------------------------- a server (Docker over SSH)
    pub fn dk_open_dialog(&mut self, editing: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let s = editing.as_ref().and_then(|id| self.dk_servers().into_iter().find(|x| &x.id == id));
        let inp = |v: String, ph: &str, masked: bool, window: &mut Window, cx: &mut Context<Self>| { let ph = ph.to_string(); cx.new(|cx| { let mut st = InputState::new(window, cx).placeholder(ph).masked(masked); st.set_value(v, window, cx); st }) };
        let d = ServerDlg { editing: editing.clone(),
            name: inp(s.as_ref().map(|x| x.name.clone()).unwrap_or_default(), "Name, e.g. Staging server", false, window, cx),
            host: inp(s.as_ref().map(|x| x.host.clone()).unwrap_or_default(), "Host, or a Host from ~/.ssh/config", false, window, cx),
            user: inp(s.as_ref().map(|x| x.user.clone()).unwrap_or_default(), "User (empty: from your config)", false, window, cx),
            port: inp(s.as_ref().filter(|x| x.port != 0).map(|x| x.port.to_string()).unwrap_or_default(), "22", false, window, cx),
            key: inp(s.as_ref().map(|x| x.key.clone()).unwrap_or_default(), "Private key file (empty: your standard keys / agent)", false, window, cx),
            pass: inp(String::new(), if editing.is_some() { "SSH password or passphrase (empty: keep the saved one)" } else { "SSH password or passphrase (empty: keys only)" }, true, window, cx),
            test: None, testing: false };
        self.docker.dlg = Some(d);
        self.open_overlay("dkserver", window, cx);
    }
    fn dk_dlg_server(&self, cx: &gpui_kit::App) -> Option<(DockerServer, String)> {
        let d = self.docker.dlg.as_ref()?;
        let v = |e: &Entity<InputState>| e.read(cx).value().trim().to_string();
        let host = v(&d.host); let name = v(&d.name);
        Some((DockerServer { context: d.editing.as_ref().and_then(|id| self.db.store.docker.iter().find(|x| &x.id == id)).map(|x| x.context.clone()).unwrap_or_default(), id: d.editing.clone().unwrap_or_else(|| format!("dk{}", crate::core::store::uid())), name: if name.is_empty() { host.clone() } else { name }, host, user: v(&d.user), port: v(&d.port).parse().unwrap_or(0), key: v(&d.key) }, d.pass.read(cx).value().to_string()))
    }
    fn dk_dlg_save(&mut self, cx: &mut Context<Self>) {
        let Some((s, pass)) = self.dk_dlg_server(cx) else { return };
        if s.host.is_empty() { self.flash("A host is needed", cx); return }
        if !pass.is_empty() { let _ = crate::core::db::keychain::set(&format!("{}#ssh", s.id), &pass); }
        // (0.11.1) a server reached with the person's own SSH setup (no key file, no password kept here) is a Docker
        // context too: the terminal's `docker --context <name>` reaches it the same way
        let mut s = s;
        let own_setup = s.key.trim().is_empty() && pass.is_empty() && crate::core::db::keychain::get(&format!("{}#ssh", s.id)).is_none();
        // a key file or a password now: reached with them (a context cannot keep either), not through its old context
        if !own_setup { s.context.clear(); }
        else if s.context.is_empty() && std::env::var("TERN_NO_ENGINE").is_err() { if let Ok(n) = crate::core::docker::make_context(&s) { s.context = n; } }
        let id = s.id.clone();
        let _ = crate::core::db::store::update_at(&self.db.store_path, |st| { st.docker.retain(|x| x.id != s.id); st.docker.push(s.clone()); });
        self.db_refresh_store();
        self.docker.dlg = None; self.overlay = None; self.docker.place = Some(id.clone()); self.docker.sel = None; self.docker.snaps.remove(&id);
        self.dk_refresh(true); self.flash("Server saved", cx); cx.notify();
    }
    fn dk_dlg_delete(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.docker.dlg.as_ref().and_then(|d| d.editing.clone()) else { return };
        crate::core::db::keychain::remove(&format!("{id}#ssh"));
        let _ = crate::core::db::store::update_at(&self.db.store_path, |st| st.docker.retain(|x| x.id != id));
        self.db_refresh_store();
        self.docker.dlg = None; self.overlay = None; self.docker.place = None; cx.notify();
    }
    fn dk_dlg_test(&mut self, cx: &mut Context<Self>) {
        let Some((mut s, pass)) = self.dk_dlg_server(cx) else { return };
        if s.host.is_empty() { return }
        let real = s.id.clone(); s.id = format!("dktest{}", crate::core::store::uid());
        let pw = if !pass.is_empty() { Some(pass) } else { crate::core::db::keychain::get(&format!("{real}#ssh")) };
        if let Some(p) = &pw { let _ = crate::core::db::keychain::set(&format!("{}#ssh", s.id), p); }
        if let Some(d) = self.docker.dlg.as_mut() { d.testing = true; d.test = None; }
        std::thread::spawn(move || { let r = crate::core::docker::exec(Some(&s), DockerOp::Snapshot { stats: false }); crate::core::db::keychain::remove(&format!("{}#ssh", s.id)); crate::core::remote::emit_db("dk\u{1}test".into(), r); });
        self.redraw(OVER, cx);
    }
    pub fn dk_dialog_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(d) = self.docker.dlg.as_ref() else { return div().into_any_element() };
        let lab = |s: &str| div().w(px(120.)).flex_none().text_size(px(13.)).text_color(t.mu).child(s.to_string());
        let line = |l: &str, el: AnyElement| div().flex().flex_wrap().items_center().gap(px(10.)).py(px(4.)).child(lab(l)).child(div().flex_1().min_w(px(200.)).child(el));
        let (name, host, user, port, key, pass) = (d.name.clone(), d.host.clone(), d.user.clone(), d.port.clone(), d.key.clone(), d.pass.clone());
        let (test, testing, editing) = (d.test.clone(), d.testing, d.editing.is_some());
        div().w(fit_w(560.)).max_h(crate::ui::overlays::ov_max(560.)).bg(t.modal).border_1().border_color(t.bd2).rounded(px(16.)).shadow_lg().flex().flex_col().overflow_hidden()
            .child(div().h(px(50.)).flex_none().flex().items_center().gap(px(10.)).px(px(16.)).border_b_1().border_color(t.bd).child(icon("box", 16., t.blue)).child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child(if editing { "Edit Docker server" } else { "Add a Docker server (over SSH)" })).child(kbd(t, "esc")))
            .child(div().id("dkdlg-body").flex_1().min_h_0().overflow_y_scroll().px(px(18.)).py(px(10.)).flex().flex_col()
                .child(line("Name", Input::new(&name).small().into_any_element()))
                .child(line("Host · port", div().flex().gap(px(6.)).child(div().flex_1().min_w_0().child(Input::new(&host).small())).child(div().w(px(80.)).child(Input::new(&port).small())).into_any_element()))
                .child(line("User", Input::new(&user).small().into_any_element()))
                .child(line("Password", Input::new(&pass).small().into_any_element()))
                .child(line("Key", Input::new(&key).small().into_any_element()))
                .child(div().pl(px(130.)).pt(px(4.)).text_size(px(12.)).text_color(t.fa).child("Tern runs docker on that server through ssh from here: your ~/.ssh/config and keys work, or a password (kept in the Keychain). The server needs Docker, and your user must be allowed to use it.")))
            .child(div().flex_none().flex().flex_wrap().items_center().gap(px(8.)).px(px(16.)).py(px(10.)).border_t_1().border_color(t.bd)
                .child(div().relative().child(probe("dkdlg-test-result")).flex_1().min_w(px(160.)).text_size(px(12.5)).text_color(match &test { Some(Ok(_)) => t.green, Some(Err(_)) => t.red, None => t.fa }).child(if testing { "Testing…".to_string() } else { match &test { Some(Ok(s)) => s.clone(), Some(Err(e)) => e.clone(), None => String::new() } }))
                .when(editing, |d| d.child(div().id("dkdlg-delete").relative().child(probe("dkdlg-delete")).child(ghost(t).text_color(t.red).child("Remove")).on_click(cx.listener(|w, _, _, cx| w.dk_dlg_delete(cx)))))
                .child(div().id("dkdlg-test").relative().child(probe("dkdlg-test")).child(ghost(t).child("Test")).on_click(cx.listener(|w, _, _, cx| w.dk_dlg_test(cx))))
                .child(div().id("dkdlg-save").relative().child(probe("dkdlg-save")).child(primary(t).child("Save")).on_click(cx.listener(|w, _, _, cx| w.dk_dlg_save(cx)))))
            .into_any_element()
    }
}
