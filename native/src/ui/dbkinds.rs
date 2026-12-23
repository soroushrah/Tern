//! (0.14.0) What the Database view adds for the new types and for time: a record's JSON (Studio 3T's JSON view, an
//! editor for a document, a Redis value, a vector's metadata), adding and deleting records of databases without SQL,
//! a vector database's similarity search (with scores), a time range (Last hour / 24 h / 7 days / custom) for a table
//! with a time column, and the line chart of any result with a time column (Grafana, InfluxDB's Data Explorer).
#[allow(unused_imports)] use crate::ui::parts::{OVER, VIEW};
use crate::core::db::chart::{self, Range};
use crate::core::db::config::{Engine, Group};
use crate::core::db::driver::{Change, Rows, Search};
use crate::core::db::ops::DbOp;
use crate::theme::{Theme, MONO};
use crate::ui::db::TabKind;
use crate::ui::kit::*;
use crate::ui::shell::Workspace;
use gpui_component::input::{Editor, EditorState, Input, InputState};
use gpui_component::Sizable;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, FontWeight, SharedString, Window};
use serde_json::{json, Value};

/// The record being written as JSON (a new one, or row `row` of `tab`).
/// (review 0.14.0) The record's key and its document as they were when the card opened: what is saved goes to that
/// record whatever the grid shows meanwhile.
pub struct RecEdit { pub tab: String, pub row: Option<usize>, pub key: Option<String>, pub old: Option<String>, pub editor: Entity<EditorState>, pub err: Option<String> }

/// A tab's time and chart settings.
#[derive(Clone, Default)]
pub struct TimeView { pub range: Range, pub chart_off: bool, pub series: usize, pub custom: Option<(Entity<InputState>, Entity<InputState>)>,
    /// (review 0.14.0) the chart of the result shown, made once per result (never per frame): (the result's mark, it)
    pub cache: std::rc::Rc<std::cell::RefCell<Option<(u64, Option<std::rc::Rc<chart::Chart>>)>>> }
/// A mark of a result, cheap to take: when it changes, its chart is made again.
fn mark(r: &Rows) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (r.ms, r.rows.len(), r.cols.len(), r.affected).hash(&mut h);
    for c in &r.cols { c.name.hash(&mut h); }
    if let Some(f) = r.rows.first() { f.hash(&mut h); } if let Some(l) = r.rows.last() { l.hash(&mut h); }
    h.finish()
}

fn now_ms() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0) }

impl Workspace {
    /// The chart of a tab's result (kept: made again only when the result changes).
    pub fn db_tab_chart(&self, tab: &str) -> Option<std::rc::Rc<chart::Chart>> {
        let x = self.db.tabs.iter().find(|x| x.id == tab)?;
        let r = x.rows.as_ref()?.as_ref().ok()?;
        let m = mark(r);
        if let Some((k, c)) = x.time.cache.borrow().as_ref() { if *k == m { return c.clone() } }
        let c = chart::chart(r).map(std::rc::Rc::new);
        *x.time.cache.borrow_mut() = Some((m, c.clone()));
        c
    }
    fn db_tab_engine(&self, tab: &str) -> Option<Engine> { let t = self.db.tabs.iter().find(|t| t.id == tab)?; self.db_conn(&t.conn).map(|c| c.engine) }
    /// The time column of a table tab, from its structure (type or name), quoted for its database.
    pub fn db_time_col(&self, tab: &str) -> Option<String> {
        let t = self.db.tabs.iter().find(|t| t.id == tab)?;
        let e = self.db_tab_engine(tab)?;
        if e == Engine::Influxdb { return Some("time".into()) }
        if !e.sql() { return None }
        let d = t.describe.as_ref()?;
        let c = d.columns.iter().find(|c| { let ty = c.ty.to_lowercase(); ty.contains("timestamp") || ty.contains("datetime") || ty == "date" || ty.starts_with("timestamptz") || ty.contains("time with") })?;
        Some(crate::core::db::driver::quote(e, &c.name))
    }
    /// The range as a condition for the tab's table (its own database's words); None: all of it.
    pub fn db_range_filter(&self, tab: &str) -> Option<String> {
        let t = self.db.tabs.iter().find(|t| t.id == tab)?;
        let e = self.db_tab_engine(tab)?;
        let col = self.db_time_col(tab)?;
        match t.time.range {
            Range::All => None,
            Range::Last(s) => Some(chart::sql_since(e, &col, s)),
            Range::Between(a, b) => Some(chart::sql_between(e, &col, &chart::iso(a), &chart::iso(b))),
        }
    }
    pub fn db_set_range(&mut self, tab: &str, r: Range, cx: &mut Context<Self>) {
        let table = { let Some(t) = self.db.tabs.iter_mut().find(|t| t.id == tab) else { return }; t.time.range = r; t.offset = 0; matches!(t.kind, TabKind::Table { .. }) };
        if table && self.db_time_col(tab).is_some() { self.db_reload_pub(tab, cx); }
        self.redraw(VIEW, cx);
    }

