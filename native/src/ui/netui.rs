//! (0.9.6) A project's Network… (right-click its tab): "This computer", or "Through <machine>" with what goes through it
//! (Claude, databases, web pages, commands). The work stays here; only the connections leave through that machine
//! (core/netvia.rs). The machine's owner also decides here whether its members may use its network.
use crate::core::netvia::NetVia;
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::kit::px;
use crate::ui::shell::Workspace;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, FontWeight, SharedString};

/// The dialog while it is open.
#[derive(Clone, Debug, Default)]
pub struct NetDlg { pub pid: String, pub v: Option<NetVia>,
    /// the chosen machine's answer: (members may use its network, you are its owner); None: not asked yet
    pub members: Option<(bool, bool)>, pub note: Option<String> }

impl Workspace {
    /// Every project's choice, for the engines, databases, pages and terminals (set again whenever it changes).
    pub fn net_sync(&self) {
        crate::core::netvia::set_all(self.saved.projects.iter().filter(|p| !crate::core::remote::is_remote(&p.root)).filter_map(|p| p.net.clone().map(|n| (p.root.clone(), n))));
    }
    pub fn open_net_dlg(&mut self, pid: &str, cx: &mut Context<Self>) {
        self.proj_menu = None;
        let v = self.saved.projects.iter().find(|p| p.id == pid).and_then(|p| p.net.clone());
        self.remote.net_dlg = Some(NetDlg { pid: pid.to_string(), v: v.clone(), ..Default::default() });
        if let Some(v) = v { self.net_ask_members(&v.machine, cx); }
        cx.notify();
    }
    /// Ask the machine whether its members may use its network (and whether you are its owner).
    fn net_ask_members(&mut self, machine: &str, cx: &mut Context<Self>) {
        let m = machine.to_string();
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move { crate::core::remote::link(&m).and_then(|l| crate::core::remote::rt().block_on(l.call(crate::core::remote::proto::Op::Call { f: "net_members".into(), args: serde_json::json!({}) }))) }).await;
            let _ = w.update(cx, |w, cx| { if let Some(d) = w.remote.net_dlg.as_mut() { match r { Ok(v) => d.members = Some((v["on"].as_bool().unwrap_or(false), v["owner"].as_bool().unwrap_or(false))), Err(e) => d.note = Some(e) } } cx.notify(); });
        }).detach();
    }
    fn net_set_members(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(m) = self.remote.net_dlg.as_ref().and_then(|d| d.v.as_ref()).map(|v| v.machine.clone()) else { return };
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move { crate::core::remote::link(&m).and_then(|l| crate::core::remote::rt().block_on(l.call(crate::core::remote::proto::Op::Call { f: "net_members".into(), args: serde_json::json!({ "on": on }) }))) }).await;
            let _ = w.update(cx, |w, cx| { if let Some(d) = w.remote.net_dlg.as_mut() { match r { Ok(v) => d.members = Some((v["on"].as_bool().unwrap_or(on), true)), Err(e) => d.note = Some(e) } } cx.notify(); });
        }).detach();
    }
    /// Save the dialog's choice for its project; Claude sessions of the project start again on the new network.
    pub fn net_save(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.remote.net_dlg.take() else { return };
        if let Some(p) = self.saved.projects.iter_mut().find(|p| p.id == d.pid) { p.net = d.v.clone(); }
        self.net_sync(); self.persist();
        let sids: Vec<String> = self.saved.projects.iter().find(|p| p.id == d.pid).map(|p| p.sessions.iter().map(|s| s.id.clone()).collect()).unwrap_or_default();
        for s in sids { let busy = self.sess(&s).is_some_and(|x| matches!(x.convo.status, crate::core::session::Status::Working | crate::core::session::Status::Waiting)); if busy { if let Some(x) = self.sess_mut(&s) { x.restart = true; } } else { self.restart_session(&s, cx); } }
        self.flash(&match &d.v { Some(v) => format!("This project's network goes through {}", if v.name.is_empty() { crate::core::remote::short(&v.machine) } else { v.name.clone() }), None => "This project uses this computer's network".into() }, cx);
        cx.notify();
    }
    /// The dialog (None when closed).
    pub fn net_dlg_view(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let d = self.remote.net_dlg.clone()?;
        let pname = self.saved.projects.iter().find(|p| p.id == d.pid).map(|p| p.name.clone()).unwrap_or_default();
        let row = |id: String, label: String, on: bool| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().flex().items_center().gap(px(10.)).px(px(10.)).h(px(34.)).rounded(px(8.)).hover(|s| s.bg(t.hover))
            .child(div().size(px(14.)).rounded(px(7.)).border_1().border_color(if on { t.clay } else { t.bd2 }).when(on, |d| d.bg(t.clay))).child(label);
        let check = |id: &str, label: &str, desc: &str, on: bool| div().id(SharedString::from(id.to_string())).relative().child(probe(id.to_string())).cursor_pointer().flex().items_start().gap(px(10.)).px(px(10.)).py(px(6.)).rounded(px(8.)).hover(|s| s.bg(t.hover))
            .child(div().mt(px(2.)).size(px(14.)).flex_none().rounded(px(3.)).border_1().border_color(if on { t.clay } else { t.bd2 }).when(on, |d| d.bg(t.clay)))
            .child(div().flex().flex_col().child(label.to_string()).child(div().text_size(px(12.)).text_color(t.fa).child(desc.to_string())));
        let mut list = div().flex().flex_col().gap(px(2.));
        list = list.child(row("net-here".into(), "This computer".into(), d.v.is_none()).on_click(cx.listener(|w, _, _, cx| { if let Some(d) = w.remote.net_dlg.as_mut() { d.v = None; d.members = None; } cx.notify(); })));
        for m in self.saved.settings.remote_macs.iter() {
            let on = d.v.as_ref().is_some_and(|v| v.machine == m.id);
            let state = match self.remote.states.get(&m.id) { Some(s) if s.online() => "online", Some(_) => "not connected", None => "not connected" };
            let (id, name) = (m.id.clone(), m.name.clone());
            list = list.child(row(format!("net-m-{}", m.id), format!("Through {} ({state})", m.name), on).on_click(cx.listener(move |w, _, _, cx| {
                let keep = w.remote.net_dlg.as_ref().and_then(|d| d.v.clone());
                if let Some(d) = w.remote.net_dlg.as_mut() { d.v = Some(NetVia { machine: id.clone(), name: name.clone(), ..keep.filter(|k| !k.machine.is_empty()).unwrap_or(NetVia { claude: true, dbs: true, web: true, ..Default::default() }) }); d.members = None; d.note = None; }
                w.net_ask_members(&id, cx); cx.notify(); })));
        }
        let what = d.v.clone().map(|v| {
            let flip = |f: fn(&mut NetVia)| move |w: &mut Workspace, _: &gpui_kit::ClickEvent, _: &mut gpui_kit::Window, cx: &mut Context<Workspace>| { if let Some(x) = w.remote.net_dlg.as_mut().and_then(|d| d.v.as_mut()) { f(x); } cx.notify(); };
            div().flex().flex_col().gap(px(2.)).mt(px(6.))
                .child(div().px(px(10.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child("WHAT GOES THROUGH IT"))
                .child(check("net-claude", "Claude", "Claude's chat with Anthropic (both engines, and this project's automations)", v.claude).on_click(cx.listener(flip(|x| x.claude = !x.claude))))
                .child(check("net-dbs", "Databases", "this project's database connections, as that machine reaches them", v.dbs).on_click(cx.listener(flip(|x| x.dbs = !x.dbs))))
                .child(check("net-web", "Web pages", "pages of this project in the web panel", v.web).on_click(cx.listener(flip(|x| x.web = !x.web))))
                .child(check("net-cmds", "Commands", "this project's terminals and Claude's Bash commands (curl, npm, git…); off: they use this computer's network", v.commands).on_click(cx.listener(flip(|x| x.commands = !x.commands))))
        });
        let members = match d.members { Some((on, true)) => Some(check("net-members", "Let members use this machine's network", "as its owner: members of this machine may reach any address through it (off: only its own localhost)", on).on_click(cx.listener(move |w, _, _, cx| w.net_set_members(!on, cx))).into_any_element()), _ => None };
        Some(div().absolute().inset_0().flex().items_center().justify_center().bg(gpui_kit::black().opacity(0.35)).occlude()
            .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(|w, _, _, cx| { w.remote.net_dlg = None; cx.notify(); }))
            .child(div().id("net-dlg").relative().child(probe("net-dlg")).w(px(460.)).max_w_full().p(px(16.)).flex().flex_col().gap(px(8.)).rounded(px(14.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg().text_size(px(13.5))
                .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child(format!("Network for {pname}")))
                .child(div().text_size(px(12.5)).text_color(t.mu).child("The work stays on this computer. What you pick goes out through a Tern machine, like a VPN for this project. When that machine is offline, this project waits for it."))
                .child(list).children(what).children(members)
                .when_some(d.note.clone(), |x, n| x.child(div().text_size(px(12.)).text_color(t.red).child(n)))
                .child(div().flex().justify_end().gap(px(8.)).mt(px(6.))
                    .child(ghost(t).id("net-cancel").child("Cancel").on_click(cx.listener(|w, _, _, cx| { w.remote.net_dlg = None; cx.notify(); })))
                    .child(div().id("net-save").relative().child(probe("net-save")).cursor_pointer().h(px(30.)).px(px(14.)).flex().items_center().rounded(px(8.)).bg(t.clay).text_color(t.on_clay).font_weight(FontWeight::SEMIBOLD).child("Save")
                        .on_click(cx.listener(|w, _, _, cx| w.net_save(cx))))))
            .into_any_element())
    }
}
