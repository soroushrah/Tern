//! (0.14.0) One way to compare models and efforts. Tern is given a model in many spellings: an alias ("opus"), a full id
//! ("claude-opus-5-5"), a dated id ("claude-haiku-4-5-20251001"), with a suffix ("opus[1m]"); Claude Code's /model list
//! (list_models) gives each row a `value` ("default", "opus", a full id) and the model it runs (`resolvedModel`), and
//! reports the model that really ran (init and each turn's result). Every place that asks "is this the current model?"
//! (the /model screen and list, the chips, tern_sessions, the team list) asks it here, so an alias and its full id are
//! the same model and Default is ticked only when nothing else was chosen.

/// A model as compared: lowercase, no "[1m]"-style suffix, no "claude-" prefix, no trailing date.
pub fn norm(m: &str) -> String {
    let m = m.trim().to_lowercase();
    let m = match m.find('[') { Some(i) => m[..i].to_string(), None => m };
    let m = m.trim_start_matches("claude-").to_string();
    // a dated id: "haiku-4-5-20251001" → "haiku-4-5"
    match m.rsplit_once('-') { Some((a, d)) if d.len() == 8 && d.chars().all(|c| c.is_ascii_digit()) => a.to_string(), _ => m }
}
/// Default (nothing chosen): empty, or Claude Code's own word for it.
pub fn is_default(m: &str) -> bool { let n = norm(m); n.is_empty() || n == "default" }
/// The family of a model ("opus", "sonnet", "haiku", "fable"), when it says one.
pub fn family(m: &str) -> Option<&'static str> { let n = norm(m); ["opus", "sonnet", "haiku", "fable"].into_iter().find(|f| n == *f || n.starts_with(&format!("{f}-"))) }

/// One row of the /model list: its value ("" or "default" for Default) and the model it runs, when Claude Code says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row { pub value: String, pub resolved: Option<String> }
impl Row {
    pub fn of(v: &serde_json::Value) -> Row { Row { value: v["value"].as_str().unwrap_or("").to_string(), resolved: v["resolvedModel"].as_str().map(str::to_string).filter(|s| !s.is_empty()) } }
    fn runs(&self, m: &str) -> bool { let n = norm(m); norm(&self.value) == n || self.resolved.as_deref().is_some_and(|r| norm(r) == n) }
}

/// Which row is the current model: the one the person chose (`pref`: an alias, a full id, with a suffix), matched by its
/// value first and else by the model it runs; with nothing chosen, the row of the model that really runs (`running`,
/// as Claude Code reported it) when it is not Default's, else Default.
pub fn current_row(rows: &[Row], pref: Option<&str>, running: Option<&str>) -> Option<usize> {
    let default_row = rows.iter().position(|r| is_default(&r.value));
    match pref.filter(|p| !is_default(p)) {
        Some(p) => {
            if let Some(i) = rows.iter().position(|r| r.value.trim().eq_ignore_ascii_case(p.trim())) { return Some(i) }
            if let Some(i) = rows.iter().position(|r| !is_default(&r.value) && norm(&r.value) == norm(p)) { return Some(i) }
            if let Some(i) = rows.iter().position(|r| !is_default(&r.value) && r.runs(p)) { return Some(i) }
            // an alias the list does not have as a value (an older list of full ids): the row of the model that runs, if
            // it is of that family, else the newest of the family (the list puts it first)
            let fam = family(p)?;
            if norm(p) == fam {
                if let Some(run) = running { if family(run) == Some(fam) { if let Some(i) = rows.iter().position(|r| !is_default(&r.value) && r.runs(run)) { return Some(i) } } }
                return rows.iter().position(|r| !is_default(&r.value) && family(&r.value) == Some(fam))
            }
            None
        }
        None => {
            let run = running.filter(|r| !is_default(r));
            match (run, default_row) {
                (Some(run), Some(d)) if rows[d].resolved.as_deref().is_some_and(|x| norm(x) != norm(run)) => rows.iter().position(|r| !is_default(&r.value) && r.runs(run)).or(Some(d)),
                (_, d) => d,
            }
        }
    }
}

