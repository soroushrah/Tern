//! Tern's manual, for Claude: what every part of Tern does, built into the app (native/manual/*.md). Claude reads it
//! with the tool tern_help (an index, a topic, or a search); the shortcuts (with the user's own changes), Tern's tools
//! for Claude and the `/` commands are written from the app itself, so they are always current.
//!
//! Rule: a feature that is added or changed updates its topic here in the same change (CLAUDE.md, RELEASING.md);
//! `manual/CHECKED` names the version the whole manual was last checked against, and a release of another version fails.
use crate::core::keymap::Action;

/// (topic, title, what it covers, text)
pub const TOPICS: &[(&str, &str, &str, &str)] = &[
    ("overview", "Tern at a glance", "the window, the rail, projects, views, what is where", include_str!("../../manual/overview.md")),
    ("files", "Files and the file tree", "the tree, selecting, new / rename / duplicate / move / copy / paste / Finder / Trash / undo, remote files", include_str!("../../manual/files.md")),
    ("editor", "The editor", "tabs, editing, saving, language servers, navigation, preview of Markdown / Mermaid / HTML", include_str!("../../manual/editor.md")),
    ("search", "Search and navigation", "Search Everywhere, files, classes, symbols, text in files, actions, recent files, switching projects", include_str!("../../manual/search.md")),
    ("run", "Run tasks, builds, packages and runtimes", "package scripts, Capacitor Android / iOS, Gradle, Xcode, the Install dependencies bar, Add / Remove package, outdated packages, a project's runtimes (JDK, Node, PHP, Python venv, Go, Rust, Ruby, .NET, Android SDK, Xcode) and their fixes, build order, memory", include_str!("../../manual/run.md")),
    ("debug", "Debugging", "breakpoints (conditions, hit counts, logpoints), the Debug panel (call stack, variables, watches, Debug Console), launch configurations and .vscode/launch.json, debuggers per language (Node, Python, PHP / Xdebug, Go, Rust / C / C++ / Swift), debug keys, remote sessions, tern_debug", include_str!("../../manual/debug.md")),
    ("terminal", "Terminals", "terminal tabs, tasks in tabs, the dev-server address chip, fixing a failed task", include_str!("../../manual/terminal.md")),
    ("git", "Git, review and commit", "changed files, Review, revert / stage, commit, branches", include_str!("../../manual/git.md")),
    ("claude", "Claude in Tern", "sessions, the message box, modes, models, permissions, plans, worktrees, artifacts, engines", include_str!("../../manual/chat.md")),
    ("agents", "Agents: now, team, automations", "what happens now in every project (needs you, running, completed), several sessions as a team (manager and workers, tasks and reports), finished work with checks, automations and watchers (ClickUp, Teams, Slack, schedules, webhooks…); how Claude sets them up for the user", include_str!("../../manual/team-and-automations.md")),
    ("databases", "Databases", "MariaDB / MySQL / PostgreSQL / Oracle, SSH, consoles, commit, results, what Claude may do", include_str!("../../manual/databases.md")),
    ("docker", "Docker", "containers here, on other machines and SSH servers; logs, shells, actions; what Claude may do", include_str!("../../manual/docker.md")),
    ("web", "Web panel", "pages in Tern, bookmarks, pages of another machine, console, screenshots, reload on save", include_str!("../../manual/web.md")),
    ("remote", "Remote projects (another machine)", "opening a folder of another machine, letting others in, what runs where, files both ways", include_str!("../../manual/remote.md")),
    ("server", "Tern Server (Tern without its window)", "installing tern-server, pairing a device, the service, updates, what runs on the server, its commands, security", include_str!("../../manual/server.md")),
    ("settings", "Settings", "every section and option", include_str!("../../manual/settings.md")),
    ("app", "The app", "updates, the tern command, Claude Code setup, keeping the device awake, importing, files Tern keeps", include_str!("../../manual/app.md")),
    ("shortcuts", "Shortcuts", "every shortcut, with the user's own changes (written from the app)", ""),
    ("commands", "/ commands", "every Claude Code / command and how Tern shows it (written from the app)", ""),
    ("tools", "Tern's tools for Claude", "every tool Tern gives Claude, what it does, which ask first (written from the app)", ""),
];
/// The version the whole manual was last checked against (a release must match it).
pub const CHECKED: &str = include_str!("../../manual/CHECKED");

