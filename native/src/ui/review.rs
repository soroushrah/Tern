//! Review: the changed files against HEAD (Review.tsx), a turn's checkpoint diff, or a worktree session's branch
//! (AgentDiff.tsx) — drawn with the component library's diff view, with Tern's file actions.
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::shell::{Center, Workspace};
use gpui_component::diff::{Diff, DiffFile, DiffMode, DiffState};
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, FontWeight, SharedString, Window};
use crate::ui::kit::px;

/// What to compare: `a` (a commit) against `b` (a commit) or, without `b`, the working tree.
#[derive(Clone, PartialEq)]
pub struct ReviewReq { pub title: String, pub cwd: String, pub a: String, pub b: Option<String>, pub files: Vec<(String, String)>, pub wt_sid: Option<String> }

pub struct ReviewUi { pub key: String, pub state: Entity<DiffState>, pub split: bool, pub files: Vec<(String, usize, usize)>, pub cur: Option<String> }

fn git_out(cwd: &str, args: &[&str]) -> String { std::process::Command::new("git").arg("-C").arg(cwd).args(args).output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default() }

/// The unified diff text for a review request (untracked files included as new).
pub fn patch_for(root: &str, req: Option<&ReviewReq>) -> String {
    match req {
        Some(r) => match &r.b { Some(b) => git_out(&r.cwd, &["diff", "--no-color", &r.a, b]), None => {
            let mut p = git_out(&r.cwd, &["diff", "--no-color", &r.a]);
            for f in git_out(&r.cwd, &["ls-files", "--others", "--exclude-standard"]).lines() { p.push_str(&git_out(&r.cwd, &["diff", "--no-color", "--no-index", "/dev/null", f])); }
            p
        } },
        None => {
            let mut p = git_out(root, &["diff", "--no-color", "HEAD"]);
            for f in git_out(root, &["ls-files", "--others", "--exclude-standard"]).lines() { p.push_str(&git_out(root, &["diff", "--no-color", "--no-index", "/dev/null", f])); }
            p
        }
    }
}

