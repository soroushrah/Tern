//! Remote projects in the window: Connect to a Mac (ID, password, the other Mac's folders), the question a Mac
//! asking to come in raises here, the Remote access settings, and what comes back from the other Mac.
#[allow(unused_imports)] use crate::ui::parts::{CENTER, OVER};
use crate::core::fsx::Entry;
use crate::core::remote::{self, client::LinkState, host::HostEv, RemoteUi};
use crate::theme::{Theme, MONO};
use crate::ui::kit::*;
use crate::ui::shell::Workspace;
use gpui_component::input::{Input, InputState};
use gpui_component::Sizable;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, FontWeight, SharedString, Window};
use crate::ui::kit::px;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct RemoteState {
    /// (0.11.0) when the machines were last asked how they are
    pub loads_at: u64,
    /// (0.11.0) restarts for an update already said (machine:time)
    pub restart_said: std::collections::HashSet<String>,
    /// (0.11.0) codespaces Start again tried (name → when), at most once in 5 minutes each
    pub cs_tried: HashMap<String, u64>,
    /// (0.11.0) sessions of a Tern Server as it lists them for this device: whose, may type, shared, who asks to join
    pub access: HashMap<String, remote::RemoteSession>,
    /// (0.9.6) a project's Network… dialog
    pub net_dlg: Option<crate::ui::netui::NetDlg>,
    /// (0.9.9) projects that use this computer's network until Tern quits ("Use this computer's network for now")
    pub net_for_now: std::collections::HashSet<String>,
    /// (0.15.0) this window's part of the network and account lists the engines read (`core::told`): it never wipes
    /// another window's, and goes with the window
    pub teller: crate::core::told::Teller,
    /// (0.9.9) each machine's answer: (members may use its network, you are its owner)
    pub net_members: HashMap<String, (bool, bool)>,
    /// (0.10.0) when each machine was last asked: a machine that cannot answer is asked again after a minute, never on
    /// every frame (Settings → Network asked it while drawing, so a failed answer made it ask without end)
    pub net_members_asked: HashMap<String, std::time::Instant>,
    /// (0.9.9) a project's Claude account… dialog: (project id, the choice: None = as all projects, "" = this Mac's sign-in)
    pub acct_dlg: Option<(String, Option<String>)>,
    /// (0.9.9) this Mac's own Claude sign-in, as `claude auth status` says it (None: not asked yet)
    pub mac_signin: Option<String>,
    /// (0.9.10) the account each machine says this device's sessions use there (the chip); asked again after a change
    pub machine_acct: HashMap<String, String>, pub machine_acct_asked: std::collections::HashSet<String>,
    /// (0.9.8) Settings → Tools: each machine's tools ("" this Mac), and the checks under way
    pub tools: HashMap<String, Result<Vec<crate::core::tools::Tool>, String>>, pub tools_busy: std::collections::HashSet<String>,
    /// each remote Mac's connection, by ID
    pub states: HashMap<String, LinkState>,
    /// Settings: the n0 switch as the network side started with it (a change applies at the next start)
    pub servers_at_start: Option<bool>,
    /// each connected machine's load, memory and disk (0.7.0), read when the globe's menu opens
    pub loads: HashMap<String, serde_json::Value>,
    /// a Mac asking to come in: (question, its name, its ID)
    pub ask: Option<(u64, String, String)>,
    /// remote files being fetched to open
    pub opening: HashSet<String>,
    /// where to put the cursor in a file of another machine that is on its way (a jump to a definition, a usage, a
    /// search hit, Back): taken when it opens
    pub goto: HashMap<String, crate::ui::lspui::Jump>,
    /// files whose other machine's version is to replace the editor's (Load Their Version after a conflict)
    pub take_theirs: HashSet<String>,
    /// saves refused (the file changed there) for files with no open editor: shown as unsaved edits once it opens
    pub refused: HashMap<String, String>,
    /// (0.18.1) the same for files whose project is closed: (why; None: it changed there, the text). They come back with it
    pub homeless: HashMap<String, (Option<String>, String)>,
    pub dlg: Option<Dlg>,
    /// the password field in Settings
    pub pw_input: Option<Entity<InputState>>,
    /// Settings: this person's own Claude API key for Tern Servers
    pub key_input: Option<Entity<InputState>>,
    /// Settings: the name for a new key
    pub key_name_input: Option<Entity<InputState>>,
    /// after a change of account: servers with sessions of this device running on another one (id, name, the new
    /// account in words, how many): Settings offers to restart them
    pub restart_asks: Vec<(String, String, String, u64)>,
    /// New ID… was clicked: asked once more
    pub confirm_new: bool,
    /// a Mac is connected to this one: kept awake meanwhile (unless you turned it off then)
    pub awake_auto: bool,
    /// machines that did not answer last time (a new try does not say "online" yet)
    pub off: HashSet<String>,
    pub awake_declined: bool,
    /// language servers of remote projects: project root → (language → None installed / Some(what to install)); None while asking
    pub lsp: HashMap<String, Option<HashMap<String, Option<String>>>>,
    /// remote Macs asked to update (the banner hides meanwhile)
    pub updating: HashSet<String>,
    /// sessions of projects on other machines: when each project's list was last read (root → ms), and those being read
    pub synced: HashMap<String, u64>,
    /// the newest team notice seen per server project (newer ones are said once)
    pub team_seen: HashMap<String, String>,
    pub syncing: HashSet<String>,
    /// the globe's menu is open (your Macs, Connect to a new Mac…), and where
    pub menu: bool,
    pub menu_at: Option<gpui_kit::Point<gpui_kit::Pixels>>,
    /// codespaces whose stop was said (codespace:stop time): once each
    pub cs_warned: HashSet<String>,
    /// (0.8.1) each connected machine's runs (Agents → Runs), read every few seconds while the Agents view is shown
    pub runs: HashMap<String, Vec<crate::core::remote::serverruns::RunRec>>,
    /// when GitHub was last asked when a codespace stops (its time not known here)
    pub cs_asked: HashMap<String, u64>,
    /// the newest Connect's watch (an older one ends)
    pub cs_watch_gen: u64,
    /// tasks found in the folders of remote projects (Run…), by project root
    pub tasks: HashMap<String, Vec<(String, String, String)>>,
    /// Review's changes, by review key (asked: None until they are read)
    pub patches: HashMap<String, Option<std::sync::Arc<crate::ui::review::Changes>>>,
    /// (0.13.0) recent projects: waiting for a machine, errors, folders gone, a row's menu (ui/recentui.rs)
    pub recent: crate::ui::recentui::RecentUi,
}

pub struct Dlg {
    pub id: Entity<InputState>,
    pub pw: Entity<InputState>,
    /// the Mac being connected to
    pub target: Option<String>,
    /// the folder shown in the browser, and what is in it
    pub browse: Option<(String, Option<Result<Vec<Entry>, String>>)>,
    pub err: Option<String>,
    /// Install on a server over SSH (0.6.7): user@host, its password if it asks for one, what the install says
    pub ssh: Entity<InputState>,
    pub ssh_pw: Entity<InputState>,
    pub ssh_open: bool,
    pub ssh_busy: bool,
    pub ssh_need_pw: bool,
    pub ssh_lines: Vec<String>,
    /// GitHub codespaces (0.6.8)
    pub cs: Option<CsUi>,
    /// a word that is not an error (after Sign out: where to revoke Tern), with a button for a page it names
    pub note: Option<String>,
    /// (0.13.0) Open Folder… with "Where": this device or a connected machine (else: Connect to a machine)
    pub pick: bool,
}
pub struct CsUi {
    pub list: Option<Result<Vec<crate::core::codespaces::Codespace>, String>>,
    pub repo: Entity<InputState>,
    pub branch: Entity<InputState>,
    /// the sizes GitHub offers for the repository typed, and the one picked (asked before anything is created)
    pub machines: Option<Result<Vec<(String, String)>, String>>,
    pub machine: String,
    /// the codespace being created, started or set up
    pub busy: Option<String>,
    /// the GitHub account Tern works as (None: not signed in yet, or not read yet)
    pub login: Option<String>,
    /// signed in with GitHub (read once from the keychain when the list opens; never on every frame)
    pub signed_in: bool,
    /// asking first: add Tern's dev container configuration to this repository's branch (its default when empty), then a
    /// new codespace
    pub setup_ask: Option<(String, String)>,
    /// asking first: a running codespace starts again to let this device in (repo, codespace)
    pub restart_ask: Option<(String, String)>,
    /// a codespace that runs but whose Tern Server did not answer, or refused this device: (codespace, repo, refused)
    pub stuck: Option<(String, String, bool)>,
    /// asking first: delete this codespace
    pub delete_ask: Option<String>,
    /// the devices let into the person's codespaces (shown when asked): (secret, when it was written)
    pub devices: Option<Result<Vec<(String, String)>, String>>,
    /// asking first: forget this device (its secret)
    pub forget_ask: Option<String>,
}

