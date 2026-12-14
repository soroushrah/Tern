//! Downloads to this Mac, as browsers do them (0.9.1): one folder for them (Settings → Files "Downloads go to", the
//! Mac's Downloads folder unless chosen), or asked each time; a name that is taken there is never replaced, the new
//! one is called "name (2).ext" (as Safari does). Also what a file dragged from a remote project to Finder needs (a
//! file promise): Finder names the place, the file comes from the other machine into it.
//! No window here: the Workspace starts these on a thread (ui/downloads.rs) and shows their progress.
use std::path::{Path, PathBuf};

/// The Mac's own Downloads folder (~/Downloads).
pub fn default_dir() -> String { std::env::var("HOME").map(|h| format!("{h}/Downloads")).unwrap_or_else(|_| "/tmp".into()) }

/// Where downloads go: the folder chosen in Settings while it is there, else the Downloads folder (as Safari falls
/// back when the chosen folder is gone, a disk unplugged).
pub fn dir_for(chosen: &str) -> String {
    let c = chosen.trim();
    if !c.is_empty() && Path::new(c).is_dir() { return c.trim_end_matches('/').to_string() }
    default_dir()
}

/// The folder in words, for messages and Settings: "Downloads" for the Downloads folder, "~/…" under home, else its path.
pub fn shown(dir: &str) -> String {
    let d = dir.trim_end_matches('/');
    if d == default_dir() { return "Downloads".into() }
    let home = std::env::var("HOME").unwrap_or_default();
    match d.strip_prefix(&home) { Some(r) if !home.is_empty() && (r.is_empty() || r.starts_with('/')) => format!("~{r}"), _ => d.to_string() }
}

/// The name and its extension, the way browsers split them: "a.tar.gz" keeps ".tar.gz", ".env" has none.
fn split_ext(name: &str) -> (&str, &str) {
    let lower = name.to_lowercase();
    for two in [".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst"] { if lower.ends_with(two) && name.len() > two.len() { return name.split_at(name.len() - two.len()) } }
    match name.rfind('.') { Some(i) if i > 0 => name.split_at(i), _ => (name, "") }
}

/// A name that is free: "report.pdf", else "report (2).pdf", "report (3).pdf" … (Safari's way; never a replace).
pub fn unique_name(taken: impl Fn(&str) -> bool, name: &str) -> String {
    if !taken(name) { return name.to_string() }
    let (stem, ext) = split_ext(name);
    for n in 2.. { let c = format!("{stem} ({n}){ext}"); if !taken(&c) { return c } }
    unreachable!()
}

/// The name each file or folder gets in `dir`: its own, or the next free one; two of the same name in one download
/// get different names too.
pub fn plan(srcs: &[String], dir: &str) -> Vec<(String, Option<String>)> {
    let mut used: Vec<String> = vec![];
    srcs.iter().map(|s| {
        let n = unique_name(|x| Path::new(dir).join(x).symlink_metadata().is_ok() || used.iter().any(|u| u == x), &crate::core::xfer::base(s));
        used.push(n.clone());
        (s.clone(), Some(n))
    }).collect()
}

/// Bring these files (another machine's, or this Mac's) into a folder of this Mac, each under its planned name. A
/// remote folder comes whole, with progress (bytes done, bytes in all).
pub fn fetch(plan: &[(String, Option<String>)], dir: &str, progress: &dyn Fn(u64, u64)) -> Result<Vec<String>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{dir}: {e}"))?;
    let (remote, here): (Vec<_>, Vec<_>) = plan.iter().cloned().partition(|(s, _)| crate::core::remote::is_remote(s));
    if !remote.is_empty() {
        // one machine at a time (a download asks its own machine for the files)
        let mut macs: Vec<String> = remote.iter().filter_map(|(s, _)| crate::core::remote::split(s).map(|x| x.0.to_string())).collect(); macs.dedup();
        for m in macs { let part: Vec<_> = remote.iter().filter(|(s, _)| crate::core::remote::split(s).is_some_and(|x| x.0 == m)).cloned().collect(); crate::core::xfer::download(&part, dir, progress)?; }
    }
    if !here.is_empty() { crate::core::xfer::local_put(&here, dir, false)?; }
    Ok(plan.iter().filter_map(|(_, n)| n.as_ref().map(|n| Path::new(dir).join(n).to_string_lossy().to_string())).collect())
}

/// The name a file promise offers Finder for this file or folder (its own name).
pub fn promise_name(src: &str) -> String { crate::core::xfer::base(src) }