fn generated(topic: &str, keymap: &[Action]) -> String {
    match topic {
        "shortcuts" => {
            let mut s = String::from("# Shortcuts\n\nThe user's current shortcuts: the keymap preset they picked (VS Code, JetBrains, Sublime Text, Zed or Tern classic) with their own changes (Settings → Shortcuts changes both; Find Action runs any of them by name; the menu bar's Edit → Find, Go, Code and Project menus have them too). A chord shows as \"⌘K ⌘S\".\nIn the file tree, Duplicate, Delete Line and Rename act on the selected files.\n\n");
            for a in keymap { s.push_str(&format!("- {}: {} (action id {})\n", a.title, if a.keys.is_empty() { "no shortcut".to_string() } else { a.keys.iter().map(|k| crate::core::keymap::label(k)).collect::<Vec<_>>().join(" or ") }, a.id)); }
            s.push_str("\nFixed keys: in the file tree ⌘C / ⌘X / ⌘V copy, cut and paste files (Finder too), ⌘Z puts back what went to the Trash, Enter renames, arrows move, ⇧-click selects a range and ⌘-click adds; in the chat Enter sends and ⇧Enter starts a new line; Escape closes a popup.\nIn the code editor ⌥-click adds a cursor (⌥⇧-click too in the JetBrains preset) and ⌥-drag selects a column; Escape goes back to one cursor. The tab switcher (Switcher): hold ⌃, press Tab (⇧Tab backwards) to move, let ⌃ go to open. With Hide All Panels on, Escape brings the panels back.\nIn the web view, as in Safari (also while a page has the keyboard; the menu bar has them too): ⌘T New Tab, ⌘L Open Location, ⌘W Close Tab, ⌘R Reload Page, ⌘[ Back, ⌘] Forward, ⌘D Add Bookmark, ⌘F Find in page, and ⌘A / ⌘C / ⌘V / ⌘X / ⌘Z / ⇧⌘Z in the page. In the editor and the file tree ⌘D / ⌘L / ⌘R keep their own meaning.\n");
            s
        }
        "commands" => {
            let mut s = format!("# / commands\n\nWhat each of Claude Code's / commands does in Tern's chat: its own screen, a Tern action, Claude doing it, or only in Claude Code's interactive CLI (typed in the chat, it answers: \"{}\"; not in the / menu).\n\n", crate::core::commands::CLI_ONLY);
            for c in crate::core::commands::manifest().commands.iter().filter(|c| !c.hidden) {
                let how = match c.kind { crate::core::commands::Kind::Screen => "Tern's own screen", crate::core::commands::Kind::Action => "a Tern action", crate::core::commands::Kind::Skill => "Claude does it", crate::core::commands::Kind::Cli => "only in Claude Code's interactive CLI" };
                s.push_str(&format!("- /{}{}: {} ({how})\n", c.name, if c.aliases.is_empty() { String::new() } else { format!(" (also /{})", c.aliases.join(", /")) }, c.desc));
            }
            s
        }
        "tools" => {
            let mut s = String::from("# Tern's tools for Claude\n\nTools named mcp__tern-db__… in every Claude session Tern starts. The ones marked \"asks first\" show the user an Allow card unless they allowed it.\n\n");
            for t in crate::core::db::mcp::tool_list() { let n = t["name"].as_str().unwrap_or(""); s.push_str(&format!("- {n}{}: {}\n", if crate::core::db::mcp::READ_TOOLS.contains(&n) { "" } else { " (asks first)" }, t["description"].as_str().unwrap_or(""))); }
            s
        }
        _ => String::new(),
    }
}
fn text(topic: &str, keymap: &[Action]) -> Option<String> {
    let t = TOPICS.iter().find(|t| t.0 == topic)?;
    Some(if t.3.is_empty() { generated(topic, keymap) } else { t.3.to_string() })
}