impl Workspace {
    /// What a machine of a remote path is called: its name as it said (a server or a Mac), else a short ID.
    pub fn machine_name(&self, path: &str) -> String {
        let Some((id, _)) = remote::split(path) else { return "this device".into() };
        if remote::localengine::is_engine(id) { return "this device".into() }
        match self.saved.settings.remote_macs.iter().find(|m| m.id == id) { Some(m) if !m.name.is_empty() => m.name.clone(), _ => remote::short(id) }
    }
    /// Connect to a Mac…: paste its ID (and its password if it has one), then pick a folder on it.
    pub fn open_remote(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = cx.new(|cx| InputState::new(window, cx).placeholder("An ID, or a server's pairing string (tern-pair:…)"));
        let pw = cx.new(|cx| InputState::new(window, cx).placeholder("Password or pairing code (only if needed)").masked(true));
        let first = id.clone(); let ssh = cx.new(|cx| InputState::new(window, cx).placeholder("user@server (or a name from your ~/.ssh/config)"));
        let ssh_pw = cx.new(|cx| InputState::new(window, cx).placeholder("Its SSH password (used once, never kept)").masked(true));
        self.remote.dlg = Some(Dlg { id, pw, target: None, browse: None, err: None, ssh, ssh_pw, ssh_open: false, ssh_busy: false, ssh_need_pw: false, ssh_lines: vec![], cs: None, note: None, pick: false });
        self.open_overlay("remote", window, cx); first.update(cx, |s, cx| s.focus(window, cx));
    }
    pub fn remote_connect(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.remote.dlg.as_ref() else { return };
        let typed = d.id.read(cx).value().trim().to_string();
        let pw = d.pw.read(cx).value().to_string();
        self.remote_connect_as(typed, pw, cx)
    }
    pub fn remote_connect_with(&mut self, pairing: &str, cx: &mut Context<Self>) { self.remote_connect_as(pairing.to_string(), String::new(), cx) }
    fn remote_connect_as(&mut self, typed: String, mut pw: String, cx: &mut Context<Self>) {
        // a Tern Server's pairing string: its ID, its one-time code and where it is
        let pairing = crate::core::server::parse_pairing(&typed);
        let id = match &pairing { Some((id, code, addr)) => { pw = code.clone(); if let Some(a) = addr { remote::set_addr(id, a); } id.clone() } None => typed.to_lowercase() };
        if let Some((pid, _, addr)) = &pairing {
            let macs = &mut self.saved.settings.remote_macs;
            match macs.iter_mut().find(|m| &m.id == pid) { Some(m) => { m.server = true; if let Some(a) = addr { m.addr = a.clone(); } } None => macs.push(crate::core::store::RemoteMac { id: pid.clone(), name: "Tern Server".into(), last_ms: 0, addr: addr.clone().unwrap_or_default(), server: true, ..Default::default() }) }
            self.persist();
        }
        let Some(d) = self.remote.dlg.as_mut() else { return };
        if id.is_empty() { d.err = Some("Paste its ID first".into()); self.redraw(OVER, cx); return }
        if id == remote::my_id() { d.err = Some("That is this device's own ID. Paste the other one.".into()); self.redraw(OVER, cx); return }
        d.err = None; d.target = Some(id.clone()); d.browse = None;
        let pw = Some(pw).filter(|p| !p.is_empty());
        if pw.is_none() { remote::reconnect(&id); }
        let fresh = pw.is_none();
        match remote::link_with(&id, pw) {
            Ok(l) => { if fresh && !l.state().online() { l.retry(None); } let st = l.state(); self.remote.states.insert(id.clone(), st.clone()); if let LinkState::Online { home, .. } = st { self.remote_browse(&remote::join(&id, &home), cx); } }
            Err(e) => { if let Some(d) = self.remote.dlg.as_mut() { d.err = Some(e); d.target = None; } }
        }
        // (its state shows beside its name too: at the top, in the lists of machines)
        cx.notify();
    }
    /// Install on a server over SSH: Tern Server is installed (or updated) there with your own ssh, then Tern connects
    /// to it with the pairing string it shows, all by itself.
    pub fn remote_ssh_install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.remote.dlg.as_mut() else { return };
        if d.ssh_busy { return }
        let target = d.ssh.read(cx).value().trim().to_string();
        if let Err(e) = crate::core::serversetup::ssh_args(&target) { d.err = Some(e); self.redraw(OVER, cx); return }
        let pw = d.ssh_pw.read(cx).value().to_string();
        let used_pw = !pw.is_empty();
        d.ssh_pw.update(cx, |s, cx| s.set_value("", window, cx));
        let Some(d) = self.remote.dlg.as_mut() else { return };
        d.ssh_busy = true; d.err = None; d.ssh_lines = vec![format!("Connecting to {target}…")];
        let t2 = target.clone();
        self.with_progress(move |say| crate::core::serversetup::ssh_install(&t2, Some(pw.as_str()).filter(|p| !p.is_empty()), say), move |w, r, cx| {
                let Some(d) = w.remote.dlg.as_mut() else { return };
                d.ssh_busy = false;
                match r {
                    Ok(pairing) => {
                        // (the address ssh reached is put in by ssh_install itself)
                        d.ssh_need_pw = false; d.ssh_open = false; d.ssh_lines.push("Installed. Connecting…".into());
                        w.remote_connect_with(&pairing, cx);
                    }
                    Err(e) if e == "password" => { d.ssh_need_pw = true; d.err = Some(if used_pw { "Wrong password: type it again (or set up an SSH key: ssh-copy-id)".into() } else { "This server asks for a password: type it below and press Install and connect".into() }); }
                    Err(e) => { d.err = Some(e); }
                }
                w.redraw(OVER, cx);
        }, cx);
        self.redraw(OVER, cx);
    }
    /// Long work off the window's thread (an install, a codespace starting): each line it says shows in the dialog,
    /// then `done` gets its result.
    fn with_progress<T: Send + 'static>(&mut self, job: impl FnOnce(Box<dyn Fn(String) + Send + Sync>) -> T + Send + 'static, done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static, cx: &mut Context<Self>) {
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<String>();
        cx.spawn(async move |w, cx| { use futures::StreamExt; while let Some(l) = rx.next().await { let _ = w.update(cx, |w, cx| { if let Some(d) = w.remote.dlg.as_mut() { d.ssh_lines.push(l); let n = d.ssh_lines.len(); if n > 8 { d.ssh_lines.drain(..n - 8); } } w.redraw(OVER, cx); }); } }).detach();
        let task = cx.background_executor().spawn(async move { job(Box::new(move |l| { let _ = tx.unbounded_send(l); })) });
        cx.spawn(async move |w, cx| { let r = task.await; let _ = w.update(cx, |w, cx| done(w, r, cx)); }).detach();
    }
    /// GitHub codespaces in the Connect dialog: listed through GitHub's API with Tern's GitHub sign-in.
    pub fn cs_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let signed_in = crate::core::github::token().is_some();
        let Some(d) = self.remote.dlg.as_mut() else { return };
        let repo = cx.new(|cx| InputState::new(window, cx).placeholder("owner/repository for a new codespace"));
        let branch = cx.new(|cx| InputState::new(window, cx).placeholder("Branch (its default if empty)"));
        d.cs = Some(CsUi { list: None, repo, branch, machines: None, machine: String::new(), busy: None, login: None, setup_ask: None, restart_ask: None, stuck: None, delete_ask: None, devices: None, forget_ask: None, signed_in });
        if signed_in { self.cs_refresh(cx); }
    }
    fn cs_refresh(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move {
                let who = crate::core::github::who(); let list = crate::core::github::list_whole();
                // the IDs of codespaces deleted on github.com go too, only when GitHub listed every codespace
                if let Ok((l, true)) = &list { let _ = crate::core::github::prune_ids(&l.iter().map(|c| c.name.clone()).collect::<Vec<_>>()); }
                (who, list)
            }).await;
            // codespaces gone on GitHub leave the globe's menu (only from a whole list)
            let login = r.0.as_ref().ok().cloned().unwrap_or_default();
            let gone: Vec<String> = match &r.1 { Ok((l, true)) if !login.is_empty() => w.update(cx, |w, _| w.saved.settings.remote_macs.iter()
                .filter(|m| !m.codespace.is_empty() && (m.gh_login.is_empty() || m.gh_login == login) && !w.remote.states.get(&m.id).is_some_and(|s| s.online()) && !l.iter().any(|c| c.name == m.codespace))
                .map(|m| m.codespace.clone()).collect()).unwrap_or_default(), _ => vec![] };
            let _ = w.update(cx, |w, _| for n in &gone { w.cs_forget_entry(n); });
            let r = (r.0, r.1.map(|x| x.0));
            let _ = w.update(cx, |w, cx| { if let Some(d) = w.remote.dlg.as_mut() { if let Some(c) = d.cs.as_mut() {
                // the sign-in was refused (revoked on GitHub): forgotten, and the Sign in button shows again
                if [r.0.as_ref().err(), r.1.as_ref().err()].iter().any(|e| e.is_some_and(|e| e == crate::core::github::SIGNED_OUT)) { c.signed_in = false; c.login = None; c.list = None; d.err = Some(crate::core::github::SIGNED_OUT.into()); }
                else { c.login = r.0.ok(); c.list = Some(r.1); } } } w.redraw(OVER, cx); });
        }).detach();
    }
    /// Sign in with GitHub (device flow, as GitHub's own CLI): the code copied, GitHub's page in the system browser
    /// (where the person is signed in to GitHub already), a card with the code until GitHub says yes; then the codespaces.
    pub fn gh_sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |w, cx| {
            let dc = match cx.background_executor().spawn(async move { crate::core::github::device_start() }).await { Ok(d) => d, Err(e) => { let _ = w.update(cx, |w, cx| w.flash(&e, cx)); return } };
            let _ = w.update(cx, |w, cx| {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(dc.user_code.clone()));
                w.gh_signin = Some((dc.user_code.clone(), dc.verification_uri.clone()));
                w.overlay = None; w.remote.dlg = None;
                if !cfg!(test) { crate::ui::opener::open_out(&dc.verification_uri, cx); }
                w.redraw(OVER, cx);
            });
            let mut every = dc.interval.max(5);
            let until = std::time::Instant::now() + std::time::Duration::from_secs(dc.expires_in);
            // this sign-in's card (a newer sign-in has its own code: this one then ends quietly)
            let mine = dc.user_code.clone();
            let still_mine = |w: &Self| w.gh_signin.as_ref().is_some_and(|g| g.0 == mine);
            loop {
                cx.background_executor().timer(std::time::Duration::from_secs(every)).await;
                if !w.update(cx, |w, _| still_mine(w)).unwrap_or(false) { return } // cancelled, or a newer sign-in
                if std::time::Instant::now() > until { let _ = w.update(cx, |w, cx| { if still_mine(w) { w.gh_signin = None; w.flash("The GitHub code ran out: sign in again", cx); } }); return }
                let code = dc.device_code.clone();
                match cx.background_executor().spawn(async move { crate::core::github::device_poll(&code) }).await {
                    crate::core::github::Poll::Waiting => {}
                    crate::core::github::Poll::SlowDown => every += 5,
                    crate::core::github::Poll::Failed(e) => { let _ = w.update(cx, |w, cx| { if still_mine(w) { w.gh_signin = None; w.flash(&e, cx); } }); return }
                    crate::core::github::Poll::Done => { let _ = w.update_in(cx, |w, window, cx| { w.gh_signin = None; w.flash("Signed in to GitHub", cx); w.open_remote(window, cx); w.cs_open(window, cx); }); return }
                }
            }
        }).detach();
    }
    /// The card while signing in with GitHub: the code (copied already), Copy, Open GitHub's page again, Cancel. It is
    /// on top of Tern's window; GitHub's page is in the browser, so nothing covers it.
    pub fn gh_signin_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (code, uri) = self.gh_signin.clone()?;
        let b = |id: &str, label: &str| div().id(SharedString::from(id.to_string())).relative().child(probe(id.to_string())).cursor_pointer().px(px(12.)).h(px(32.)).flex().items_center().rounded(px(7.)).bg(t.chip).text_size(px(13.)).child(label.to_string());
        let (c2, u2) = (code.clone(), uri.clone());
        Some(div().absolute().occlude().top(px(56.)).left_0().right_0().flex().justify_center().px(px(12.))
            .child(div().w_full().max_w(px(460.)).p(px(16.)).rounded(px(14.)).bg(t.modal).border_1().border_color(t.blue).shadow_lg().flex().flex_col().gap(px(8.))
                .child(div().font_weight(FontWeight::SEMIBOLD).child("Sign in with GitHub"))
                .child(div().text_size(px(13.)).text_color(t.mu).child("GitHub's page is open in your browser: type this code there (it is copied already), then press Authorize. This card closes by itself."))
                .child(div().relative().child(probe("gh-code")).font_family(MONO).text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child(code))
                .child(div().flex().flex_wrap().gap(px(8.))
                    .child(b("gh-copy", "Copy").on_click(cx.listener(move |w, _, _, cx| { cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(c2.clone())); w.flash("Copied", cx); })))
                    .child(b("gh-page", "Open GitHub's page again").on_click(cx.listener(move |_, _, _, cx| { crate::ui::opener::open_out(&u2, cx); })))
                    .child(div().flex_1())
                    .child(b("gh-cancel", "Cancel").on_click(cx.listener(|w, _, _, cx| { w.gh_signin = None; w.redraw(OVER, cx); })))))
            .into_any_element())
    }
    /// A GitHub error in the codespaces part: said in the dialog (or as a message when it is closed); a refused sign-in
    /// is forgotten and Sign in with GitHub shows again.
    fn cs_fail(&mut self, e: String, cx: &mut Context<Self>) {
        let out = e == crate::core::github::SIGNED_OUT;
        match self.remote.dlg.as_mut() {
            Some(d) => { if let Some(c) = d.cs.as_mut() { c.busy = None; if out { c.signed_in = false; c.login = None; c.list = None; } } d.err = Some(e); }
            None => self.flash(&e, cx),
        }
        self.redraw(OVER, cx);
    }
    /// Connect to a codespace made from Tern's setup (any version of it): its identity and this device given to it,
    /// started if stopped, then connected by the ID Tern made for it. One tap.
    pub fn cs_connect(&mut self, name: &str, _idle_min: u32, cx: &mut Context<Self>) { self.cs_connect_r(name, false, cx) }
    /// The same, started again first when it runs (asked first: the stop notice's "Start it again now").
    fn cs_connect_r(&mut self, name: &str, restart: bool, cx: &mut Context<Self>) {
        if let Some(c) = self.remote.dlg.as_mut().and_then(|d| d.cs.as_mut()) { if c.busy.is_some() { return } c.busy = Some(name.to_string()); }
        if let Some(d) = self.remote.dlg.as_mut() { d.err = None; d.ssh_lines = vec![format!("Asking GitHub about {name}…")]; }
        let n2 = name.to_string();
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move { crate::core::github::get(&n2) }).await;
            let _ = w.update(cx, |w, cx| {
                if let Some(c) = w.remote.dlg.as_mut().and_then(|d| d.cs.as_mut()) { c.busy = None; }
                match r {
                    Ok(c) if c.config != crate::core::github::DEVCONTAINER => w.cs_fail(format!("{} was made without Tern's setup, so Tern cannot connect to it: make a New codespace for {} (this one stays as it is)", c.name, c.repo), cx),
                    Ok(c) => w.cs_go(c.repo.clone(), Some(c.name.clone()), String::new(), String::new(), restart, cx),
                    Err(e) => w.cs_fail(e, cx),
                }
            });
        }).detach();
        cx.notify();
    }
    /// The repository set up (the person said yes), then the new codespace.
    fn cs_setup_then(&mut self, cx: &mut Context<Self>) {
        let Some((repo, branch)) = self.remote.dlg.as_mut().and_then(|d| d.cs.as_mut()).and_then(|c| c.setup_ask.take()) else { return };
        if let Some(d) = self.remote.dlg.as_mut() { d.err = None; d.ssh_lines = vec![format!("Setting {repo} up for Tern…")]; }
        let (r2, b2) = (repo.clone(), branch.clone());
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move { crate::core::github::set_up(&r2, &b2) }).await;
            let _ = w.update(cx, |w, cx| match r {
                Ok(()) => { let m = w.remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).map(|c| c.machine.clone()).unwrap_or_default(); w.cs_go(repo.clone(), None, branch.clone(), m, false, cx) }
                Err(e) => w.cs_fail(e, cx),
            });
        }).detach();
    }
    /// The person said yes: the running codespace starts again (it lets this device in then).
    fn cs_restart(&mut self, cx: &mut Context<Self>) {
        let Some((repo, name)) = self.remote.dlg.as_mut().and_then(|d| d.cs.as_mut()).and_then(|c| c.restart_ask.take().or_else(|| c.stuck.take().map(|s| (s.1, s.0)))) else { return };
        self.cs_go(repo, Some(name), String::new(), String::new(), true, cx);
    }
    /// Delete a codespace (the person said yes): gone on GitHub, from the globe's menu and its ID.
    fn cs_delete(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.remote.dlg.as_mut().and_then(|d| d.cs.as_mut()).and_then(|c| c.delete_ask.take()) else { return };
        if let Some(d) = self.remote.dlg.as_mut() { d.err = None; d.ssh_lines = vec![format!("Deleting {name}…")]; }
        let n2 = name.clone();
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move { crate::core::github::delete_codespace(&n2) }).await;
            let _ = w.update(cx, |w, cx| match r {
                Ok(()) => { w.cs_forget_entry(&name); if let Some(d) = w.remote.dlg.as_mut() { d.ssh_lines = vec![]; } w.flash(&format!("Deleted {name} on GitHub"), cx); w.cs_refresh(cx); }
                Err(e) => w.cs_fail(e, cx),
            });
        }).detach();
        self.redraw(OVER, cx);
    }
    /// A deleted codespace leaves the globe's menu (disconnected first).
    pub fn cs_forget_entry(&mut self, name: &str) {
        for m in self.saved.settings.remote_macs.iter().filter(|m| m.codespace == name) { remote::disconnect(&m.id); }
        self.saved.settings.remote_macs.retain(|m| m.codespace != name);
        crate::core::github::forget_id(name);
        self.persist();
    }
    /// The devices let into the person's codespaces, read from GitHub.
    fn cs_devices(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move { crate::core::github::devices() }).await;
            let _ = w.update(cx, |w, cx| { if r.as_ref().err().is_some_and(|e| e == crate::core::github::SIGNED_OUT) { return w.cs_fail(r.err().unwrap_or_default(), cx) } if let Some(c) = w.remote.dlg.as_mut().and_then(|d| d.cs.as_mut()) { c.devices = Some(r); } w.redraw(OVER, cx); });
        }).detach();
    }
    /// Forget a device (the person said yes): its secret goes; each codespace drops it at its next start.
    fn cs_forget(&mut self, cx: &mut Context<Self>) {
        let Some(sec) = self.remote.dlg.as_mut().and_then(|d| d.cs.as_mut()).and_then(|c| c.forget_ask.take()) else { return };
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move { crate::core::github::forget_device(&sec) }).await;
            let _ = w.update(cx, |w, cx| match r {
                Ok(()) => { w.flash("Forgotten: your codespaces no longer let that device in once they start again", cx); w.cs_devices(cx); }
                Err(e) => w.cs_fail(e, cx),
            });
        }).detach();
    }
    /// Open the codespace (existing, or new) through GitHub's API, then connect to its Tern Server.
    fn cs_go(&mut self, repo: String, existing: Option<String>, branch: String, machine: String, restart: bool, cx: &mut Context<Self>) {
        let Some(d) = self.remote.dlg.as_mut() else { return };
        if let Some(c) = d.cs.as_mut() { if c.busy.is_some() { return } c.busy = Some(existing.clone().unwrap_or("new".into())); c.machines = None; c.stuck = None; }
        d.err = None; d.ssh_lines = vec![];
        let me = remote::my_id();
        let ask = (repo.clone(), existing.clone().unwrap_or_default());
        // the ID this device saved for it (the globe's menu) is the one it knows, once its server let this device in
        // under it (an ID only worked out never counts)
        if let Some(n) = existing.as_deref() { if crate::core::github::known_id(n).is_none() { if let Some(m) = self.saved.settings.remote_macs.iter().find(|m| m.codespace == n && m.reached) { crate::core::github::remember_id(n, &m.id); } } }
        self.with_progress(move |say| crate::core::github::open(&repo, existing.as_deref(), &branch, &machine, 240, &me, restart, say), move |w, r, cx| {
            if let Some(c) = w.remote.dlg.as_mut().and_then(|d| d.cs.as_mut()) { c.busy = None; }
            match r {
                Ok((sid, cs)) => {
                    if let Some(d) = w.remote.dlg.as_mut() { d.ssh_lines.push("The codespace runs; Tern Server starts in it (a minute the first time). Connecting…".into()); }
                    w.cs_opened(&sid, &cs, cx);
                }
                Err(e) if e == crate::core::github::RESTART => { if let Some(c) = w.remote.dlg.as_mut().and_then(|d| d.cs.as_mut()) { c.restart_ask = Some(ask.clone()); } }
                Err(e) => w.cs_fail(e, cx),
            }
            w.redraw(OVER, cx);
        }, cx);
        self.redraw(OVER, cx);
    }
    /// A codespace runs (Tern's setup in it): remembered under its server's ID, then connected with no pairing code
    /// (the codespace knows this device already; its Tern Server may take a minute to start: connecting retries).
    /// With the Connect dialog open its folders show there; closed (Claude opened it, or the person went on working),
    /// the connection is made all the same and a message says so.
    pub fn cs_opened(&mut self, sid: &str, cs: &crate::core::codespaces::Codespace, cx: &mut Context<Self>) {
        let name = if cs.display.is_empty() { cs.name.clone() } else { cs.display.clone() };
        let macs = &mut self.saved.settings.remote_macs;
        // the same codespace under an ID it no longer has (a new seed after "Use this device"): one entry
        macs.retain(|m| m.id == sid || m.codespace != cs.name);
        let stop_at = crate::core::codespaces::stop_at_ms(cs);
        let login = self.remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).and_then(|c| c.login.clone()).unwrap_or_default();
        match macs.iter_mut().find(|m| m.id == sid) { Some(m) => { m.codespace = cs.name.clone(); m.idle_min = cs.idle_min; m.server = true; m.stop_at_ms = stop_at; if !login.is_empty() { m.gh_login = login.clone(); } }
            None => macs.push(crate::core::store::RemoteMac { id: sid.to_string(), name: name.clone(), last_ms: crate::core::claude::now_ms(), server: true, codespace: cs.name.clone(), idle_min: cs.idle_min, stop_at_ms: stop_at, gh_login: login.clone(), ..Default::default() }) }
        self.persist();
        self.cs_watch(sid, cs, cx);
        if self.remote.dlg.is_some() { return self.remote_connect_as(sid.to_string(), String::new(), cx) }
        remote::reconnect(sid);
        match remote::link_with(sid, None) {
            Ok(l) => { if !l.state().online() { l.retry(None); } self.remote.states.insert(sid.to_string(), l.state()); self.flash(&format!("{name} runs on GitHub: connecting to it (a minute the first time); it is in the globe's menu"), cx); }
            Err(e) => self.flash(&e, cx),
        }
        cx.notify();
    }
    /// Two minutes after a codespace runs (its Tern Server starts in a minute), still not connected with the Connect
    /// dialog open on it: the dialog says what to look at (its creation log on GitHub) and offers to start it again;
    /// refused (it does not know this device yet): it offers to start it again, which lets it in.
    fn cs_watch(&mut self, sid: &str, cs: &crate::core::codespaces::Codespace, cx: &mut Context<Self>) {
        let secs = std::env::var("TERN_TEST_CS_STUCK_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(120u64);
        let (sid, name, repo) = (sid.to_string(), cs.name.clone(), cs.repo.clone());
        self.remote.cs_watch_gen += 1;
        let mine = self.remote.cs_watch_gen;
        let until = std::time::Instant::now() + std::time::Duration::from_secs(secs);
        cx.spawn(async move |w, cx| loop {
            cx.background_executor().timer(std::time::Duration::from_millis(if cfg!(test) { 200 } else { 2000 })).await;
            let Ok(go_on) = w.update(cx, |w, cx| {
                if w.remote.cs_watch_gen != mine { return false }
                let st = w.remote.states.get(&sid).cloned();
                if st.as_ref().is_some_and(|s| s.online()) { return false }
                let Some(d) = w.remote.dlg.as_mut() else { return false };
                // refused: said at once (the dialog lets go of a refused target); no answer: after the wait
                let refused = matches!(st, Some(LinkState::Denied(_)));
                if !refused && d.target.as_deref() != Some(sid.as_str()) { return false }
                if !refused && std::time::Instant::now() < until { return true }
                if let Some(c) = d.cs.as_mut() { if c.busy.is_none() { c.stuck = Some((name.clone(), repo.clone(), refused)); } }
                cx.notify(); false
            }) else { return };
            if !go_on { return }
        }).detach();
    }
    /// A codespace's Tern Server let this device in under this ID: the ID is kept (here and on GitHub), and its stop
    /// time read from GitHub.
    fn cs_came_online(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(m) = self.saved.settings.remote_macs.iter().find(|m| m.id == id && !m.codespace.is_empty()).cloned() else { return };
        if let Some(x) = self.saved.settings.remote_macs.iter_mut().find(|x| x.id == id) { if !x.reached { x.reached = true; self.persist(); } }
        if crate::core::github::token().is_none() { return }
        cx.spawn(async move |w, cx| {
            let (n2, i2) = (m.codespace.clone(), m.id.clone());
            let c = cx.background_executor().spawn(async move { let _ = crate::core::github::confirm_id(&n2, &i2); crate::core::github::get(&n2).ok() }).await;
            let Some(c) = c else { return };
            let at = crate::core::codespaces::stop_at_ms(&c);
            if at == 0 { return }
            let _ = w.update(cx, |w, cx| { if let Some(x) = w.saved.settings.remote_macs.iter_mut().find(|x| x.id == m.id) { x.stop_at_ms = at; x.idle_min = c.idle_min; } w.persist(); cx.notify(); });
        }).detach();
    }
    /// Every half minute: a connected codespace GitHub stops within ten minutes (its last use as GitHub sees it plus its
    /// idle time; work through Tern is not seen) is said once, with GitHub asked first (a use GitHub saw since moves it).
    pub fn cs_stop_tick(&mut self, cx: &mut Context<Self>) {
        let now = crate::core::claude::now_ms();
        // a notice whose time has passed goes by itself
        if self.cs_stop_note.as_ref().is_some_and(|n| now > n.2 + 60_000) { self.cs_stop_note = None; self.redraw(OVER, cx); }
        // (0.11.0) how long each codespace has run, as seen here
        let mut up_changed = false;
        for m in self.saved.settings.remote_macs.iter_mut().filter(|m| !m.codespace.is_empty()) {
            let on = self.remote.states.get(&m.id).is_some_and(|s| s.online());
            if on && m.up_ms == 0 { m.up_ms = now; up_changed = true; self.remote.cs_tried.remove(&m.codespace); } else if !on && m.up_ms != 0 { m.up_ms = 0; up_changed = true; }
        }
        if up_changed { self.persist(); cx.notify(); }
        // (0.11.0) every minute the connected machines say how they are (a restart for an update is told to everyone,
        // not only when the globe's menu opens)
        if now.saturating_sub(self.remote.loads_at) >= 60_000 { self.remote.loads_at = now; self.remote_read_loads(cx); }
        // (0.11.0) Start again: a codespace GitHub stopped, which this device still needs (a project of it open, or a
        // project's network through it), is started again (at most once in 5 minutes) and reconnected
        for m in self.saved.settings.remote_macs.clone().into_iter().filter(|m| m.cs_again && !m.codespace.is_empty()) {
            if self.remote.states.get(&m.id).is_some_and(|s| s.online()) { continue }
            let needed = self.saved.projects.iter().any(|p| remote::split(&p.root).is_some_and(|(i, _)| i == m.id) || p.net.as_ref().is_some_and(|n| n.machine == m.id)) || self.saved.settings.net_default.as_ref().is_some_and(|n| n.machine == m.id);
            if !needed || self.remote.cs_tried.get(&m.codespace).is_some_and(|t| now < t + 5 * 60_000) { continue }
            self.remote.cs_tried.insert(m.codespace.clone(), now);
            let (name, id, label) = (m.codespace.clone(), m.id.clone(), m.name.clone());
            cx.spawn(async move |w, cx| {
                let n2 = name.clone();
                let r = cx.background_executor().spawn(async move { match crate::core::github::get(&n2) { Ok(c) if c.state == "Shutdown" => crate::core::github::start(&n2).map(|_| true), Ok(_) => Ok(false), Err(e) => Err(e) } }).await;
                let _ = w.update(cx, |w, cx| { match r { Ok(true) => { w.flash(&format!("GitHub stopped {label}: starting it again"), cx); let _ = remote::link(&id); } Ok(false) => {} Err(e) => w.flash(&format!("{label}: {e}"), cx) } });
            }).detach();
        }
        for m in self.saved.settings.remote_macs.clone() {
            if m.codespace.is_empty() || !self.remote.states.get(&m.id).is_some_and(|s| s.online()) { continue }
            // its time not known here, or past (another device started it again): GitHub is asked, every ten minutes
            let unknown = m.stop_at_ms == 0 || now > m.stop_at_ms + 5 * 60_000;
            let near = !unknown && now + 10 * 60_000 >= m.stop_at_ms;
            if unknown { if self.remote.cs_asked.get(&m.codespace).is_some_and(|t| now < t + 10 * 60_000) { continue } self.remote.cs_asked.insert(m.codespace.clone(), now); }
            else if !near || self.remote.cs_warned.contains(&format!("{}:{}", m.codespace, m.stop_at_ms)) { continue }
            let n2 = m.codespace.clone();
            cx.spawn(async move |w, cx| {
                let r = cx.background_executor().spawn(async move { crate::core::github::get(&n2) }).await;
                let _ = w.update(cx, |w, cx| {
                    let mut at = m.stop_at_ms;
                    if let Ok(c) = &r {
                        if c.state != "Available" { return }
                        let s = crate::core::codespaces::stop_at_ms(c);
                        if s > 0 { at = s; }
                    }
                    if at != m.stop_at_ms { if let Some(x) = w.saved.settings.remote_macs.iter_mut().find(|x| x.id == m.id) { x.stop_at_ms = at; } w.persist(); }
                    let now = crate::core::claude::now_ms();
                    // said once per stop, within its last ten minutes
                    if at == 0 || now + 10 * 60_000 < at || now > at + 60_000 || !w.remote.cs_warned.insert(format!("{}:{at}", m.codespace)) { w.redraw(OVER, cx); return }
                    let clock = crate::core::codespaces::clock(at);
                    if !cfg!(test) { crate::core::files::notify(&format!("GitHub stops {} at {clock}", m.name), "Unless it sees use in its own editor. Its files are kept; Claude sessions and terminals there stop. Start it again from Tern's globe."); }
                    w.cs_stop_note = Some((m.codespace.clone(), m.name.clone(), at));
                    w.redraw(OVER, cx);
                });
            }).detach();
        }
    }
    /// (0.11.0) Codespaces running now (connected), by their names.
    pub fn running_codespaces(&self) -> Vec<String> {
        self.saved.settings.remote_macs.iter().filter(|m| !m.codespace.is_empty() && self.remote.states.get(&m.id).is_some_and(|s| s.online())).map(|m| m.name.clone()).collect()
    }
    /// (0.11.0) Stop a codespace (the globe's Stop): asked once; what runs there stops, its files are kept.
    pub fn cs_stop_ask_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (cs, name) = self.cs_stop_ask.clone()?;
        Some(div().absolute().occlude().inset_0().bg(t.scrim).flex().items_center().justify_center().key_context("Overlay")
            .child(div().w(px(400.)).max_w(gpui_kit::relative(0.9)).p(px(18.)).rounded(px(14.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg().flex().flex_col().gap(px(10.))
                .child(div().relative().child(probe("cs-stopask")).font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).child(format!("Stop {name}?")))
                .child(div().text_size(px(13.)).text_color(t.mu).child("What runs there stops; its files are kept."))
                .child(div().flex().justify_end().gap(px(8.)).pt(px(4.))
                    .child(div().id("cs-stopask-cancel").relative().child(probe("cs-stopask-cancel")).child(ghost(t).child("Cancel")).on_click(cx.listener(|w, _, _, cx| { w.cs_stop_ask = None; w.redraw(OVER, cx); })))
                    .child(div().id("cs-stopask-yes").relative().child(probe("cs-stopask-yes")).child(div().h(px(28.)).px(px(14.)).flex().items_center().rounded(px(8.)).cursor_pointer().bg(t.red).text_color(gpui_kit::white()).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child("Stop"))
                        .on_click(cx.listener(move |w, _, _, cx| { w.cs_stop_ask = None; w.redraw(OVER, cx); w.cs_stop_now(&cs, cx); })))))
            .into_any_element())
    }
    /// Stop a codespace on GitHub; this device disconnects from it first.
    pub fn cs_stop_now(&mut self, codespace: &str, cx: &mut Context<Self>) {
        if let Some(m) = self.saved.settings.remote_macs.iter_mut().find(|m| m.codespace == codespace) { remote::disconnect(&m.id); m.up_ms = 0; }
        // stopped by the person: Start again leaves it stopped until it is connected again
        self.remote.cs_tried.insert(codespace.to_string(), u64::MAX / 2);
        self.persist();
        self.cs_stop(codespace, cx);
    }
    /// The notice: GitHub stops a codespace soon. Start it again now (a fresh idle time; what runs there stops), or OK.
    pub fn cs_stop_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (cs, name, at) = self.cs_stop_note.clone()?;
        let clock = crate::core::codespaces::clock(at);
        Some(div().absolute().occlude().top(px(56.)).left_0().right_0().flex().justify_center().px(px(12.))
            .child(div().w_full().max_w(px(460.)).p(px(16.)).rounded(px(14.)).bg(t.modal).border_1().border_color(t.amber).shadow_lg().flex().flex_col().gap(px(8.))
                .child(div().relative().child(probe("cs-stop-note")).font_weight(FontWeight::SEMIBOLD).child(format!("GitHub stops {name} at {clock}{}", if self.saved.settings.remote_macs.iter().any(|m| m.codespace == cs && m.cs_again) { " · Tern starts it again" } else { "" })))
                .child(div().text_size(px(13.)).text_color(t.mu).child("Unless it sees use from another editor connected to it, or on its page on GitHub: work through Tern is not counted. Its files are kept; Claude sessions and terminals running there stop. Starting it again now gives it a fresh idle time (what runs there stops now instead)."))
                .child(div().flex().flex_wrap().justify_end().gap(px(8.))
                    .child(div().id("cs-stop-again").relative().child(probe("cs-stop-again")).child(ghost(t).child("Start it again now")).on_click(cx.listener(move |w, _, window, cx| { w.cs_stop_note = None; w.open_remote(window, cx); w.cs_open(window, cx); w.cs_connect_r(&cs, true, cx); })))
                    .child(div().id("cs-stop-ok").relative().child(probe("cs-stop-ok")).child(primary(t).child("OK")).on_click(cx.listener(|w, _, _, cx| { w.cs_stop_note = None; w.redraw(OVER, cx); })))))
            .into_any_element())
    }
    /// New codespace: first the sizes GitHub offers (and the question), then create, set up and connect.
    fn cs_new(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.remote.dlg.as_mut().and_then(|d| d.cs.as_mut()) else { return };
        let repo = c.repo.read(cx).value().trim().to_string();
        c.machines = None; c.machine.clear();
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move { crate::core::github::machines(&repo) }).await;
            let _ = w.update(cx, |w, cx| { if let Err(e) = &r { if e == crate::core::github::SIGNED_OUT { return w.cs_fail(e.clone(), cx) } } if let Some(c) = w.remote.dlg.as_mut().and_then(|d| d.cs.as_mut()) { if let Ok(m) = &r { c.machine = m.first().map(|x| x.0.clone()).unwrap_or_default(); } c.machines = Some(r); } w.redraw(OVER, cx); });
        }).detach();
        self.redraw(OVER, cx);
    }
    fn cs_create(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.remote.dlg.as_mut().and_then(|d| d.cs.as_mut()) else { return };
        if c.busy.is_some() { return }
        let (repo, branch) = (c.repo.read(cx).value().trim().to_string(), c.branch.read(cx).value().trim().to_string());
        let (r2, b2) = (repo.clone(), branch.clone());
        // the branch set up first (asked) when it is not yet; then the new codespace
        cx.spawn(async move |w, cx| {
            let up = cx.background_executor().spawn(async move { crate::core::github::is_set_up(&r2, &b2) }).await;
            let _ = w.update(cx, |w, cx| match up {
                Ok(true) => { let m = w.remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).map(|c| c.machine.clone()).unwrap_or_default(); w.cs_go(repo.clone(), None, branch.clone(), m, false, cx) }
                Ok(false) => { if let Some(x) = w.remote.dlg.as_mut().and_then(|d| d.cs.as_mut()) { x.setup_ask = Some((repo.clone(), branch.clone())); } w.redraw(OVER, cx); }
                Err(e) => w.cs_fail(e, cx),
            });
        }).detach();
        self.redraw(OVER, cx);
    }
    pub(crate) fn cs_stop(&mut self, name: &str, cx: &mut Context<Self>) {
        let n = name.to_string();
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move { crate::core::github::stop(&n) }).await;
            let _ = w.update(cx, |w, cx| { match r { Ok(()) => { w.flash("Stopped: GitHub no longer bills its hours (its storage stays). Connect starts it again.", cx); w.cs_refresh(cx); } Err(e) => w.cs_fail(e, cx) } });
        }).detach();
    }
    pub(crate) fn remote_browse(&mut self, path: &str, cx: &mut Context<Self>) {
        if let Some(d) = self.remote.dlg.as_mut() { d.browse = Some((path.to_string(), None)); }
        remote::browse(path); cx.notify();
    }
    #[cfg(test)] pub fn remote_browse_pub(&mut self, path: &str, cx: &mut Context<Self>) { self.remote_browse(path, cx) }
    /// A Mac from the globe's menu: connect (again) and show its folders.
    pub fn remote_quick(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.remote.menu = false;
        self.open_remote(window, cx);
        // a codespace not connected: started again (GitHub stopped it), its Tern Server too, then connected
        if let Some(m) = self.saved.settings.remote_macs.iter().find(|m| m.id == id && !m.codespace.is_empty()).cloned() {
            if !self.remote.states.get(id).is_some_and(|s| s.online()) {
                self.cs_open(window, cx);
                // knock first (a running codespace answers in seconds, GitHub not needed); only when it does not answer,
                // GitHub starts it (it stopped) and gives it this device again
                if let Some(c) = self.remote.dlg.as_mut().and_then(|d| d.cs.as_mut()) { c.busy = Some(m.codespace.clone()); }
                if let Some(d) = self.remote.dlg.as_mut() { d.ssh_lines = vec![format!("Connecting to {}…", m.name)]; }
                let (id2, name) = (id.to_string(), m.codespace.clone());
                cx.spawn(async move |w, cx| {
                    let i3 = id2.clone();
                    let up = cx.background_executor().spawn(async move { remote::reconnect(&i3); remote::link_with(&i3, None).ok().is_some_and(|l| { if !l.state().online() { l.retry(None); } remote::rt().block_on(async { l.online(std::time::Duration::from_secs(if cfg!(test) { 4 } else { 6 })).await.is_ok() }) }) }).await;
                    let _ = w.update(cx, |w, cx| {
                        if let Some(c) = w.remote.dlg.as_mut().and_then(|d| d.cs.as_mut()) { c.busy = None; }
                        if up { w.remote_connect_as(id2.clone(), String::new(), cx) } else { w.cs_connect(&name, 0, cx) }
                    });
                }).detach();
                return
            }
        }
        if let Some(d) = self.remote.dlg.as_ref() { let inp = d.id.clone(); let id = id.to_string(); inp.update(cx, |s, cx| s.set_value(id, window, cx)); }
        self.remote_connect(cx);
    }
    /// How each connected machine is doing (load, memory, disk), read for the globe's menu.
    pub fn remote_read_loads(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.remote.states.iter().filter(|(_, s)| s.online()).map(|(i, _)| i.clone()).filter(|i| remote::link(i).ok().is_some_and(|l| l.has("machine_load"))).collect();
        for id in ids {
            cx.spawn(async move |w, cx| {
                let i2 = id.clone();
                let r = cx.background_executor().spawn(async move { remote::call(&remote::join(&i2, "/"), "machine", serde_json::json!({})) }).await;
                if let Ok(v) = r { let _ = w.update(cx, |w, cx| {
                    // (0.11.0) the machine restarts for an update soon: said once
                    let at = v["restart_at"].as_u64().unwrap_or(0);
                    if at > crate::core::claude::now_ms() && w.remote.restart_said.insert(format!("{id}:{at}")) {
                        let name = w.saved.settings.remote_macs.iter().find(|m| m.id == id).map(|m| m.name.clone()).unwrap_or_else(|| remote::short(&id));
                        let mins = (at - crate::core::claude::now_ms()).div_ceil(60_000);
                        let line = format!("{name} restarts in {mins} minute{} for an update (it waits for running work)", if mins == 1 { "" } else { "s" });
                        if w.window_active { w.flash(&line, cx); } else { crate::core::files::notify(&name, &line); }
                    }
                    w.remote.loads.insert(id, v); w.redraw(OVER, cx); }); }
            }).detach();
        }
    }
    /// Turn the browser on a server on or off (its Chromium is set up there first: a minute).
    pub fn remote_browser(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        self.flash(if on { "Turning on the browser on the server…" } else { "Turning off the browser on the server…" }, cx);
        let i2 = id.to_string();
        cx.spawn(async move |w, cx| {
            let i3 = i2.clone();
            let r = cx.background_executor().spawn(async move { remote::call(&remote::join(&i3, "/"), "browser_set", serde_json::json!({ "on": on })) }).await;
            let _ = w.update(cx, |w, cx| { match r { Ok(v) => w.flash(v.as_str().unwrap_or("Done"), cx), Err(e) => w.flash(&e, cx) } w.remote_read_loads(cx); });
        }).detach();
    }
    /// A machine's load and disk in a few words, and whether its disk is almost full.
    pub fn load_words(v: &serde_json::Value) -> (String, bool) {
        let free = v["disk_free_gb"].as_f64().unwrap_or(0.0);
        // the machine's own word (one rule, there)
        let low = v["disk_low"].as_bool().unwrap_or(false);
        let load = v["load"].as_f64().unwrap_or(-1.0); let cpus = v["cpus"].as_u64().unwrap_or(1).max(1) as f64;
        // plain words: busy or not, the memory it has left, the disk's free space (small amounts with a decimal)
        let busy = if load < 0.0 { "" } else if load / cpus > 0.9 { "busy" } else if load / cpus > 0.5 { "working" } else { "idle" };
        let gb = |x: f64| if x < 10.0 { format!("{x:.1} GB") } else { format!("{x:.0} GB") };
        let mem = v["mem_free_gb"].as_f64().filter(|m| *m > 0.0).map(|m| format!(" · {} memory free", gb(m))).unwrap_or_default();
        (format!("{busy}{mem}{}{} disk free{}", if busy.is_empty() && mem.is_empty() { "" } else { " · " }, gb(free), if low { " (almost full)" } else { "" }), low)
    }
    /// The globe's menu, the one list of machines (0.13.0): each machine
    /// with its status dot and words, its own recent projects under it, and for a connected one Open Folder…,
    /// Terminal, Docker and ⏏ Disconnect (visible buttons: touch); a tap on one not connected connects it (no folder
    /// forced); Connect to a Machine… at the bottom. Status is what the links say (never tested while drawing).
    pub fn remote_menu(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.remote.menu { return None }
        let item = |id: String| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().flex().items_center().gap(px(8.)).px(px(10.)).min_h(px(34.)).rounded(px(7.)).text_size(px(13.)).hover(|s| s.bg(t.hover));
        let chip_btn = |id: String, label: &str| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().flex_none().px(px(8.)).h(px(24.)).flex().items_center().rounded(px(6.)).bg(t.chip).text_size(px(12.)).text_color(t.tx).hover(|s| s.bg(t.hover)).child(label.to_string());
        let macs = self.saved.settings.remote_macs.clone();
        let at = self.remote.menu_at.unwrap_or(gpui_kit::point(px(200.), px(12.)));
        let mut col = div().absolute().occlude().left((at.x - px(16.)).max(px(8.))).top(px(46.)).w(px(420.)).max_w(gpui_kit::relative(0.9)).max_h(crate::ui::overlays::ov_max(640.)).p(px(4.)).flex().flex_col().rounded(px(10.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg()
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let mut body = div().id("rmac-list").flex_1().min_h_0().overflow_y_scroll().flex().flex_col();
        if !macs.is_empty() { body = body.child(div().px(px(10.)).pt(px(6.)).pb(px(4.)).text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child("MACHINES")); }
        for (i, m) in macs.iter().enumerate() {
            let st = self.remote.states.get(&m.id).cloned();
            let online = st.as_ref().is_some_and(|s| s.online());
            // a link being made or kept (it reconnects by itself) vs. none: "not connected"
            let trying = !online && !remote::is_disconnected(&m.id) && matches!(st, Some(LinkState::Connecting) | Some(LinkState::Waiting { .. }) | Some(LinkState::Offline(_))) && (m.linked || self.saved.projects.iter().any(|p| remote::split(&p.root).is_some_and(|(x, _)| x == m.id)));
            let denied = match &st { Some(LinkState::Denied(w)) => Some(w.clone()), _ => None };
            // how it is doing (a disk almost full in amber)
            let lw = self.remote.loads.get(&m.id).filter(|_| online).map(Self::load_words);
            // a Tern Server: the browser there, on or off by a tap (0.7.1)
            let br = self.remote.loads.get(&m.id).filter(|v| online && v["server"] == true).map(|v| v["browser"] == true);
            let id1 = m.id.clone();
            let kind = if !m.codespace.is_empty() { if online && m.stop_at_ms > crate::core::claude::now_ms() { format!("codespace · {}GitHub stops it at {}", up_words(m.up_ms), crate::core::codespaces::clock(m.stop_at_ms)) } else { format!("codespace · {}", crate::core::codespaces::stop_short(m.idle_min)) } } else if m.server { "server".to_string() } else { remote::short(&m.id) };
            let state_words = match &st {
                Some(LinkState::Online { via, rtt, .. }) => match via_words(via, *rtt) { w if w.is_empty() => "connected".to_string(), w => format!("connected · {w}") },
                Some(LinkState::Waiting { .. }) if trying => "waiting to be let in".to_string(),
                _ if denied.is_some() => "not let in: tap to connect".to_string(),
                _ if trying => "connecting…".to_string(),
                _ if !m.codespace.is_empty() => "tap to start and connect".to_string(),
                _ => "not connected · tap to connect".to_string(),
            };
            let dot = if online { t.green } else if trying { t.amber } else if denied.is_some() { t.red } else { t.fa };
            let codespace = !m.codespace.is_empty();
            let mut row = item(format!("rmac-{i}")).child(div().size(px(8.)).flex_none().rounded(px(4.)).bg(dot))
                .child(div().flex_1().min_w_0().flex().flex_col().child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(t.tx).font_weight(FontWeight::MEDIUM).child(m.name.clone())).child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(11.5)).text_color(t.fa).child(format!("{kind} · {state_words}")))
                    .when_some(lw, |d, (w, low)| d.child(div().relative().child(probe(format!("rmac-load-{i}"))).text_size(px(11.5)).text_color(if low { t.amber } else { t.fa }).child(w)))
                    .when_some(denied.clone(), |d, w| d.child(div().text_size(px(11.5)).text_color(t.red).child(w))));
            // eject-style Disconnect next to the machine (Finder's ⏏); a machine not connected: forget it (✕)
            if online || trying {
                let id2 = m.id.clone();
                row = row.child(div().id(SharedString::from(format!("rmac-off-{i}"))).relative().child(probe(format!("rmac-off-{i}"))).cursor_pointer().flex_none().px(px(8.)).h(px(24.)).flex().items_center().gap(px(4.)).rounded(px(6.)).bg(t.chip).text_size(px(12.)).text_color(t.tx).hover(|s| s.bg(t.hover)).child("⏏").child("Disconnect")
                    .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Disconnect: Claude and terminals keep running there").build(window, cx))
                    .on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); w.remote.menu = false; w.machine_disconnect(&id2, cx); })));
            } else {
                let id3 = m.id.clone();
                row = row.child(div().id(SharedString::from(format!("rmac-x-{i}"))).relative().child(probe(format!("rmac-x-{i}"))).cursor_pointer().flex_none().px(px(6.)).text_color(t.fa).hover(|s| s.text_color(t.tx)).child("✕")
                    .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Forget this machine").build(window, cx))
                    .on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); w.saved.settings.remote_macs.retain(|x| x.id != id3); w.persist(); cx.notify(); })));
            }
            // a tap: connected → Open Folder… on it; not connected → connect here (a codespace or one that refused: the dialog)
            row = row.on_click(cx.listener(move |w, _, window, cx| {
                if w.remote.states.get(&id1).is_some_and(|s| s.online()) { w.open_folder_on(Some(&id1), window, cx); }
                else if codespace || matches!(w.remote.states.get(&id1), Some(LinkState::Denied(_))) { w.remote_quick(&id1, window, cx); }
                else { w.machine_connect(&id1, cx); }
            }));
            body = body.child(row);
            // what it offers when connected: Open Folder…, Terminal, Docker (and a server's and a codespace's own)
            let mut acts = div().flex().flex_wrap().gap(px(6.)).pl(px(26.)).pr(px(10.)).pb(px(4.));
            let mut any = false;
            if online {
                any = true;
                let (a, b, c) = (m.id.clone(), m.id.clone(), m.id.clone());
                acts = acts.child(div().id(SharedString::from(format!("rmac-open-{i}"))).relative().child(probe(format!("rmac-open-{i}"))).cursor_pointer().flex_none().px(px(8.)).h(px(24.)).flex().items_center().rounded(px(6.)).bg(t.clay).text_color(t.on_clay).text_size(px(12.)).child("Open Folder…")
                        .on_click(cx.listener(move |w, _, window, cx| { cx.stop_propagation(); w.open_folder_on(Some(&a), window, cx); })))
                    .child(chip_btn(format!("rmac-term-{i}"), "Terminal").on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); w.machine_terminal(&b, cx); })))
                    .child(chip_btn(format!("rmac-docker-{i}"), "Docker").on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); w.machine_docker(&c, cx); })));
            }
            if let Some(on) = br { any = true; let id4 = m.id.clone(); acts = acts.child(chip_btn(format!("rmac-br-{i}"), if on { "Browser on" } else { "Browser off" }).when(on, |d| d.bg(t.sel_soft)).on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); w.remote_browser(&id4, !on, cx); }))); }
            // (0.11.0) a codespace: Start again (when GitHub stops it), on or off; a running one: Stop (billed by the hour)
            if codespace {
                any = true;
                let (id7, again) = (m.id.clone(), m.cs_again);
                acts = acts.child(chip_btn(format!("rmac-csagain-{i}"), if again { "Start again: on" } else { "Start again: off" }).when(again, |d| d.bg(t.sel_soft))
                    .on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); if let Some(x) = w.saved.settings.remote_macs.iter_mut().find(|x| x.id == id7) { x.cs_again = !again; } w.persist(); w.flash(if again { "Start again: off" } else { "Start again: on (when GitHub stops it and you still use it)" }, cx); cx.notify(); })));
                if online { let (cs6, n6) = (m.codespace.clone(), m.name.clone()); acts = acts.child(chip_btn(format!("rmac-csstop-{i}"), "Stop").text_color(t.red).on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); w.remote.menu = false; w.cs_stop_ask = Some((cs6.clone(), n6.clone())); w.redraw(OVER, cx); }))); }
            }
            if any { body = body.child(acts); }
            // its own recent projects (a tap opens; not connected: it connects first)
            for (j, r) in crate::core::recent::of_machine(&self.saved.recent, &m.id).into_iter().take(4).enumerate() {
                body = body.child(div().pl(px(16.)).child(self.recent_row(t, &format!("rmac-r-{i}-{j}"), r, false, true, cx)));
            }
        }
        if !macs.is_empty() { body = body.child(div().h(px(1.)).my(px(4.)).bg(t.bd)); }
        body = body.child(item("rmac-new".into()).child(icon("plus", 13., t.mu)).child(div().text_color(t.tx).child("Connect to a Machine…")).on_click(cx.listener(|w, _, window, cx| { w.remote.menu = false; w.open_remote(window, cx); })));
        if !macs.is_empty() { body = body.child(item("rmac-setup".into()).child(icon("gear", 13., t.mu)).child(div().text_color(t.mu).child("Machine Settings…")).on_click(cx.listener(|w, _, window, cx| { w.remote.menu = false; w.open_overlay("settings", window, cx); if let Some(o) = w.overlay.as_mut() { o.tab = "machines".into(); } cx.notify(); }))); }
        col = col.child(body);
        Some(col.into_any_element())
    }
    /// The Mac being worked on: who is connected now, and Disconnect (it must be let in again).
    pub fn remote_guests_chip(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let g = &remote::told().guests;
        let (name, id) = g.first().cloned()?;
        let more = g.len().saturating_sub(1);
        Some(div().flex().items_center().gap(px(6.)).text_color(t.green).child(icon("globe", 13., t.green)).child(format!("{name}{} connected", if more > 0 { format!(" +{more}") } else { String::new() }))
            .child(div().id("rm-kick").relative().child(probe("rm-kick")).cursor_pointer().px(px(6.)).h(px(20.)).flex().items_center().rounded(px(5.)).bg(t.chip).text_size(px(12.)).text_color(t.tx).hover(|s| s.bg(t.hover)).child("Disconnect")
                .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Disconnect it now; it must be let in again (Allow, or the password) to come back").build(window, cx))
                .on_click(cx.listener(move |w, _, _, cx| { remote::kick(&id); w.flash("Disconnected: it must be let in again to come back", cx); cx.notify(); })))
            .into_any_element())
    }
    /// Open a folder of the other Mac as a project.
    pub fn remote_open_folder(&mut self, path: &str, cx: &mut Context<Self>) {
        self.overlay = None; self.remote.dlg = None;
        self.open_project_from(path, cx);
    }
    /// (0.13.0) The same, chosen by the person in the folders dialog: This Tab / New Tab is asked when needed.
    pub fn remote_open_folder_asking(&mut self, path: &str, cx: &mut Context<Self>) {
        self.overlay = None; self.remote.dlg = None;
        self.open_project_asking(path, cx);
    }

    /// Keep the Mac awake as the setting says, or while a Mac is connected to this one (the screen may sleep then).
    pub fn apply_awake(&self) {
        let mode = if self.saved.settings.keep_awake != "off" { self.saved.settings.keep_awake.as_str() } else if self.remote.awake_auto { "system" } else { "off" };
        crate::core::awake::apply(mode);
    }
    pub fn awake_on(&self) -> bool { self.saved.settings.keep_awake != "off" || self.remote.awake_auto }
    /// ☕ (status bar) and Tern menu → Keep Mac Awake: on or off for this Mac.
    pub fn toggle_awake(&mut self, cx: &mut Context<Self>) {
        if self.awake_on() {
            self.saved.settings.keep_awake = "off".into();
            // turned off while a Mac is connected: it stays off until that Mac has left
            if self.remote.awake_auto { self.remote.awake_auto = false; self.remote.awake_declined = true; }
        } else { self.saved.settings.keep_awake = "on".into(); }
        self.apply_awake(); self.persist();
        self.flash(if self.awake_on() { "Kept awake while Tern is open" } else { "Keep awake is off" }, cx);
        cx.notify();
    }
    /// Take what came from the network side.
    pub fn pump_remote(&mut self, window: &mut Window, cx: &mut Context<Self>) { for ev in remote::take_ui() { self.on_remote(ev, window, cx); } }
    /// What came back from the other Mac (or from a Mac asking to come in).
    pub fn on_remote(&mut self, ev: RemoteUi, window: &mut Window, cx: &mut Context<Self>) {
        // (0.18.1) what the window draws of the network side is taken here, with the event that tells of it
        if matches!(ev, RemoteUi::State { .. } | RemoteUi::Host(_) | RemoteUi::Saved { .. } | RemoteUi::Changed) && remote::look() { cx.notify(); }
        match ev {
            RemoteUi::Dir { path, entries } => { self.tree.dirs.insert(path, entries); }
            RemoteUi::Git { root, status, branch } => { if let Some(p) = self.saved.projects.iter_mut().find(|p| p.root == root) { p.git = std::sync::Arc::new(crate::core::gitstat::map_of(status, crate::core::gitstat::limit())); p.branch = branch; } }
            // (0.18.2) larger than the editor takes: read only. An editor that has it goes on in that view, or asks when it has edits
            RemoteUi::Big { path } => {
                let jump = self.remote.goto.remove(&path); let opening = self.remote.opening.remove(&path);
                if let Some(mine) = self.remote.refused.remove(&path).or_else(|| self.editors.carry.remove(&path)) { self.editors.open_text(&path, String::new(), window, cx, |w: &mut Workspace, p: &str, cx| { if w.saved.settings.auto_save { w.schedule_save(p.to_string(), cx); } w.redraw(CENTER, cx); }); self.editors.set_unsaved(&path, mine, window, cx); }
                let theirs = self.remote.take_theirs.remove(&path);
                if self.editors.docs.contains_key(&path) { if self.editors.is_dirty(&path, cx) && !theirs { self.editors.changed.insert(path.clone()); } else { self.editors.changed.remove(&path); self.editors.outgrew.push(path.clone()); self.big_instead(window, cx); } if opening { self.open_at_home(&path, window, cx); } self.redraw(CENTER.and(crate::ui::parts::STATUS), cx); }
                else if opening { self.big_open(&path, jump, cx); self.open_at_home(&path, window, cx); }
            }
            RemoteUi::File { path, text } => {
                let jump = self.remote.goto.remove(&path);
                if self.remote.opening.remove(&path) {
                    match text {
                        Ok(t) => { let was = remote::base_of(&path); remote::seen(&path, &t); /* (its text is not the one the waiting edits were made on) */ let other = was.is_some() && was != remote::base_of(&path); self.editors.views.remove(&path); self.editors.big.remove(&path); let carried = self.editors.carry.remove(&path); self.editors.open_text(&path, t, window, cx, |w: &mut Workspace, p: &str, cx| { if w.saved.settings.auto_save { w.schedule_save(p.to_string(), cx); } w.lsp_changed(p, cx); w.redraw(CENTER, cx); });
                            // a refused save of this file: the user's text comes back as unsaved edits, with the question
                            if let Some(mine) = self.remote.refused.remove(&path) { self.editors.set_unsaved(&path, mine, window, cx); self.editors.changed.insert(path.clone()); }
                            else if let Some(mine) = carried { self.editors.set_unsaved(&path, mine, window, cx); if other && self.editors.is_dirty(&path, cx) { self.editors.changed.insert(path.clone()); } }
                            if let Some(st) = self.editors.docs.get(&path).map(|d| d.state.clone()) { self.attach_lsp(&path, &st, cx); }
                            if self.review_edits(&path) { self.redraw(crate::ui::parts::VIEW, cx); } else { self.open_at_home(&path, window, cx); }
                            if let Some(j) = jump { self.jump_in(&path, j, window, cx); } }
                        // a refused save of a file that cannot be read there (removed): the user's text still gets an
                        // editor, unsaved, with the question (Keep Mine puts the file back)
                        Err(e) if self.remote.refused.contains_key(&path) || self.editors.carry.contains_key(&path) => {
                            let mine = self.remote.refused.remove(&path).or_else(|| self.editors.carry.remove(&path)).unwrap_or_default();
                            self.editors.open_text(&path, String::new(), window, cx, |w: &mut Workspace, p: &str, cx| { if w.saved.settings.auto_save { w.schedule_save(p.to_string(), cx); } w.redraw(CENTER, cx); });
                            self.editors.set_unsaved(&path, mine, window, cx); self.editors.changed.insert(path.clone());
                            self.open_at_home(&path, window, cx);
                            self.flash(&format!("{} is not on the other machine any more ({e}): your text is kept here; Keep Mine puts it back", path.rsplit('/').next().unwrap_or("")), cx); cx.notify();
                        }
                        // "Open as Text Anyway" of a card: the card stays, with why
                        Err(e) if self.editors.views.contains_key(&path) => self.flash(&format!("Not text there: {e}"), cx),
                        Err(e) => self.flash(&format!("Could not open it: {e}"), cx),
                    }
                } else {
                    match text {
                        Ok(t) if self.remote.take_theirs.remove(&path) => { remote::seen(&path, &t); self.editors.set_text(&path, &t, window, cx); self.editors.changed.remove(&path); cx.notify(); }
                        Ok(t) => { let t2 = t.clone(); if self.editors.reload_text(&path, t, window, cx) { remote::seen(&path, &t2); } }
                        Err(e) if self.remote.take_theirs.remove(&path) => self.flash(&format!("Could not load their version: {e}"), cx),
                        Err(_) => {}
                    }
                }
            }
            // written there: the editor's saved text is what was written (edits made since stay unsaved)
            // written there: an editor showing that text (or edited since) counts it as saved; one with no edits that
            // shows something else takes what was written (another writer here, e.g. /export, wrote the file)
            RemoteUi::Saved { path, err: None, text } => {
                self.review_nonce += 1;
                // one of this editor's own saves: it and the ones sent before it are answered
                let mine = match self.editors.sent.get_mut(&path).and_then(|v| v.iter().position(|t| *t == text.as_str()).map(|i| (v, i))) { Some((v, i)) => { v.drain(..=i); true } None => false };
                let state = self.editors.docs.get(&path).map(|d| (d.state.read(cx).text().clone(), d.saved.clone()));
                match state {
                    // this editor's own save: what it sent is saved now (edits or an undo made since stay as they are)
                    Some((now, _)) if mine => { let r = gpui_component::input::Rope::from_str(&text); self.editors.confirm(&path, if now == r { now } else { r }) }
                    // another writer here (e.g. /export): an editor with no edits shows it; one with edits asks
                    Some((now, saved)) if now == saved => { if now != text.as_str() { self.editors.set_text(&path, &text, window, cx); remote::seen(&path, &text); } }
                    Some((now, _)) if now != text.as_str() => { self.editors.changed.insert(path.clone()); }
                    Some((now, _)) => self.editors.confirm(&path, now),
                    None => {}
                }
                self.remote.homeless.remove(&path); self.file_written(&path, cx);
                self.refresh_git(); cx.notify();
            }
            // the other machine is away: kept and written when it is back; the editor stays unsaved until then
            RemoteUi::Saved { err: Some(e), .. } if e == "waiting" => { cx.notify(); }
            // changed (or removed) there since this Tern saw it: nothing overwritten; the user's text stays theirs to keep
            RemoteUi::Saved { path, err: Some(e), text } if e == "conflict" => {
                self.editors.changed.insert(path.clone());
                if !self.editors.docs.contains_key(&path) { self.not_written(&path, None, text, window, cx); self.redraw(CENTER, cx); return }
                self.flash(&format!("{} changed on the other machine since you last saw it: nothing was overwritten. Choose which version to keep.", path.rsplit('/').next().unwrap_or("")), cx); cx.notify();
            }
            // it could not write it (a full disk, no permission): the text stays the person's, also when its tab was closed
            // meanwhile (it opens again), and the bar over it says why
            RemoteUi::Saved { path, err: Some(e), text } => {
                if !self.editors.docs.contains_key(&path) { self.not_written(&path, Some(e), text, window, cx); self.redraw(CENTER, cx); return }
                self.flash(&format!("Not saved on the other machine ({}): {e}", path.rsplit('/').next().unwrap_or("")), cx);
                self.editors.unsaved.insert(path, e); self.redraw(CENTER, cx);
            }
            RemoteUi::State { id, state } => {
                // remembered for the globe's menu (named as that Mac calls itself)
                // the shown project is on this machine: its Claude Code is checked (the card says what is missing there)
                if state.online() && !self.remote.states.get(&id).is_some_and(|s| s.online()) { self.claude_up.forget(&id); }
                if state.online() && self.project().is_some_and(|p| remote::split(&p.root).is_some_and(|(i, _)| i == id)) { self.check_claude_health(cx); }
                // (this Mac's engine is not a Mac of the recent list)
                if let (false, LinkState::Online { host, .. }) = (remote::localengine::is_engine(&id), &state) {
                    let now = crate::core::claude::now_ms();
                    let macs = &mut self.saved.settings.remote_macs;
                    // (0.13.0) connected: it stays so until Disconnect (also with no project of it open, and after a restart)
                    match macs.iter_mut().find(|m| m.id == id) { Some(m) => { m.name = host.clone(); m.last_ms = now; m.linked = true; } None => macs.push(crate::core::store::RemoteMac { addr: String::new(), server: false, id: id.clone(), name: host.clone(), last_ms: now, linked: true, ..Default::default() }) }
                    macs.sort_by(|a, b| b.last_ms.cmp(&a.last_ms)); self.persist();
                }
                let back = state.online() && !self.remote.states.get(&id).is_some_and(|s| s.online());
                self.remote.states.insert(id.clone(), state.clone());
                match &state { LinkState::Online { .. } => { self.remote.off.remove(&id); } LinkState::Offline(_) | LinkState::Denied(_) => { self.remote.off.insert(id.clone()); } _ => {} }
                if back { self.web_back_online(&id, cx); }
                // back: the sessions of every project on that machine (running ones are joined again, ones that went on
                // meanwhile are read again)
                // this person's own Claude key, for the server's sessions started from here
                if back { self.send_keys(vec![id.clone()]); }
                // a codespace: its ID is right (it let this device in): kept, and said on GitHub for the other devices;
                // and when GitHub stops it, from GitHub (another device may have started it)
                if back { self.cs_came_online(&id, cx); }
                if back { for r in self.saved.projects.iter().filter(|p| remote::split(&p.root).is_some_and(|(i, _)| i == id)).map(|p| p.root.clone()).collect::<Vec<_>>() { self.remote_sessions_sync(&r, cx); } }
                // the dialog: in → show the other Mac's folders
                if let (LinkState::Online { home, .. }, Some(d)) = (&state, self.remote.dlg.as_ref()) { if d.target.as_deref() == Some(&id) && d.browse.is_none() { let h = remote::join(&id, home); self.remote_browse(&h, cx); } }
                if let (LinkState::Denied(w), Some(d)) = (&state, self.remote.dlg.as_mut()) { if d.target.as_deref() == Some(&id) { d.err = Some(w.clone()); d.target = None; } }
                // back online: read the project again (what failed while it was away)
                if back && self.project().is_some_and(|p| p.root.starts_with(&remote::join(&id, ""))) { self.refresh_project(); }
                // (0.13.0) a recent project waiting for this machine opens now (or why not is said)
                self.recent_on_state(&id, &state, cx);
                if back { self.recent_menu_sync(cx); }
            }
            RemoteUi::Patch { key, text } => self.changes_come(key, move || text, cx),
            RemoteUi::ReviewDone(r) => self.review_done(r, cx),
            RemoteUi::Db { tag, r } => self.on_db(tag, r, window, cx),
            RemoteUi::Lsp { root, status } => { self.remote.lsp.insert(root, Some(status)); }
            RemoteUi::Slash { root, list } => { self.slash_cache.insert(root, list); }
            RemoteUi::Pty { tid, data, code } => self.term_remote(&tid, data, code.filter(|c| *c >= 0).map(|c| c as u32)),
            RemoteUi::Changed => cx.notify(),
            RemoteUi::RunInfo { root, info, tasks } => {
                // (an older Tern there sends a task's `${…}` as it is written: filled in, or refused, before it goes back to run)
                let there = remote::host_path(&root); let tasks = tasks.into_iter().map(|(n, c, g)| (n, crate::core::taskvars::checked(&there, &c), g)).collect();
                self.remote.tasks.insert(root.clone(), tasks); self.run_info.insert(root, *info); }
            RemoteUi::Browse { id, path, entries } => { if let Some(d) = self.remote.dlg.as_mut() { if d.target.as_deref() == Some(&id) && d.browse.as_ref().is_some_and(|b| b.0 == path) { d.browse = Some((path, Some(entries))); } } }
            RemoteUi::Host(e) => match e {
                HostEv::Ask { ask, name, id } => {
                    // someone is waiting: Tern comes to the front (it may be hidden or behind other windows), and macOS says so
                    crate::core::files::notify(&format!("{name} wants to connect"), "Allow or Deny in Tern");
                    cx.activate(true); window.activate_window();
                    self.remote.ask = Some((ask, name, id));
                }
                HostEv::UpdateWanted { name } => { self.upd.auto = true; self.flash(&format!("{name} asked to update Tern here: it updates when Claude is done"), cx); self.check_updates(false, cx); }
                HostEv::AskEnded { ask, timed_out } => { if self.remote.ask.as_ref().is_some_and(|a| a.0 == ask) { self.remote.ask = None; if timed_out { self.flash("Nobody answered in 2 minutes: it stopped waiting", cx); } } }
                // only a Tern Server (no window) pairs or refuses without asking
                HostEv::Paired { .. } | HostEv::Refused { .. } => {}
                HostEv::Notice { title, text } => { if !self.window_active { crate::core::files::notify(&title, &text); } }
                HostEv::Joined { name, .. } => {
                    // someone works on this Mac now: it does not sleep meanwhile (☕ turns it off)
                    if self.saved.settings.keep_awake == "off" && !self.remote.awake_declined && !self.remote.awake_auto { self.remote.awake_auto = true; self.apply_awake(); }
                    self.flash(&format!("{name} connected{}", if self.remote.awake_auto { " · kept awake while it is connected" } else { "" }), cx);
                }
                HostEv::Left { name, .. } => {
                    if remote::told().guests.is_empty() { self.remote.awake_declined = false; if self.remote.awake_auto { self.remote.awake_auto = false; self.apply_awake(); } }
                    self.flash(&format!("{name} disconnected"), cx);
                }
                HostEv::WrongPassword { name, locked_min } => {
                    let t = match locked_min { Some(m) => format!("{name}: too many wrong passwords. The password is off for {m} min."), None => format!("{name} tried a wrong password") };
                    crate::core::files::notify("Remote access", &t); self.flash(&t, cx);
                }
            },
        }
        cx.notify();
    }

    /// The Connect to a Mac popup.
    pub fn remote_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(d) = self.remote.dlg.as_ref() else { return div().into_any_element() };
        let st = d.target.as_ref().and_then(|id| self.remote.states.get(id).cloned());
        let head = |title: &str| div().h(px(52.)).flex_none().flex().items_center().gap(px(10.)).px(px(16.)).border_b_1().border_color(t.bd).child(icon("globe", 16., t.blue)).child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child(title.to_string())).child(kbd(t, "esc"));
        let modal = div().w(fit_w(620.)).max_h(crate::ui::overlays::ov_max(600.)).bg(t.modal).border_1().border_color(t.bd2).rounded(px(16.)).shadow_lg().flex().flex_col().overflow_hidden();
        let btn = |id: &str, _: &str| div().id(SharedString::from(id.to_string())).cursor_pointer().relative().child(probe(id.to_string()));
        if let Some((path, list)) = d.browse.clone() {
            // (0.13.0) a folder of a machine, or of this device (Open Folder… with "Where")
            let (id, host_path) = remote::split(&path).map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or_else(|| (String::new(), path.clone()));
            let local = id.is_empty();
            let up = std::path::Path::new(&host_path).parent().map(|p| if local { p.to_string_lossy().to_string() } else { remote::join(&id, &p.to_string_lossy()) });
            let folders: AnyElement = match list {
                None => div().flex_1().p(px(22.)).text_color(t.mu).child("Reading folders…").into_any_element(),
                Some(Err(e)) => div().flex_1().p(px(22.)).text_color(t.red).child(e).into_any_element(),
                Some(Ok(v)) => { let tt = *t; let v: Vec<(String, String)> = v.into_iter().filter(|e| e.is_dir && !e.name.starts_with('.')).map(|e| (e.name, e.path)).collect();
                    long_rows(SharedString::from(format!("rb-list:{path}")), v, 36., move |_, i, (name, p), _, cx| { let (t, p, id) = (&tt, p.clone(), format!("rb-{i}"));
                        div().w_full().pb(px(2.)).child(div().id(SharedString::from(id.clone())).cursor_pointer().relative().child(probe(id)).h(px(34.)).flex().items_center().gap(px(10.)).px(px(12.)).rounded(px(8.)).hover(|s| s.bg(t.hover)).child(icon("folder", 15., t.blue)).child(name.clone())
                            .on_click(cx.listener(move |w, _, _, cx| { if crate::core::remote::is_remote(&p) { w.remote_browse(&p, cx) } else { w.local_browse(&p, cx) } }))).into_any_element() }, window, cx).w_full().p(px(8.)).into_any_element() }
            };
            let host = if local { "this device".to_string() } else { match &st { Some(LinkState::Online { host, .. }) => host.clone(), _ => self.machine_label(&id) } };
            let pick = d.pick;
            let p2 = path.clone();
            // Open Folder…: "Where" (this device or a connected machine); after Connect: "Connected to <name>"
            let title = if pick { "Open Folder".to_string() } else { format!("Connected to {host}") };
            let mut places = vec![crate::ui::dropdown::item("here", "This device")];
            for (mid, name) in self.machines_online() { places.push(crate::ui::dropdown::item(format!("m:{mid}"), name)); }
            let where_dd = pick.then(|| self.dropdown(t, "rb-where", &if local { "here".to_string() } else { format!("m:{id}") }, places, "This device", cx, |w, v, cx| { let m = v.strip_prefix("m:").map(str::to_string); w.folder_where(m.as_deref(), cx); }));
            return modal.child(head(&title))
                .when_some(where_dd, |d, dd| d.child(div().flex_none().flex().items_center().gap(px(10.)).px(px(16.)).pt(px(10.)).child(div().text_size(px(13.)).text_color(t.mu).child("Where")).child(dd)
                    .when(local, |d| d.child(div().flex_1()).child(btn("rb-finder", "").flex_none().child(ghost(t).child("Choose in Finder…")).on_click(cx.listener(|w, _, _, cx| { w.overlay = None; w.remote.dlg = None; w.redraw(OVER, cx); w.pick_folder(cx); }))))))
                .child(div().flex_none().flex().items_center().gap(px(8.)).px(px(16.)).py(px(8.)).border_b_1().border_color(t.bd)
                    .when_some(up, |d, u| d.child(btn("rb-up", "").child(chip(t).child("↑ Up")).on_click(cx.listener(move |w, _, _, cx| { if crate::core::remote::is_remote(&u) { w.remote_browse(&u, cx) } else { w.local_browse(&u, cx) } }))))
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().font_family(MONO).text_size(px(12.5)).text_color(t.mu).child(host_path.clone())))
                // the folders scroll; the bar with Open stays whole below them
                .child(folders)
                .child(div().flex_none().flex().flex_wrap().items_center().gap(px(8.)).px(px(16.)).py(px(10.)).border_t_1().border_color(t.bd)
                    .child(div().flex_1().min_w(px(180.)).text_size(px(12.5)).text_color(t.fa).child(if local { "Open a folder of this device as a project." } else { "It stays connected: open a folder now or later (Machines)." }))
                    .when(!local, |d| d.child(btn("rb-setup", "").flex_none().child(ghost(t).child("Copy my Claude setup")).on_click(cx.listener(move |w, _, _, cx| {
                        let id2 = id.clone();
                        w.flash("Copying your Claude setup (settings, CLAUDE.md, agents, skills; never your login)…", cx);
                        cx.spawn(async move |w, cx| { let r = cx.background_executor().spawn(async move { remote::copy_setup(&id2) }).await;
                            let _ = w.update(cx, |w, cx| match r { Ok(m) => w.flash(&m, cx), Err(e) => w.flash(&format!("Not copied: {e}"), cx) }); }).detach();
                    }))))
                    // Done: closes, the machine stays connected (no folder forced)
                    .child(btn("rb-done", "").flex_none().child(ghost(t).child(if pick { "Cancel" } else { "Done" })).on_click(cx.listener(|w, _, _, cx| { w.overlay = None; w.remote.dlg = None; w.redraw(OVER, cx); })))
                    .child(btn("rb-open", "").flex_none().child(primary(t).child("Open This Folder")).on_click(cx.listener(move |w, _, _, cx| w.remote_open_folder_asking(&p2, cx)))))
                .into_any_element();
        }
        let (idi, pwi) = (d.id.clone(), d.pw.clone());
        let (sshi, sshpw, ssh_open, ssh_busy, need_pw, ssh_lines) = (d.ssh.clone(), d.ssh_pw.clone(), d.ssh_open, d.ssh_busy, d.ssh_need_pw, d.ssh_lines.clone());
        let busy = matches!(st, Some(LinkState::Connecting) | Some(LinkState::Offline(_))) && d.target.is_some();
        let waiting = matches!(st, Some(LinkState::Waiting { .. }));
        let no_pw = matches!(st, Some(LinkState::Waiting { no_pw: true }));
        let status: Option<(String, gpui_kit::Hsla)> = if let Some(e) = d.err.as_ref().filter(|_| !d.ssh_open) { Some((e.clone(), t.red)) } else if no_pw { Some(("No password is set there: waiting for someone there to click Allow (Settings → Sharing there sets one).".into(), t.amber)) }
            else if waiting { Some(("Waiting to be let in: someone there must click Allow.".into(), t.amber)) }
            else if let Some(LinkState::Offline(w)) = &st { Some((format!("Still trying… {w}"), t.amber)) } else if busy { Some(("Connecting…".into(), t.mu)) } else if let Some(n) = d.note.clone().filter(|_| d.target.is_none()) { Some((n, t.mu)) } else { None };
        let sect_err = d.err.clone();
        let tab = if d.ssh_open { 1 } else if d.cs.is_some() { 2 } else { 0 };
        modal.relative().child(probe("rc-dlg")).child(head("Connect to a machine"))
            // its body scrolls (codespaces, an install's output, a password): every button stays in reach
            .child(div().id("rc-body").flex_1().min_h_0().overflow_y_scroll().child(div().flex_none().p(px(16.)).flex().flex_col().gap(px(10.))
                // (0.10.0) three ways in, picked first (a newcomer met the hardest one first and the easy one as a link at the bottom)
                .child(div().flex().p(px(2.)).rounded(px(9.)).bg(t.island2).children([("rc-tab-mac", "Has Tern", tab == 0), ("rc-tab-ssh", "Install Tern on a server", tab == 1), ("rc-tab-cs", "GitHub codespace", tab == 2)].into_iter().enumerate().map(|(k, (id, label, on))|
                    div().id(id).relative().child(probe(id)).cursor_pointer().flex_1().h(px(28.)).flex().items_center().justify_center().rounded(px(7.)).text_size(px(13.)).when(on, |d| d.bg(t.island).text_color(t.tx).shadow_sm()).when(!on, |d| d.text_color(t.mu)).child(label)
                        .on_click(cx.listener(move |w, _, window, cx| { if let Some(d) = w.remote.dlg.as_mut() { d.ssh_open = k == 1; if k != 2 { d.cs = None; } } if k == 2 { w.cs_open(window, cx); } w.redraw(OVER, cx); })))))
                .when(tab == 0, |d| d.child(div().text_size(px(12.5)).text_color(t.fa).child("Tern with a window: its ID from Settings → Sharing there. Tern Server: the pairing string from tern-server pair.")))
                // Paste (⌘V as well): the ID or pairing string is what a tablet user pastes first
                .when(tab == 0, |d| d.child(div().flex().gap(px(6.)).child(div().flex_1().min_w_0().child(Input::new(&idi))).child({ let i2 = idi.clone(); btn("rc-paste", "").flex_none().h(px(32.)).px(px(10.)).flex().items_center().rounded(px(8.)).bg(t.chip).text_size(px(13.)).child("Paste")
                    .on_click(cx.listener(move |_, _, window, cx| { if let Some(v) = cx.read_from_clipboard().and_then(|c| c.text()) { i2.update(cx, |s, cx| s.set_value(v.trim().to_string(), window, cx)); } })) }))
                .child(div().flex().gap(px(6.)).child(div().flex_1().min_w_0().child(Input::new(&pwi))).child({ let p2 = pwi.clone(); btn("rc-pastepw", "").flex_none().h(px(32.)).px(px(10.)).flex().items_center().rounded(px(8.)).bg(t.chip).text_size(px(13.)).child("Paste")
                    .on_click(cx.listener(move |_, _, window, cx| { if let Some(v) = cx.read_from_clipboard().and_then(|c| c.text()) { p2.update(cx, |s, cx| s.set_value(v.trim().to_string(), window, cx)); } })) })))
                .when_some(status, |d, (s, c)| {
                    // a message that names a page on GitHub (an organization's approval, …): a button opens it, and Copy
                    let url = s.split_whitespace().find(|w| w.starts_with("github.com/")).map(|w| format!("https://{}", w.trim_end_matches(|c: char| !c.is_alphanumeric() && c != '/')));
                    let s2 = s.clone();
                    d.child(div().relative().child(probe("rc-status")).text_size(px(13.)).text_color(c).child(s))
                        .when_some(url, |d, u| d.child(div().flex().gap(px(8.))
                            .child(div().id("rc-status-open").relative().child(probe("rc-status-open")).cursor_pointer().h(px(28.)).px(px(10.)).flex().items_center().rounded(px(7.)).bg(t.chip).text_size(px(12.5)).child("Open on GitHub").on_click(move |_, _, cx| crate::ui::opener::open_out(&u, cx)))
                            .child(div().id("rc-status-copy").relative().child(probe("rc-status-copy")).cursor_pointer().h(px(28.)).px(px(10.)).flex().items_center().rounded(px(7.)).bg(t.chip).text_size(px(12.5)).child("Copy").on_click(move |_, _, cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(s2.clone()))))))
                })
                .when(tab == 2, |d| d.child(self.cs_view(t, cx)))
                // no Tern Server yet: install it from here with your own ssh (keys, ~/.ssh/config), then it connects
                .when(tab == 1, |d| d.child(div().flex().flex_col().gap(px(8.))
                    .when(!ssh_open, |x| x.child(btn("rc-ssh", "").flex().items_center().gap(px(8.)).text_size(px(13.)).text_color(t.blue).child("No Tern Server there yet? Install it over SSH…")
                        .on_click(cx.listener(|w, _, window, cx| { if let Some(d) = w.remote.dlg.as_mut() { d.ssh_open = true; let s = d.ssh.clone(); s.update(cx, |s, cx| s.focus(window, cx)); } w.redraw(OVER, cx); }))))
                    .when(ssh_open, |x| x
                        .child(div().text_size(px(12.5)).text_color(t.fa).child("Uses your SSH login once to install Tern. Then Tern connects on its own."))
                        .child(Input::new(&sshi))
                        .when(need_pw, |x| x.child(Input::new(&sshpw)))
                        .when_some(sect_err.clone().filter(|_| ssh_open), |x, e| x.child(div().relative().child(probe("rc-ssh-err")).text_size(px(13.)).text_color(t.red).child(e)))
                        .when(!ssh_lines.is_empty(), |x| x.child(div().relative().child(probe("rc-ssh-log")).p(px(8.)).rounded(px(8.)).bg(t.island2).font_family(MONO).text_size(px(11.5)).text_color(t.mu).flex().flex_col()
                            .children(ssh_lines.iter().map(|l| div().overflow_hidden().whitespace_nowrap().text_ellipsis().child(l.clone())))))
                        .child(div().flex().justify_end().child(btn("rc-ssh-go", "").child(primary(t).child(if ssh_busy { "Installing…" } else { "Install and connect" }))
                            .on_click(cx.listener(|w, _, window, cx| w.remote_ssh_install(window, cx))))))))
            ))
            // Cancel and Connect stay at the bottom, outside what scrolls
            .child(div().flex_none().relative().child(probe("rc-foot")).flex().justify_end().gap(px(8.)).px(px(16.)).py(px(10.)).border_t_1().border_color(t.bd)
                    .child(btn("rc-cancel", "").child(ghost(t).child("Cancel")).on_click(cx.listener(|w, _, _, cx| { w.overlay = None; w.remote.dlg = None; w.redraw(OVER, cx); })))
                    .when(tab == 0, |d| d.child(btn("rc-go", "").child(primary(t).child(if busy || waiting { "Connecting…" } else { "Connect" })).on_click(cx.listener(|w, _, _, cx| w.remote_connect(cx))))))
            .into_any_element()
    }

    /// GitHub codespaces in the Connect dialog: yours (one tap starts, sets up and connects), stop, and a new one
    /// (its size picked and the cost said before anything is created).
    fn cs_view(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(d) = self.remote.dlg.as_ref() else { return div().into_any_element() };
        if !crate::core::codespaces::enabled() { return div().into_any_element() }
        let btn = |id: String| div().id(SharedString::from(id.clone())).cursor_pointer().relative().child(probe(id));
        let Some(c) = d.cs.as_ref() else {
            return div().border_t_1().border_color(t.bd).pt(px(10.)).child(btn("rc-cs".into()).text_size(px(13.)).text_color(t.blue).child("Work in a GitHub codespace…")
                .on_click(cx.listener(|w, _, window, cx| w.cs_open(window, cx)))).into_any_element()
        };
        let busy = c.busy.clone();
        let mut col = div().border_t_1().border_color(t.bd).pt(px(10.)).flex().flex_col().gap(px(6.))
            .child(div().flex().items_center().gap(px(8.)).child(div().flex_1().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child("GitHub codespaces"))
                .when_some(c.login.clone(), |r, l| r.child(div().text_size(px(12.)).text_color(t.fa).child(format!("as {l}")))
                    .child(btn("rc-gh-out".into()).h(px(28.)).px(px(8.)).flex().items_center().text_size(px(12.5)).text_color(t.blue).child("Sign out").on_click(cx.listener(|w, _, _, cx| { crate::core::github::sign_out(); if let Some(c) = w.remote.dlg.as_mut().and_then(|d| d.cs.as_mut()) { c.login = None; c.list = None; c.signed_in = false; c.devices = None; } if let Some(d) = w.remote.dlg.as_mut() { d.note = Some("Signed out on this device. To end Tern's access to your GitHub account on every device, revoke Tern at github.com/settings/applications".into()); } w.redraw(OVER, cx); })))))
            .child(div().text_size(px(12.5)).text_color(t.mu).child("Claude, terminals and files run in the codespace. It stops 4 hours after it starts (files kept; Connect starts it again)."));
        if !c.signed_in {
            return col.child(div().text_size(px(13.)).child("Sign in with GitHub once. Nothing to install."))
                .child(div().flex().justify_end().child(btn("rc-gh-in".into()).h(px(30.)).px(px(12.)).flex().items_center().rounded(px(7.)).bg(t.clay).text_color(t.on_clay).text_size(px(13.)).child("Sign in with GitHub")
                    .on_click(cx.listener(|w, _, window, cx| w.gh_sign_in(window, cx))))).into_any_element()
        }
        let small = |id: String, label: &str, primary: bool| btn(id).h(px(28.)).px(px(10.)).flex().items_center().rounded(px(7.)).text_size(px(12.5)).when(primary, |b| b.bg(t.clay).text_color(t.on_clay)).when(!primary, |b| b.bg(t.chip)).child(label.to_string());
        if let Some((_, name)) = c.restart_ask.clone() {
            return col.child(div().relative().child(probe("rc-cs-restart")).p(px(10.)).rounded(px(8.)).bg(t.island2).flex().flex_col().gap(px(6.))
                .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(format!("Start {name} again for this device?")))
                .child(div().text_size(px(12.5)).text_color(t.mu).child("To let this device in, it starts again: sessions and terminals there stop (files are kept)."))
                .child(div().flex().justify_end().gap(px(8.))
                    .child(small("rc-cs-restart-no".into(), "Not now", false).on_click(cx.listener(|w, _, _, cx| { if let Some(c) = w.remote.dlg.as_mut().and_then(|d| d.cs.as_mut()) { c.restart_ask = None; } w.redraw(OVER, cx); })))
                    .child(small("rc-cs-restart-yes".into(), "Start it again", true).on_click(cx.listener(|w, _, _, cx| w.cs_restart(cx)))))).into_any_element()
        }
        if let Some(name) = c.delete_ask.clone() {
            let x = c.list.as_ref().and_then(|l| l.as_ref().ok()).and_then(|l| l.iter().find(|x| x.name == name)).cloned().unwrap_or_default();
            let what = if x.repo.is_empty() { name.clone() } else { format!("{} ({}{})", if x.display.is_empty() { &x.name } else { &x.display }, x.repo, if x.branch.is_empty() { String::new() } else { format!(", {}", x.branch) }) };
            return col.child(div().relative().child(probe("rc-cs-del-ask")).p(px(10.)).rounded(px(8.)).bg(t.island2).flex().flex_col().gap(px(6.))
                .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(format!("Delete {what}?")))
                .child(div().text_size(px(12.5)).text_color(t.amber).child(format!("{}Its files and anything not pushed to GitHub are gone for good, Claude's sessions there too. GitHub stops billing its storage.", if x.unpushed { "It has work that is not pushed to GitHub. " } else { "" })))
                .child(div().flex().justify_end().gap(px(8.))
                    .child(small("rc-cs-del-no".into(), "Cancel", false).on_click(cx.listener(|w, _, _, cx| { if let Some(c) = w.remote.dlg.as_mut().and_then(|d| d.cs.as_mut()) { c.delete_ask = None; } w.redraw(OVER, cx); })))
                    .child(btn("rc-cs-del-yes".into()).h(px(28.)).px(px(10.)).flex().items_center().rounded(px(7.)).bg(t.red).text_color(gpui_kit::white()).text_size(px(12.5)).child("Delete").on_click(cx.listener(|w, _, _, cx| w.cs_delete(cx)))))).into_any_element()
        }
        if let Some((repo, branch)) = c.setup_ask.clone() {
            let on = if branch.is_empty() { "its default branch".to_string() } else { format!("the branch {branch}") };
            return col.child(div().relative().child(probe("rc-cs-ask")).p(px(10.)).rounded(px(8.)).bg(t.island2).flex().flex_col().gap(px(6.))
                .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(format!("Set {repo} up for Tern?")))
                .child(div().text_size(px(12.5)).text_color(t.mu).child(format!("Tern adds one file to the repository, {} (a commit on {on}). It keeps the repository's own dev container settings and adds Tern Server and Claude Code, which then start in every codespace made from it. Codespaces made before stay as they are.", crate::core::github::DEVCONTAINER)))
                .child(div().text_size(px(12.5)).text_color(t.amber).child("GitHub bills each hour it runs, plus storage (free hours first)."))
                .child(div().flex().justify_end().gap(px(8.))
                    .child(btn("rc-cs-ask-no".into()).h(px(28.)).px(px(10.)).flex().items_center().rounded(px(7.)).bg(t.chip).text_size(px(12.5)).child("Cancel").on_click(cx.listener(|w, _, _, cx| { if let Some(c) = w.remote.dlg.as_mut().and_then(|d| d.cs.as_mut()) { c.setup_ask = None; } w.redraw(OVER, cx); })))
                    .child(btn("rc-cs-ask-yes".into()).h(px(28.)).px(px(10.)).flex().items_center().rounded(px(7.)).bg(t.clay).text_color(t.on_clay).text_size(px(12.5)).child("Set up and make a codespace").on_click(cx.listener(|w, _, _, cx| w.cs_setup_then(cx)))))).into_any_element()
        }
        let mut col = col
            .when(!d.ssh_open && !d.ssh_lines.is_empty(), |x| x.child(div().relative().child(probe("rc-cs-log")).p(px(8.)).rounded(px(8.)).bg(t.island2).font_family(MONO).text_size(px(11.5)).text_color(t.mu).flex().flex_col()
                .children(d.ssh_lines.iter().map(|l| div().overflow_hidden().whitespace_nowrap().text_ellipsis().child(l.clone())))));
        // runs on GitHub, and Tern Server there did not answer (or refused this device): what to look at, a way on
        let stuck = c.stuck.clone().filter(|_| busy.is_none());
        if let Some((name, _, refused)) = stuck {
            col = col.child(div().relative().child(probe("rc-cs-stuck")).p(px(10.)).rounded(px(8.)).bg(t.island2).flex().flex_col().gap(px(6.))
                .child(div().text_size(px(13.)).text_color(t.amber).child(if refused { format!("{name} did not let this device in. A codespace learns which devices it lets in when it starts: start it again (Claude sessions and terminals there stop; its files are kept).") }
                    else { format!("Tern Server in {name} has not answered for two minutes. If the codespace is still starting, wait a little. If not, its creation log says why: on github.com/codespaces, its … menu → View creation log. Starting it again often helps (what runs there stops; its files are kept).") }))
                .child(div().flex().flex_wrap().justify_end().gap(px(8.))
                    .when(!refused, |r| r.child(small("rc-cs-stuck-log".into(), "Open on GitHub", false).on_click(|_, _, cx| crate::ui::opener::open_out("https://github.com/codespaces", cx))))
                    .child(small("rc-cs-stuck-again".into(), "Start it again", true).on_click(cx.listener(|w, _, _, cx| w.cs_restart(cx))))));
        }
        match &c.list {
            None => { col = col.child(div().text_size(px(13.)).text_color(t.mu).child("Reading your codespaces…")); }
            Some(Err(e)) => { col = col.child(div().relative().child(probe("rc-cs-err")).text_size(px(13.)).text_color(t.red).child(e.clone())); }
            Some(Ok(v)) if v.is_empty() => { col = col.child(div().text_size(px(13.)).text_color(t.mu).child("You have no codespaces yet: make one below.")); }
            Some(Ok(v)) => for (i, x) in v.iter().enumerate() {
                let (n1, n2, n3, idle) = (x.name.clone(), x.name.clone(), x.name.clone(), x.idle_min);
                let running = x.state == "Available";
                col = col.child(div().flex().items_center().gap(px(8.)).p(px(8.)).rounded(px(8.)).bg(t.island2)
                    .child(div().size(px(8.)).flex_none().rounded(px(4.)).bg(if running { t.green } else { t.fa }))
                    .child(div().flex_1().min_w_0().flex().flex_col()
                        .child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(13.)).child(format!("{} · {}", if x.display.is_empty() { &x.name } else { &x.display }, x.repo)))
                        .child(div().text_size(px(11.5)).text_color(t.fa).child(format!("{}{} · {} · {}", x.branch, if x.machine.is_empty() { String::new() } else { format!(" · {}", x.machine) }, x.state, format!("GitHub stops it {}", crate::core::codespaces::stop_words(x.idle_min))))))
                    .when(running, |r| r.child(btn(format!("rc-cs-stop-{i}")).h(px(28.)).px(px(10.)).flex().items_center().rounded(px(7.)).bg(t.chip).text_size(px(12.5)).child("Stop")
                        .on_click(cx.listener(move |w, _, _, cx| w.cs_stop(&n2, cx)))))
                    .child(btn(format!("rc-cs-del-{i}")).h(px(28.)).px(px(8.)).flex().items_center().rounded(px(7.)).text_size(px(12.5)).text_color(t.red).child("Delete")
                        .on_click(cx.listener(move |w, _, _, cx| { if let Some(c) = w.remote.dlg.as_mut().and_then(|d| d.cs.as_mut()) { c.delete_ask = Some(n3.clone()); } w.redraw(OVER, cx); })))
                    .when(x.config != crate::core::github::DEVCONTAINER, |r| r.child(div().text_size(px(11.5)).text_color(t.fa).child("made without Tern's setup")))
                    .when(x.config == crate::core::github::DEVCONTAINER, |r| r.child(btn(format!("rc-cs-go-{i}")).h(px(28.)).px(px(10.)).flex().items_center().rounded(px(7.)).bg(t.clay).text_color(t.on_clay).text_size(px(12.5))
                        .child(if busy.as_deref() == Some(n1.as_str()) { "Starting…" } else { "Connect" })
                        .on_click(cx.listener(move |w, _, _, cx| w.cs_connect(&n1, idle, cx))))));
            }
        }
        col = col.child(div().pt(px(4.)).text_size(px(12.5)).text_color(t.mu).child("New codespace"))
            .child(div().flex().gap(px(6.)).child(div().flex_1().min_w_0().child(Input::new(&c.repo))).child(div().w(px(170.)).child(Input::new(&c.branch))));
        match &c.machines {
            None => { col = col.child(div().flex().justify_end().child(btn("rc-cs-new".into()).h(px(28.)).px(px(10.)).flex().items_center().rounded(px(7.)).bg(t.chip).text_size(px(12.5)).child(if busy.as_deref() == Some("new") { "Creating…" } else { "Next…" }).on_click(cx.listener(|w, _, _, cx| w.cs_new(cx))))); }
            Some(Err(e)) => { col = col.child(div().text_size(px(13.)).text_color(t.red).child(e.clone())); }
            Some(Ok(ms)) => {
                let mut row = div().flex().flex_wrap().gap(px(6.));
                for (i, (name, what)) in ms.iter().enumerate() {
                    let (n, sel) = (name.clone(), *name == c.machine);
                    row = row.child(btn(format!("rc-cs-m-{i}")).h(px(28.)).px(px(10.)).flex().items_center().rounded(px(7.)).text_size(px(12.5)).bg(if sel { t.sel_soft } else { t.chip }).child(what.clone())
                        .on_click(cx.listener(move |w, _, _, cx| { if let Some(c) = w.remote.dlg.as_mut().and_then(|d| d.cs.as_mut()) { c.machine = n.clone(); } w.redraw(OVER, cx); })));
                }
                col = col.child(row)
                    .child(div().text_size(px(12.5)).text_color(t.amber).child("This creates a codespace on your GitHub account. GitHub bills it for every hour it runs, plus its storage (your plan's free hours count first). Stop it, or let it stop when idle, to stop the hours."))
                    .child(div().flex().justify_end().gap(px(8.))
                        .child(btn("rc-cs-cancel".into()).h(px(28.)).px(px(10.)).flex().items_center().rounded(px(7.)).bg(t.chip).text_size(px(12.5)).child("Cancel").on_click(cx.listener(|w, _, _, cx| { if let Some(c) = w.remote.dlg.as_mut().and_then(|d| d.cs.as_mut()) { c.machines = None; } w.redraw(OVER, cx); })))
                        .child(btn("rc-cs-create".into()).h(px(28.)).px(px(10.)).flex().items_center().rounded(px(7.)).bg(t.clay).text_color(t.on_clay).text_size(px(12.5)).child("Create and connect").on_click(cx.listener(|w, _, _, cx| w.cs_create(cx)))));
            }
        }
        // the devices that can open the person's codespaces: one lost or given away is forgotten here
        col = match &c.devices {
            None => col.child(btn("rc-cs-devs".into()).pt(px(6.)).text_size(px(12.5)).text_color(t.blue).child("Devices that can open your codespaces…").on_click(cx.listener(|w, _, _, cx| w.cs_devices(cx)))),
            Some(Err(e)) => col.child(div().pt(px(6.)).text_size(px(12.5)).text_color(t.red).child(e.clone())),
            Some(Ok(v)) => {
                let me = crate::core::github::trust_secret(&remote::my_id());
                let mut box_ = div().relative().child(probe("rc-cs-devlist")).mt(px(6.)).p(px(10.)).rounded(px(8.)).bg(t.island2).flex().flex_col().gap(px(6.))
                    .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child("Devices that can open your codespaces"))
                    .child(div().text_size(px(12.5)).text_color(t.mu).child("Each Tern you connected with. A device you lost or gave away is still signed in to GitHub: first revoke Tern on GitHub (every device then signs in again), then Forget it here. Your codespaces no longer let a forgotten device in once they start again."))
                    .child(div().flex().child(small("rc-cs-revoke".into(), "Open GitHub's page", false).on_click(|_, _, cx| crate::ui::opener::open_out("https://github.com/settings/applications", cx))));
                if v.is_empty() { box_ = box_.child(div().text_size(px(12.5)).text_color(t.fa).child("None yet")); }
                for (i, (sec, at)) in v.iter().enumerate() {
                    let this = sec == &me || sec.starts_with(&format!("{me}_"));
                    let (s1, asking) = (sec.clone(), c.forget_ask.as_deref() == Some(sec.as_str()));
                    let named = crate::core::github::device_words(sec);
                    let code = sec.trim_start_matches("TERN_TRUST_").chars().take(8).collect::<String>().to_lowercase();
                    let what = match (this, named.is_empty()) { (true, _) => "This device".to_string(), (false, true) => format!("Another device · {code}"), (false, false) => format!("{named} · {code}") };
                    box_ = box_.child(div().flex().flex_wrap().items_center().gap(px(8.))
                        .child(div().flex_1().min_w(px(160.)).text_size(px(12.5)).child(format!("{what}{}", at.get(..10).map(|d| format!(" · added {d}")).unwrap_or_default())))
                        .when(!asking, |r| r.child(small(format!("rc-cs-forget-{i}"), "Forget", false).on_click(cx.listener(move |w, _, _, cx| { if let Some(c) = w.remote.dlg.as_mut().and_then(|d| d.cs.as_mut()) { c.forget_ask = Some(s1.clone()); } w.redraw(OVER, cx); }))))
                        .when(asking, |r| r.child(div().text_size(px(12.)).text_color(t.amber).child(if this { "Forget this device?" } else { "Forget it?" }))
                            .child(small("rc-cs-forget-no".into(), "Cancel", false).on_click(cx.listener(|w, _, _, cx| { if let Some(c) = w.remote.dlg.as_mut().and_then(|d| d.cs.as_mut()) { c.forget_ask = None; } w.redraw(OVER, cx); })))
                            .child(small("rc-cs-forget-yes".into(), "Forget", true).on_click(cx.listener(|w, _, _, cx| w.cs_forget(cx))))));
                }
                col.child(box_)
            }
        };
        col.into_any_element()
    }
    /// Claude's codespace ops (tern_remote): start and connect one, or (after the person allowed it) make one and add
    /// Tern's file to its repository.
    pub fn cs_tool_run(&mut self, n: u64, a: serde_json::Value, cx: &mut Context<Self>) {
        let reply = move |r: Result<String, String>| crate::core::db::mcp::web_reply(n, r);
        let (name, repo, branch, machine) = (a["codespace"].as_str().unwrap_or("").to_string(), a["repo"].as_str().unwrap_or("").to_string(), a["branch"].as_str().unwrap_or("").to_string(), a["size"].as_str().unwrap_or("").to_string());
        let create = a["op"] == "codespace_create";
        // stopping one (the person allowed it)
        if a["op"] == "codespace_stop" {
            cx.spawn(async move |_w, cx| { let r = cx.background_executor().spawn(async move { crate::core::github::stop(&name) }).await; reply(r.map(|_| "Stopped (its hours are no longer billed; its storage stays)".to_string())); }).detach();
            return
        }
        // deleting one (the person allowed it): gone on GitHub and from the globe's menu
        if a["op"] == "codespace_delete" {
            let n2 = name.clone();
            cx.spawn(async move |w, cx| {
                let r = cx.background_executor().spawn(async move { crate::core::github::delete_codespace(&n2) }).await;
                if r.is_ok() { let _ = w.update(cx, |w, _| w.cs_forget_entry(&name)); }
                reply(r.map(|_| format!("Deleted {name} on GitHub")));
            }).detach();
            return
        }
        let me = remote::my_id();
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move {
                let (repo, existing) = if create { (repo, None) } else { let c = crate::core::github::get(&name)?; if c.config != crate::core::github::DEVCONTAINER { return Err(format!("{} was made without Tern's setup, so Tern cannot connect to it: codespace_create makes one for {} (billed; the user is asked)", c.name, c.repo)) } (c.repo, Some(name)) };
                // the person allowed the commit with the creation (the card says so)
                if create && !crate::core::github::is_set_up(&repo, &branch)? { crate::core::github::set_up(&repo, &branch)?; }
                crate::core::github::open(&repo, existing.as_deref(), &branch, &machine, 240, &me, false, |_| {})
            }).await;
            match r {
                Ok((sid, cs)) => { let _ = w.update(cx, |w, cx| w.cs_opened(&sid, &cs, cx)); reply(Ok(format!("{} runs on GitHub; Tern is connecting to its Tern Server (a minute the first time). Its machine ID is {sid}: op list shows when it is connected, then op open with a folder under /workspaces.", cs.name))) }
                Err(e) if e == crate::core::github::RESTART => reply(Err("This codespace runs but does not know this device yet: it must start again to let it in, which stops what runs there. Ask the user to press Connect on it in Connect to a machine… → Work in a GitHub codespace… (Tern asks them first).".into())),
                Err(e) => reply(Err(e)),
            }
        }).detach();
    }
    /// Claude asks to make a codespace: one question at a time (a second is answered at once); the card goes when
    /// Claude no longer waits for it.
    pub fn cs_claude_asks(&mut self, n: u64, a: serde_json::Value, cx: &mut Context<Self>) {
        if self.cs_claude_ask.is_some() { return crate::core::db::mcp::web_reply(n, Err("Tern is already asking the user about another codespace: wait for that answer".into())) }
        // deleting or stopping one: the card names it as GitHub does (repository, branch, work not pushed)
        if matches!(a["op"].as_str(), Some("codespace_delete" | "codespace_stop")) && a.get("_cs").is_none() {
            let name = a["codespace"].as_str().unwrap_or("").to_string();
            cx.spawn(async move |w, cx| {
                let r = cx.background_executor().spawn(async move { crate::core::github::get(&name) }).await;
                let _ = w.update(cx, |w, cx| match r {
                    Ok(c) if a["op"] == "codespace_stop" && c.state != "Available" => crate::core::db::mcp::web_reply(n, Ok(format!("{} is not running ({})", c.name, c.state))),
                    Ok(c) => { let mut a = a.clone(); a["_cs"] = serde_json::to_value(&c).unwrap_or_default(); w.cs_claude_asks(n, a, cx) }
                    Err(e) => crate::core::db::mcp::web_reply(n, Err(e)),
                });
            }).detach();
            return
        }
        self.cs_claude_ask = Some((n, a, std::time::Instant::now()));
        // the card goes when Claude no longer waits for it (its wait ran out, or its session ended)
        cx.spawn(async move |w, cx| loop {
            cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
            let Ok(go_on) = w.update(cx, |w, cx| {
                if !w.cs_claude_ask.as_ref().is_some_and(|x| x.0 == n) { return false }
                if crate::core::db::mcp::web_waiting(n) { return true }
                w.cs_claude_ask = None; w.redraw(OVER, cx); false
            }) else { return };
            if !go_on { return }
        }).detach();
        self.redraw(OVER, cx);
    }
    /// Claude asks to make a codespace (billed) and, when its repository is not set up yet, to commit Tern's file:
    /// Allow / Deny, on top of everything, answerable by touch.
    pub fn cs_claude_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (_, a, _) = self.cs_claude_ask.clone()?;
        let del = a["op"] == "codespace_delete";
        let stop = a["op"] == "codespace_stop";
        let known: crate::core::codespaces::Codespace = serde_json::from_value(a["_cs"].clone()).unwrap_or_default();
        let cs = format!("{} ({}{})", if known.display.is_empty() { &known.name } else { &known.display }, known.repo, if known.branch.is_empty() { String::new() } else { format!(", {}", known.branch) });
        let repo = a["repo"].as_str().unwrap_or("").to_string();
        let branch = a["branch"].as_str().unwrap_or("").to_string();
        let on = if branch.is_empty() { "its default branch".to_string() } else { format!("the branch {branch}") };
        Some(div().absolute().occlude().top(px(56.)).left_0().right_0().flex().justify_center().px(px(12.))
            .child(div().w_full().max_w(px(460.)).p(px(16.)).rounded(px(14.)).bg(t.modal).border_1().border_color(t.amber).shadow_lg().flex().flex_col().gap(px(8.))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(if del { format!("Claude wants to delete the codespace {cs}") } else if stop { format!("Claude wants to stop the codespace {cs}") } else { format!("Claude wants to make a codespace for {repo}") }))
                .child(div().text_size(px(13.)).text_color(if known.unpushed && del { t.amber } else { t.mu }).child(if del { format!("{}Its files and anything not pushed to GitHub are gone for good, Claude's sessions there too.", if known.unpushed { "It has work that is not pushed to GitHub. " } else { "" }) } else if stop { "Claude sessions and terminals running there stop, also those of your other devices (its files are kept).".to_string() } else { format!("GitHub bills it for every hour it runs, plus its storage. If {repo} is not set up for Tern yet, Tern also adds {} to it (a commit on {on}).", crate::core::github::DEVCONTAINER) }))
                .child(div().flex().justify_end().gap(px(8.))
                    .child(div().id("cs-claude-deny").relative().child(probe("cs-claude-deny")).child(ghost(t).child("Deny")).on_click(cx.listener(|w, _, _, cx| { if let Some((n, a, _)) = w.cs_claude_ask.take() { crate::core::db::mcp::web_reply(n, Err(match a["op"].as_str() { Some("codespace_delete") => "The user said no: the codespace stays".into(), Some("codespace_stop") => "The user said no: the codespace keeps running".into(), _ => "The user said no: no codespace was made, nothing was committed".into() })); } w.redraw(OVER, cx); })))
                    .child(div().id("cs-claude-allow").relative().child(probe("cs-claude-allow")).child(primary(t).child("Allow")).on_click(cx.listener(|w, _, _, cx| { if let Some((n, a, _)) = w.cs_claude_ask.take() { if crate::core::db::mcp::web_waiting(n) { w.cs_tool_run(n, a, cx); } else { w.flash("Claude no longer waits for this: nothing was made", cx); } } w.redraw(OVER, cx); })))))
            .into_any_element())
    }
    /// A Mac asking to come in: Allow / Deny, on top of everything.
    pub fn remote_ask_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (ask, name, id) = self.remote.ask.clone()?;
        Some(div().absolute().occlude().top(px(56.)).left_0().right_0().flex().justify_center()
            .child(div().w(px(460.)).p(px(16.)).max_w(gpui_kit::relative(0.94)).rounded(px(14.)).bg(t.modal).border_1().border_color(t.amber).shadow_lg().flex().flex_col().gap(px(8.))
                .child(div().flex().items_center().gap(px(8.)).child(icon("globe", 16., t.amber)).child(div().font_weight(FontWeight::SEMIBOLD).child(format!("{name} wants to connect"))))
                .child(div().text_size(px(13.)).text_color(t.mu).child(format!("ID {} · If you allow it, it can open and change your files and run Claude here, now and later (until you remove it in Settings → Sharing).", remote::short(&id))))
                .child(div().flex().justify_end().gap(px(8.))
                    .child(div().id("ra-deny").relative().child(probe("ra-deny")).child(ghost(t).child("Deny")).on_click(cx.listener(move |w, _, _, cx| { remote::answer(ask, false); w.remote.ask = None; w.redraw(OVER, cx); })))
                    .child(div().id("ra-allow").relative().child(probe("ra-allow")).child(primary(t).child("Allow")).on_click(cx.listener(move |w, _, _, cx| { remote::answer(ask, true); w.remote.ask = None; w.redraw(OVER, cx); })))))
            .into_any_element())
    }

    /// Settings → Share this Mac.
    /// (0.10.0) Two pages: Settings → Share this Mac (`machines` false: this Mac's ID, who may come in) and Settings →
    /// Machines (`machines` true: the machines you work on and the Claude account your sessions use on each).
    /// (0.11.0) Settings → Claude's Account table, the machines' part: New machines (the default for them) and one row
    /// per machine (Default says what it is now). Moved from My machines, which keeps only the machines.
    pub fn acct_machines(&mut self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out: Vec<AnyElement> = vec![];
        let row = |label: &str, hint: &str, ctl: AnyElement| div().flex().flex_col().gap(px(3.)).border_b_1().border_color(t.bd).py(px(8.))
            .child(div().min_h(px(30.)).flex().items_center().gap(px(14.)).child(div().flex_1().min_w_0().child(label.to_string())).child(div().flex_none().max_w_full().child(ctl)))
            .when(!hint.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(t.fa).child(hint.to_string())));
        let b = |id: &str, label: &str| div().id(SharedString::from(id.to_string())).cursor_pointer().relative().child(probe(id.to_string())).h(px(28.)).px(px(10.)).flex().items_center().rounded(px(8.)).bg(t.chip).text_size(px(13.)).hover(|s| s.bg(t.hover)).child(label.to_string());
        // (0.7.5) which Claude account sessions on each Tern Server use: this person's named keys, a default (off: a
        // server's own account), and a choice per server (as the default, off, or one of the keys)
        if crate::core::claude_keys::move_old(&mut self.saved.settings) { self.persist(); }
        let keys = self.saved.settings.claude_keys.clone();
        let def = self.saved.settings.claude_default.clone();
        // (0.9.10) every machine: Tern Servers and other Macs running Tern alike
        if crate::core::claude_keys::macs_keep_own(&mut self.saved.settings) { self.persist(); }
        let servers_list: Vec<crate::core::store::RemoteMac> = self.saved.settings.remote_macs.clone();
        let roles = remote::told().roles.clone();
        let chipb = |id: String, label: String, sel: bool| div().id(SharedString::from(id.clone())).cursor_pointer().relative().child(probe(id)).h(px(28.)).px(px(10.)).flex().items_center().rounded(px(8.)).text_size(px(13.)).max_w(px(200.)).overflow_hidden().whitespace_nowrap().text_ellipsis().when(sel, |d| d.bg(t.sel_soft).text_color(t.tx)).when(!sel, |d| d.bg(t.chip).text_color(t.mu)).child(label);

        // sessions running on the account before the change: restart them on the new one? (what they do now stops)
        for (i, (id, name, acct, n)) in self.remote.restart_asks.clone().into_iter().enumerate() {
            let (id2, id3) = (id.clone(), id.clone());
            out.push(div().relative().child(probe(format!("rm-restart-{i}"))).my(px(4.)).p(px(10.)).rounded(px(8.)).bg(t.island2).flex().flex_col().gap(px(6.))
                .child(div().text_size(px(13.)).child(format!("{name} has {n} running session{} on the account used before. Restart {} on {acct}?", if n == 1 { "" } else { "s" }, if n == 1 { "it" } else { "them" })))
                .child(div().text_size(px(12.5)).text_color(t.amber).child("What they are doing now stops (subagents too). The conversations stay: your next message there starts them again on the new account."))
                .child(div().flex().justify_end().gap(px(8.))
                    .child(b(&format!("rm-restart-no-{i}"), "Not now").on_click(cx.listener(move |w, _, _, cx| { w.remote.restart_asks.retain(|x| x.0 != id2); cx.notify(); })))
                    .child(b(&format!("rm-restart-yes-{i}"), if n == 1 { "Restart it" } else { "Restart them" }).on_click(cx.listener(move |w, _, _, cx| {
                        w.remote.restart_asks.retain(|x| x.0 != id3);
                        let id4 = id3.clone();
                        cx.spawn(async move |w, cx| {
                            let r = cx.background_executor().spawn(async move { remote::call(&remote::join(&id4, "/"), "my_restart", serde_json::json!({ "dry": false })) }).await;
                            let _ = w.update(cx, |w, cx| match r { Ok(v) => w.flash(&format!("Restarted {}: your next message there starts {} on the new account", v["count"].as_u64().unwrap_or(0), if v["count"] == 1 { "it" } else { "them" }), cx), Err(e) => w.flash(&e, cx) });
                        }).detach();
                        cx.notify();
                    })))).into_any_element());
        }
        // the default
        // (0.11.3) dropdowns: the keys are a list that grows
        let mut ditems = vec![crate::ui::dropdown::item("", "Its own sign-in")];
        for name in &keys { ditems.push(crate::ui::dropdown::item(name.clone(), name.clone())); }
        let dctl = self.dropdown(t, "rm-kdef", &def, ditems, "Its own sign-in", cx, |w, v, cx| { w.saved.settings.claude_default = v; w.persist(); w.keys_changed(cx); cx.notify(); });
        out.push(row("New machines", "", dctl).into_any_element());
        // each server
        for (j, m) in servers_list.iter().enumerate() {
            // "off" is the server's own account: on a server this device does not own, only when its owner set a company key
            let off_ok = roles.get(&m.id).is_none_or(|(owner, company)| *owner || *company);
            let now = match crate::core::claude_keys::effective(&self.saved.settings, m) { Some(_) => String::new(), None if off_ok => String::new(), None => "Shared machine without a company key: choose one of yours".to_string() };
            let mut items = vec![crate::ui::dropdown::item("", format!("Default ({})", if def.is_empty() { "its own sign-in".to_string() } else { def.clone() }))];
            if off_ok { items.push(crate::ui::dropdown::item("off", "Its own sign-in")); }
            for name in &keys { items.push(crate::ui::dropdown::item(name.clone(), name.clone())); }
            let id1 = m.id.clone();
            let mut ctl = div().flex().flex_wrap().items_center().gap(px(6.))
                .child(self.dropdown(t, &format!("rm-srv-{j}"), &m.claude, items, "Default", cx, move |w, v, cx| { if let Some(x) = w.saved.settings.remote_macs.iter_mut().find(|x| x.id == id1) { x.claude = v; } w.persist(); w.keys_changed(cx); cx.notify(); }));
            // (0.8.4) kept there: its runs and automations go on after the server restarts
            if crate::core::claude_keys::effective(&self.saved.settings, m).is_some() { let id4 = m.id.clone(); ctl = ctl.child(chipb(format!("rm-srv-{j}-keep"), "Keep after restart".into(), m.keep_key).on_click(cx.listener(move |w, _, _, cx| { if let Some(x) = w.saved.settings.remote_macs.iter_mut().find(|x| x.id == id4) { x.keep_key = !x.keep_key; } w.persist(); w.keys_changed(cx); cx.notify(); }))); }
            out.push(row(&m.name, &now, ctl.into_any_element()).into_any_element());
        }
        out
    }
    pub fn remote_settings(&mut self, t: &Theme, machines: bool, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if !crate::core::instance::is_main() {
            return vec![div().py(px(10.)).text_size(px(13.5)).text_color(t.mu).child(format!("This is Tern window {}. Remote access is served by your first Tern window: turn it on and copy the ID there. This window can still connect to other machines (the globe), with an ID of its own: each asks to allow it once.", crate::core::instance::n())).into_any_element()]
        }
        let cfg = remote::sharing();
        let me = cfg.me.clone();
        let pw = self.remote.pw_input.get_or_insert_with(|| cx.new(|cx| InputState::new(window, cx).placeholder("New password").masked(true))).clone();
        let row = |label: &str, hint: &str, ctl: AnyElement| div().flex().flex_col().gap(px(3.)).border_b_1().border_color(t.bd).py(px(8.))
            .child(div().min_h(px(30.)).flex().items_center().gap(px(14.)).child(div().flex_1().min_w_0().child(label.to_string())).child(div().flex_none().max_w_full().child(ctl)))
            .when(!hint.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(t.fa).child(hint.to_string())));
        let b = |id: &str, label: &str| div().id(SharedString::from(id.to_string())).cursor_pointer().relative().child(probe(id.to_string())).h(px(28.)).px(px(10.)).flex().items_center().rounded(px(8.)).bg(t.chip).text_size(px(13.)).text_color(t.tx).hover(|s| s.bg(t.hover)).child(label.to_string());
        let on = cfg.on;
        let seg = |id: &str, label: &str, sel: bool| div().id(SharedString::from(id.to_string())).cursor_pointer().relative().child(probe(id.to_string())).h(px(26.)).px(px(12.)).flex().items_center().rounded(px(7.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM).when(sel, |d| d.bg(t.island).text_color(t.tx).shadow_sm()).when(!sel, |d| d.text_color(t.mu)).child(label.to_string());
        let me2 = me.clone();
        let mut out = vec![
            row("Your ID", "Give it to the device you work from.", div().flex().items_center().gap(px(6.))
                .child(div().relative().child(probe("rm-id")).w(px(250.)).overflow_hidden().whitespace_nowrap().text_ellipsis().font_family(MONO).text_size(px(12.)).text_color(t.mu).child(me.clone()))
                .child(b("rm-copy", "Copy").on_click(cx.listener(move |w, _, _, cx| { cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(me2.clone())); w.flash("ID copied", cx); })))
                .when(!self.remote.confirm_new, |d| d.child(b("rm-new", "New ID…").on_click(cx.listener(|w, _, _, cx| { w.remote.confirm_new = true; cx.notify(); }))))
                // asked once more: the old ID stops working and everyone must be let in again
                .when(self.remote.confirm_new, |d| d.child(b("rm-new-no", "Keep it").on_click(cx.listener(|w, _, _, cx| { w.remote.confirm_new = false; cx.notify(); })))
                    .child(div().id("rm-new-yes").cursor_pointer().relative().child(probe("rm-new-yes")).h(px(28.)).px(px(10.)).flex().items_center().rounded(px(8.)).bg(t.red).text_size(px(13.)).text_color(gpui_kit::white()).child("Make a new ID").on_click(cx.listener(|w, _, _, cx| { w.remote.confirm_new = false; remote::new_id(); w.flash("New ID made: the old one no longer works", cx); cx.notify(); })))).into_any_element()).into_any_element(),
            row("Let others in", "", div().flex().items_center().p(px(2.)).rounded(px(9.)).bg(t.island2)
                .child(seg("rm-on", "On", on).on_click(cx.listener(|w, _, _, cx| { if let Err(e) = remote::set_access(true) { w.flash(&e, cx); } cx.notify(); })))
                .child(seg("rm-off", "Off", !on).on_click(cx.listener(|_, _, _, cx| { let _ = remote::set_access(false); cx.notify(); }))).into_any_element()).into_any_element(),
            row("Password", if cfg.password { "The ID and the password let a device in." } else { "None: you are asked each time." }, div().flex().items_center().gap(px(6.))
                .child(div().w(px(180.)).child(Input::new(&pw).small()))
                .child(b("rm-setpw", if cfg.password { "Change" } else { "Set" }).on_click(cx.listener(move |w, _, window, cx| { let v = pw.read(cx).value().to_string(); if v.chars().count() < 6 { w.flash("Use at least 6 characters", cx); return } remote::update_host(|c| c.set_password(Some(&v))); pw.update(cx, |s, cx| s.set_value("", window, cx)); w.flash("Password set", cx); cx.notify(); })))
                .when(cfg.password, |d| d.child(b("rm-nopw", "Remove").on_click(cx.listener(|w, _, _, cx| { remote::update_host(|c| c.set_password(None)); w.flash("No password: you are asked about each new device", cx); cx.notify(); })))).into_any_element()).into_any_element(),
        ];
        if machines { out.clear(); }
        if crate::core::claude_keys::move_old(&mut self.saved.settings) { self.persist(); }
        // (0.9.10) every machine: Tern Servers and other Macs running Tern alike
        if crate::core::claude_keys::macs_keep_own(&mut self.saved.settings) { self.persist(); }
        let servers_list: Vec<crate::core::store::RemoteMac> = self.saved.settings.remote_macs.clone();
        if machines {
        if servers_list.is_empty() { out.push(div().py(px(8.)).text_color(t.mu).child("No machines yet").into_any_element()); }
        // (0.11.0) the machines themselves; which Claude account each uses is in Settings → Claude
        for (j, m) in servers_list.iter().enumerate() {
            let online = self.remote.states.get(&m.id).is_some_and(|s| s.online());
            let kind = if !m.codespace.is_empty() { "codespace" } else if m.server { "server" } else { "machine" };
            let mut ctl = div().flex().flex_wrap().items_center().gap(px(6.));
            if m.server && online { let id5 = m.id.clone(); ctl = ctl.child(b(&format!("rm-team-{j}"), "Team…").on_click(cx.listener(move |w, _, window, cx| w.open_team(&id5, window, cx)))); }
            if !online { let id6 = m.id.clone(); ctl = ctl.child(b(&format!("rm-conn-{j}"), "Connect").on_click(cx.listener(move |w, _, window, cx| { w.overlay = None; w.remote_quick(&id6, window, cx); }))); }
            out.push(row(&m.name, &format!("{kind} · {}", if online { "connected" } else { "not connected" }), ctl.into_any_element()).into_any_element());
        }
        out.push(div().pt(px(6.)).pb(px(4.)).flex().child(b("rm-add-machine", "Connect to a machine…").on_click(cx.listener(|w, _, window, cx| { w.overlay = None; w.open_remote(window, cx); cx.notify(); }))).into_any_element());
        }
        if machines { return out }
        let servers = self.saved.settings.remote_servers;
        let started = self.remote.servers_at_start.get_or_insert(servers).to_owned();
        out.push(row("Reach other networks", &format!("Through n0's free relay; it never sees content.{}", if started != servers { " Applies when Tern restarts." } else { "" }),
            div().flex().items_center().p(px(2.)).rounded(px(9.)).bg(t.island2)
                .child(seg("rm-n0-on", "On", servers).on_click(cx.listener(|w, _, _, cx| { w.saved.settings.remote_servers = true; w.persist(); cx.notify(); })))
                .child(seg("rm-n0-off", "Off", !servers).on_click(cx.listener(|w, _, _, cx| { w.saved.settings.remote_servers = false; w.persist(); cx.notify(); }))).into_any_element()).into_any_element());
        let guests = remote::told().guests.clone();
        if cfg.trusted.is_empty() { out.push(row("Allowed", "None yet", div().into_any_element()).into_any_element()); }
        for (i, tr) in cfg.trusted.iter().enumerate() {
            let now_in = guests.iter().any(|g| g.1 == tr.id);
            let id = tr.id.clone();
            out.push(row(&tr.name, &format!("ID {}{}", remote::short(&tr.id), if now_in { " · connected now" } else { "" }), b(&format!("rm-rm-{i}"), "Remove").on_click(cx.listener(move |w, _, _, cx| { remote::remove_trusted(&id); w.flash("Removed: it must be let in again", cx); cx.notify(); })).into_any_element()).into_any_element());
        }
        out
    }

    /// A remote project whose Mac is not connected: what is happening, and what to do.
    pub fn remote_banner(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let root = self.project()?.root.clone();
        let (id, _) = remote::split(&root)?; let id = id.to_string();
        let st = self.remote.states.get(&id).cloned().unwrap_or(LinkState::Connecting);
        let (text, color, retry) = match &st {
            LinkState::Online { version, host, .. } => {
                let cur = crate::core::update::current();
                if version.is_empty() || !crate::core::update::newer(cur, version) || self.remote.updating.contains(&id) { return None }
                let (r1, v1) = (root.clone(), version.clone());
                return Some(div().mx(px(8.)).mb(px(6.)).px(px(12.)).py(px(6.)).flex().items_center().gap(px(10.)).rounded(px(10.)).bg(t.island2).border_1().border_color(t.blue).text_size(px(13.))
                    .child(icon("globe", 14., t.blue)).child(div().relative().child(probe("rm-old")).flex_1().min_w_0().child(format!("{host} has Tern {version} (here {cur}). Update it from here: it restarts when Claude is done there, and reconnects by itself.")))
                    .child(div().id("rm-update").relative().child(probe("rm-update")).cursor_pointer().h(px(24.)).px(px(10.)).flex().items_center().rounded(px(7.)).bg(t.clay).text_color(t.on_clay).text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).child("Update it")
                        .on_click(cx.listener(move |w, _, _, cx| {
                            let (r2, v2, id2) = (r1.clone(), v1.clone(), id.clone()); w.remote.updating.insert(id2.clone()); w.redraw(OVER, cx);
                            cx.spawn(async move |w, cx| {
                                let r = cx.background_executor().spawn(async move { crate::core::remote::update_other(&r2) }).await;
                                let _ = w.update(cx, |w, cx| { match r { Ok(()) => w.flash("It updates when Claude is done there, then reconnects", cx),
                                    Err(e) => { w.remote.updating.remove(&id2); w.flash(&if e.contains("does not know") { format!("Tern {v2} there cannot be updated from here: update it there once (Tern menu → Check for Updates…)") } else { e }, cx) } } w.redraw(OVER, cx); });
                            }).detach();
                        })))
                    .into_any_element())
            }
            LinkState::Waiting { no_pw } => (if *no_pw { "No password is set there, so yours is not used: waiting for someone there to click Allow (Settings → Sharing there sets one).".to_string() } else { "Waiting for someone there to click Allow (Tern there shows the question).".to_string() }, t.amber, false),
            LinkState::Connecting => ("Connecting…".to_string(), t.mu, false),
            LinkState::Offline(w) if w == "Disconnected" => ("Disconnected. Claude and terminals keep running there until you connect again.".to_string(), t.mu, true),
            LinkState::Offline(w) => (format!("Not connected, trying again by itself: {w}. Keep working: saves and messages wait and are sent when it is back."), t.amber, true),
            LinkState::Denied(w) => (w.clone(), t.red, true),
        };
        let waiting = remote::told().unsent.get(&id).copied().unwrap_or(0);
        let text = if waiting > 0 { format!("{text} · {waiting} saved file{} waiting", if waiting == 1 { "" } else { "s" }) } else { text };
        let (i1, i2) = (id.clone(), id.clone());
        let btn = |idn: &str, l: &str| div().id(SharedString::from(idn.to_string())).relative().child(probe(idn.to_string())).cursor_pointer().h(px(24.)).px(px(10.)).flex().items_center().rounded(px(7.)).bg(t.chip).text_size(px(12.5)).text_color(t.tx).hover(|s| s.bg(t.hover)).child(l.to_string());
        Some(div().mx(px(8.)).mb(px(6.)).px(px(12.)).py(px(6.)).flex().items_center().gap(px(10.)).rounded(px(10.)).bg(t.island2).border_1().border_color(color).text_size(px(13.))
            .child(icon("globe", 14., color)).child(div().relative().child(probe("rm-banner")).flex_1().min_w_0().child(text))
            .when(retry, |d| d.child(btn("rm-retry", if matches!(&st, LinkState::Offline(w) if w == "Disconnected") { "Connect" } else { "Try again" }).on_click(cx.listener(move |w, _, _, cx| { remote::reconnect(&i1); w.redraw(OVER, cx); }))))
            .when(matches!(st, LinkState::Denied(_)), |d| d.child(btn("rm-pw", "Use password…").on_click(cx.listener(move |w, _, window, cx| { w.open_remote(window, cx); let id = i2.clone(); if let Some(dl) = w.remote.dlg.as_ref() { let inp = dl.id.clone(); inp.update(cx, |s, cx| s.set_value(id, window, cx)); } }))))
            .into_any_element())
    }
    /// The state of a remote project's Mac, for its tab: (color, words).
    pub fn remote_badge(&self, root: &str, t: &Theme) -> Option<(gpui_kit::Hsla, String)> {
        let (id, _) = remote::split(root)?;
        Some(match self.remote.states.get(id) {
            Some(LinkState::Online { host, via, rtt, .. }) => (t.green, format!("Connected to {host}{}", match via_words(via, *rtt) { w if w.is_empty() => w, w => format!(" · {w}") })),
            Some(LinkState::Waiting { .. }) => (t.amber, "Waiting to be let in".into()),
            Some(LinkState::Denied(w)) => (t.red, w.clone()),
            Some(LinkState::Offline(w)) => (t.amber, format!("Reconnecting… {w}")),
            _ => (t.fa, "Connecting…".into()),
        })
    }
}

