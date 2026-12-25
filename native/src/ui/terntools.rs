//! Tern's tools for Claude, answered by the window (tern_help, tern_view, tern_open, tern_tasks, tern_run,
//! tern_terminal, tern_files, tern_action): Claude sees what the user has open, opens files and views, runs tasks in
//! terminal tabs the user watches, reads them, and moves / trashes files the way the tree does. A session of a remote
//! project asks through the other Mac (remote::host::ask_guest); paths are then that Mac's, and are mapped here.
use crate::ui::shell::{Center, Workspace};
use crate::ui::terminal::RunState;
use gpui_kit::{Context, Window};
use serde_json::Value;

/// Commands Claude may run with tern_action: views, navigation, popups; none edits the open file's text.
pub const ACTIONS: &[&str] = &["SearchEverywhere", "GotoFile", "GotoClass", "GotoSymbol", "RecentFiles", "GotoAction", "FindInPath", "ReplaceInPath", "Find", "GotoLine",
    "CollapseRegion", "ExpandRegion", "SaveAll", "PreviousTab", "NextTab", "Back", "Forward", "GotoDeclaration", "GotoSuperMethod", "FindUsages", "ShowUsages", "MethodUp", "MethodDown", "CopyReference", "GotoNextError", "GotoPreviousError",
    "ActivateProjectToolWindow", "ActivateStructureToolWindow", "ActivateTerminalToolWindow", "Tern.AgentMode", "Tern.Run", "Tern.ToggleClaude", "Tern.Agents", "Tern.Inbox", "Synchronize", "Tern.SwitchProject", "Tern.ReviewChanges", "ShowSettings", "Tern.ToggleTheme",
    // (0.9.1) tabs, places and the editor's layout (ui/editx.rs); none changes the text
    "ReopenClosedTab", "RecentLocations", "SplitVertically", "SplitHorizontally", "MoveEditorToOppositeTabGroup", "Unsplit", "HideAllWindows", "GotoTest", "ShowBookmarks",
    // (0.9.1) the shown file's changes, blame and Local History (ui/gitgutter.rs); none changes the text
    "VcsShowNextChangeMarker", "VcsShowPrevChangeMarker", "Annotate", "LocalHistory.ShowHistory"];

/// All of a terminal's text (its history too), the last `n` lines.
pub fn term_tail(p: &mut vt100::Parser, n: usize) -> String { crate::core::termtext::tail(p, n) }

impl Workspace {
    /// The project a tool call is about: the session's own project (by its id), else the one whose folder (or
    /// worktree, 0.10.0) the session runs in. Never the project the user happens to be looking at: a session of another
    /// project would act on the wrong files.
    pub(crate) fn tool_project(&self, sid: &str, cwd: &str) -> Option<crate::core::store::Project> {
        (!sid.is_empty()).then(|| self.proj_of(sid)).flatten().or_else(|| crate::core::store::project_for_dir(&self.saved.projects, cwd)).cloned()
    }
    /// (0.10.0) Docker set to Ask: Tern's own Allow / Deny card in the session's chat (the same card as Claude Code's
    /// questions), whatever the session's mode. The answer goes back to the waiting tool (`answer_card`); the card
    /// goes when the tool no longer waits.
    pub(crate) fn docker_ask_card(&mut self, n: u64, sid: &str, a: &Value, cx: &mut Context<Self>) {
        let rid = docker_ask_id(n);
        let (tool, input) = (a["tool"].as_str().unwrap_or("mcp__tern-db__docker_exec").to_string(), a["input"].clone());
        let name = self.proj_of(sid).map(|p| p.name.clone());
        let Some(s) = self.sess_mut(sid) else { return crate::core::db::mcp::web_reply(n, Err("this session is not in this Tern window".into())) };
        crate::core::session::reduce(&mut s.convo, crate::core::claude::Ev::Perm { request_id: rid.clone(), tool: tool.clone(), input, tool_use_id: None, suggestions: vec![] }, crate::core::claude::now_ms());
        if !self.window_active { crate::core::files::notify(&format!("{} needs your answer", name.unwrap_or_default()), &format!("May it use {}?", tool.trim_start_matches("mcp__tern-db__"))); }
        cx.notify();
        let sid = sid.to_string();
        cx.spawn(async move |w, cx| loop {
            cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
            if crate::core::db::mcp::web_waiting(n) { continue }
            // answered, or the tool stopped waiting: a card still open says it expired
            let _ = w.update(cx, |w, cx| {
                let open = w.sess(&sid).is_some_and(|s| s.convo.msgs.iter().any(|m| matches!(m, crate::core::claude::Msg::Perm { id, state: crate::core::claude::PermState::Pending, .. } if *id == rid)));
                if open { if let Some(s) = w.sess_mut(&sid) { s.convo.msgs.each_mut(|m| m.is_card(&rid), |m| if let crate::core::claude::Msg::Perm { state, note, .. } = m { *state = crate::core::claude::PermState::Denied; *note = Some("expired".into()); }); } cx.notify(); }
            });
            return
        }).detach();
    }
    /// A path Claude gave (absolute on its Mac, or relative to the project) as Tern names it.
    fn tool_path(root: &str, p: &str) -> String {
        let p = p.trim();
        if crate::core::remote::is_remote(p) { return p.to_string() }
        let abs = if p.starts_with('/') { p.to_string() } else { format!("{}/{}", crate::core::remote::split(root).map(|x| x.1.to_string()).unwrap_or(root.to_string()).trim_end_matches('/'), p.trim_start_matches("./")) };
        match crate::core::remote::split(root) { Some((id, _)) => crate::core::remote::join(id, &abs), None => abs }
    }
    /// A path as Claude knows it (the other Mac's own path for a remote project).
    fn claude_path(p: &str) -> String { crate::core::remote::split(p).map(|x| x.1.to_string()).unwrap_or(p.to_string()) }

