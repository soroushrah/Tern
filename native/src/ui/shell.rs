//! The window: title bar with project tabs, the left menu, tree / editor / Claude / terminal panels, the status bar.
//! Mirrors App.tsx + TitleBar.tsx + styles.css (.titlebar, .ptab, .searchpill, .body, .rail, .island, .status).
use crate::core::store::{self, Project, Saved};
use crate::theme::{Theme, SANS};
use crate::ui::kit::*;
use gpui_kit::prelude::*;
use gpui_kit::{div, px, rgb, AnyElement, App, Context, FontWeight, Hsla, MouseButton, SharedString, Window};

pub fn hex(s: &str) -> Hsla { rgb(u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0x7aa2ff)).into() }

#[derive(Clone, Copy, PartialEq)]
pub enum Center { Editor, Review }

pub struct Workspace {
    pub saved: Saved,
    pub show_claude: bool,
    pub show_term: bool,
    pub center: Center,
    pub toast: Option<SharedString>,
}

impl Workspace {
    pub fn new(open: Option<String>, _cx: &mut Context<Self>) -> Self {
        let mut saved = store::load();
        if let Some(root) = open { add_project(&mut saved, &root); }
        Workspace { saved, show_claude: false, show_term: false, center: Center::Editor, toast: None }
    }
    pub fn theme(&self) -> Theme { if self.saved.settings.theme == "light" { Theme::light() } else { Theme::dark() } }
    pub fn project(&self) -> Option<&Project> { let id = self.saved.active_id.as_ref()?; self.saved.projects.iter().find(|p| &p.id == id) }
    fn persist(&self) { store::save(&self.saved); }

    fn title_bar(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let active = self.saved.active_id.clone();
        let tabs = self.saved.projects.iter().map(|p| {
            let on = Some(&p.id) == active.as_ref(); let id = p.id.clone(); let close = p.id.clone();
            div().id(SharedString::from(format!("ptab-{}", p.id))).h(px(32.)).px(px(12.)).rounded(px(10.)).flex().items_center().gap(px(8.))
                .text_size(px(14.)).font_weight(FontWeight::MEDIUM).border_1()
                .when(on, |d| d.bg(t.island2).border_color(t.bd2).text_color(t.tx)).when(!on, |d| d.border_color(gpui_kit::transparent_black()).text_color(t.mu).hover(|s| s.bg(t.hover)))
                .child(div().size(px(8.)).rounded(px(4.)).bg(hex(&p.color)))
                .child(p.name.clone())
                .when(on, |d| d.child(div().id(SharedString::from(format!("pclose-{close}"))).opacity(0.5).rounded(px(5.)).hover(|s| s.opacity(1.).bg(t.bd2))
                    .child(icon("x", 12., t.mu)).on_click(cx.listener(move |w, _, _, cx| { w.close_project(&close); cx.notify(); }))))
                .on_click(cx.listener(move |w, _, _, cx| { w.saved.active_id = Some(id.clone()); w.persist(); cx.notify(); }))
        });
        div().h(px(48.)).flex_none().flex().items_center().gap(px(14.)).pl(px(86.)).pr(px(14.))
            .child(div().flex().gap(px(4.)).items_center().children(tabs)
                .child(iconbtn(t).id("open-folder").hover(|s| s.bg(t.hover)).child(icon("plus", 16., t.mu)).on_click(cx.listener(|w, _, _, cx| w.pick_folder(cx)))))
            .child(div().flex_1().h_full())
            .child(iconbtn(t).id("run").hover(|s| s.bg(t.hover)).child(icon("play", 15., t.green)))
            .child(div().id("search-pill").h(px(32.)).w(px(280.)).rounded(px(10.)).bg(t.island).border_1().border_color(t.bd).text_color(t.mu)
                .flex().items_center().gap(px(8.)).pl(px(12.)).pr(px(8.)).text_size(px(14.))
                .child(icon("search", 15., t.mu)).child(div().flex_1().child("Search everywhere")).child(kbd(t, "⇧⇧")))
            .into_any_element()
    }

    fn rail(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let btn = |id: &'static str, on: bool| div().id(id).size(px(36.)).rounded(px(10.)).flex().items_center().justify_center().when(on, |d| d.bg(t.island2));
        let tree_on = self.saved.show_tree; let rev_on = self.center == Center::Review;
        div().w(px(44.)).flex_none().flex().flex_col().gap(px(4.)).items_center().pt(px(6.))
            .child(btn("rail-project", tree_on).child(icon("folder", 18., if tree_on { t.blue } else { t.mu })).on_click(cx.listener(|w, _, _, cx| { w.saved.show_tree = !w.saved.show_tree; w.persist(); cx.notify(); })))
            .child(btn("rail-review", rev_on).child(icon("diff", 18., if rev_on { t.blue } else { t.mu })).on_click(cx.listener(|w, _, _, cx| { w.center = if w.center == Center::Review { Center::Editor } else { Center::Review }; cx.notify(); })))
            .child(btn("rail-claude", self.show_claude).child(claude_mark(20., (!self.show_claude).then_some(t.mu))).on_click(cx.listener(|w, _, _, cx| { w.show_claude = !w.show_claude; cx.notify(); })))
            .child(btn("rail-term", self.show_term).child(icon("term", 18., if self.show_term { t.blue } else { t.mu })).on_click(cx.listener(|w, _, _, cx| { w.show_term = !w.show_term; cx.notify(); })))
            .into_any_element()
    }