    /// The bar under a table's toolbar: the range, the JSON view, Add, and a vector database's similarity search.
    pub fn db_kind_bar(&mut self, t: &Theme, tab: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let x = self.db.tabs.iter().find(|x| x.id == tab)?;
        let table = matches!(x.kind, TabKind::Table { .. });
        let e = self.db_conn(&x.conn).map(|c| c.engine)?;
        let has_docs = x.rows.as_ref().and_then(|r| r.as_ref().ok()).is_some_and(|r| !r.docs.is_empty());
        let time_col = table && self.db_time_col(tab).is_some();
        let console_time = !table && self.db_tab_chart(tab).is_some();
        let vector = e.group() == Group::Vector && table;
        let records = !e.sql() && table && e != Engine::Influxdb || e == Engine::Influxdb && table;
        if !(has_docs || time_col || console_time || vector || records) { return None }
        if vector && x.search.is_none() { let s = cx.new(|cx| InputState::new(window, cx).placeholder("Find similar: a text, a record's id, or [0.1, 0.2, …]")); let tb = tab.to_string(); let sub = cx.subscribe(&s, move |w: &mut Workspace, _, ev: &gpui_component::input::InputEvent, cx| if let gpui_component::input::InputEvent::PressEnter { .. } = ev { w.db_search(&tb, cx); }); if let Some(x) = self.db.tabs.iter_mut().find(|x| x.id == tab) { x.search = Some(s); x.search_sub = Some(sub); } }
        let x = self.db.tabs.iter().find(|x| x.id == tab)?;
        let (json, range, search, searched, custom) = (x.json, x.time.range, x.search.clone(), x.searched, x.time.custom.clone());
        let chip = |id: String, label: String, on: bool| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().h(px(24.)).px(px(9.)).flex().items_center().rounded(px(6.)).text_size(px(12.)).when(on, |d| d.bg(t.island).text_color(t.tx).shadow_sm()).when(!on, |d| d.text_color(t.mu).hover(|s| s.bg(t.hover))).child(label);
        let btn = |id: &str, label: &str| div().id(SharedString::from(id.to_string())).relative().child(probe(id.to_string())).cursor_pointer().h(px(26.)).px(px(10.)).flex().items_center().rounded(px(7.)).bg(t.chip).text_size(px(12.5)).text_color(t.tx).hover(|s| s.bg(t.hover)).child(label.to_string());
        let mut bar = div().flex_none().flex().flex_wrap().items_center().gap(px(8.)).px(px(10.)).py(px(6.)).border_b_1().border_color(t.bd);
        if vector {
            let (t1, t2) = (tab.to_string(), tab.to_string());
            bar = bar.child(div().flex_1().min_w(px(220.)).when_some(search, |d, s| d.child(Input::new(&s).small())))
                .child(btn("db-search", "Search").on_click(cx.listener(move |w, _, _, cx| w.db_search(&t1, cx))))
                .when(searched, |d| d.child(btn("db-search-clear", "Show all").on_click(cx.listener(move |w, _, _, cx| { if let Some(x) = w.db.tabs.iter_mut().find(|x| x.id == t2) { x.searched = false; } w.db_reload_pub(&t2, cx); }))));
        }
        if time_col || console_time {
            let mut seg = div().flex().flex_none().p(px(2.)).rounded(px(8.)).bg(t.island2);
            for (i, r) in [Range::Last(3600), Range::Last(86400), Range::Last(604800), Range::All].into_iter().enumerate() {
                let tb = tab.to_string(); let label = match r { Range::Last(3600) => "1 h", Range::Last(86400) => "24 h", Range::Last(604800) => "7 days", _ => "All" };
                seg = seg.child(chip(format!("db-range-{i}"), label.into(), range == r).on_click(cx.listener(move |w, _, _, cx| { if let Some(x) = w.db.tabs.iter_mut().find(|x| x.id == tb) { x.time.custom = None; } w.db_set_range(&tb, r, cx); })));
            }
            let tb = tab.to_string(); let is_custom = matches!(range, Range::Between(..)) || custom.is_some();
            seg = seg.child(chip("db-range-custom".into(), "Custom…".into(), is_custom).on_click(cx.listener(move |w, _, window, cx| {
                let (a, b) = match w.db.tabs.iter().find(|x| x.id == tb).map(|x| x.time.range) { Some(Range::Between(a, b)) => (chart::iso(a), chart::iso(b)), _ => (chart::iso(now_ms() - 86_400_000), chart::iso(now_ms())) };
                let f = cx.new(|cx| { let mut s = InputState::new(window, cx).placeholder("From, e.g. 2026-12-01 00:00"); s.set_value(a, window, cx); s });
                let to = cx.new(|cx| { let mut s = InputState::new(window, cx).placeholder("To"); s.set_value(b, window, cx); s });
                if let Some(x) = w.db.tabs.iter_mut().find(|x| x.id == tb) { x.time.custom = Some((f, to)); } w.redraw(VIEW, cx); })));
            bar = bar.child(div().text_size(px(12.)).text_color(t.fa).child(if table { "Time" } else { "Chart" })).child(seg);
            if let Some((f, to)) = custom { let tb = tab.to_string();
                bar = bar.child(div().w(px(160.)).child(Input::new(&f).small())).child(div().text_color(t.fa).child("–")).child(div().w(px(160.)).child(Input::new(&to).small()))
                    .child(btn("db-range-apply", "Apply").on_click(cx.listener(move |w, _, _, cx| { let Some((a, b)) = w.db.tabs.iter().find(|x| x.id == tb).and_then(|x| x.time.custom.clone()) else { return };
                        let (a, b) = (a.read(cx).value().to_string(), b.read(cx).value().to_string());
                        match (chart::parse_time(&a), chart::parse_time(&b)) { (Some(a), Some(b)) if a <= b => w.db_set_range(&tb, Range::Between(a, b), cx), _ => w.flash("A time as 2026-12-18 10:00 (UTC), the first before the second", cx) } })));
            }
        }
        if has_docs || records {
            bar = bar.child(div().flex_1());
            if has_docs { let tb = tab.to_string(); bar = bar.child(div().flex().flex_none().p(px(2.)).rounded(px(8.)).bg(t.island2)
                .child(chip("db-view-table".into(), "Table".into(), !json).on_click({ let tb = tb.clone(); cx.listener(move |w, _, _, cx| { if let Some(x) = w.db.tabs.iter_mut().find(|x| x.id == tb) { x.json = false; } w.redraw(VIEW, cx); }) }))
                .child(chip("db-view-json".into(), "JSON".into(), json).on_click(cx.listener(move |w, _, _, cx| { if let Some(x) = w.db.tabs.iter_mut().find(|x| x.id == tb) { x.json = true; } w.redraw(VIEW, cx); })))); }
            if records { let tb = tab.to_string(); bar = bar.child(btn("db-rec-add", if e == Engine::Influxdb { "+ Point" } else { "+ Add" }).on_click(cx.listener(move |w, _, window, cx| w.db_rec_open(&tb, None, window, cx)))); }
        }
        Some(bar.into_any_element())
    }