    /// tern_remote: the machines Tern works on (list, connect with a pairing string, status, open a folder there).
    fn tool_remote(&mut self, n: u64, a: &Value, cx: &mut Context<Self>) {
        use crate::core::remote::{self, client::LinkState};
        let reply = move |r: Result<String, String>| crate::core::db::mcp::web_reply(n, r);
        let find = |w: &Self, m: &str| -> Option<String> { let m = m.trim().to_lowercase(); if m.len() == 64 { return Some(m) } w.saved.settings.remote_macs.iter().find(|x| x.name.to_lowercase() == m || x.id.starts_with(&m)).map(|x| x.id.clone()) };
        match a["op"].as_str().unwrap_or("list") {
            "list" => {
                let macs = &self.saved.settings.remote_macs;
                if macs.is_empty() { return reply(Ok("No other machine yet. A Tern Server: install it on the server, run  tern-server pair  there and give me the pairing string. Another machine with Tern: Settings → Sharing there, then its ID.".into())) }
                reply(Ok(macs.iter().map(|m| { let st = self.remote.states.get(&m.id).map(|s| if s.online() { "connected".to_string() } else { format!("{s:?}") }).unwrap_or("not connected".into()); format!("- {} ({}){} · ID {} · {st}", m.name, if m.server { "Tern Server" } else { "Tern app" }, if m.addr.is_empty() { String::new() } else { format!(" at {}", m.addr) }, m.id) }).collect::<Vec<_>>().join("\n")))
            }
            "connect" => {
                let (id, pw) = match a["pairing"].as_str().and_then(crate::core::server::parse_pairing) {
                    Some((id, code, addr)) => {
                        if let Some(ad) = &addr { remote::set_addr(&id, ad); }
                        let macs = &mut self.saved.settings.remote_macs;
                        match macs.iter_mut().find(|m| m.id == id) { Some(m) => { m.server = true; if let Some(ad) = &addr { m.addr = ad.clone(); } } None => macs.push(crate::core::store::RemoteMac { id: id.clone(), name: "Tern Server".into(), last_ms: 0, addr: addr.unwrap_or_default(), server: true, ..Default::default() }) }
                        self.persist(); (id, Some(code))
                    }
                    None => match a["id"].as_str().map(|x| x.trim().to_lowercase()) { Some(id) if id.len() == 64 => (id, a["password"].as_str().map(str::to_string).filter(|p| !p.is_empty())), _ => return reply(Err("Give `pairing` (tern-pair:… from  tern-server pair  on the server) or a 64-character `id`".into())) },
                };
                let l = match remote::link_with(&id, pw.clone()) { Ok(l) => l, Err(e) => return reply(Err(e)) };
                if pw.is_none() { l.retry(None); }
                // answer when connected, refused or after 30 s (waited on the network's own runtime)
                let _ = cx;
                remote::rt().spawn(async move {
                    let mut rx = l.watch();
                    let end = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
                    let st = loop { let s = rx.borrow_and_update().clone(); if s.online() || matches!(s, LinkState::Denied(_)) { break s } if tokio::time::timeout_at(end, rx.changed()).await.is_err() { break l.state() } };
                    reply(match st { LinkState::Online { host, home, version, .. } => Ok(format!("Connected to {host} (Tern {version}); its home folder is {home}. Open a folder there with op open.")), LinkState::Denied(w) => Err(format!("Not let in: {w}")), s => Err(format!("Not connected yet: {s:?}")) });
                });
            }
            "status" => {
                let Some(id) = a["machine"].as_str().and_then(|m| find(self, m)) else { return reply(Err("No such machine (op list shows them)".into())) };
                let st = remote::link(&id).map(|l| l.state());
                let root = remote::join(&id, "/");
                cx.spawn(async move |_w, cx| {
                    let h = cx.background_executor().spawn(async move { remote::call(&root, "health", serde_json::json!({})).ok().and_then(|v| crate::core::claude_health::Health::from_json(&v)) }).await;
                    reply(Ok(format!("{}\nClaude Code there: {}", match st { Ok(LinkState::Online { host, version, via, .. }) => format!("{host}: connected (Tern {version}{})", if via.is_empty() { String::new() } else { format!(", {via}") }), Ok(s) => format!("not connected: {s:?}"), Err(e) => e }, h.map(|h| crate::core::server::health_words(&h)).unwrap_or("unknown (not connected, or an older Tern there)".into()))));
                }).detach();
            }
            // install Tern Server over SSH with this Mac's keys (no password through Claude), then connect to it
            "install" => {
                let target = a["target"].as_str().unwrap_or("").to_string();
                if let Err(e) = crate::core::serversetup::ssh_args(&target) { return reply(Err(e)) }
                cx.spawn(async move |w, cx| {
                    let r = cx.background_executor().spawn({ let t = target.clone(); async move { crate::core::serversetup::ssh_install(&t, None, |_| {}) } }).await;
                    match r {
                        Ok(p) => { let _ = w.update(cx, |w, cx| w.tool_remote(n, &serde_json::json!({ "op": "connect", "pairing": p }), cx)); }
                        Err(e) if e == "password" => reply(Err(format!("{target} asks for a password: the user installs it in Connect to a machine… → Install it over SSH (the password is typed there), or sets up an SSH key"))),
                        Err(e) => reply(Err(e)),
                    }
                }).detach();
            }
            // GitHub codespaces through GitHub's API (signed in with GitHub in Tern): list, connect (starts it), stop, create
            "codespaces" | "codespace" | "codespace_stop" | "codespace_create" | "codespace_delete" if !crate::core::codespaces::enabled() => reply(Err("Codespaces are not available in this version of Tern yet".into())),
            "codespaces" | "codespace" | "codespace_stop" | "codespace_create" | "codespace_delete" if crate::core::github::token().is_none() => reply(Err("Not signed in with GitHub: ask the user to open Connect to a machine… → Work in a GitHub codespace… → Sign in with GitHub".into())),
            "codespaces" => { cx.spawn(async move |_w, cx| { let r = cx.background_executor().spawn(async move { crate::core::github::list() }).await;
                reply(r.map(|v| if v.is_empty() { "No codespaces".into() } else { v.iter().map(|c| format!("- {} · {} · {} · {} · GitHub stops it {}{}", c.name, c.repo, c.branch, c.state, crate::core::codespaces::stop_words(c.idle_min), if c.config == crate::core::github::DEVCONTAINER { "" } else { " · made without Tern's setup (Tern cannot connect to it)" })).collect::<Vec<_>>().join("\n") })); }).detach(); }
            // starting one of the person's codespaces: done; making one (billed) or committing Tern's file: asked first
            "codespace" => self.cs_tool_run(n, a.clone(), cx),
            // stopping one stops what runs there (Claude and terminals, also other devices'): asked too
            // (what the card shows comes from GitHub, never from Claude's own arguments)
            "codespace_create" | "codespace_delete" | "codespace_stop" => { let mut a = a.clone(); if let Some(o) = a.as_object_mut() { o.remove("_cs"); } self.cs_claude_asks(n, a, cx) }
            // the browser on a server: on or off (owners; its Chromium is set up there first)
            "browser" => {
                let Some(id) = a["machine"].as_str().and_then(|m| find(self, m)) else { return reply(Err("No such machine (op list shows them)".into())) };
                let on = a["on"].as_bool().unwrap_or(true);
                cx.spawn(async move |_w, cx| { let r = cx.background_executor().spawn(async move { remote::call(&remote::join(&id, "/"), "browser_set", serde_json::json!({ "on": on })) }).await; reply(r.map(|v| v.as_str().unwrap_or("Done").to_string())); }).detach();
            }
            "copy_setup" => {
                let Some(id) = a["machine"].as_str().and_then(|m| find(self, m)) else { return reply(Err("No such machine (op list shows them)".into())) };
                cx.spawn(async move |_w, cx| { let r = cx.background_executor().spawn(async move { remote::copy_setup(&id) }).await; reply(r); }).detach();
            }
            "open" => {
                let Some(id) = a["machine"].as_str().and_then(|m| find(self, m)) else { return reply(Err("No such machine (op list shows them)".into())) };
                let Some(f) = a["folder"].as_str().filter(|f| f.starts_with('/')) else { return reply(Err("Give `folder`: an absolute path on that machine".into())) };
                let path = remote::join(&id, f.trim_end_matches('/'));
                self.remote_open_folder(&path, cx);
                reply(Ok(format!("Opened {f} on {} as a project: its files, terminals and Claude sessions run there", self.machine_name(&path))))
            }
            o => reply(Err(format!("Unknown op {o}"))),
        }
    }
    pub fn tern_request(&mut self, n: u64, req: Value, window: &mut Window, cx: &mut Context<Self>) {
        let reply = move |r: Result<String, String>| crate::core::db::mcp::web_reply(n, r);
        let tool = req["tool"].as_str().unwrap_or("").to_string();
        let a = req["args"].clone();
        let cwd = a["_cwd"].as_str().unwrap_or("").to_string();
        let sid = a["_sid"].as_str().unwrap_or("").to_string();
        // the manual and the machines list are about no project
        if tool == "tern_help" { return reply(Ok(crate::core::manual::help(a["topic"].as_str().unwrap_or(""), a["search"].as_str().unwrap_or(""), &self.keymap))) }
        if tool == "tern_remote" { return self.tool_remote(n, &a, cx) }
        if tool == "tern_docker_ask" { return self.docker_ask_card(n, &sid, &a, cx) }
        let Some(p) = self.tool_project(&sid, &cwd) else { return reply(Err(format!("This session's folder ({}) is in none of the projects open in this Tern window", Self::claude_path(&cwd)))) };
        let root = p.root.clone();
        match tool.as_str() {
            t if crate::ui::agenttools::TOOLS.contains(&t) => self.agent_tool(n, t, &a, &p, window, cx),
            "tern_vars" | "tern_signin" | "tern_http" => self.vars_tool(n, &tool, &a, &p, cx),
            "tern_remote" => self.tool_remote(n, &a, cx),
            "tern_help" => reply(Ok(crate::core::manual::help(a["topic"].as_str().unwrap_or(""), a["search"].as_str().unwrap_or(""), &self.keymap))),
            "tern_view" => reply(Ok(self.tool_view(&p, cx))),
            "tern_open" => {
                if let Some(path) = a["path"].as_str().filter(|s| !s.is_empty()) {
                    if self.project().map(|x| x.id.clone()) != Some(p.id.clone()) { return reply(Err(format!("The user is looking at another project; the file belongs to {} (they can switch with ⌥⌘P)", p.name))) }
                    let full = Self::tool_path(&root, path);
                    self.open_file(&full, window, cx);
                    // not text: shown on its card or as a picture (no line to go to)
                    // (0.18.2) a very large one: read only, at the line
                    let at = a["line"].as_u64().filter(|l| *l > 0); if self.big(&full).is_some() { if let Some(l) = at { self.goto_line(&full, l as usize, window, cx); } return reply(Ok(format!("Opened {}{}, read only: it is larger than the editor takes", Self::claude_path(&full), at.map(|l| format!(" at line {l}")).unwrap_or_default()))) }
                    if let Some(v) = self.editors.views.get(&full) { return reply(Ok(format!("Shown {} ({}{}): {}, so Tern shows it as {}; it is not opened in the editor", Self::claude_path(&full), v.kind.word(), v.size.map(|n| format!(", {}", crate::core::filetypes::size_words(n))).unwrap_or_default(), v.why.clone().unwrap_or("it is not text".into()), if crate::core::remote::is_remote(&full) { "a card with Download Here, Download to… and Open as Text Anyway (the file is on the other machine)" } else if v.kind == crate::core::filetypes::Kind::Image && v.why.is_none() { "a picture" } else { "a card" }))) }
                    if let Some(l) = a["line"].as_u64().filter(|l| *l > 0) { self.goto_line(&full, l as usize, window, cx); }
                    return reply(Ok(format!("Opened {}{}", Self::claude_path(&full), a["line"].as_u64().map(|l| format!(" at line {l}")).unwrap_or_default())))
                }
                let v = a["view"].as_str().unwrap_or("").to_lowercase();
                match v.as_str() {
                    "editor" => { self.center = Center::Editor; }
                    "review" => { self.center = Center::Review; self.review = None; }
                    "database" | "databases" => self.open_db(cx),
                    "docker" => { self.center = Center::Docker; self.dk_refresh(true); }
                    "web" => { self.center = Center::Web; }
                    "agents" | "team" => { self.center = Center::Agents; self.agents.page = crate::ui::agents::Page::Overview; }
                    "inbox" => { self.center = Center::Agents; self.agents.page = crate::ui::agents::Page::Inbox(None); }
                    "automations" => { self.center = Center::Agents; self.agents.page = crate::ui::agents::Page::Autos; }
                    s if s.starts_with("agents:") => {
                        self.center = Center::Agents;
                        let raw = a["view"].as_str().unwrap_or("");
                        let rest = &raw[7..];
                        let (kind, what) = rest.split_once(':').unwrap_or((rest, ""));
                        self.agents.page = match kind {
                            // (0.13.0) an automation of a machine (this device's engine, a server), by its id or name
                            "automation" => match self.agents.machines.iter().find_map(|(m, x)| x.automations.iter().find(|y| y.id == what || y.name.eq_ignore_ascii_case(what)).map(|y| (m.clone(), y.id.clone()))) { Some((m, id)) => crate::ui::agents::Page::Auto2(m, id), None => return reply(Err(format!("No automation \"{what}\" (tern_automate op list names them)"))) },
                            "inbox" => crate::ui::agents::Page::Inbox(Some(what.to_string()).filter(|w| !w.is_empty())),
                            "session" => match self.team_find(&p.id, what) { Some(sid) => crate::ui::agents::Page::Team(sid), None => return reply(Err(format!("No session \"{what}\""))) },
                            "new" => crate::ui::agents::Page::New,
                            _ => crate::ui::agents::Page::Overview,
                        };
                    }
                    "terminal" => { self.show_term = true; }
                    "claude" => { self.show_claude = true; }
                    "remote" => self.open_remote(window, cx),
                    "run" | "search" | "settings" | "switcher" | "commit" => self.open_overlay(&v, window, cx),
                    s if s.starts_with("settings:") => { let sec = s[9..].to_string(); self.open_overlay("settings", window, cx); if let Some(o) = self.overlay.as_mut() { o.tab = sec; } }
                    _ => return reply(Err("Give a path, or a view: editor, review, agents, agents:automation:<id or name>, agents:inbox[:<id>], agents:session:<id or title>, database, docker, web, terminal, claude, remote, run, search, settings, settings:<section>, switcher, commit".into())),
                }
                cx.notify();
                reply(Ok(format!("Showing {v}")))
            }
            "tern_tasks" => self.tool_tasks(n, p, cx),
            "tern_run" => self.tool_run(n, p, a, cx),
            "tern_packages" | "tern_runtimes" => self.tool_pkg(n, &tool, p, a, cx),
            "tern_terminal" => {
                let lines = a["lines"].as_u64().unwrap_or(200).clamp(1, 2000) as usize;
                match a["tab"].as_str().filter(|s| !s.is_empty()) {
                    Some(id) => match self.terms.iter_mut().find(|t| t.id == id) {
                        Some(t) => { let state = term_state(t); let text = term_tail(&mut t.surf.screen(), lines); reply(Ok(format!("{} · {state}\n{}", t.title, if text.is_empty() { "(no output yet)".into() } else { text }))) }
                        None => reply(Err(format!("No terminal tab {id}: tern_terminal without a tab lists them"))),
                    },
                    None => {
                        let list: Vec<String> = self.terms.iter().filter(|t| t.proj == p.id).map(|t| format!("tab {} · {} · {}{}{}", t.id, t.title, term_state(t), t.cmd.as_ref().map(|c| format!(" · {}", c.chars().take(200).collect::<String>())).unwrap_or_default(), t.url.as_ref().map(|u| format!(" · serving {u}")).unwrap_or_default())).collect();
                        reply(Ok(if list.is_empty() { "No terminal tabs in this project".into() } else { list.join("\n") }))
                    }
                }
            }
            "tern_files" => self.tool_files(&root, &a, cx, reply),
            "tern_action" => {
                let id = a["id"].as_str().unwrap_or("");
                if !ACTIONS.contains(&id) { return reply(Err(format!("Not one of the commands you may run: {}", ACTIONS.join(", ")))) }
                self.run_keymap_action(id, window, cx); cx.notify();
                reply(Ok(format!("Ran {id}")))
            }
            _ => reply(Err(format!("Unknown tool {tool}"))),
        }
    }

