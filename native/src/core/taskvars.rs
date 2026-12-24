//! `${…}` in a project's Run tasks (0.18.1). A command goes to a shell, where a name nobody set is simply empty:
//! `rm -rf ${folder}/dist` would then be `rm -rf /dist`. So every `${name}` is one of these, or the task is not run:
//!
//! - a name Tern knows: `${projectFolder}`, and what other editors' files call it (`${workspaceFolder}`,
//!   `${workspaceRoot}`, `${cwd}`), `${workspaceFolderBasename}`, `${userHome}`, `${pathSeparator}`, `${env:NAME}`;
//!   put in as one word, whatever quotes it stands in (a folder's name may have spaces);
//! - the shell's own, left to it: a name in capitals (`${HOME}`), one set in the environment, in the task's `env` or in
//!   the command itself (`for f in …; do … ${f}`), and one with a default (`${port:-80}`).
//!
//! `\${name}` is left as written, and so is what is no variable at all (`${a.b}` in a script given to a program).
use std::collections::HashSet;

/// What `${…}` may use besides the names Tern knows.
pub struct Vars<'a> { pub root: &'a str, /** set by the task itself (its `env`) */ pub set: HashSet<&'a str>, /** where a name may be set too */ pub command: &'a str }

enum Is { /** this text */ Text(String), /** the shell's variable of this name */ Env(String), /** the shell's own: as written */ Shell }
#[derive(Clone, Copy, PartialEq)]
enum In { Plain, Single, Double }