#[allow(dead_code)] fn _unused(_: &Window) {}

/// How the connection reaches the other Mac, in words: directly on this network, directly over the internet, or
/// through a relay (n0's server passes the encrypted data along: when a direct way is blocked, or just before one is found).
pub fn via_words(via: &str, rtt: u32) -> String {
    let ms = if rtt > 0 { format!(", {rtt} ms") } else { String::new() };
    match via { "lan" => format!("direct, same network{ms}"), "direct" => format!("direct{ms}"), "relay" => format!("through a relay{ms}"), _ => String::new() }
}


// ---------------------------------------------------------------- sessions belong to the machine (0.6.3)
/// What this window knows of a session, to decide what to read from the other machine.
#[allow(dead_code)] struct Known { rev: u64, live: bool, title: String }
impl Workspace {
    /// Every few seconds: the shown project, if it is on another machine, reads that machine's sessions (every 30 s,
    /// and at once when it is shown or comes back online).
    pub fn remote_sessions_tick(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let Some((id, _)) = remote::split(&root) else { return };
        if !self.remote.states.get(id).is_some_and(|s| s.online()) { return }
        let now = crate::core::claude::now_ms();
        if self.remote.synced.get(&root).is_some_and(|t| now.saturating_sub(*t) < 30_000) { return }
        self.remote_sessions_sync(&root, cx);
    }
    /// Read the sessions the other machine keeps for a project: new ones appear here, ones that went on while this
    /// window was away get their conversation again from Claude's transcript there, running ones are joined (their
    /// output shows live, questions waiting for an answer included).
    pub fn remote_sessions_sync(&mut self, root: &str, cx: &mut Context<Self>) {
        if std::env::var("TERN_NO_ENGINE").is_ok() && std::env::var("TERN_REMOTE_LOCAL").is_err() { return }
        if !self.remote.syncing.insert(root.to_string()) { return }
        self.remote.synced.insert(root.to_string(), crate::core::claude::now_ms());
        // every project of this window (a session of a project inside another is known once)
        let known: HashMap<String, Known> = self.saved.projects.iter().flat_map(|p| p.sessions.iter())
            .map(|s| (s.id.clone(), Known { rev: s.remote_rev, live: self.engines.alive(&s.id), title: s.title.clone() })).collect();
        let closed: Vec<String> = self.chat.remote_closed.iter().filter(|(_, c)| *c == root || c.starts_with(&format!("{root}/"))).map(|(k, _)| k.clone()).collect();
        let root = root.to_string();
        cx.spawn(async move |w, cx| {
            let r2 = root.clone();
            let got = cx.background_executor().spawn(async move {
                let mut forgot: Vec<String> = vec![];
                let list: Vec<remote::RemoteSession> = remote::sessions(&r2)?.into_iter().filter(|e| !closed.contains(&e.sid)).collect();
                let mid = remote::split(&r2).map(|x| x.0.to_string()).unwrap_or_default();
                // the conversation from Claude's transcript there: for a session new here, or one that went on meanwhile
                let mut msgs: HashMap<String, crate::core::msgs::Msgs> = HashMap::new();
                for e in &list {
                    let k = known.get(&e.sid);
                    let behind = k.is_none_or(|k| !k.live && e.rev > k.rev);
                    if !behind || e.claude_id.is_empty() { continue }
                    let cwd = remote::join(&mid, &e.cwd);
                    // the machine serves it as it has it (0.7.0); an older one sends Claude's transcript to rebuild here
                    if remote::link(&mid).ok().is_some_and(|l| l.has("conversations")) {
                        // message by message: one of a kind this Tern does not know (a newer machine) is left out, the rest shows
                        let Ok(v) = remote::call(&r2, "conversation", serde_json::json!({ "sid": e.sid })) else { continue };
                        let m: crate::core::msgs::Msgs = crate::core::claude::msgs_lenient(&v).into();
                        if m.is_empty() && k.is_some() { continue }
                        msgs.insert(e.sid.clone(), m); continue
                    }
                    let lines = crate::core::files::transcript(&cwd, &e.claude_id);
                    if lines.is_empty() && k.is_some() { continue }
                    msgs.insert(e.sid.clone(), crate::core::claude::msgs_from_transcript(&lines, &cwd));
                }
                // sessions closed here while the machine was away: closed there now
                for sid in &closed { if remote::call(&r2, "sess_forget", serde_json::json!({ "sid": sid })).is_ok() { forgot.push(sid.clone()); } }
                // the project's team, when the machine runs it (0.6.5)
                let team: Option<crate::core::remote::serverteam::TeamState> = remote::link(&mid).ok().filter(|l| l.has("server_team")).and_then(|_| remote::call(&r2, "team_state", serde_json::json!({ "root": r2 })).ok()).and_then(|v| serde_json::from_value(v).ok());
                // terminal tabs the machine opened itself (Claude's tern_run while no window showed the session)
                let tabs: Vec<serde_json::Value> = remote::call(&r2, "srv_tabs", serde_json::json!({ "root": r2 })).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
                Ok::<_, String>((list, msgs, forgot, tabs, team))
            }).await;
            let _ = w.update(cx, |w, cx| {
                w.remote.syncing.remove(&root);
                if let Ok((list, msgs, forgot, tabs, team)) = got { for f in forgot { w.chat.remote_closed.remove(&f); } w.apply_remote_sessions(&root, list, msgs, cx); w.apply_server_tabs(&root, tabs, cx); if let Some(t) = team { w.apply_server_team(&root, t, cx); } }
            });
        }).detach();
    }
    /// The machine runs this project's team: its tasks, Inbox and checks show here as they are there; what is new
    /// since this window last looked is said (a notification when Tern is not in front).
    fn apply_server_team(&mut self, root: &str, t: crate::core::remote::serverteam::TeamState, cx: &mut Context<Self>) {
        let seen = self.remote.team_seen.get(root).cloned();
        let mid = remote::split(root).map(|x| x.0.to_string()).unwrap_or_default();
        let mut t = t;
        for i in t.inbox.iter_mut() { i.files = i.files.iter().map(|f| if f.starts_with('/') { remote::join(&mid, f) } else { f.clone() }).collect(); if let Some(w) = i.wt.as_mut().filter(|w| w.path.starts_with('/')) { w.path = remote::join(&mid, &w.path); } }
        let Some(p) = self.saved.projects.iter_mut().find(|p| p.root == root) else { return };
        // items this window made (an automation's run, a review) stay: the machine's list is the team's part
        let mine: Vec<crate::core::team::InboxItem> = p.inbox.iter().filter(|i| i.kind != "task" && i.state != "dismissed" && !t.inbox.iter().any(|x| x.id == i.id)).cloned().collect();
        let mut inbox = t.inbox.clone(); inbox.extend(mine); inbox.sort_by(|a, b| b.created.cmp(&a.created)); crate::core::team::trim_inbox(&mut inbox);
        let changed = p.team != t.tasks || p.inbox != inbox || p.checks != t.checks || p.checks_fix != t.checks_fix || p.checks_limit != t.checks_limit;
        p.team = t.tasks.clone(); p.inbox = inbox; p.checks = t.checks.clone(); p.checks_fix = t.checks_fix; p.checks_limit = t.checks_limit;
        let pname = p.name.clone();
        if let Some(n) = t.notices.first() {
            if seen.is_some() && seen.as_deref() != Some(n.id.as_str()) {
                let fresh: Vec<_> = t.notices.iter().take_while(|x| Some(x.id.as_str()) != seen.as_deref()).take(5).cloned().collect();
                // one line for all that is new (never only the last of several)
                let line = if fresh.len() == 1 { format!("{}: {}", fresh[0].title, fresh[0].text) } else { fresh.iter().map(|x| x.title.clone()).collect::<Vec<_>>().join(" · ") };
                if !fresh.is_empty() { if !self.window_active { crate::core::files::notify(&pname, &line); } else { self.flash(&line, cx); } }
            }
            self.remote.team_seen.insert(root.to_string(), n.id.clone());
        } else if seen.is_none() { self.remote.team_seen.insert(root.to_string(), String::new()); }
        if changed { self.chat.dirty = true; cx.notify(); }
    }
    /// The machine's own terminal tabs show here as tabs of the project, with their output so far (running or ended).
    fn apply_server_tabs(&mut self, root: &str, tabs: Vec<serde_json::Value>, cx: &mut Context<Self>) {
        let Some(mid) = remote::split(root).map(|x| x.0.to_string()) else { return };
        let Some(proj) = self.saved.projects.iter().find(|p| p.root == root).map(|p| p.id.clone()) else { return };
        let mut added = false;
        for t in tabs {
            let tid = t["tid"].as_str().unwrap_or("").to_string();
            if !tid.starts_with("srv-") || self.terms.iter().any(|x| x.id == tid) { continue }
            let title = t["title"].as_str().unwrap_or("Terminal").to_string();
            self.terms.push(crate::ui::terminal::TermTab { id: tid, proj: proj.clone(), title, cmd: t["cmd"].as_str().map(String::from), cwd: remote::join(&mid, t["root"].as_str().unwrap_or("")),
                surf: crate::ui::termsurface::TermSurface::new(cx), pty: None, run: Some(crate::ui::terminal::RunState::Queued), heavy: false, after: None, env: vec![], url: None });
            added = true;
        }
        if added { self.schedule(cx); cx.notify(); }
    }
    pub(crate) fn apply_remote_sessions(&mut self, root: &str, list: Vec<remote::RemoteSession>, mut msgs: HashMap<String, crate::core::msgs::Msgs>, cx: &mut Context<Self>) {
        use crate::core::session::Status;
        let Some(mid) = remote::split(root).map(|x| x.0.to_string()) else { return };
        let host_root = remote::split(root).map(|x| x.1.to_string()).unwrap_or_default();
        // this Mac's engine: its sessions go in the project on this Mac, each with its folder there (so it runs there)
        let target = crate::ui::thismac::target_root(root);
        let engine = target != root;
        let mut join: Vec<(String, String)> = vec![];
        let mut changed = false;
        // oldest first, so new ones are added in the order they were made
        for e in list.iter().rev() {
            // (0.11.0) whose it is and whether this device types in it (a server of 0.11.0 says; older ones do not)
            if !e.person.is_empty() { let was = self.remote.access.insert(e.sid.clone(), e.clone()); if was.as_ref().is_none_or(|w| w.can_type != e.can_type || w.asks != e.asks || w.shared != e.shared) { changed = true; } }
            let cwd_full = remote::join(&mid, &e.cwd);
            let exists = self.saved.projects.iter().any(|p| p.sessions.iter().any(|s| s.id == e.sid));
            // a project of this window inside this one, closer to the session's folder: it is that project's
            let inside = |h: &str| e.cwd == h || e.cwd.starts_with(&format!("{}/", h.trim_end_matches('/')));
            let closer = if engine { self.saved.projects.iter().any(|p| !remote::is_remote(&p.root) && p.root.len() > target.len() && inside(&p.root)) }
                else { self.saved.projects.iter().any(|p| p.root.len() > root.len() && remote::split(&p.root).is_some_and(|(i, h)| i == mid && inside(h))) };
            if !exists && closer { continue }
            if !exists {
                // started on another device: shown here too
                let Some(m) = msgs.remove(&e.sid) else { continue };
                let mut s = crate::ui::chat::logic::blank_session(self, if e.title.is_empty() { "Session".into() } else { e.title.chars().take(40).collect() });
                s.remote_title = s.title.clone();
                // a name only if the machine has one (a placeholder here is never told to the machine)
                s.id = e.sid.clone(); s.named = !e.title.is_empty();
                if !e.mode.is_empty() { s.mode = e.mode.clone(); }
                if !e.effort.is_empty() { s.effort = Some(e.effort.clone()); }
                if !e.model.is_empty() { s.model_pref = Some(e.model.clone()); }
                if !e.role.is_empty() { s.role = Some(e.role.clone()); }
                // its own worktree there: shown with its branch (Review & merge, pull request act there)
                if let Some(w) = e.wt.clone() { s.wt = Some(crate::core::store::Worktree { path: remote::join(&mid, &w.path), ..w }); }
                else if engine || e.cwd.trim_end_matches('/') != host_root.trim_end_matches('/') { s.cwd = Some(cwd_full.clone()); }
                s.convo.msgs = m; s.convo.cli_id = Some(e.claude_id.clone()).filter(|c| !c.is_empty()); s.remote_rev = e.rev;
                if let Some(p) = self.saved.projects.iter_mut().find(|p| p.root == target) { p.sessions.push(s); }
                changed = true;
            } else if let Some(m) = msgs.remove(&e.sid) {
                // it went on while this window was away: its conversation as Claude has it (and what only a newer Tern knows)
                if let Some(s) = self.sess_mut(&e.sid) { s.convo.msgs = crate::ui::chat::logic::with_newer(&s.convo.msgs, m); s.remote_rev = e.rev; if !e.claude_id.is_empty() { s.convo.cli_id = Some(e.claude_id.clone()); } }
                changed = true;
            }
            // its worktree as the machine has it (merged, or not any more: git says), with or without new messages
            if let Some(w) = e.wt.clone() { let w = crate::core::store::Worktree { path: remote::join(&mid, &w.path), ..w }; if let Some(s) = self.sess_mut(&e.sid) { if s.wt.as_ref() != Some(&w) { s.wt = Some(w); changed = true; } } }
            let live = self.engines.alive(&e.sid);
            let mut tell: Option<String> = None;
            if let Some(s) = self.sess_mut(&e.sid) {
                // its name: changed there since this window last saw it → taken; changed here (named, or given by the
                // first message) → told to the machine; a placeholder of a session with nothing in it is never told
                let mine = s.title != s.remote_title && (s.named || !s.convo.msgs.is_empty());
                if mine { if e.title != s.title { tell = Some(s.title.clone()); } s.remote_title = s.title.clone(); }
                else if !e.title.is_empty() && e.title != s.remote_title { s.title = e.title.chars().take(40).collect(); s.remote_title = e.title.clone(); changed = true; }
                if !live {
                    let st = if e.waiting { Status::Waiting } else if e.busy { Status::Working } else { Status::Idle };
                    // not running there any more: not shown as working (the next message resumes it); Done and Error stay
                    if matches!(s.convo.status, Status::Working | Status::Waiting) || (e.running && st != Status::Idle) { if s.convo.status != st { s.convo.status = st; changed = true; } }
                }
            }
            if let Some(t) = tell { let (r, sid) = (root.to_string(), e.sid.clone()); std::thread::spawn(move || { let _ = remote::call(&r, "sess_note", serde_json::json!({ "sid": sid, "title": t })); }); }
            // which project it belongs to (a worktree session runs in another folder): the machine's team needs it
            if e.project.is_empty() { let (r, sid, pr) = (root.to_string(), e.sid.clone(), host_root.clone()); std::thread::spawn(move || { let _ = remote::call(&r, "sess_note", serde_json::json!({ "sid": sid, "project": pr })); }); }
            if e.running && !live { join.push((e.sid.clone(), cwd_full)); }
        }
        // Open on a run of this Mac's engine: its session is here now
        if engine { if let Some(sid) = self.agents.open_after_sync.take() { if self.saved.projects.iter().any(|p| p.sessions.iter().any(|s| s.id == sid)) { self.agents_pick_session(&sid, cx); changed = true; } } }
        for (sid, cwd) in join {
            if remote::session_join(&sid, &cwd, self.tx.clone()).is_ok() { self.fetch_plan_limits(&sid, cx); self.chat.live.insert(sid); changed = true; }
        }
        if changed { self.chat.dirty = true; cx.notify(); }
    }
}