/// Finder took a promise for `src` and named the place: `to` (a folder of Finder's, and the name). The file or folder
/// comes there; a name taken there meanwhile is not replaced ("name (2)"). The path it got.
pub fn fulfil_promise(src: &str, to: &Path, progress: &dyn Fn(u64, u64)) -> Result<PathBuf, String> {
    let dir = to.parent().ok_or("Finder named no folder")?.to_string_lossy().to_string();
    let want = to.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| promise_name(src));
    let name = unique_name(|x| Path::new(&dir).join(x).symlink_metadata().is_ok(), &want);
    fetch(&[(src.to_string(), Some(name.clone()))], &dir, progress)?;
    Ok(Path::new(&dir).join(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_are_never_replaced_but_numbered_like_safari() {
        let taken = ["report.pdf", "report (2).pdf", "notes", "a.tar.gz", ".env"];
        let t = |n: &str| taken.contains(&n);
        assert_eq!(unique_name(t, "report.pdf"), "report (3).pdf");
        assert_eq!(unique_name(t, "notes"), "notes (2)", "a folder");
        assert_eq!(unique_name(t, "a.tar.gz"), "a (2).tar.gz", "the whole extension kept");
        assert_eq!(unique_name(t, ".env"), ".env (2)", "a dot file has no extension");
        assert_eq!(unique_name(t, "new.txt"), "new.txt");
        let d = std::env::temp_dir().join(format!("tern-dl-plan-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a.txt"), "old").unwrap();
        let p = plan(&["/x/a.txt".into(), "/y/a.txt".into(), "/z/b".into()], &d.to_string_lossy());
        assert_eq!(p.iter().map(|x| x.1.clone().unwrap()).collect::<Vec<_>>(), vec!["a (2).txt", "a (3).txt", "b"], "taken there, and twice in one download");
        // this Mac's files copy in; what was there stays
        std::fs::write(d.join("src.txt"), "new").unwrap();
        let srcs = vec![d.join("src.txt").to_string_lossy().to_string()];
        let out = d.join("out"); std::fs::create_dir_all(&out).unwrap(); std::fs::write(out.join("src.txt"), "kept").unwrap();
        let got = fetch(&plan(&srcs, &out.to_string_lossy()), &out.to_string_lossy(), &|_, _| {}).unwrap();
        assert_eq!(got, vec![out.join("src (2).txt").to_string_lossy().to_string()]);
        assert_eq!(std::fs::read_to_string(out.join("src.txt")).unwrap(), "kept", "never replaced");
        assert_eq!(std::fs::read_to_string(out.join("src (2).txt")).unwrap(), "new");
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn the_chosen_folder_is_used_while_it_is_there() {
        let d = std::env::temp_dir().join(format!("tern-dl-dir-{}", std::process::id())); std::fs::create_dir_all(&d).unwrap();
        assert_eq!(dir_for(&d.to_string_lossy()), d.to_string_lossy().trim_end_matches('/'));
        assert_eq!(dir_for(""), default_dir());
        assert_eq!(dir_for("/no/such/folder/tern"), default_dir(), "gone: the Downloads folder again");
        assert_eq!(shown(&default_dir()), "Downloads");
        let home = std::env::var("HOME").unwrap();
        assert_eq!(shown(&format!("{home}/Desktop")), "~/Desktop");
        assert_eq!(shown("/Volumes/Disk/x"), "/Volumes/Disk/x");
        let _ = std::fs::remove_dir_all(&d);
    }
}

/// A file promise Finder took, through an in-process "other Mac": the file and a whole folder come into the folder
/// Finder named, and a name taken there is kept.
#[cfg(test)]
mod remote_tests {
    use super::*;
    #[test]
    fn a_promised_file_and_folder_come_from_the_other_mac_into_finders_folder() {
        let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let home = crate::core::remote::testkit::home("dl-promise", "/usr/bin/false");
        let proj = home.dir.join("proj"); std::fs::create_dir_all(proj.join("assets/icons")).unwrap();
        let big: Vec<u8> = (0..(2 * 1024 * 1024 + 77)).map(|i| (i % 253) as u8).collect();
        std::fs::write(proj.join("assets/icons/logo.png"), &big).unwrap(); std::fs::write(proj.join("assets/readme.txt"), "hi").unwrap();
        std::fs::write(proj.join("report.pdf"), "pdf").unwrap();
        let r = |p: &str| crate::core::remote::join(&home.id, &proj.join(p).to_string_lossy());
        let finder = std::env::temp_dir().join(format!("tern-dl-finder-{}", std::process::id())); let _ = std::fs::remove_dir_all(&finder); std::fs::create_dir_all(&finder).unwrap();
        assert_eq!(promise_name(&r("report.pdf")), "report.pdf");
        assert_eq!(promise_name(&r("assets")), "assets");
        let seen = std::sync::Mutex::new((0u64, 0u64));
        let got = fulfil_promise(&r("report.pdf"), &finder.join("report.pdf"), &|d, t| *seen.lock().unwrap() = (d, t)).expect("the file");
        assert_eq!(got, finder.join("report.pdf"));
        assert_eq!(std::fs::read_to_string(&got).unwrap(), "pdf");
        let got = fulfil_promise(&r("assets"), &finder.join("assets"), &|d, t| *seen.lock().unwrap() = (d, t)).expect("the folder");
        assert_eq!(std::fs::read(got.join("icons/logo.png")).unwrap(), big, "a folder whole, every byte");
        assert_eq!(std::fs::read_to_string(got.join("readme.txt")).unwrap(), "hi");
        let (d, t) = *seen.lock().unwrap(); assert!(d == t && t >= big.len() as u64, "progress to the end: {d}/{t}");
        // dropped again where it is already: a second one beside it
        let again = fulfil_promise(&r("report.pdf"), &finder.join("report.pdf"), &|_, _| {}).expect("again");
        assert_eq!(again, finder.join("report (2).pdf"));
        assert_eq!(std::fs::read_to_string(finder.join("report.pdf")).unwrap(), "pdf");
        // Download to This Mac: the planned names in the chosen folder
        let p = plan(&[r("report.pdf"), r("assets")], &finder.to_string_lossy());
        let got = fetch(&p, &finder.to_string_lossy(), &|_, _| {}).expect("download");
        assert_eq!(got, vec![finder.join("report (3).pdf").to_string_lossy().to_string(), finder.join("assets (2)").to_string_lossy().to_string()]);
        assert!(finder.join("assets (2)/icons/logo.png").exists());
        let _ = std::fs::remove_dir_all(&finder); let _ = std::fs::remove_dir_all(&home.dir);
    }
}