/// tern_help: no topic → the index; a topic → its text; a search → the sections that have every word.
pub fn help(topic: &str, search: &str, keymap: &[Action]) -> String {
    let (topic, search) = (topic.trim().to_lowercase(), search.trim().to_lowercase());
    if !topic.is_empty() {
        return text(&topic, keymap).unwrap_or_else(|| format!("No topic \"{topic}\". Topics: {}", TOPICS.iter().map(|t| t.0).collect::<Vec<_>>().join(", ")))
    }
    if !search.is_empty() {
        let words: Vec<&str> = search.split_whitespace().collect();
        let mut out = String::new();
        for (id, title, _, _) in TOPICS {
            let body = text(id, keymap).unwrap_or_default();
            // sections: a heading and what follows it, up to the next heading
            let mut secs: Vec<String> = vec![]; let mut cur = String::new();
            for l in body.lines() { if l.starts_with('#') && !cur.trim().is_empty() { secs.push(std::mem::take(&mut cur)); } cur.push_str(l); cur.push('\n'); }
            secs.push(cur);
            for s in secs { let low = s.to_lowercase(); if words.iter().all(|w| low.contains(w)) { out.push_str(&format!("[{title} · tern_help topic \"{id}\"]\n{}\n", s.trim())); out.push('\n'); } }
            if out.len() > 14_000 { out.truncate(14_000); out.push_str("\n… (more: search with more words, or read a topic)"); break }
        }
        return if out.is_empty() { format!("Nothing in the manual has all of \"{search}\". Topics: {}", TOPICS.iter().map(|t| t.0).collect::<Vec<_>>().join(", ")) } else { out }
    }
    let mut s = String::from("Tern's manual. Read a topic with tern_help {\"topic\": …} or search it with {\"search\": \"words\"}.\n\n");
    for (id, title, about, _) in TOPICS { s.push_str(&format!("- {id}: {title} ({about})\n")); }
    s
}