/// A word for the shell, quoted when it must be.
pub fn quote(s: &str) -> String { if s.is_empty() || s.chars().any(|c| c.is_whitespace() || "\"'$`\\|&;<>()*?!#~{}[]".contains(c)) { format!("'{}'", s.replace('\'', "'\\''")) } else { s.to_string() } }
fn word(c: char) -> bool { c.is_ascii_alphanumeric() || c == '_' }
/// Whether text of a command gives `name` a value: `name=…`, `for name in`, `read name`, `getopts … name`.
fn sets(command: &str, name: &str) -> bool {
    command.match_indices(name).any(|(i, _)| {
        let (before, after) = (&command[..i], &command[i + name.len()..]);
        if before.ends_with(word) || before.ends_with(['$', '{']) || after.starts_with(word) { return false }
        let line = before.rsplit(['\n', ';', '&', '|', '(']).next().unwrap_or("");
        // (`let x = 1`, `x => …`: a script given to a program)
        after.starts_with('=') || after.trim_start().starts_with('=') || line.trim_end().ends_with("for") && after.trim_start().starts_with("in") || line.split_whitespace().any(|w| matches!(w, "read" | "getopts"))
    })
}
impl Vars<'_> {
    fn known(&self, name: &str) -> Option<String> {
        let root = self.root.trim_end_matches('/');
        Some(match name {
            "projectFolder" | "workspaceFolder" | "workspaceRoot" | "cwd" => root.to_string(),
            "workspaceFolderBasename" => root.rsplit('/').next().unwrap_or("").to_string(),
            "userHome" => crate::core::lsp_recipes::home(),
            "pathSeparator" | "/" => "/".into(),
            _ => return None,
        })
    }
    fn mine(&self, name: &str) -> bool { self.set.contains(name) || sets(self.command, name) }
    /// The `${…}` that `s` starts with: what it is, and its length (0: none, the `$` is only text).
    fn at(&self, s: &str) -> Result<(Is, usize), String> {
        let Some(body) = s.strip_prefix("${") else { return Ok((Is::Shell, 0)) };
        let whole = |n: usize| body[n..].find('}').map(|i| n + i + 3).unwrap_or(s.len());
        if body.starts_with("/}") { return Ok((Is::Text("/".into()), 4)) }
        let name = &body[..body.find(|c| !word(c)).unwrap_or(body.len())]; let rest = &body[name.len()..];
        // `${1}`, `${#list}`, `${@}`: the shell's
        if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) { return Ok((Is::Shell, 0)) }
        let no = |s: &str| Err(format!("{s} is not a name Tern knows"));
        if rest.starts_with('}') {
            if self.mine(name) { return Ok((Is::Shell, name.len() + 3)) }
            if let Some(v) = self.known(name) { return Ok((Is::Text(v), name.len() + 3)) }
            if !name.contains(|c: char| c.is_ascii_lowercase()) || std::env::var_os(name).is_some() || matches!(name, "http_proxy" | "https_proxy" | "all_proxy" | "no_proxy" | "ftp_proxy") { return Ok((Is::Shell, name.len() + 3)) }
            return no(&format!("${{{name}}}"));
        }
        let gives = [":-", ":=", ":?", ":+", "-", "=", "?", "+"].iter().any(|o| rest.starts_with(o));
        if let Some(what) = rest.strip_prefix(':').filter(|_| !gives && matches!(name, "env" | "config" | "command" | "input" | "extensionInstallFolder")) {
            let n = whole(name.len()); let v = &what[..what.find('}').unwrap_or(what.len())];
            if name == "env" && !v.is_empty() && !v.starts_with(|c: char| c.is_ascii_digit()) && v.chars().all(word) { return Ok((Is::Env(v.to_string()), n)) }
            return no(&s[..n]);
        }
        if !rest.starts_with([':', '-', '=', '?', '+', '%', '#', '/', '^', ',', '[', '@']) { return Ok((Is::Shell, 0)) }
        // one of Tern's names is not in the shell: `${projectFolder%/}` would be empty there
        if self.mine(name) || self.known(name).is_none() && (gives || !name.contains(|c: char| c.is_ascii_lowercase()) || std::env::var_os(name).is_some()) { return Ok((Is::Shell, 0)) }
        no(&s[..whole(name.len())])
    }
    /// A command with its `${…}` put in.
    pub fn command(&self, s: &str) -> Result<String, String> {
        let (mut out, mut i, mut on) = (String::with_capacity(s.len()), 0, In::Plain);
        while let Some(c) = s[i..].chars().next() {
            if c == '\\' && on != In::Single { out.push(c); i += 1; if let Some(n) = s[i..].chars().next() { out.push(n); i += n.len_utf8(); } continue }
            match c { '\'' if on != In::Double => on = if on == In::Single { In::Plain } else { In::Single }, '"' if on != In::Single => on = if on == In::Double { In::Plain } else { In::Double }, _ => {} }
            let (is, n) = if c == '$' { self.at(&s[i..])? } else { (Is::Shell, 0) };
            match (is, on) {
                (Is::Shell, _) => { let n = n.max(c.len_utf8()); out.push_str(&s[i..i + n]); i += n; continue }
                (Is::Text(v), In::Plain) => out.push_str(&quote(&v)),
                (Is::Text(v), In::Single) => out.push_str(&v.replace('\'', "'\\''")),
                (Is::Text(v), In::Double) => for c in v.chars() { if "\\\"$`".contains(c) { out.push('\\'); } out.push(c) },
                (Is::Env(v), In::Single) => { out.push_str("'\"${"); out.push_str(&v); out.push_str("}\"'"); }
                (Is::Env(v), _) => { out.push_str("${"); out.push_str(&v); out.push('}'); }
            }
            i += n;
        }
        Ok(out)
    }
    /// A folder or a value of `env` as one word of the shell: `pre` before it when it is no absolute path.
    pub fn one(&self, s: &str, pre: &str) -> Result<String, String> {
        // (text, whether it is the shell's variable)
        let (mut parts, mut i): (Vec<(String, bool)>, usize) = (vec![(String::new(), false)], 0);
        while let Some(c) = s[i..].chars().next() {
            let (is, n) = if c == '$' { self.at(&s[i..])? } else { (Is::Shell, 0) };
            match is {
                Is::Shell if n == 0 => { parts.last_mut().unwrap().0.push(c); i += c.len_utf8(); continue }
                Is::Text(v) => parts.last_mut().unwrap().0.push_str(&v),
                Is::Shell => { parts.push((s[i..i + n].to_string(), true)); parts.push((String::new(), false)); }
                Is::Env(v) => { parts.push((format!("${{{v}}}"), true)); parts.push((String::new(), false)); }
            }
            i += n;
        }
        if !(parts[0].0.starts_with('/') || parts[0].0.is_empty() && parts.len() > 1) { parts[0].0.insert_str(0, pre); }
        if parts.len() == 1 { return Ok(quote(&parts[0].0)) }
        Ok(parts.into_iter().filter(|p| !p.0.is_empty()).map(|(t, shell)| if shell { format!("\"{t}\"") } else { quote(&t) }).collect())
    }
}

/// What stands for a task that is not run: a command that only says why and fails, so whatever would run it (a tab, a
/// chain, an older Tern) stops there. `refused` gives the reason again.
pub fn refusal(why: &str) -> String { format!("{{ echo 'Not run: {}' >&2; false; }}", why.replace('\'', "'\\''").replace('\n', " ")) }
pub fn refused(command: &str) -> Option<String> { command.strip_prefix("{ echo 'Not run: ").and_then(|c| c.strip_suffix("' >&2; false; }")).map(|w| w.replace("'\\''", "'")) }