/// The same model, whatever the spelling (an alias matches its own family's models only through a list: here, only an
/// alias against an alias or a full id against a full id, suffixes and dates ignored).
pub fn same(a: &str, b: &str) -> bool { if is_default(a) || is_default(b) { return is_default(a) && is_default(b) } norm(a) == norm(b) }

/// An effort as compared ("" and "default" are Default; case ignored).
pub fn norm_effort(e: &str) -> String { let e = e.trim().to_lowercase(); if e == "default" { String::new() } else { e } }
pub fn same_effort(a: &str, b: &str) -> bool { norm_effort(a) == norm_effort(b) }

/// The model to show for a session: what really ran (Claude Code's report) when known, else what was chosen.
pub fn shown(running: Option<&str>, pref: Option<&str>) -> Option<String> {
    running.filter(|r| !r.trim().is_empty()).or(pref.filter(|p| !p.trim().is_empty())).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Claude Code 2.1.351's list_models answer, as it really comes (values and resolvedModel; descriptions left out).
    fn real_list() -> Vec<Row> {
        let v: serde_json::Value = serde_json::from_str(include_str!("../../tests/claude-cli/list_models_values.json")).unwrap();
        v["models"].as_array().unwrap().iter().map(Row::of).collect()
    }
    fn value(rows: &[Row], i: Option<usize>) -> Option<&str> { i.map(|i| rows[i].value.as_str()) }

    #[test]
    fn spellings_of_one_model_are_the_same() {
        assert_eq!(norm("claude-opus-5-5[1m]"), "opus-5-5");
        assert_eq!(norm("claude-haiku-4-5-20251001"), "haiku-4-5");
        assert!(same("claude-opus-5-5", "opus-5-5[1m]") && same("", "default") && !same("opus", ""));
        assert_eq!(family("claude-opus-5-5"), Some("opus")); assert_eq!(family("opus[1m]"), Some("opus")); assert_eq!(family("my-model"), None);
        assert!(same_effort("", "Default") && same_effort("HIGH", "high") && !same_effort("high", "max"));
    }

    #[test]
    fn the_model_list_ticks_what_was_chosen_and_what_runs() {
        let rows = real_list();
        // started with "opus" (the owner's report: Default was ticked)
        assert_eq!(value(&rows, current_row(&rows, Some("opus"), None)), Some("opus"));
        assert_eq!(value(&rows, current_row(&rows, Some("opus"), Some("claude-opus-5-5"))), Some("opus"));
        // a full id, a suffix
        assert_eq!(value(&rows, current_row(&rows, Some("claude-opus-5-5"), None)), Some("opus"));
        assert_eq!(value(&rows, current_row(&rows, Some("opus[1m]"), Some("claude-opus-5-5[1m]"))), Some("opus"));
        assert_eq!(value(&rows, current_row(&rows, Some("claude-sonnet-5"), None)), Some("claude-sonnet-5"));
        assert_eq!(value(&rows, current_row(&rows, Some("claude-haiku-4-5"), None)), Some("claude-haiku-4-5-20251001"));
        // nothing chosen: Default, unless another model really runs
        assert_eq!(value(&rows, current_row(&rows, None, None)), Some("default"));
        assert_eq!(value(&rows, current_row(&rows, Some(""), Some("claude-opus-5-5"))), Some("default"));
        assert_eq!(value(&rows, current_row(&rows, None, Some("claude-sonnet-5-5"))), Some("sonnet"));
        // after a tap on Sonnet (pref "sonnet") while Opus still answered the last message: Sonnet
        assert_eq!(value(&rows, current_row(&rows, Some("sonnet"), Some("claude-opus-5-5"))), Some("sonnet"));
        // a model the list does not have: nothing ticked (never Default)
        assert_eq!(current_row(&rows, Some("my-model-x"), None), None);
        // an older list of full ids only (Tern's built-in one): an alias ticks its family's row
        let old = vec![Row { value: "".into(), resolved: None }, Row { value: "claude-fable-5-2".into(), resolved: None }, Row { value: "claude-opus-5-5".into(), resolved: None }];
        assert_eq!(value(&old, current_row(&old, Some("opus"), None)), Some("claude-opus-5-5"));
        assert_eq!(value(&old, current_row(&old, None, Some("claude-opus-5-5"))), Some(""), "Default when it says nothing of what it runs");
    }
}