impl Workspace {
    pub fn review_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let _ = window;
        let Some(root) = self.project().map(|p| p.root.clone()) else { return div().into_any_element() };
        let req = self.review.clone();
        let git_sig = self.project().map(|p| { let mut v: Vec<_> = p.git.iter().map(|(a, b)| format!("{a}{b}")).collect(); v.sort(); v.join("|") }).unwrap_or_default();
        let key = format!("{}|{}|{}|{}", root, req.as_ref().map(|r| format!("{}{}{:?}", r.cwd, r.a, r.b)).unwrap_or_default(), git_sig, self.review_nonce);
        if self.review_ui.as_ref().is_none_or(|u| u.key != key) {
            let patch = patch_for(&root, req.as_ref());
            let files = DiffFile::parse(&patch).unwrap_or_default();
            let list: Vec<(String, usize, usize)> = files.iter().map(|f| (f.path().to_string(), f.additions(), f.deletions())).collect();
            let split = self.review_ui.as_ref().map(|u| u.split).unwrap_or(false);
            let cur = self.review_ui.as_ref().and_then(|u| u.cur.clone()).filter(|c| list.iter().any(|x| &x.0 == c)).or(list.first().map(|x| x.0.clone()));
            let state = match self.review_ui.as_ref() { Some(u) => { let st = u.state.clone(); st.update(cx, |s, cx| s.set_files(files, cx)); st } None => cx.new(|cx| DiffState::new(files, cx)) };
            state.update(cx, |s, cx| s.set_mode(if split { DiffMode::Split } else { DiffMode::Unified }, cx));
            self.review_ui = Some(ReviewUi { key, state, split, files: list, cur });
        }
        let u = self.review_ui.as_ref().unwrap();
        let (state, split, list, cur) = (u.state.clone(), u.split, u.files.clone(), u.cur.clone());
        let wt = req.as_ref().and_then(|r| r.wt_sid.clone());
        let head_title = req.as_ref().map(|r| r.title.clone());
        let head = div().h(px(44.)).flex_none().flex().items_center().gap(px(8.)).px(px(12.)).border_b_1().border_color(t.bd)
            .child(ghost(t).id("rv-back").child("← Back to editor").on_click(cx.listener(|w, _, _, cx| { w.center = Center::Editor; w.review = None; cx.notify(); })))
            .when_some(head_title, |d, x| d.child(div().font_weight(FontWeight::SEMIBOLD).child(x)))
            .child(div().flex_1())
            .child(ghost(t).id("rv-mode").child(if split { "Unified" } else { "Side by side" }).on_click(cx.listener(|w, _, _, cx| { if let Some(u) = w.review_ui.as_mut() { u.split = !u.split; let m = if u.split { DiffMode::Split } else { DiffMode::Unified }; let st = u.state.clone(); st.update(cx, |s, cx| s.set_mode(m, cx)); } cx.notify(); })))
            .when(req.is_none(), |d| d
                .child(ghost(t).id("rv-reject").when(cur.is_none(), |d| d.opacity(0.5)).child("Reject file").on_click(cx.listener(|w, _, _, cx| w.review_file_act("reject", cx))))
                .child(ghost(t).id("rv-stage").when(cur.is_none(), |d| d.opacity(0.5)).child("Stage file").on_click(cx.listener(|w, _, _, cx| w.review_file_act("stage", cx))))
                .child(primary(t).id("rv-commit").when(list.is_empty(), |d| d.opacity(0.5)).child("Commit all…").on_click(cx.listener(|w, _, window, cx| w.open_overlay("commit", window, cx)))))
            .when_some(wt, |d, sid| { let (s1, s2) = (sid.clone(), sid.clone()); let merged = self.sess(&sid).and_then(|s| s.wt.as_ref().map(|w| w.merged)).unwrap_or(false);
                d.child(ghost(t).id("rv-discard").text_color(t.red).child("Discard").on_click(cx.listener(move |w, _, _, cx| { w.center = Center::Editor; w.review = None; w.wt_discard(&s1, cx); })))
                 .child(primary(t).id("rv-merge").when(merged, |d| d.opacity(0.5)).child(if merged { "Merged" } else { "Merge" }).on_click(cx.listener(move |w, _, _, cx| { w.wt_merge(&s2, cx); w.review_nonce += 1; cx.notify(); }))) });
        let body: AnyElement = if list.is_empty() {
            div().flex_1().flex().items_center().justify_center().child(div().flex().flex_col().items_center().text_color(t.fa).child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).mb(px(6.)).child("No changes")).child("The working tree matches HEAD.")).into_any_element()
        } else {
            let files = div().id("rv-files").w(px(260.)).flex_none().border_r_1().border_color(t.bd).overflow_y_scroll().py(px(6.)).children(list.iter().map(|(f, a, dl)| { let on = cur.as_deref() == Some(f.as_str()); let f2 = f.clone(); let name = f.rsplit('/').next().unwrap_or(f).to_string();
                div().id(SharedString::from(format!("rvf-{f}"))).h(px(30.)).flex().items_center().gap(px(8.)).px(px(12.)).text_size(px(13.)).when(on, |d| d.bg(t.sel)).when(!on, |d| d.hover(|s| s.bg(t.hover)))
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(name)).child(div().text_size(px(12.)).text_color(t.green).child(format!("+{a}"))).child(div().text_size(px(12.)).text_color(t.red).child(format!("−{dl}")))
                    .on_click(cx.listener(move |w, _, _, cx| { if let Some(u) = w.review_ui.as_mut() { u.cur = Some(f2.clone()); let st = u.state.clone(); let p = f2.clone(); st.update(cx, |s, cx| { s.set_all_files_collapsed(true, cx); s.set_file_collapsed(&p, false, cx); }); } cx.notify(); })) }));
            div().flex_1().min_h_0().flex().child(files).child(div().flex_1().min_w_0().child(Diff::new(&state).size_full())).into_any_element()
        };
        island(t).flex_1().child(head).child(body).into_any_element()
    }
    fn review_file_act(&mut self, what: &str, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let Some(cur) = self.review_ui.as_ref().and_then(|u| u.cur.clone()) else { return };
        let name = cur.rsplit('/').next().unwrap_or("").to_string();
        let r = if what == "reject" {
            let tracked = !git_out(&root, &["ls-files", &cur]).trim().is_empty();
            if tracked { crate::core::fsx::git(&root, &["restore", "--source=HEAD", "--staged", "--worktree", "--", &cur]).map(|_| ()) } else { std::fs::remove_file(format!("{root}/{cur}")).map_err(|e| e.to_string()) }
        } else { crate::core::fsx::git(&root, &["add", "--", &cur]).map(|_| ()) };
        match r { Ok(()) => { self.refresh_git(); self.reload_clean(cx); self.review_nonce += 1; self.flash(&format!("{} {name}", if what == "reject" { "Reverted" } else { "Staged" }), cx); } Err(e) => self.flash(&e, cx) }
    }
}
