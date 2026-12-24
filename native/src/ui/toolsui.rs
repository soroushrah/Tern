//! (0.9.8) Settings → Tools: what Tern needs, on this Mac and on each connected machine (checked there: the machine
//! that does the work is what matters, also from a tablet), with Install buttons that run the right command for that
//! system in a terminal on that machine, and Sign in with GitHub (pull requests and codespaces).
use crate::core::tools::Tool;
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::kit::px;
use crate::ui::shell::Workspace;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, FontWeight, SharedString, Window};

impl Workspace {
    /// Check every machine again ("" is this Mac).
    pub fn tools_check(&mut self, cx: &mut Context<Self>) {
        let mut ids: Vec<String> = vec![String::new()];
        ids.extend(self.saved.settings.remote_macs.iter().filter(|m| self.remote.states.get(&m.id).is_some_and(|s| s.online())).map(|m| m.id.clone()));
        for id in ids {
            if !self.remote.tools_busy.insert(id.clone()) { continue }
            let i2 = id.clone();
            cx.spawn(async move |w, cx| {
                let r: Result<Vec<Tool>, String> = cx.background_executor().spawn(async move {
                    if i2.is_empty() { return Ok(crate::core::tools::check()) }
                    let l = crate::core::remote::link(&i2)?;
                    let v = crate::core::remote::rt().block_on(l.call(crate::core::remote::proto::Op::Call { f: "tools".into(), args: serde_json::json!({}) })).map_err(|e| if e.contains("Unknown") || e.contains("No such") { "Its Tern is older: update it to see this".to_string() } else { e })?;
                    serde_json::from_value(v).map_err(|e| e.to_string())
                }).await;
                let _ = w.update(cx, |w, cx| { w.remote.tools_busy.remove(&id); w.remote.tools.insert(id, r); cx.notify(); });
            }).detach();
        }
        cx.notify();
    }
    /// Install a tool: its command in a terminal on that machine (in its home folder), where the person sees it run.
    fn tools_install(&mut self, machine: &str, t: &Tool, cx: &mut Context<Self>) {
        let Some(cmd) = t.install.clone() else { return };
        let home = if machine.is_empty() { crate::backend::extras::home() } else { match self.remote.states.get(machine) { Some(crate::core::remote::client::LinkState::Online { home, .. }) if !home.is_empty() => crate::core::remote::join(machine, home), _ => { self.flash("That machine is not connected", cx); return } } };
        self.overlay = None;
        self.run_in_terminal_at(&format!("Install {}", t.name), &cmd, &home, cx);
        self.show_term = true;
        // checked again a little later (the person may need to type a password first)
        self.remote.tools.remove(machine);
        cx.notify();
    }
    /// The section's rows.
    pub fn tools_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.remote.tools.is_empty() && self.remote.tools_busy.is_empty() { self.tools_check(cx); }
        let _ = window;
        let mut out: Vec<AnyElement> = vec![];
        out.push(div().text_size(px(12.5)).text_color(t.mu).child("What Tern needs, on each machine that does the work. Claude Code and git are required; the others are needed only by the feature named next to them.").into_any_element());
        // GitHub: one sign-in, for pull requests and codespaces
        let gh = crate::core::github::token().is_some();
        out.push(div().id("tools-gh").relative().child(probe("tools-gh")).mt(px(10.)).py(px(8.)).border_b_1().border_color(t.bd).flex().items_center().gap(px(10.))
            .child(div().size(px(8.)).rounded(px(4.)).bg(if gh { t.green } else { t.fa }))
            .child(div().flex_1().flex().flex_col().child(div().font_weight(FontWeight::SEMIBOLD).child("GitHub")).child(div().text_size(px(12.)).text_color(t.fa).child(if gh { "Signed in: pull requests open in your name; codespaces" } else { "Not signed in: needed for pull requests and codespaces (no gh program needed)" })))
            .child(if gh { ghost(t).id("tools-gh-out").child("Sign out").on_click(cx.listener(|_, _, _, cx| { crate::core::github::sign_out(); cx.notify(); })).into_any_element() }
                else { div().id("tools-gh-in").relative().child(probe("tools-gh-in")).cursor_pointer().h(px(28.)).px(px(12.)).flex().items_center().rounded(px(8.)).bg(t.clay).text_color(t.on_clay).text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).child("Sign in with GitHub")
                    .on_click(cx.listener(|w, _, window, cx| { w.overlay = None; cx.notify(); w.gh_sign_in(window, cx); })).into_any_element() }).into_any_element());
        let mut machines: Vec<(String, String)> = vec![(String::new(), "This device".into())];
        machines.extend(self.saved.settings.remote_macs.iter().filter(|m| self.remote.states.get(&m.id).is_some_and(|s| s.online())).map(|m| (m.id.clone(), m.name.clone())));
        for (mid, mname) in machines {
            out.push(div().mt(px(18.)).mb(px(4.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(mname.to_uppercase()).into_any_element());
            match self.remote.tools.get(&mid).cloned() {
                None => out.push(div().text_size(px(12.5)).text_color(t.fa).child("Checking…").into_any_element()),
                Some(Err(e)) => out.push(div().text_size(px(12.5)).text_color(t.red).child(e).into_any_element()),
                Some(Ok(list)) => for tool in list {
                    let ok = tool.found.is_some();
                    let (m2, t2) = (mid.clone(), tool.clone());
                    let key = format!("tools-{}-{}", if mid.is_empty() { "here" } else { mid.as_str() }, tool.id);
                    out.push(div().id(SharedString::from(key.clone())).relative().child(probe(key.clone())).py(px(7.)).border_b_1().border_color(t.bd).flex().items_center().gap(px(10.))
                        .child(div().size(px(8.)).rounded(px(4.)).flex_none().bg(if ok { t.green } else if tool.required { t.red } else { t.fa }))
                        .child(div().flex_1().min_w_0().flex().flex_col()
                            .child(div().flex().items_center().gap(px(6.)).child(div().font_weight(FontWeight::SEMIBOLD).child(tool.name.clone())).child(div().text_size(px(11.)).text_color(t.fa).child(if tool.required { "required" } else { "optional" })))
                            .child(div().text_size(px(12.)).text_color(t.fa).child(tool.why.clone()))
                            .child(div().text_size(px(12.)).text_color(if ok { t.mu } else if tool.required { t.red } else { t.fa }).child(match (&tool.found, &tool.install) { (Some(v), _) => v.clone(), (None, Some(c)) => format!("Missing. Install runs: {c}"), (None, None) => format!("Missing. {}", tool.help.clone().unwrap_or_default()) })))
                        .when(!ok && tool.install.is_some(), |d| d.child(div().id(SharedString::from(format!("{key}-install"))).relative().child(probe(format!("{key}-install"))).cursor_pointer().h(px(28.)).px(px(12.)).flex().items_center().rounded(px(8.)).bg(if tool.required { t.clay } else { t.chip }).text_color(if tool.required { t.on_clay } else { t.tx }).text_size(px(12.5)).child("Install")
                            .on_click(cx.listener(move |w, _, _, cx| w.tools_install(&m2, &t2, cx)))))
                        .into_any_element());
                },
            }
        }
        let busy = !self.remote.tools_busy.is_empty();
        out.push(div().mt(px(12.)).child(ghost(t).id("tools-again").child(if busy { "Checking…" } else { "Check again" }).on_click(cx.listener(|w, _, _, cx| { w.remote.tools.clear(); w.tools_check(cx); }))).into_any_element());
        out
    }
}
