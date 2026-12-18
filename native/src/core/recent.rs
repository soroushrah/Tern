//! (0.13.0) Recent projects: the folders opened last, on this device or on a machine, kept in the saved state (they
//! survive a restart). File → Open Recent shows the last 10, Switch Project the rest (up to `KEEP`), the welcome
//! screen the last 5, and the globe's menu each machine's own. A project of another machine is remembered with its
//! machine (its root is `tern://<machine id>/<path>`, and the machine's name when it was opened).
//! No window code: what another client would need (the list, its order, a machine's part of it) is here.
use serde::{Deserialize, Serialize};

/// How many are kept (Switch Project lists them all, filtered as you type).
pub const KEEP: usize = 50;
/// How many File → Open Recent shows (macOS apps show about 10).
pub const MENU: usize = 10;
/// How many the welcome screen shows (then "More…").
pub const WELCOME: usize = 5;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct RecentProject {
    /// the folder: a path here, or `tern://<machine id>/<path>` on another machine
    pub root: String,
    /// its name (the project tab's label when it was last open)
    pub name: String,
    /// the machine's name when it was opened (a machine forgotten since is still named)
    #[serde(default, skip_serializing_if = "String::is_empty")] pub machine: String,
    /// when it was last opened or closed (ms since the epoch)
    #[serde(default)] pub at: u64,
}

fn same(a: &str, b: &str) -> bool { a.trim_end_matches('/') == b.trim_end_matches('/') }

/// Opened (or closed) now: first in the list, once; at most `KEEP` kept.
pub fn note(list: &mut Vec<RecentProject>, root: &str, name: &str, machine: &str, now: u64) {
    let root = root.trim_end_matches('/');
    if root.is_empty() { return }
    let machine = if machine.is_empty() { list.iter().find(|r| same(&r.root, root)).map(|r| r.machine.clone()).unwrap_or_default() } else { machine.to_string() };
    list.retain(|r| !same(&r.root, root));
    list.insert(0, RecentProject { root: root.to_string(), name: name.to_string(), machine, at: now });
    list.truncate(KEEP);
}

/// A project open when Tern starts (an older Tern kept no list): known, after the ones already there.
pub fn known(list: &mut Vec<RecentProject>, root: &str, name: &str, machine: &str, at: u64) {
    let root = root.trim_end_matches('/');
    if root.is_empty() || list.iter().any(|r| same(&r.root, root)) { return }
    list.push(RecentProject { root: root.to_string(), name: name.to_string(), machine: machine.to_string(), at });
    list.truncate(KEEP);
}

/// Remove from Recent.
pub fn remove(list: &mut Vec<RecentProject>, root: &str) -> bool { let n = list.len(); list.retain(|r| !same(&r.root, root)); list.len() != n }

/// The machine a recent project is on (None: this device).
pub fn machine_of(root: &str) -> Option<String> { crate::core::remote::split(root).map(|x| x.0.to_string()) }

/// A machine's own recent projects (the globe's menu), newest first.
pub fn of_machine<'a>(list: &'a [RecentProject], id: &str) -> Vec<&'a RecentProject> {
    list.iter().filter(|r| machine_of(&r.root).as_deref() == Some(id)).collect()
}

/// The recent projects that are not open now (`open`: the open projects' roots), newest first.
pub fn not_open<'a>(list: &'a [RecentProject], open: &[String]) -> Vec<&'a RecentProject> {
    list.iter().filter(|r| !open.iter().any(|o| same(o, &r.root))).collect()
}

/// Rows a filter keeps: every word typed is in the name, the path or the machine's name (case ignored).
pub fn matches(r: &RecentProject, machine_name: &str, query: &str) -> bool {
    let hay = format!("{} {} {}", r.name, crate::core::remote::split(&r.root).map(|x| x.1).unwrap_or(&r.root), machine_name).to_lowercase();
    query.split_whitespace().all(|w| hay.contains(&w.to_lowercase()))
}

