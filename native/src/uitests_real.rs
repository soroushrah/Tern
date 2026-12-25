//! (0.18.2) By hand: Tern's window (off the screen) with the real engines on a real project. `TERN_REAL_WINDOW=steps.json
//! TERN_SERVERS_DIR=… <test binary> real_engines_in_the_window --ignored`; what each step showed is in `steps.json.out`.
//! `{root, settings?, steps: [{open: "a.php"} | {at: "text|more"} | {sel: "te|xt mo|re"} | {act: "ExtractMethod"} | {type: "x"} | {press: "enter"} | {list: "label"} | {accept: "label"} | {params: true} |
//! {run: "GotoDeclaration"} | {rename: "new"} | {problems: true} | {hits: true} | {save: true} | {choose: ["py", "basedpyright"]} | {engines: true} | {wait: ms} | {line: true} | {text: true} | {sh: "cmd"}]}`
use crate::ui::shell::Workspace;
use crate::uitests::*;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

struct W { h: AnyWindowHandle, ws: Entity<Workspace>, root: String }
impl W {
    fn path(&self, cx: &mut TestAppContext) -> String { cx.read(|cx| self.ws.read(cx).project().and_then(|p| p.active.clone()).unwrap_or_default()) }
    fn tick(&self, cx: &mut TestAppContext) {
        std::thread::sleep(Duration::from_millis(10)); cx.executor().advance_clock(Duration::from_millis(30));
        cx.update_window(self.h, |_, window, cx| self.ws.update(cx, |w, cx| w.pump_remote(window, cx))).unwrap(); cx.run_until_parked(); frame(cx, self.h);
    }
    /// Waits for it; how long it took (None: never).
    fn until(&self, cx: &mut TestAppContext, secs: u64, f: impl Fn(&mut TestAppContext) -> bool) -> Option<u64> { let t = Instant::now(); loop { if f(cx) { return Some(t.elapsed().as_millis() as u64) } if t.elapsed().as_secs() >= secs { return None } self.tick(cx); } }
    fn text(&self, cx: &mut TestAppContext) -> String { let p = self.path(cx); if cx.read(|cx| self.ws.read(cx).editors.docs.contains_key(&p)) { ed(cx, &self.ws, &p) } else { String::new() } }
    fn place(&self, cx: &mut TestAppContext) -> Value { let p = self.path(cx); let l = if cx.read(|cx| self.ws.read(cx).editors.docs.contains_key(&p)) { caret_line(cx, &self.ws, &p) } else { 0 }; let t = self.text(cx).lines().nth(l as usize).unwrap_or("").trim().chars().take(160).collect::<String>(); json!([p.strip_prefix(&format!("{}/", self.root)).unwrap_or(&p), l + 1, t]) }
    fn labels(&self, cx: &mut TestAppContext) -> Vec<String> { cx.read(|cx| self.ws.read(cx).sug.list.as_ref().filter(|l| l.shown()).map(|l| l.labels()).unwrap_or_default()) }
    fn toast(&self, cx: &mut TestAppContext) -> String { cx.read(|cx| self.ws.read(cx).toast.clone().map(|t| t.to_string()).unwrap_or_default()) }
    fn open(&self, cx: &mut TestAppContext, p: &str) { let p = if p.starts_with('/') { p.to_string() } else { format!("{}/{p}", self.root) }; cx.update_window(self.h, |_, window, cx| self.ws.update(cx, |w, cx| w.open_file(&p, window, cx))).unwrap(); self.until(cx, 10, |cx| cx.read(|cx| self.ws.read(cx).editors.docs.contains_key(&p))); }
    fn hits(&self, cx: &mut TestAppContext) -> Option<Value> { cx.read(|cx| self.ws.read(cx).overlay.as_ref().filter(|o| o.fixed).map(|o| json!({"n": o.hits.len(), "note": o.sr.note, "files": o.hits.iter().map(|x| x["path"].as_str().unwrap_or("").rsplit('/').next().unwrap_or("").to_string()).collect::<std::collections::BTreeSet<_>>()}))) }
    fn step(&self, cx: &mut TestAppContext, s: &Value) -> Value {
        let secs = s["secs"].as_u64().unwrap_or(10); let (k, v) = s.as_object().unwrap().iter().find(|(k, _)| *k != "secs").unwrap(); let word = v.as_str().unwrap_or("");
        match k.as_str() {
            "open" => { self.open(cx, word); json!(self.path(cx) == word || self.path(cx).ends_with(word)) }
            "at" => { let t = self.text(cx); let Some(i) = t.find(&word.replace('|', "")) else { return json!("text not found") }; let p = self.path(cx); caret_to(cx, self.h, &self.ws, &p, i + word.find('|').unwrap_or(word.len())); json!(true) }
            // (selected: what stands between the two `|`)
            "sel" => { let t = self.text(cx); let Some(i) = t.find(&word.replace('|', "")) else { return json!("text not found") }; let p = self.path(cx); let (a, b) = (word.find('|').unwrap(), word.rfind('|').unwrap() - 1); let st = cx.read(|cx| self.ws.read(cx).editors.docs[&p].state.clone()); cx.update_window(self.h, |_, window, cx| st.update(cx, |s, cx| { s.focus(window, cx); s.set_selected_range(i + a..i + b, cx); })).unwrap(); frame(cx, self.h); json!(true) }
            // (a command that lists the engine's actions: run, its first one taken; what is new in the text)
            "act" => { let was = self.text(cx); cx.update(|cx| self.ws.update(cx, |w, cx| { w.toast = None; w.toast_undo = None; cx.notify(); })); let id = word.to_string(); cx.update_window(self.h, |_, window, cx| self.ws.update(cx, |w, cx| w.run_keymap_action(&id, window, cx))).unwrap();
                let ms = self.until(cx, secs, |cx| self.text(cx) != was || !self.toast(cx).is_empty() || crate::ui::codeacts::asked().is_some_and(|a| a.found())); if self.text(cx) == was && self.toast(cx).is_empty() { press(cx, self.h, "enter"); self.until(cx, 5, |cx| self.text(cx) != was || !self.toast(cx).is_empty()); }
                for _ in 0..20 { self.tick(cx); } let now = self.text(cx); let old: std::collections::HashSet<&str> = was.lines().collect(); json!({"ms": ms, "said": self.toast(cx), "new": now.lines().filter(|l| !old.contains(l)).map(str::trim).collect::<Vec<_>>(), "lines": now.lines().count() as i64 - was.lines().count() as i64}) }
            "type" => { let t = Instant::now(); for c in word.chars() { if c == '\n' { press(cx, self.h, "enter"); } else { input(cx, self.h, &c.to_string()); } self.tick(cx); } json!(t.elapsed().as_millis() as u64) }
            "press" => { press(cx, self.h, word); json!(true) }
            "list" => { let ms = self.until(cx, secs, |cx| self.labels(cx).iter().any(|l| l == word || l.starts_with(&format!("{word}(")))); let l = self.labels(cx); json!({"ms": ms, "place": l.iter().position(|l| l == word || l.starts_with(&format!("{word}("))), "n": l.len(), "first": l.into_iter().take(5).collect::<Vec<_>>()}) }
            "accept" => { let l = self.labels(cx); let Some(i) = l.iter().position(|l| l == word || l.starts_with(&format!("{word}("))) else { return json!("not in the list") }; for _ in 0..i { press(cx, self.h, "down"); } let was = self.text(cx); press(cx, self.h, "enter"); self.until(cx, 3, |cx| self.text(cx) != was); for _ in 0..30 { self.tick(cx); }
                let now = self.text(cx); let old: std::collections::HashSet<&str> = was.lines().collect(); json!(now.lines().filter(|l| !old.contains(l)).map(str::trim).collect::<Vec<_>>()) }
            "params" => { let said = |cx: &mut TestAppContext| cx.read(|cx| self.ws.read(cx).par.now.as_ref().and_then(|p| p.said())); let ms = self.until(cx, secs, |cx| said(cx).is_some()); json!({"ms": ms, "said": said(cx).map(|x| (x.0.chars().take(300).collect::<String>(), x.1))}) }
            "run" => { cx.update(|cx| self.ws.update(cx, |w, cx| { w.toast = None; w.toast_undo = None; cx.notify(); })); let was = (self.place(cx), self.text(cx)); let id = word.to_string(); cx.update_window(self.h, |_, window, cx| self.ws.update(cx, |w, cx| w.run_keymap_action(&id, window, cx))).unwrap();
                let ms = self.until(cx, secs, |cx| self.place(cx) != was.0 || self.text(cx) != was.1 || self.hits(cx).is_some() || !self.toast(cx).is_empty() || crate::ui::codeacts::asked().is_some_and(|a| a.found()) || cx.read(|cx| self.ws.read(cx).par.now.as_ref().is_some_and(|p| p.is_told()))); for _ in 0..5 { self.tick(cx); }
                json!({"ms": ms, "at": self.place(cx), "hits": self.hits(cx), "said": self.toast(cx), "changed": self.text(cx) != was.1}) }
            "rename" => { cx.update(|cx| self.ws.update(cx, |w, cx| { w.toast = None; w.toast_undo = None; cx.notify(); })); cx.update_window(self.h, |_, window, cx| self.ws.update(cx, |w, cx| w.run_keymap_action("RenameElement", window, cx))).unwrap(); let boxed = |cx: &mut TestAppContext| cx.read(|cx| self.ws.read(cx).overlay.as_ref().filter(|o| o.kind == "rename").and_then(|o| o.input.as_ref()).map(|i| i.read(cx).value().to_string()));
                let name = word.to_string(); if self.until(cx, 5, |cx| boxed(cx).is_some()).is_none() { return json!({"no box": self.toast(cx)}) } let was = boxed(cx); cx.update_window(self.h, |_, window, cx| { let i = self.ws.read(cx).overlay.as_ref().and_then(|o| o.input.clone()).unwrap(); i.update(cx, |s, cx| s.set_value(name, window, cx)); }).unwrap(); let t = self.text(cx); click(cx, self.h, "ov-ok");
                let ms = self.until(cx, secs, |cx| self.text(cx) != t || !self.toast(cx).is_empty()); for _ in 0..20 { self.tick(cx); } json!({"was": was, "ms": ms, "said": self.toast(cx)}) }
            "problems" => { let p = self.path(cx); let l = |cx: &mut TestAppContext| cx.read(|cx| self.ws.read(cx).lsp.file_diags(&p)); let ms = self.until(cx, secs, |cx| l(cx).iter().any(|d| word.is_empty() || d.message.contains(word))); json!({"ms": ms, "list": l(cx).iter().take(12).map(|d| format!("{}: {} [{}]", d.range.start.line + 1, d.message.chars().take(110).collect::<String>(), d.source.clone().unwrap_or_default())).collect::<Vec<_>>()}) }
            "save" => { let ps: Vec<String> = cx.read(|cx| { let w = self.ws.read(cx); w.editors.docs.keys().filter(|p| w.editors.is_dirty(p, cx)).cloned().collect() }); press(cx, self.h, "cmd-s"); let p = self.path(cx); json!({"dirty": ps.len(), "ms": self.until(cx, secs, |cx| cx.read(|cx| !self.ws.read(cx).editors.is_dirty(&p, cx)))}) }
            "choose" => { let own = |i: usize| -> &'static str { Box::leak(v[i].as_str().unwrap().to_string().into_boxed_str()) }; let (g, id) = (own(0), own(1)); let _ = g; let e = crate::core::installs::use_engine(id); cx.update(|cx| self.ws.update(cx, |w, _| { let tx = w.lsp_tx.clone(); w.lsp.tools_changed(&self.root, &[], &tx); })); json!(format!("{e:?}")) }
            "engines" => { cx.read(|cx| { let w = self.ws.read(cx); let r = w.lsp.running(&self.root); let kb = crate::core::lsp::memory_of(&r.iter().map(|x| x.1.clone()).collect::<Vec<_>>()); json!({"runs": r.iter().zip(kb).map(|((k, s), m)| json!([k.replace(&self.root, ""), s.label, m.unwrap_or(0) / 1024, s.reading().words()])).collect::<Vec<_>>(), "status": w.lsp_status.iter().map(|(k, v)| json!([k.replace(&self.root, ""), v.0, format!("{:?}", v.1)])).collect::<Vec<_>>()}) }) }
            "running" => { json!({"ms": self.until(cx, secs, |cx| cx.read(|cx| self.ws.read(cx).lsp.running(&self.root).iter().any(|(_, s)| s.label == word && s.reading() != crate::core::lsp::Reading::Starting)))}) }
            "wait" => { let end = Instant::now() + Duration::from_millis(v.as_u64().unwrap_or(0)); while Instant::now() < end { self.tick(cx); } json!(true) }
            "line" => self.place(cx), "text" => json!(self.text(cx)), "hits" => json!(self.hits(cx)),
            "sh" => { let o = std::process::Command::new("/bin/sh").args(["-c", word]).current_dir(&self.root).output().unwrap(); json!(String::from_utf8_lossy(&o.stdout).chars().take(3000).collect::<String>()) }
            x => json!(format!("no such step: {x}")),
        }
    }
}
#[gpui_kit::test]
#[ignore = "by hand: needs real engines and a real project"]
fn real_engines_in_the_window(cx: &mut TestAppContext) {
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner()); let f = std::env::var("TERN_REAL_WINDOW").unwrap(); let q: Value = serde_json::from_slice(&std::fs::read(&f).unwrap()).unwrap(); let root = std::fs::canonicalize(q["root"].as_str().unwrap()).unwrap().to_string_lossy().to_string();
    let mut st = state(json!([]), json!({})); st["projects"][0]["root"] = json!(root); st["settings"]["autoSave"] = json!(false); if let Some(o) = q["settings"].as_object() { for (k, v) in o { st["settings"][k] = v.clone(); } }
    let (h, ws) = open(cx, st); cx.executor().allow_parking(); cx.update(|cx| ws.update(cx, |w, _| w.lsp.off.store(false, std::sync::atomic::Ordering::Relaxed))); let w = W { h, ws, root }; let t = Instant::now(); let mut out = vec![];
    for s in q["steps"].as_array().unwrap() { let v = w.step(cx, s); out.push(json!([t.elapsed().as_millis() as u64, s, v])); std::fs::write(format!("{f}.out"), serde_json::to_vec_pretty(&out).unwrap()).unwrap(); }
    cx.update(|cx| w.ws.update(cx, |w, _| w.lsp.stop_root(None))); std::thread::sleep(Duration::from_millis(500));
}