#[cfg(test)]
mod tests {
    use super::*;
    fn vars<'a>(root: &'a str, command: &'a str) -> Vars<'a> { Vars { root, set: HashSet::new(), command } }
    fn cmd(root: &str, c: &str) -> Result<String, String> { vars(root, c).command(c) }

    /// (0.18.1) `rm -rf ${workspaceFolder}/dist` in `.tern/tasks.json` was `rm -rf /dist`.
    #[test]
    fn every_name_of_the_projects_folder_is_known() {
        for n in ["projectFolder", "workspaceFolder", "workspaceRoot", "cwd"] { assert_eq!(cmd("/p/shop/", &format!("rm -rf ${{{n}}}/dist")).unwrap(), "rm -rf /p/shop/dist"); }
        assert_eq!(cmd("/p/shop", "echo ${workspaceFolderBasename}${/}a${pathSeparator}b").unwrap(), "echo shop/a/b");
        assert_eq!(cmd("/p/shop", "x ${userHome}/y").unwrap(), format!("x {}/y", quote(&crate::core::lsp_recipes::home())));
    }
    /// A folder's name with spaces or signs stays one word, in any quotes: checked with a real shell.
    #[test]
    fn a_folder_with_spaces_is_one_word() {
        let root = "/p/it's my $HOME \"x\"";
        for c in ["printf '[%s]' ${projectFolder}/dist", "printf '[%s]' \"${projectFolder}/dist\"", "printf '[%s]' '${projectFolder}/dist'"] {
            let o = std::process::Command::new("/bin/sh").args(["-c", &cmd(root, c).unwrap()]).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&o.stdout), format!("[{root}/dist]"), "{c}");
        }
    }
    #[test]
    fn a_name_nobody_knows_is_never_run_as_empty() {
        for c in ["rm -rf ${workspaceFoldr}/dist", "rm -rf \"${file}\"", "x '${dir}'", "x ${config:out.dir}/a", "x ${input:name}", "x ${command:pick}", "x ${workspaceFolder:api}/a", "x ${projectFolder%/}", "x ${out%/}", "x ${env:}", "echo ${dirs}; dir=1", "echo ${folder"] {
            let e = cmd("/p", c); if c == "echo ${folder" { assert_eq!(e.unwrap(), c, "not closed: the shell says so itself"); continue }
            let e = e.unwrap_err(); assert!(e.contains("${") && e.contains("Tern"), "{c}: {e}");
        }
    }
    /// The shell's own stay as they are written.
    #[test]
    fn the_shells_own_variables_still_work() {
        for c in ["echo ${HOME}/x $HOME ${PATH%%:*}", "for f in *.js; do echo ${f} ${f%.js}; done", "v=$(cat VERSION); echo ${v}", "cat x | while read -r name; do echo \"${name}\"; done", "echo ${port:-80} ${1} ${#} ${@}", "echo \\${file}", "node -e 'console.log(`${a.b}`)'", "node -e 'const n = 1; console.log(`${n}`)'", "echo it costs 5$", "echo ünï ${HOME}"] { assert_eq!(cmd("/p", c).unwrap(), c); }
        let c = "echo ${mode}"; assert_eq!(Vars { root: "/p", set: ["mode"].into(), command: c }.command(c).unwrap(), c);
        assert_eq!(cmd("/p", "a ${env:FOO} \"${env:FOO}\" '${env:FOO}/x'").unwrap(), "a ${FOO} \"${FOO}\" ''\"${FOO}\"'/x'");
    }
    #[test]
    fn a_folder_or_a_value_is_one_word() {
        let v = vars("/a b", "");
        assert_eq!(v.one("web", "/a b/").unwrap(), "'/a b/web'"); assert_eq!(v.one("${workspaceFolder}/web", "/a b/").unwrap(), "'/a b/web'");
        assert_eq!(v.one("${HOME}/x y", "/a b/").unwrap(), "\"${HOME}\"'/x y'"); assert_eq!(v.one("${env:OUT}", "").unwrap(), "\"${OUT}\"");
        assert_eq!(v.one("dev", "").unwrap(), "dev"); assert_eq!(v.one("", "").unwrap(), "''"); assert!(v.one("${nope}/x", "").is_err());
    }
    #[test]
    fn a_refusal_says_why_and_fails() {
        let why = "it's ${x}, `y` and $(z)"; let c = refusal(why);
        let o = std::process::Command::new("/bin/sh").args(["-c", &format!("{c} && echo went on")]).output().unwrap();
        assert!(!o.status.success() && o.stdout.is_empty()); assert_eq!(String::from_utf8_lossy(&o.stderr), format!("Not run: {why}\n"));
        assert_eq!(refused(&c).unwrap(), why); assert!(refused("npm start").is_none());
    }
}