    /// The result of a tab: its chart above its grid (a time column), or its records as JSON.
    pub fn db_result_view(&mut self, t: &Theme, tab: &str, editable: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(x) = self.db.tabs.iter().find(|x| x.id == tab) else { return div().into_any_element() };
        // (review 0.14.0) nothing copied whole per frame: the first 100 documents for the JSON view, the chart kept
        if x.json { if let Some(r) = x.rows.as_ref().and_then(|r| r.as_ref().ok()).filter(|r| !r.docs.is_empty()) { let (docs, n) = (r.docs.iter().take(100).cloned().collect::<Vec<_>>(), r.docs.len()); return self.db_json_list(t, tab, docs, n, editable, cx) } }
        let chart_el = self.db_chart(t, tab, cx);
        let grid = self.db_grid_pub(t, tab, editable, window, cx);
        let Some(chart_el) = chart_el else { return grid };
        div().flex_1().min_h_0().flex().flex_col().child(chart_el).child(grid).into_any_element()
    }

    /// The chart of a result with a time column (downsampled to the width it has; a result's own range for a console).
    fn db_chart(&self, t: &Theme, tab: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let x = self.db.tabs.iter().find(|x| x.id == tab)?;
        let c = self.db_tab_chart(tab)?;
        let r = x.rows.as_ref()?.as_ref().ok()?;
        let tv = x.time.clone();
        let table = matches!(x.kind, TabKind::Table { .. });
        let hide = { let tb = tab.to_string(); div().id("db-chart-toggle").relative().child(probe("db-chart-toggle")).cursor_pointer().px(px(8.)).h(px(22.)).flex().items_center().rounded(px(6.)).text_size(px(12.)).text_color(t.mu).hover(|s| s.bg(t.hover)).child(if tv.chart_off { "Show chart" } else { "Hide chart" })
            .on_click(cx.listener(move |w, _, _, cx| { if let Some(x) = w.db.tabs.iter_mut().find(|x| x.id == tb) { x.time.chart_off = !x.time.chart_off; } w.redraw(VIEW, cx); })) };
        if tv.chart_off { return Some(div().flex_none().flex().justify_end().px(px(10.)).py(px(2.)).border_b_1().border_color(t.bd).child(hide).into_any_element()) }
        // a console's range picks among its own points (counted back from the newest); a table's was asked of the database
        let newest = c.points.last().map(|p| p.0).unwrap_or(0);
        let pts = if table { c.points.clone() } else { chart::within(&c.points, tv.range, newest) };
        let si = tv.series.min(c.series.len().saturating_sub(1));
        let col = c.series[si];
        let pts = chart::downsample(&pts, 400);
        let data: Vec<(i64, f64)> = pts.iter().filter_map(|(tm, v)| v.get(si).cloned().flatten().map(|y| (*tm, y))).collect();
        if data.len() < 2 { return None }
        let span = data.last().unwrap().0 - data[0].0;
        let label = move |ms: i64| { let s = chart::iso(ms); if span < 86_400_000 { s[11..16].to_string() } else if span < 365 * 86_400_000 { s[5..16].to_string() } else { s[..10].to_string() } };
        let series_names: Vec<(usize, String)> = c.series.iter().enumerate().map(|(i, &k)| (i, r.cols[k].name.clone())).collect();
        // a few series: chips; more (a list that grows with the result): a dropdown (review 0.14.0)
        let mut pick = div().flex().flex_wrap().gap(px(4.)).min_w_0();
        if series_names.len() > 4 { let tb = tab.to_string();
            pick = pick.child(div().max_w(px(220.)).child(self.dropdown(t, "db-series", &si.to_string(), series_names.iter().map(|(i, n)| crate::ui::dropdown::item(i.to_string(), n.clone())).collect(), "Series", cx, move |w, v, cx| { if let Some(x) = w.db.tabs.iter_mut().find(|x| x.id == tb) { x.time.series = v.parse().unwrap_or(0); } w.redraw(VIEW, cx); })));
        } else if series_names.len() > 1 { for (i, n) in series_names { let tb = tab.to_string(); let on = i == si;
            pick = pick.child(div().id(SharedString::from(format!("db-series-{i}"))).relative().child(probe(format!("db-series-{i}"))).cursor_pointer().h(px(22.)).max_w(px(160.)).px(px(8.)).flex().items_center().rounded(px(6.)).text_size(px(12.)).when(on, |d| d.bg(t.blue.opacity(0.18)).text_color(t.tx)).when(!on, |d| d.text_color(t.mu).hover(|s| s.bg(t.hover))).child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(n))
                .on_click(cx.listener(move |w, _, _, cx| { if let Some(x) = w.db.tabs.iter_mut().find(|x| x.id == tb) { x.time.series = i; } w.redraw(VIEW, cx); }))); } }
        let n = data.len();
        let chart_el = gpui_component::chart::LineChart::new(data).id(SharedString::from(format!("db-chart-{tab}"))).x(move |p: &(i64, f64)| SharedString::from(label(p.0))).y(|p: &(i64, f64)| p.1).stroke(t.blue).linear().x_tick_count(6)
            .tooltip_title(|p: &(i64, f64)| SharedString::from(format!("{} UTC", chart::iso(p.0))));
        Some(div().flex_none().h(px(220.)).flex().flex_col().gap(px(4.)).px(px(10.)).pt(px(6.)).pb(px(4.)).border_b_1().border_color(t.bd)
            .child(div().relative().child(probe("db-chart")).flex().items_center().gap(px(8.)).min_w_0().text_size(px(12.)).text_color(t.mu)
                .child(div().flex_shrink(1.).min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(r.cols[col].name.clone())).child(format!("over {} · {} point{}{}", r.cols[c.time_col].name, n, if n == 1 { "" } else { "s" }, if c.points.len() > 400 { " (averaged)" } else { "" }))
                .child(pick).child(div().flex_1()).child(div().flex_none().child(hide)))
            .child(div().flex_1().min_h_0().child(chart_el))
            .into_any_element())
    }

    /// Studio 3T's JSON view: each record whole, selectable; a tap edits it.
    /// Studio 3T's JSON view: each record whole, with Edit, Copy and Delete on it (taps; a double-click edits too). At most
    /// the first 100 of the page are drawn (said), the table view has them all.
    fn db_json_list(&self, t: &Theme, tab: &str, docs: Vec<String>, total: usize, editable: bool, cx: &mut Context<Self>) -> AnyElement {
        let mut list = div().id(SharedString::from(format!("db-json-{tab}"))).flex_1().min_h_0().overflow_y_scroll().p(px(10.)).flex().flex_col().gap(px(8.));
        let small = |id: String, label: &str| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().h(px(22.)).px(px(8.)).flex().items_center().rounded(px(6.)).bg(t.chip).text_size(px(12.)).text_color(t.mu).hover(|s| s.bg(t.hover).text_color(t.tx)).child(label.to_string());
        for (i, d) in docs.into_iter().enumerate() { let (t1, t2, t3) = (tab.to_string(), tab.to_string(), tab.to_string()); let copy = d.clone();
            list = list.child(div().id(SharedString::from(format!("db-doc-{i}"))).relative().child(probe(format!("db-doc-{i}"))).p(px(10.)).rounded(px(8.)).bg(t.island2).border_1().border_color(t.bd).font_family(MONO).text_size(px(12.5)).whitespace_normal().flex().flex_col().gap(px(6.))
                .when(editable, |d| d.hover(|s| s.border_color(t.bd2)).on_click(cx.listener(move |w, e: &gpui_kit::ClickEvent, window, cx| { if e.click_count() >= 2 { w.db_rec_open(&t1, Some(i), window, cx); } })))
                .child(div().flex().gap(px(6.)).justify_end()
                    .when(editable, |d| d.child(small(format!("db-doc-edit-{i}"), "Edit").on_click(cx.listener(move |w, _, window, cx| { cx.stop_propagation(); w.db_rec_open(&t2, Some(i), window, cx); }))))
                    .child(small(format!("db-doc-copy-{i}"), "Copy").on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(copy.clone())); w.flash("Copied", cx); })))
                    .when(editable, |d| d.child(small(format!("db-doc-del-{i}"), "Delete").on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); w.db_ask_delete(&t3, i, cx); })))))
                .child(d)); }
        if total > 100 { list = list.child(div().text_size(px(12.)).text_color(t.fa).child(format!("The first 100 of {total} records here; Table shows them all."))); }
        list.into_any_element()
    }

    /// The JSON editor for a record: a new one (a template of the database's shape) or row `row`.
    pub fn db_rec_open(&mut self, tab: &str, row: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.db.menu = None;
        let Some(e) = self.db_tab_engine(tab) else { return };
        let rows = self.db.tabs.iter().find(|x| x.id == tab).and_then(|x| x.rows.as_ref()).and_then(|x| x.as_ref().ok());
        let doc = row.and_then(|r| rows.and_then(|x| x.docs.get(r).cloned()));
        let key = row.and_then(|r| rows.and_then(|x| x.key_col.and_then(|k| x.rows.get(r).and_then(|w| w.get(k).cloned().flatten()))));
        if row.is_some() && key.is_none() { self.flash("This record has no key to change it by", cx); return }
        let old = doc.clone();
        let text = match (doc, e) {
            (Some(d), _) => d,
            (None, Engine::Redis | Engine::Valkey) => "{\n  \"key\": \"\",\n  \"type\": \"string\",\n  \"value\": \"\",\n  \"ttl\": -1\n}".into(),
            (None, Engine::Mongodb) => "{\n  \n}".into(),
            (None, Engine::Influxdb) => format!("{{\n  \"tags\": {{}},\n  \"fields\": {{ \"value\": 0 }},\n  \"time\": \"{}Z\"\n}}", chart::iso(now_ms()).replace(' ', "T")),
            (None, _) => "{\n  \"id\": \"\",\n  \"vector\": [],\n  \"metadata\": {}\n}".into(),
        };
        let ed = cx.new(|cx| EditorState::new(window, cx).language("json").default_value(text));
        ed.update(cx, |s, cx| s.focus(window, cx));
        self.db.rec = Some(RecEdit { tab: tab.into(), row, key, old, editor: ed, err: None });
        self.redraw(VIEW, cx);
    }
    /// Save the JSON editor's record (held for Commit when the connection is manual, as every change).
    pub fn db_rec_save(&mut self, cx: &mut Context<Self>) {
        let Some(r) = self.db.rec.as_ref() else { return };
        let (tab, key, old_doc) = (r.tab.clone(), r.key.clone(), r.old.clone());
        let text = r.editor.read(cx).value().to_string();
        let v: Value = match serde_json::from_str(&text) { Ok(v) => v, Err(e) => { if let Some(r) = self.db.rec.as_mut() { r.err = Some(format!("Not JSON: {e}")); } self.redraw(VIEW, cx); return } };
        let Some(e) = self.db_tab_engine(&tab) else { return };
        let Some(x) = self.db.tabs.iter().find(|x| x.id == tab) else { return };
        let TabKind::Table { db, table } = &x.kind else { return };
        let mut values = serde_json::Map::new();
        match (e, &key) {
            (Engine::Mongodb, _) => { values.insert(String::new(), v); }
            (Engine::Redis | Engine::Valkey, None) | (Engine::Influxdb, _) => { if let Value::Object(m) = v { values = m; } }
            (Engine::Redis | Engine::Valkey, Some(_)) => { values.insert("value".into(), v.get("value").cloned().unwrap_or(v)); }
            (_, None) => { if let Value::Object(m) = v { values = m; } }
            (_, Some(_)) => {
                // a vector record: its metadata (properties) as edited; a field taken out is removed
                let old: Option<Value> = old_doc.as_deref().and_then(|d| serde_json::from_str(d).ok());
                let pick = |o: &Value| o.get("metadata").or_else(|| o.get("properties")).or_else(|| o.get("payload")).cloned().unwrap_or(json!({}));
                if let Value::Object(m) = pick(&v) { values = m; }
                if let Some(Value::Object(o)) = old.as_ref().map(pick) { for k in o.keys() { if !values.contains_key(k) { values.insert(k.clone(), Value::Null); } } }
            }
        }
        let ch = Change { op: "save".into(), key, values };
        let (db, table, conn) = (db.clone(), table.clone(), x.conn.clone());
        self.db.rec = None;
        self.db_req_pub(format!("rec\u{1}{tab}"), &conn, DbOp::Change { db, table, change: ch });
        self.redraw(VIEW, cx);
    }
    /// Ask before deleting row `row`'s record: the question names its key, and the key (not the row) is what is deleted.
    pub fn db_ask_delete(&mut self, tab: &str, row: usize, cx: &mut Context<Self>) {
        self.db.menu = None;
        let Some(key) = self.db.tabs.iter().find(|x| x.id == tab).and_then(|x| x.rows.as_ref()).and_then(|r| r.as_ref().ok()).and_then(|r| r.key_col.and_then(|k| r.rows.get(row).and_then(|w| w.get(k).cloned().flatten()))) else { self.flash("This record has no key to delete it by", cx); return };
        self.db.confirm = Some(crate::ui::db::Confirm { title: "Delete this record?".into(), body: format!("{} is deleted from the database (on a manual-commit connection it waits for Commit).", key.chars().take(120).collect::<String>()), tab: tab.into(), sql: String::new(), danger: true, act: crate::ui::db::Act::DeleteRec(key) });
        self.redraw(VIEW, cx);
    }
    /// Delete a record by its key (after the question).
    pub fn db_rec_delete(&mut self, tab: &str, key: &str, cx: &mut Context<Self>) {
        let Some(x) = self.db.tabs.iter().find(|x| x.id == tab) else { return };
        let TabKind::Table { db, table } = &x.kind else { return };
        let ch = Change { op: "delete".into(), key: Some(key.to_string()), values: Default::default() };
        let (db, table, conn) = (db.clone(), table.clone(), x.conn.clone());
        self.db_req_pub(format!("rec\u{1}{tab}"), &conn, DbOp::Change { db, table, change: ch });
        self.redraw(VIEW, cx);
    }
    /// The edited cells of a table of a database without SQL, as changes of their records.
    pub fn db_submit_records(&mut self, tab: &str, cx: &mut Context<Self>) {
        let Some(x) = self.db.tabs.iter().find(|x| x.id == tab) else { return };
        let TabKind::Table { db, table } = &x.kind else { return };
        let Some(Ok(rows)) = &x.rows else { return };
        let Some(kc) = rows.key_col else { self.flash("These records have no key: change them in a console", cx); return };
        let e = self.db_conn(&x.conn).map(|c| c.engine).unwrap_or_default();
        let mut by_row: std::collections::BTreeMap<usize, Vec<(usize, Option<String>)>> = Default::default();
        for ((r, c), v) in &x.edits { by_row.entry(*r).or_default().push((*c, v.clone())); }
        let mut changes = vec![];
        for (r, cells) in by_row {
            let Some(key) = rows.rows.get(r).and_then(|w| w.get(kc).cloned().flatten()) else { continue };
            let mut values = serde_json::Map::new();
            for (c, v) in cells {
                let name = rows.cols[c].name.clone();
                // a value as JSON when it reads as JSON (numbers, true, an object), else as text
                let val = match v { None => Value::Null, Some(s) => serde_json::from_str::<Value>(&s).ok().filter(|_| !(e == Engine::Redis || e == Engine::Valkey) || name != "value" || s.trim_start().starts_with(['{', '['])).unwrap_or(Value::String(s)) };
                let name = if c == kc && matches!(e, Engine::Redis | Engine::Valkey) { "key".to_string() } else { name };
                values.insert(name, val);
            }
            changes.push(Change { op: "save".into(), key: Some(key), values });
        }
        let (db, table, conn) = (db.clone(), table.clone(), x.conn.clone());
        let n = changes.len();
        for (i, ch) in changes.into_iter().enumerate() { self.db_req_pub(format!("edit\u{1}{tab}\u{1}{}", if i + 1 == n { "last" } else { "" }), &conn, DbOp::Change { db: db.clone(), table: table.clone(), change: ch }); }
    }
    /// A vector database's similarity search from the tab's box: a vector ([…]), a record's id (as shown in the grid),
    /// or a text (made a vector by the connection's embedding setting, or the database's own model).
    pub fn db_search(&mut self, tab: &str, cx: &mut Context<Self>) {
        let Some(x) = self.db.tabs.iter().find(|x| x.id == tab) else { return };
        let TabKind::Table { db, table } = &x.kind else { return };
        let q = x.search.as_ref().map(|s| s.read(cx).value().trim().to_string()).unwrap_or_default();
        if q.is_empty() { return }
        let filter = x.filter.as_ref().map(|f| f.read(cx).value().to_string()).unwrap_or_default();
        let ids: Vec<String> = x.rows.as_ref().and_then(|r| r.as_ref().ok()).map(|r| r.key_col.map(|k| r.rows.iter().filter_map(|w| w.get(k).cloned().flatten()).collect()).unwrap_or_default()).unwrap_or_default();
        let mut s = Search { filter, limit: 20, ..Default::default() };
        if q.starts_with('[') { match serde_json::from_str::<Vec<f32>>(&q) { Ok(v) => s.vector = Some(v), Err(_) => { self.flash("A vector is a list of numbers: [0.1, 0.2, …]", cx); return } } }
        else if ids.iter().any(|i| *i == q) { s.id = Some(q.clone()); } else { s.text = q.clone(); }
        let (db, table, conn) = (db.clone(), table.clone(), x.conn.clone());
        if let Some(x) = self.db.tabs.iter_mut().find(|x| x.id == tab) { x.loading = true; x.searched = true; x.msg = None; }
        self.db_req_pub(format!("search\u{1}{tab}"), &conn, DbOp::Search { db, table, search: s });
        self.redraw(VIEW, cx);
    }

    /// The JSON editor's card.
    pub fn db_rec_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let r = self.db.rec.as_ref()?;
        let title = if r.row.is_some() { "Edit the record" } else { "Add a record" };
        let ed = r.editor.clone(); let err = r.err.clone();
        Some(div().absolute().occlude().inset_0().bg(t.scrim).flex().items_center().justify_center()
            .on_key_down(cx.listener(|w, e: &gpui_kit::KeyDownEvent, _, cx| { if e.keystroke.key == "escape" { w.db.rec = None; w.redraw(OVER, cx); } }))
            .child(div().w(fit_w(620.)).h(px(460.)).max_h(gpui_kit::relative(0.9)).p(px(16.)).rounded(px(14.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg().flex().flex_col().gap(px(10.))
                .child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).child(title))
                .child(div().flex_1().min_h_0().rounded(px(8.)).border_1().border_color(t.bd).font_family(MONO).text_size(px(13.)).child(Editor::new(&ed).bordered(false).h_full()))
                .when_some(err, |d, e| d.child(div().text_size(px(12.5)).text_color(t.red).child(e)))
                .child(div().flex().justify_end().gap(px(8.))
                    .child(div().id("dbrec-cancel").relative().child(probe("dbrec-cancel")).child(ghost(t).child("Cancel")).on_click(cx.listener(|w, _, _, cx| { w.db.rec = None; w.redraw(OVER, cx); })))
                    .child(div().id("dbrec-save").relative().child(probe("dbrec-save")).child(primary(t).child("Save")).on_click(cx.listener(|w, _, _, cx| w.db_rec_save(cx))))))
            .into_any_element())
    }
}