    fn tool_view(&self, p: &crate::core::store::Project, cx: &mut Context<Self>) -> String {
        let mut s = String::new();
        let here = self.project().map(|x| x.id == p.id).unwrap_or(false);
        s.push_str(&format!("Tern {} · project {} · folder {}{}\n", crate::core::update::current(), p.name, Self::claude_path(&p.root), if crate::core::remote::is_remote(&p.root) { " (on the other machine; you run there too)" } else { "" }));
        if !here { s.push_str(&format!("The user is looking at another project now: {}\n", self.project().map(|x| x.name.clone()).unwrap_or_default())); }
        let view = match self.center { Center::Editor => "editor", Center::Review => "review (changed files)", Center::Database => "databases", Center::Docker => "docker", Center::Web => "web panel", Center::Agents => "agents (team, inbox, automations)" };
        s.push_str(&format!("View: {view} · Claude panel {} · terminal {} · theme {}\n", if self.show_claude { "shown" } else { "hidden" }, if self.show_term { "shown" } else { "hidden" }, self.saved.settings.theme));
        if let Some((path, b)) = p.active.clone().and_then(|a| self.big(&a).map(|b| (a, b))) {
            let b = b.borrow(); let (x, y) = b.selected(); let said = b.said(4000);
            s.push_str(&format!("File in front: {}{} · read only (very large: {})\n", Self::claude_path(&path), b.place.map(|(l, c)| format!(" · line {l}, column {c}")).unwrap_or_default(), crate::core::filetypes::size_words(b.size())));
            if y > x { s.push_str(&format!("Selected text ({} bytes):\n```\n{said}\n```\n", y - x)); }
        } else if let Some(v) = p.active.clone().and_then(|a| self.editors.views.get(&a).map(|v| (a, v.clone()))) {
            s.push_str(&format!("File in front: {} ({}{}, shown {}, not text: no cursor or selection)\n", Self::claude_path(&v.0), v.1.kind.word(), v.1.size.map(|n| format!(", {}", crate::core::filetypes::size_words(n))).unwrap_or_default(), if v.1.kind == crate::core::filetypes::Kind::Image { "as a picture" } else { "on a card" }));
        } else if let Some(a) = p.active.clone() {
            let (line, col, sel, dirty) = self.editors.docs.get(&a).map(|d| { let st = d.state.read(cx); let pos = st.cursor_position(); let sel = st.selected_value().to_string(); (pos.line + 1, pos.character + 1, sel, self.editors.is_dirty(&a, cx)) }).unwrap_or((1, 1, String::new(), false));
            s.push_str(&format!("File in the editor: {} · line {line}, column {col}{}\n", Self::claude_path(&a), if dirty { " · not saved yet" } else { "" }));
            if !sel.is_empty() { s.push_str(&format!("Selected text ({} characters):\n```\n{}\n```\n", sel.chars().count(), sel.chars().take(4000).collect::<String>())); }
        } else { s.push_str("No file open in the editor\n"); }
        if !p.tabs.is_empty() { s.push_str(&format!("Open tabs: {}\n", p.tabs.iter().map(|t| Self::claude_path(&t.path)).collect::<Vec<_>>().join(", "))); }
        if here && !self.files.sel.is_empty() { s.push_str(&format!("Selected in the file tree: {}\n", self.files.sel.iter().map(|x| Self::claude_path(x)).collect::<Vec<_>>().join(", "))); }
        let terms: Vec<String> = self.terms.iter().filter(|t| t.proj == p.id).map(|t| format!("{} ({}, {}{})", t.title, t.id, term_state(t), t.url.as_ref().map(|u| format!(", serving {u}")).unwrap_or_default())).collect();
        if !terms.is_empty() { s.push_str(&format!("Terminal tabs: {}\n", terms.join("; "))); }
        let pages: Vec<String> = self.web.tabs.iter().filter(|t| t.project == p.id || t.project.is_empty()).map(|t| format!("{} · {} ({})", t.title, t.url, t.id)).collect();
        if !pages.is_empty() { s.push_str(&format!("Web pages: {}\n", pages.join("; "))); }
        if let Some(b) = &p.branch { s.push_str(&format!("Git branch: {b} · {} changed file(s)\n", p.git.len())); }
        // (0.12.0) tabs and panels the user put in windows of their own (often on another monitor)
        if !self.wins.list.is_empty() {
            let ws: Vec<String> = self.wins.list.iter().filter(|w| !w.pieces.is_empty()).map(|w| format!("{}[{}]", if w.kind.whole() { "project window " } else { "" }, w.pieces.iter().enumerate().map(|(i, x)| format!("{} {}{}", x.kind, if x.kind == "file" { Self::claude_path(&x.id) } else { self.piece_title(x) }, if i == w.active { " (shown)" } else { "" })).collect::<Vec<_>>().join(", "))).collect();
            s.push_str(&format!("Windows of their own (beside the main window): {}\n", ws.join(" ")));
        }
        s
    }