/// Its label in a menu: the name ("shop"), with the machine's name for another machine's ("api — Office server"),
/// and the folder above it when two have the same name (as macOS' Open Recent does).
pub fn menu_label(list: &[RecentProject], r: &RecentProject, machine_name: Option<&str>) -> String {
    let twin = list.iter().any(|o| o.name == r.name && !same(&o.root, &r.root) && machine_of(&o.root) == machine_of(&r.root));
    let path = crate::core::remote::split(&r.root).map(|x| x.1).unwrap_or(&r.root).trim_end_matches('/');
    let parent = std::path::Path::new(path).parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string());
    let mut s = r.name.clone();
    if twin { if let Some(p) = parent { s = format!("{s} ({p})"); } }
    if let Some(m) = machine_name.filter(|m| !m.is_empty()) { s = format!("{s} — {m}"); }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    fn r(root: &str) -> String { crate::core::remote::join("abc", root) }
    #[test]
    fn recent_projects_are_kept_newest_first_once_each_and_at_most_fifty() {
        let mut l = vec![];
        note(&mut l, "/Users/me/shop/", "shop", "", 1);
        note(&mut l, &r("/home/me/api"), "api", "Office server", 2);
        note(&mut l, "/Users/me/shop", "shop", "", 3);
        assert_eq!(l.iter().map(|x| x.root.as_str()).collect::<Vec<_>>(), vec!["/Users/me/shop", r("/home/me/api").as_str()], "once each, newest first, no trailing slash");
        // a machine's name stays with its project, also when opened again without it
        note(&mut l, &r("/home/me/api"), "api", "", 4);
        assert_eq!(l[0].machine, "Office server");
        for i in 0..80 { note(&mut l, &format!("/p/{i}"), "p", "", 10 + i); }
        assert_eq!(l.len(), KEEP);
        assert_eq!(l[0].root, "/p/79");
        assert!(remove(&mut l, "/p/79/") && !remove(&mut l, "/nowhere"));
        assert_eq!(l[0].root, "/p/78");
        // nothing for an empty root
        let n = l.len(); note(&mut l, "", "x", "", 1); assert_eq!(l.len(), n);
        // a project open at start is known, after the others, never moved
        let mut k = vec![]; note(&mut k, "/a", "a", "", 5); known(&mut k, "/b", "b", "", 0); known(&mut k, "/a/", "a", "", 0);
        assert_eq!(k.iter().map(|x| x.root.as_str()).collect::<Vec<_>>(), vec!["/a", "/b"]);
        // kept in the saved state (survives a restart), with a machine's project's machine
        let mut st = crate::core::store::Saved::default(); note(&mut st.recent, &r("/srv/x"), "x", "Box", 9);
        let back: crate::core::store::Saved = serde_json::from_value(serde_json::to_value(&st).unwrap()).unwrap();
        assert_eq!(back.recent, st.recent);
        assert!(serde_json::to_value(&st).unwrap()["recentProjects"][0]["machine"] == "Box");
    }
    #[test]
    fn a_machines_projects_and_the_ones_not_open_are_found() {
        let mut l = vec![];
        note(&mut l, "/a", "a", "", 1);
        note(&mut l, &r("/srv/b"), "b", "Box", 2);
        note(&mut l, &crate::core::remote::join("other", "/c"), "c", "Other", 3);
        assert_eq!(of_machine(&l, "abc").iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), vec!["b"]);
        assert_eq!(machine_of("/a"), None);
        assert_eq!(not_open(&l, &["/a/".to_string()]).iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), vec!["c", "b"]);
        assert!(matches(&l[1], "Box", "box b") && matches(&l[1], "Box", "SRV") && !matches(&l[1], "Box", "shop"));
    }
    #[test]
    fn menu_labels_are_names_with_the_machine_and_the_folder_above_for_twins() {
        let mut l = vec![];
        note(&mut l, "/work/a/app", "app", "", 1);
        note(&mut l, "/work/b/app", "app", "", 2);
        note(&mut l, &r("/srv/api"), "api", "Office server", 3);
        assert_eq!(menu_label(&l, &l[0].clone(), Some("Office server")), "api — Office server");
        assert_eq!(menu_label(&l, &l[1].clone(), None), "app (b)");
        assert_eq!(menu_label(&l, &l[2].clone(), None), "app (a)");
    }
}