pub fn send_my_key_keep(list: Vec<(String, Option<(String, String)>, bool)>) {
    if list.is_empty() { return }
    std::thread::spawn(move || { for (id, key, keep) in list {
        let Ok(l) = remote::link(&id) else { continue };
        // this device's time zone: automations made there for this person keep their hours (0.6.6; 0.13.0 the
        // machine's automations)
        if l.has("server_auto") || l.has("agents2") { let _ = remote::call(&remote::join(&id, "/"), "my_zone", serde_json::json!({ "tz": crate::core::remote::serverauto::here_zone() })); }
        if !l.has("server_team") { continue }
        let (label, k) = key.unwrap_or_default();
        let root = remote::join(&id, "/");
        if let Ok(v) = remote::call(&root, "my_key", serde_json::json!({ "key": k, "label": label, "keep": keep })) {
            if v.is_object() { remote::role_said(&id, &v); }
        }
    } });
}
impl Workspace {
    /// Send each of these machines (the Tern Servers among them) the key chosen for it in Settings → Remote.
    pub fn send_keys(&mut self, ids: Vec<String>) {
        if crate::core::claude_keys::move_old(&mut self.saved.settings) { self.persist(); }
        let s = &self.saved.settings;
        // (0.9.10) every machine, Macs too (before: Tern Servers only)
        let list: Vec<(String, Option<(String, String)>, bool)> = ids.into_iter().filter_map(|id| s.remote_macs.iter().find(|m| m.id == id).map(|m| (id.clone(), crate::core::claude_keys::effective(s, m), m.keep_key))).collect();
        send_my_key_keep(list);
    }
    /// A key, the default or a server's choice changed: the connected servers get their key at once, and say whether
    /// sessions of this device run there on another account (then Settings offers to restart them on the new one).
    pub fn keys_changed(&mut self, cx: &mut Context<Self>) {
        if crate::core::claude_keys::move_old(&mut self.saved.settings) { self.persist(); }
        let s = &self.saved.settings;
        let list: Vec<(String, String, Option<(String, String)>)> = s.remote_macs.iter().filter(|m| self.remote.states.get(&m.id).is_some_and(|x| x.online())).map(|m| (m.id.clone(), m.name.clone(), crate::core::claude_keys::effective(s, m))).collect();
        if list.is_empty() { self.remote.restart_asks.clear(); return }
        let keeps: HashMap<String, bool> = s.remote_macs.iter().map(|m| (m.id.clone(), m.keep_key)).collect();
        cx.spawn(async move |w, cx| {
            let asks = cx.background_executor().spawn(async move {
                let mut asks = vec![];
                for (id, name, key) in list {
                    let Ok(l) = remote::link(&id) else { continue };
                    if !l.has("server_team") { continue }
                    let (label, k) = key.unwrap_or_default();
                    let root = remote::join(&id, "/");
                    let keep = keeps.get(&id).copied().unwrap_or(false);
                    if let Ok(v) = remote::call(&root, "my_key", serde_json::json!({ "key": k, "label": label, "keep": keep })) { if v.is_object() { remote::role_said(&id, &v); } }
                    let n = remote::call(&root, "my_restart", serde_json::json!({ "dry": true })).ok().and_then(|v| v["count"].as_u64()).unwrap_or(0);
                    if n > 0 { asks.push((id, name, if label.is_empty() { "its own sign-in".to_string() } else { format!("your key \"{label}\"") }, n)); }
                }
                asks
            }).await;
            let _ = w.update(cx, |w, cx| { w.remote.restart_asks = asks; w.acct_forget_machines(); cx.notify(); });
        }).detach();
    }
}