    /// (0.10.0) The Run tasks of a project (the one in view or not: a background worker of another project lists its own).
    fn tool_run_tasks(&self, p: &crate::core::store::Project) -> Vec<crate::core::tasks::RunTask> {
        let Some((info, tc)) = self.run_info.get(&p.root) else { return vec![] };
        let low = crate::core::tasks::low_ram_for(&self.saved.settings.build_mode, tc.mem_gb);
        let found = if crate::core::remote::is_remote(&p.root) { self.remote.tasks.get(&p.root).cloned().unwrap_or_default() } else { crate::core::tasks::detect_tasks(&p.root) };
        crate::core::tasks::all_tasks(info, low, p.web_build.clone(), found)
    }
    /// (0.10.0) Look at a project's build files (as the Run picker does for the project in view), for any project.
    fn tool_load_run_info(&mut self, p: &crate::core::store::Project, cx: &mut Context<Self>) {
        if self.project().is_some_and(|x| x.id == p.id) { return self.load_run_info(cx) }
        let jh = p.java_home.clone().filter(|x| !x.is_empty()).unwrap_or(self.saved.settings.java_home.clone()); let ah = p.android_home.clone().filter(|x| !x.is_empty()).unwrap_or(self.saved.settings.android_home.clone());
        let root = p.root.clone();
        if crate::core::remote::is_remote(&root) { crate::core::remote::run_info_async(&root, p.java_home.as_deref().unwrap_or(""), p.android_home.as_deref().unwrap_or("")); return }
        cx.spawn(async move |w, cx| {
            let r2 = root.clone();
            let data = cx.background_executor().spawn(async move { let _ = crate::core::runnables::lang_tasks(&r2); (crate::core::files::run::project_info_impl(&r2), crate::core::runtimes::toolchain(&r2, &jh, &ah)) }).await;
            let _ = w.update(cx, |w, cx| { w.run_info.insert(root, data); cx.notify(); });
        }).detach();
    }
    fn tool_tasks(&mut self, n: u64, p: crate::core::store::Project, cx: &mut Context<Self>) {
        if !self.run_info.contains_key(&p.root) { self.tool_load_run_info(&p, cx); }
        cx.spawn(async move |w, cx| {
            for _ in 0..100 {
                let r = w.update(cx, |w, _| w.run_info.get(&p.root).map(|(_, tc)| crate::core::tasks::tasks_text(&w.tool_run_tasks(&p), tc)));
                match r { Ok(Some(t)) => { crate::core::db::mcp::web_reply(n, Ok(t)); return } Ok(None) => {} Err(_) => return }
                cx.background_executor().timer(std::time::Duration::from_millis(200)).await;
            }
            crate::core::db::mcp::web_reply(n, Err("Tern is still looking at the project's build files; try again in a moment".into()));
        }).detach();
    }
    fn tool_run(&mut self, n: u64, p: crate::core::store::Project, a: Value, cx: &mut Context<Self>) {
        let reply = move |r: Result<String, String>| crate::core::db::mcp::web_reply(n, r);
        if let Some(id) = a["stop"].as_str().filter(|s| !s.is_empty()) {
            let Some(t) = self.terms.iter_mut().find(|t| t.id == id) else { return reply(Err(format!("No terminal tab {id}"))) };
            if let Some(pty) = t.pty.as_mut() { pty.kill(); } if t.run == Some(RunState::Queued) { t.run = Some(RunState::Stopped); }
            cx.notify(); return reply(Ok(format!("Stopped {}", t.title)))
        }
        // (0.10.0) in the session's own folder (a worker's worktree: its own changes are built and tested), in its
        // project whether or not the user looks at it (the tab opens there without switching)
        let dir = crate::core::store::run_dir(&p, a["_cwd"].as_str().unwrap_or(""));
        let tab = if let Some(task) = a["task"].as_str().filter(|s| !s.is_empty()) {
            if !self.run_info.contains_key(&p.root) { self.tool_load_run_info(&p, cx); return reply(Err("Tern is still looking at the project's build files; try again in a moment (tern_tasks lists the tasks)".into())) }
            let Some(t) = self.tool_run_tasks(&p).into_iter().find(|t| t.id == task) else { return reply(Err(format!("No task {task}: tern_tasks lists them"))) };
            if let Some(why) = crate::core::tasks::refused(&t) { return reply(Err(why)) }
            let tc = self.run_info.get(&p.root).map(|x| x.1.clone());
            let miss = crate::core::tasks::missing_tools(&t, tc.as_ref());
            if !miss.is_empty() { return reply(Err(format!("{} needs {} first", t.title, miss.iter().map(|m| format!("{} ({})", m.0, m.1)).collect::<Vec<_>>().join(", ")))) }
            self.run_task_for(&p, t, None, Some(dir), cx)
        } else if let Some(c) = a["command"].as_str().filter(|s| !s.trim().is_empty()) {
            let title = a["title"].as_str().filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| c.chars().take(40).collect());
            // with the project's JDK and Android SDK set up, like a build task
            self.run_task_for(&p, crate::core::tasks::RunTask { id: "cmd".into(), group: "Scripts", title, cmd: c.to_string(), heavy: false, needs: vec!["JDK".into()], steps: vec![] }, None, Some(dir), cx)
        } else { return reply(Err("Give a task id (tern_tasks) or a command".into())) };
        if tab.is_empty() { return reply(Err("Could not start it".into())) }
        let wait = a["wait_seconds"].as_u64().unwrap_or(120).min(600);
        // (tern_packages / tern_runtimes: the answer starts with the exact command Tern ran)
        let shown = a["show_command"].as_bool().unwrap_or(false).then(|| a["command"].as_str().map(|c| format!("Command: {c}\n"))).flatten().unwrap_or_default();
        cx.spawn(async move |w, cx| {
            let start = std::time::Instant::now();
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
                let r = w.update(cx, |w, _| {
                    let t = w.terms.iter_mut().find(|t| t.id == tab)?;
                    let done = matches!(t.run, Some(RunState::Ok) | Some(RunState::Fail) | Some(RunState::Stopped) | Some(RunState::Skipped));
                    (done || start.elapsed().as_secs() >= wait).then(|| format!("{shown}tab {} · {} · {}\n{}", t.id, t.title, term_state(t), term_tail(&mut t.surf.screen(), 150)))
                });
                match r { Ok(Some(t)) => { crate::core::db::mcp::web_reply(n, Ok(t)); return } Ok(None) => {} Err(_) => return }
                if start.elapsed().as_secs() > wait + 20 { crate::core::db::mcp::web_reply(n, Err("The terminal tab was closed".into())); return }
            }
        }).detach();
    }

    /// tern_packages / tern_runtimes: read where the project is (in the background); a command runs as tern_run's do.
    fn tool_pkg(&mut self, n: u64, tool: &str, p: crate::core::store::Project, a: Value, cx: &mut Context<Self>) {
        let reply = move |r: Result<String, String>| crate::core::db::mcp::web_reply(n, r);
        let op = a["op"].as_str().unwrap_or("list").to_string();
        let remote = crate::core::remote::is_remote(&p.root);
        let global = if remote { (String::new(), String::new()) } else { (self.saved.settings.java_home.clone(), self.saved.settings.android_home.clone()) };
        let (root, tool, a2) = (p.root.clone(), tool.to_string(), a.clone());
        cx.spawn(async move |w, cx| {
            let t2 = tool.clone();
            let r = cx.background_executor().spawn(async move { if t2 == "tern_packages" { crate::core::packages::tool(&root, &a2) } else { crate::core::runtimes::tool(&root, &a2, (&global.0, &global.1)) } }).await;
            let _ = w.update(cx, |w, cx| match r {
                Err(e) => reply(Err(e)),
                Ok(crate::core::packages::ToolAns::Text(t)) => { if tool == "tern_runtimes" && op == "set" { w.pkg.rt.remove(&p.root); w.run_info.remove(&p.root); } reply(Ok(t)) }
                Ok(crate::core::packages::ToolAns::Run { title, cmd }) => {
                    w.pkg.managers.remove(&p.root); w.pkg.rt.remove(&p.root);
                    let mut run = serde_json::json!({"command": cmd, "title": title, "show_command": true, "_cwd": a["_cwd"]}); if let Some(s) = a["wait_seconds"].as_u64() { run["wait_seconds"] = s.into(); }
                    w.tool_run(n, p, run, cx);
                }
            });
        }).detach();
    }

    pub(crate) fn tool_files(&mut self, root: &str, a: &Value, cx: &mut Context<Self>, reply: impl Fn(Result<String, String>) + Clone + 'static) {
        let r = self.tool_files_now(root, a, cx, reply.clone()); if let Some(r) = r.transpose() { reply(r); }
    }
    /// (Ok(None): answered later, a language helper changes the imports with the move)
    fn tool_files_now(&mut self, root: &str, a: &Value, cx: &mut Context<Self>, reply: impl Fn(Result<String, String>) + Clone + 'static) -> Result<Option<String>, String> {
        let paths: Vec<String> = a["paths"].as_array().map(|v| v.iter().filter_map(|x| x.as_str()).map(|x| Self::tool_path(root, x)).collect()).unwrap_or_default();
        if paths.is_empty() { return Err("Give paths".into()) }
        let base = crate::core::remote::split(root).map(|x| x.1.to_string()).unwrap_or(root.to_string());
        let inside = |p: &str| { let q = Self::claude_path(p); q == base || q.starts_with(&format!("{}/", base.trim_end_matches('/'))) };
        if let Some(out) = paths.iter().find(|p| !inside(p)) { return Err(format!("{} is not in this project", Self::claude_path(out))) }
        let parent = |p: &str| p.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default();
        match a["op"].as_str().unwrap_or("") {
            "trash" => {
                if paths.iter().any(|p| Self::claude_path(p) == base) { return Err("Not the project folder itself".into()) }
                // (0.18.1) text the user has not saved is never thrown away for them (what Auto-save is about to write goes first)
                if self.saved.settings.auto_save { for p in self.files_unsaved(&paths, cx) { if !crate::core::remote::is_remote(&p) && !self.editors.changed.contains(&p) { let _ = self.editors.save(&p, cx); } } self.redraw(crate::ui::parts::CENTER, cx); }
                let kept = self.files_unsaved(&paths, cx);
                if !kept.is_empty() { return Err(format!("Not moved to the Trash: the user has unsaved text in {}. Ask them to save it or to discard it first.", kept.iter().map(|p| Self::claude_path(p)).collect::<Vec<_>>().join(", "))) }
                let done: Vec<(String, String)> = serde_json::from_value(crate::core::xfer::op(&paths[0], serde_json::json!({"op": "trash", "paths": paths}))?).map_err(|e| e.to_string())?;
                let n = done.len(); self.files.undo.push(done); self.files_gone(&paths, &[], cx); self.reload_dirs(&paths.iter().map(|p| parent(p)).collect::<Vec<_>>());
                self.flash(&format!("Claude moved {n} item{} to the Trash · ⌘Z in the tree puts {} back", if n == 1 { "" } else { "s" }, if n == 1 { "it" } else { "them" }), cx);
                Ok(Some(format!("Moved {n} item(s) to the Trash (the user can put them back)")))
            }
            "rename" | "move" => {
                let to = a["to"].as_str().filter(|s| !s.is_empty()).ok_or("Give `to`")?;
                let pairs: Vec<(String, String)> = if a["op"] == "rename" {
                    if paths.len() != 1 { return Err("rename: one path".into()) }
                    let t = if to.contains('/') { Self::tool_path(root, to) } else { format!("{}/{to}", parent(&paths[0])) };
                    vec![(paths[0].clone(), t)]
                } else { let d = Self::tool_path(root, to); paths.iter().map(|p| (p.clone(), format!("{d}/{}", crate::core::xfer::base(p)))).collect() };
                if let Some(out) = pairs.iter().find(|x| !inside(&x.1)) { return Err(format!("{} is not in this project", Self::claude_path(&out.1))) }
                let list = pairs.iter().map(|(f, t)| format!("{} → {}", Self::claude_path(f), Self::claude_path(t))).collect::<Vec<_>>().join("\n");
                let (mv, l2, r2, p2) = (a["op"] == "move", list.clone(), reply.clone(), pairs.clone());
                self.move_with_helpers(pairs, if mv { "Moved" } else { "Renamed" }, cx, move |w, cx| {
                    let mut dirs = vec![];
                    let r = p2.iter().try_for_each(|(f, t)| -> Result<(), String> {
                        if mv { let _ = crate::core::xfer::op(t, serde_json::json!({"op": "new_dir", "path": parent(t)})); }
                        crate::core::xfer::op(f, serde_json::json!({"op": "rename", "from": f, "to": t}))?;
                        w.files_moved(f, t, cx); dirs.push(parent(f)); dirs.push(parent(t)); Ok(())
                    });
                    w.reload_dirs(&dirs); reply(r.map(|_| list));
                }, move |r, _, _| r2(r.map(|_| format!("{l2}\nThe language helper changed the imports that name them"))));
                Ok(None)
            }
            _ => Err("op: move, rename or trash".into()),
        }
    }
}

fn term_state(t: &crate::ui::terminal::TermTab) -> &'static str {
    match t.run { Some(RunState::Queued) => "waiting its turn", Some(RunState::Running) => "running", Some(RunState::Ok) => "finished", Some(RunState::Fail) => "failed", Some(RunState::Stopped) => "stopped", Some(RunState::Skipped) => "skipped", None => if t.pty.is_some() { "shell open" } else { "ended" } }
}

/// (0.10.0) The id of Tern's own Docker question card (answered to the waiting tool, not to Claude Code).
pub fn docker_ask_id(n: u64) -> String { format!("tern-dk-{n}") }
pub fn docker_ask_n(id: &str) -> Option<u64> { id.strip_prefix("tern-dk-")?.parse().ok() }