    fn status(&self, t: &Theme) -> AnyElement {
        let p = self.project();
        div().h(px(30.)).flex_none().flex().items_center().gap(px(18.)).px(px(16.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(t.mu)
            .when_some(p.and_then(|p| p.branch.clone()), |d, b| d.child(div().flex().items_center().gap(px(6.)).child(icon("branch", 13., t.mu)).child(b)))
            .when_some(p, |d, p| d.child(if p.git.is_empty() { "clean".to_string() } else { format!("{} changed", p.git.len()) }))
            .child(div().flex_1())
            .when_some(self.toast.clone(), |d, x| d.child(div().text_color(t.green).child(x)))
            .into_any_element()
    }

    fn welcome(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        div().flex_1().flex().items_center().justify_center().child(
            div().flex().flex_col().items_center().text_color(t.mu)
                .child(claude_mark(84., None))
                .child(div().text_size(px(44.)).font_weight(FontWeight::BOLD).text_color(t.tx).child("Tern"))
                .child(div().my(px(14.)).child("A light IDE with JetBrains keys and Claude Code built in."))
                .child(primary(t).id("open-folder-big").h(px(40.)).px(px(22.)).text_size(px(14.)).rounded(px(12.)).child("Open a folder").on_click(cx.listener(|w, _, _, cx| w.pick_folder(cx)))))
            .into_any_element()
    }

    fn pick_folder(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Open".into()) });
        cx.spawn(async move |w, cx| {
            if let Ok(Ok(Some(paths))) = rx.await { if let Some(p) = paths.first() { let root = p.to_string_lossy().to_string(); let _ = w.update(cx, |w, cx| { add_project(&mut w.saved, &root); w.persist(); cx.notify(); }); } }
        }).detach();
    }
    fn close_project(&mut self, id: &str) {
        self.saved.projects.retain(|p| p.id != id);
        self.saved.active_id = self.saved.projects.last().map(|p| p.id.clone());
        self.persist();
    }
}

pub fn add_project(s: &mut Saved, root: &str) {
    let root = root.trim_end_matches('/').to_string();
    if let Some(p) = s.projects.iter().find(|p| p.root == root) { s.active_id = Some(p.id.clone()); return }
    let id = store::uid();
    let name = std::path::Path::new(&root).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or(root.clone());
    let color = store::COLORS[s.projects.len() % store::COLORS.len()].to_string();
    s.projects.push(Project { id: id.clone(), name, root, color, tabs: vec![], active: None, expanded: Default::default(), sessions: vec![], active_session: None, terms: vec![], active_term: None, split: "1".into(), panes: vec![], last_active: 0, git: Default::default(), branch: None, touched: vec![] });
    s.active_id = Some(id);
}

impl Render for Workspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let body: AnyElement = match self.project() {
            None => self.welcome(&t, cx),
            Some(p) => {
                let p = p.clone();
                div().flex_1().flex().gap(px(8.)).px(px(8.)).min_h_0()
                    .child(self.rail(&t, cx))
                    .when(self.saved.show_tree && self.center != Center::Review, |d| d.child(island(&t).w(px(self.saved.layout.tree)).flex_none()
                        .child(div().h(px(44.)).flex_none().flex().items_center().gap(px(8.)).px(px(14.)).border_b_1().border_color(t.bd).font_weight(FontWeight::SEMIBOLD).child(p.name.clone()))))
                    .child(div().flex_1().flex().flex_col().gap(px(8.)).min_w_0()
                        .child(island(&t).flex_1().child(div().flex_1().flex().items_center().justify_center().text_color(t.fa)
                            .child(div().flex().flex_col().items_center().child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).mb(px(8.)).child("No file open")).child("Press ⇧ ⇧ to search, or pick a file in the tree")))))
                    .when(self.show_claude, |d| d.child(island(&t).w(px(self.saved.layout.claude)).flex_none()))
                    .into_any_element()
            }
        };
        div().size_full().flex().flex_col().bg(t.bg).text_color(t.tx).font_family(SANS).text_size(px(14.))
            .child(self.title_bar(&t, cx))
            .child(body)
            .child(self.status(&t))
    }
}

#[allow(dead_code)] fn _unused(_: MouseButton, _: &App) {}