/// A file a database client opens, and its type (by its name only: nothing is read while a menu is drawn).
pub fn db_file_engine(path: &str) -> Option<Engine> {
    const FILES: [(&str, Engine); 8] = [(".db", Engine::Sqlite), (".sqlite", Engine::Sqlite), (".sqlite3", Engine::Sqlite), (".db3", Engine::Sqlite), (".s3db", Engine::Sqlite), (".sl3", Engine::Sqlite),
        // (0.15.0)
        (".duckdb", Engine::Duckdb), (".ddb", Engine::Duckdb)];
    let l = path.to_lowercase();
    FILES.iter().find(|(e, _)| l.ends_with(e)).map(|x| x.1)
}

impl Workspace {
    /// (0.14.0) A SQLite or (0.15.0) DuckDB file from the tree: the project's connection to it (made the first time,
    /// kept with the project, opening on the machine that has the file), shown in Databases.
    pub fn db_open_file(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let local = crate::core::remote::split(path).map(|x| x.1.to_string()).unwrap_or(path.to_string());
        let engine = db_file_engine(&local).unwrap_or(Engine::Sqlite);
        let existing = self.db_conns().into_iter().find(|c| c.engine == engine && c.file == local).map(|c| c.id);
        let id = match existing { Some(id) => id, None => {
            let name = std::path::Path::new(&local).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or(engine.label().into());
            // the flavor is the engine's own tile (its id is the engine's name)
            let kind = serde_json::to_value(engine).unwrap_or_default();
            let c: crate::core::db::config::DbConn = match serde_json::from_value(json!({"id": format!("db{}", crate::core::store::uid()), "name": name, "engine": kind, "flavor": kind, "host": "", "file": local})) { Ok(c) => c, Err(_) => return };
            let id = c.id.clone();
            let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
            match crate::core::remote::split(&root) {
                Some((_, folder)) => { let f = folder.to_string(); self.db_store_edit(true, json!({"op": "put", "conn": c, "folder": f})); }
                None => self.db_store_edit(false, json!({"op": "put", "conn": c, "folder": root})),
            }
            self.persist();
            id
        } };
        self.open_db(cx);
        if !self.db.expanded.contains(&id) { self.db_toggle_conn_pub(&id, cx); }
        self.flash("Opened in Databases", cx);
        let _ = window;
    }
}

#[allow(unused)] fn _uses(_: Input) {}