/// (0.11.0) How long a codespace has run, as seen here ("up 1 h 20 min · "); nothing when not known.
pub fn up_words(up_ms: u64) -> String {
    if up_ms == 0 { return String::new() }
    let min = crate::core::claude::now_ms().saturating_sub(up_ms) / 60_000;
    if min < 1 { "up now · ".into() } else if min < 60 { format!("up {min} min · ") } else { format!("up {} h {} min · ", min / 60, min % 60) }
}

impl Workspace {
    /// (0.11.0) A session of a Tern Server this device may not type in (another person's): watched.
    pub fn watch_only(&self, sid: &str) -> Option<String> { self.remote.access.get(sid).filter(|a| !a.can_type).map(|a| a.person.clone()) }
    /// (0.11.0) This device's own session on a Tern Server (its person's): may share it.
    pub fn own_server_session(&self, sid: &str) -> Option<bool> { self.remote.access.get(sid).filter(|a| a.mine).map(|a| a.shared) }
    fn sess_root(&self, sid: &str) -> Option<String> { self.saved.projects.iter().find(|p| p.sessions.iter().any(|s| s.id == sid)).map(|p| p.root.clone()) }
    /// Ask the session's person to let this device type in it.
    pub fn join_ask(&mut self, sid: &str, cx: &mut Context<Self>) {
        let Some(root) = self.sess_root(sid) else { return };
        let (sid2, r2) = (sid.to_string(), root.clone());
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move { remote::call(&r2, "join_ask", serde_json::json!({ "sid": sid2 })) }).await;
            let _ = w.update(cx, |w, cx| { match r { Ok(_) => w.flash("Asked: you can type once they let you", cx), Err(e) => w.flash(&e, cx) } });
        }).detach();
        if let Some(a) = self.remote.access.get_mut(sid) { a.asks.clear(); }
        self.remote.synced.remove(&root);
    }
    /// This device's person answers who asked to join (yes: Let others type).
    pub fn join_answer(&mut self, sid: &str, yes: bool, cx: &mut Context<Self>) {
        let Some(root) = self.sess_root(sid) else { return };
        if let Some(a) = self.remote.access.get_mut(sid) { a.asks.clear(); if yes { a.shared = true; } }
        let (sid2, r2) = (sid.to_string(), root.clone());
        std::thread::spawn(move || { let _ = remote::call(&r2, "join_answer", serde_json::json!({ "sid": sid2, "yes": yes })); });
        cx.notify();
    }
    /// "Let others type" on or off for this device's own session on a Tern Server.
    pub fn set_shared(&mut self, sid: &str, on: bool, cx: &mut Context<Self>) {
        let Some(root) = self.sess_root(sid) else { return };
        if let Some(a) = self.remote.access.get_mut(sid) { a.shared = on; }
        let (sid2, r2) = (sid.to_string(), root);
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move { remote::call(&r2, "sess_note", serde_json::json!({ "sid": sid2, "shared": on })) }).await;
            let _ = w.update(cx, |w, cx| { match r { Ok(_) => w.flash(if on { "Others can type in this session" } else { "Only you type in this session" }, cx), Err(e) => w.flash(&e, cx) } });
        }).detach();
        cx.notify();
    }
}