/// (0.11.1) Settings' search: every option the Settings topic names, as (its label, the section's id, its words), read
/// from the manual itself (so it says what the app has). `tabs`: the sections' ids and titles.
pub fn settings_index(tabs: &[(&str, &str)]) -> Vec<(String, String, String)> {
    // (0.11.3) the manual is built into the app: parsed once per list of tabs (the Settings search asks every frame)
    static KEPT: crate::core::memo::Memo<Vec<(String, String, String)>> = crate::core::memo::Memo::new();
    let key = tabs.iter().map(|t| t.0).collect::<Vec<_>>().join(",");
    KEPT.get(&key, std::time::Duration::from_secs(u64::MAX / 4), "", || settings_index_now(tabs))
}
fn settings_index_now(tabs: &[(&str, &str)]) -> Vec<(String, String, String)> {
    let text = TOPICS.iter().find(|t| t.0 == "settings").map(|t| t.3).unwrap_or("");
    let mut out = vec![]; let mut sec: Option<String> = None;
    let id_of = |h: &str| -> Option<String> {
        let h = h.trim().trim_start_matches("## ").to_lowercase();
        let h = h.split(" (").next().unwrap_or("").split(" →").next().unwrap_or("").trim().to_string();
        let alias = match h.as_str() { "tools" => "installed tools", x => x };
        tabs.iter().find(|(_, title)| title.to_lowercase() == alias).map(|(id, _)| id.to_string())
    };
    for l in text.lines() {
        if l.starts_with("## ") { sec = id_of(l); continue }
        let Some(s) = sec.as_ref() else { continue };
        let b = l.trim_start();
        let Some(rest) = b.strip_prefix("- ") else { continue };
        let rest = rest.trim_start_matches(|c: char| c == '(' || c.is_ascii_digit() || c == '.' || c == ')' || c == ' ');
        let Some(q) = rest.strip_prefix('"') else { continue };
        let Some(end) = q.find('"') else { continue };
        let label = q[..end].trim().to_string();
        if label.is_empty() || label.len() > 60 { continue }
        let words: String = q[end + 1..].chars().take(160).collect();
        out.push((label, s.clone(), words.trim_start_matches([':', ' ']).to_string()));
    }
    out
}
/// The options whose label or words have every word of the query (case ignored), labels first.
pub fn settings_find(index: &[(String, String, String)], q: &str) -> Vec<(String, String, String)> {
    let words: Vec<String> = q.split_whitespace().map(|w| w.to_lowercase()).collect();
    if words.is_empty() { return vec![] }
    let hit = |s: &str| { let s = s.to_lowercase(); words.iter().all(|w| s.contains(w.as_str())) };
    let mut v: Vec<(String, String, String)> = index.iter().filter(|(l, _, _)| hit(l)).cloned().collect();
    v.extend(index.iter().filter(|(l, _, w)| !hit(l) && hit(&format!("{l} {w}"))).cloned());
    v.truncate(40); v
}
#[cfg(test)]
mod tests {
    use super::*;
    fn all_text() -> String { TOPICS.iter().map(|t| t.3).collect::<Vec<_>>().join("\n") }
    /// Every tool Tern gives Claude is explained in a written topic (not only in the generated list).
    #[test]
    fn every_tool_is_in_the_manual() {
        let all = all_text();
        let missing: Vec<String> = crate::core::db::mcp::tool_list().iter().map(|t| t["name"].as_str().unwrap_or("").to_string()).filter(|n| !all.contains(n.as_str())).collect();
        assert!(missing.is_empty(), "explain these tools in native/manual/*.md: {missing:?}");
    }
    /// Every Settings section and every option label shown there is in the settings topic.
    #[test]
    #[cfg(feature = "ui")]
    fn every_settings_section_is_in_the_manual() {
        let s = TOPICS.iter().find(|t| t.0 == "settings").unwrap().3;
        let missing: Vec<&str> = crate::ui::overlays::SETTINGS_TABS.iter().map(|x| x.1).filter(|t| !s.contains(t)).collect();
        assert!(missing.is_empty(), "add these Settings sections to native/manual/settings.md: {missing:?}");
    }
    /// Every shortcut action is named in a written topic too (what it does, not only its key).
    #[test]
    fn every_shortcut_is_explained() {
        let all = all_text();
        let missing: Vec<&str> = crate::core::keymap::DEFAULTS.iter().map(|a| a.1).filter(|t| !all.contains(t.split(" (").next().unwrap_or(t))).collect();
        assert!(missing.is_empty(), "explain these shortcuts in native/manual/*.md: {missing:?}");
    }
    /// The manual was checked for this version (bump manual/CHECKED after checking every topic against the release).
    #[test]
    fn the_manual_was_checked_for_this_release() {
        // scripts/release.sh and the release build set TERN_RELEASE_VERSION; otherwise it is a version at all
        let c = CHECKED.trim();
        assert!(c.split('.').count() == 3 && c.split('.').all(|x| x.parse::<u32>().is_ok()), "native/manual/CHECKED: a version like 0.3.2");
        if let Ok(want) = std::env::var("TERN_RELEASE_VERSION") { assert_eq!(c, want.trim_start_matches('v'), "check every topic of native/manual against this release, then write its version in native/manual/CHECKED"); }
    }
    #[test]
    fn help_has_an_index_topics_and_search() {
        let km = crate::core::keymap::build(&Default::default());
        assert!(help("", "", &km).contains("databases"));
        assert!(help("shortcuts", "", &km).contains("Search Everywhere"));
        assert!(help("", "capacitor android", &km).to_lowercase().contains("android"));
        assert!(help("nope", "", &km).starts_with("No topic"));
    }
}