impl Workspace {
    /// (0.11.0) Another person working in this project on a Tern Server now (a session of theirs running): their name.
    pub fn other_at_work(&self, p: &crate::core::store::Project) -> Option<String> {
        if !remote::is_remote(&p.root) { return None }
        p.sessions.iter().filter_map(|s| self.remote.access.get(&s.id)).find(|a| !a.mine && (a.running || a.busy)).map(|a| a.person.clone())
    }
    /// A new session (the + of the Claude panel, ⌘T): where another person works here, its own copy (a worktree) when
    /// chosen; asked once per project.
    pub fn new_session_ui(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.project().cloned() else { self.new_session(cx); return };
        match (self.other_at_work(&p), p.own_copy) {
            (Some(who), None) => { self.copy_ask = Some((p.id.clone(), who)); cx.notify(); }
            (Some(_), Some(true)) => self.new_worktree_session(cx),
            _ => { self.new_session(cx); }
        }
    }
    pub fn copy_ask_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (pid, who) = self.copy_ask.clone()?;
        let pick = move |own: bool| { let pid = pid.clone(); move |w: &mut Workspace, _: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut Context<Workspace>| {
            w.copy_ask = None;
            if let Some(p) = w.saved.projects.iter_mut().find(|p| p.id == pid) { p.own_copy = Some(own); }
            w.persist();
            if own { w.new_worktree_session(cx); } else { w.new_session(cx); }
            cx.notify();
        } };
        Some(div().absolute().occlude().inset_0().bg(t.scrim).flex().items_center().justify_center().key_context("Overlay")
            .child(div().w(px(400.)).max_w(gpui_kit::relative(0.9)).p(px(18.)).rounded(px(14.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg().flex().flex_col().gap(px(10.))
                .child(div().relative().child(probe("copy-ask")).font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).child(format!("{who} is working here")))
                .child(div().text_size(px(13.)).text_color(t.mu).child("Your own copy keeps your work apart (its own branch)."))
                .child(div().flex().justify_end().gap(px(8.)).pt(px(4.))
                    .child(div().id("copy-same").relative().child(probe("copy-same")).child(ghost(t).flex().items_center().child("Same folder")).on_click(cx.listener(pick(false))))
                    .child(div().id("copy-own").relative().child(probe("copy-own")).child(primary(t).flex().items_center().child("My own copy")).on_click(cx.listener(pick(true))))))
            .into_any_element())
    }
}
