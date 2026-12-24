//! `${…}` in a project's Run tasks (0.18.1). There are two kinds, told apart by the name alone:
//!
//! - the names an editor defines (`${workspaceFolder}`, `${file}`, `${env:NAME}`, …: a fixed list). No shell knows them,
//!   so `rm -rf ${fileDirname}/build` would be `rm -rf /build`: Tern puts them in, wherever they stand (in quotes, a
//!   here-document), or does not run the task and says why. One the command uses as a variable of its own
//!   (`for file in *; do echo ${file}`) is the shell's;
//! - every other one is the shell's and goes to it as it is written, as in a terminal: a name that is not set is empty,
//!   and `${out:?}` stops there. A shell's text is never judged here.
//!
//! What is put in stays one word, whatever quotes it stands in (a folder's name may have spaces). `\${name}` is left as
//! written.
use std::collections::HashSet;

/// Where a task's `${…}` stand. `set`: variables the task gives itself (its `env`).
pub struct Vars<'a> { pub root: &'a str, pub set: HashSet<&'a str> }

/// The names editors define.
const NAMES: [&str; 23] = ["projectFolder", "workspaceFolder", "workspaceFolderBasename", "workspaceRoot", "workspaceRootFolderName", "cwd", "userHome", "file", "fileWorkspaceFolder", "fileWorkspaceFolderBasename",
    "relativeFile", "relativeFileDirname", "fileBasename", "fileBasenameNoExtension", "fileExtname", "fileDirname", "fileDirnameBasename", "lineNumber", "columnNumber", "selectedText", "execPath", "pathSeparator", "defaultBuildTask"];
/// … and those with something behind a colon (`${env:NAME}`).
const KINDS: [&str; 5] = ["env", "config", "input", "command", "extensionInstallFolder"];

enum Is { /** this text */ Text(String), /** the shell's variable of this name */ Env(String), /** the shell's, or no variable: as written */ Shell }

/// A word for the shell, quoted when it must be.
pub fn quote(s: &str) -> String { if s.is_empty() || s.chars().any(|c| c.is_whitespace() || "\"'$`\\|&;<>()*?!#~{}[]".contains(c)) { format!("'{}'", s.replace('\'', "'\\''")) } else { s.to_string() } }
fn word(c: char) -> bool { c.is_ascii_alphanumeric() || c == '_' }
fn escaped(v: &str, signs: &str) -> String { let mut out = String::new(); for c in v.chars() { if signs.contains(c) { out.push('\\'); } out.push(c); } out }

/// Whether a command gives this name a value itself: `file=…`, `for file in …`, `read file`; also a script in it
/// (`const file = …`). A flag (`--file=…`) is none.
fn sets(command: &str, name: &str) -> bool {
    without_flags(&command.replace("\\\n", " ")).split([';', '&', '|', '(', ')', '\n', '`']).any(|cmd| {
        let w: Vec<&str> = cmd.split(|c: char| c.is_whitespace() || c == '\'' || c == '"').filter(|w| !w.is_empty()).collect();
        w.iter().enumerate().any(|(i, w1)| {
            let Some(r) = w1.strip_prefix(name) else { return false };
            let r = if r.starts_with('[') { r.split_once(']').map(|x| x.1).unwrap_or("") } else { r };
            if r.is_empty() { return i > 0 && matches!(w[i - 1], "for" | "select" | "const" | "let" | "var") || w[..i].iter().any(|x| matches!(*x, "read" | "mapfile" | "readarray" | "getopts")) }
            r.starts_with("+=") || r.starts_with('=') && !r.starts_with("==")
        })
    })
}
/// A command without its flags, each with what is glued to it (`--x="a b"`).
fn without_flags(s: &str) -> String {
    let (mut out, mut it) = (String::new(), s.chars().peekable());
    while let Some(c) = it.next() {
        if c != '-' || out.ends_with(|p: char| !p.is_whitespace() && !";&|()`'\"".contains(p)) { out.push(c); continue }
        let mut open = None;
        while let Some(&x) = it.peek() {
            match open { None if x.is_whitespace() || ";&|()".contains(x) => break, None if x == '\'' || x == '"' => open = Some(x), Some(q) if x == q => open = None, _ => {} }
            it.next(); if x == '\\' { it.next(); }
        }
        out.push(' ');
    }
    out
}

/// Where in a command something is put in: only how it is written there depends on it.
#[derive(Clone, Copy, PartialEq)]
enum In { /** outside quotes, up to this sign (`$( … )`, backquotes); true: a sum, `(( … ))` */ Open(Option<char>, bool), Double, Single, /** `$'…'` */ Ansi, /** `# …` */ Note }

impl Vars<'_> {
    fn known(&self, name: &str) -> Option<String> {
        let root = match self.root.trim_end_matches('/') { "" => self.root, r => r };
        Some(match name {
            "projectFolder" | "workspaceFolder" | "workspaceRoot" | "cwd" => root.to_string(),
            "workspaceFolderBasename" | "workspaceRootFolderName" => root.rsplit('/').next().unwrap_or("").to_string(),
            "userHome" => crate::core::lsp_recipes::home(),
            "pathSeparator" => "/".into(),
            _ => return None,
        })
    }
    /// The `${…}` that `s` starts with, and its length (0: as written). `own`: whether the shell has this name.
    fn at(&self, s: &str, own: impl Fn(&str) -> bool) -> Result<(Is, usize), String> {
        let Some(body) = s.strip_prefix("${") else { return Ok((Is::Shell, 0)) };
        if body.starts_with("/}") { return Ok((Is::Text("/".into()), 4)) }
        let name = &body[..body.find(|c| !word(c)).unwrap_or(body.len())]; let rest = &body[name.len()..];
        let n = rest.find('}').map(|i| name.len() + i + 3).unwrap_or(s.len());
        let no = |why: &str| Err(format!("Tern cannot fill in {} in a task{why}", &s[..n]));
        if let Some(what) = rest.strip_prefix(':').filter(|w| KINDS.contains(&name) && w.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_' || c == '}')) {
            let v = &what[..what.find('}').unwrap_or(what.len())];
            return if name == "env" && !v.is_empty() && v.chars().all(word) { Ok((Is::Env(v.to_string()), n)) } else { no("") }
        }
        if !NAMES.contains(&name) || self.set.contains(name) || own(name) { return Ok((Is::Shell, 0)) }
        if rest.starts_with('}') { return match self.known(name) { Some(v) if !v.is_empty() => Ok((Is::Text(v), n)), Some(_) => no(": it is empty"), None => no("") } }
        // (`${projectFolder%/}` would be empty in the shell; `${file.name}` is a script's)
        if rest.starts_with([':', '-', '=', '?', '+', '%', '#', '/', '^', ',', '[', '@']) { no("") } else { Ok((Is::Shell, 0)) }
    }
    /// Text with its `${…}` put in as `put` writes them.
    fn text(&self, s: &str, own: &dyn Fn(&str) -> bool, put: &dyn Fn(Is) -> Result<String, String>) -> Result<String, String> {
        let (mut out, mut i) = (String::new(), 0);
        while let Some(c) = s[i..].chars().next() {
            if c == '\\' { out.push(c); i += 1; if let Some(n) = s[i..].chars().next() { out.push(n); i += n.len_utf8(); } continue }
            match self.at(&s[i..], own)? { (Is::Shell, _) => { out.push(c); i += c.len_utf8(); } (is, n) => { out.push_str(&put(is)?); i += n; } }
        }
        Ok(out)
    }
    /// A command with its `${…}` put in. Its quotes are followed only to write what is put in as one word there.
    pub fn command(&self, s: &str) -> Result<String, String> {
        let own = |name: &str| sets(s, name);
        let (mut out, mut i) = (String::with_capacity(s.len()), 0);
        let mut on = vec![In::Open(None, false)];
        let mut docs: Vec<(String, bool, bool)> = vec![]; // (here-documents begun on this line: the end, in quotes, `<<-`)
        while let Some(c) = s[i..].chars().next() {
            let (rest, now) = (&s[i..], *on.last().unwrap_or(&In::Open(None, false)));
            // (a quote ends single quotes, whatever stands before it)
            if c == '\\' && now != In::Note { out.push(c); i += 1; if let Some(n) = s[i..].chars().next().filter(|n| now != In::Single || *n != '\'') { out.push(n); i += n.len_utf8(); } continue }
            if c == '\n' && matches!(now, In::Open(..)) && !docs.is_empty() {
                // the text of here-documents: up to the line that is its end, and without quotes
                for (end, quoted, dash) in docs.drain(..) {
                    out.push('\n'); i = (i + 1).min(s.len());
                    let n = s[i..].split('\n').take_while(|l| (if dash { l.trim_start_matches('\t') } else { l }) != end).map(|l| l.len() + 1).sum::<usize>().min(s.len() - i);
                    out.push_str(&self.text(&s[i..i + n], &own, &|is| match is {
                        Is::Text(v) => Ok(if quoted { v } else { escaped(&v, "\\$`") }), Is::Env(v) if !quoted => Ok(format!("${{{v}}}")),
                        Is::Env(v) => Err(format!("Tern cannot fill in ${{env:{v}}} in a here-document whose end is in quotes")), Is::Shell => Ok(String::new()) })?);
                    i += n; let line = s[i..].split('\n').next().unwrap_or(""); out.push_str(line); i += line.len();
                }
                continue
            }
            let (is, n) = self.at(rest, own)?;
            let mut take = 1;
            match (is, now) {
                (Is::Text(v), In::Open(..) | In::Note) => out.push_str(&quote(&v)),
                (Is::Text(v), In::Double) => out.push_str(&escaped(&v, "\\\"$`")),
                (Is::Text(v), In::Single) => out.push_str(&v.replace('\'', "'\\''")),
                (Is::Text(v), In::Ansi) => out.push_str(&escaped(&v, "\\'")),
                (Is::Env(v), In::Single) => out.push_str(&format!("'\"${{{v}}}\"'")),
                (Is::Env(v), In::Ansi) => out.push_str(&format!("'\"${{{v}}}\"$'")),
                (Is::Env(v), _) => out.push_str(&format!("${{{v}}}")),
                (Is::Shell, In::Single | In::Ansi) => if c == '\'' { on.pop(); },
                (Is::Shell, In::Note) => if c == '\n' { on.pop(); continue },
                (Is::Shell, In::Double) => match c { '"' => { on.pop(); } '`' => on.push(In::Open(Some('`'), false)), '$' if rest.starts_with("$(") => { on.push(In::Open(Some(')'), false)); take = 2; } _ => {} },
                (Is::Shell, In::Open(close, sum)) => {
                    let begins = s[..i].chars().next_back().is_none_or(|p| p.is_whitespace() || ";&|()`".contains(p));
                    match c {
                        _ if Some(c) == close => { on.pop(); }
                        '\'' => on.push(In::Single), '"' => on.push(In::Double), '`' => on.push(In::Open(Some('`'), false)),
                        '$' if rest.starts_with("$'") => { on.push(In::Ansi); take = 2; }
                        '(' => on.push(In::Open(Some(')'), sum || s[..i].ends_with('('))),
                        '#' if begins => on.push(In::Note),
                        '<' if rest.starts_with("<<<") => take = 3,
                        '<' if rest.starts_with("<<") && !sum => {
                            let dash = rest[2..].starts_with('-'); let from = 2 + dash as usize; let from = from + (rest[from..].len() - rest[from..].trim_start_matches([' ', '\t']).len());
                            take = from + rest[from..].find(|c: char| c.is_whitespace() || ";&|()<>".contains(c)).unwrap_or(rest.len() - from);
                            let raw = &rest[from..take]; let end: String = raw.chars().filter(|c| !"'\"\\".contains(*c)).collect();
                            if !end.is_empty() { docs.push((end, raw.contains(['\'', '"', '\\']), dash)); }
                        }
                        _ => {}
                    }
                }
            }
            if n > 0 { i += n; continue }
            let take = take.max(c.len_utf8()).min(s.len() - i); out.push_str(&s[i..i + take]); i += take;
        }
        Ok(out)
    }
    /// A folder or a value of `env` as one word of the shell: `pre` before it when it is no absolute path.
    pub fn one(&self, s: &str, pre: &str) -> Result<String, String> {
        // (text, whether it is the shell's variable)
        let (mut parts, mut i): (Vec<(String, bool)>, usize) = (vec![(String::new(), false)], 0);
        while let Some(c) = s[i..].chars().next() {
            let (is, mut n) = self.at(&s[i..], |_| false)?;
            let shells = match is {
                Is::Text(v) => { parts.last_mut().unwrap().0.push_str(&v); i += n; continue }
                Is::Env(v) => format!("${{{v}}}"),
                // `${port}`, `${port:-80}`: to its own `}`, with what stands in it
                Is::Shell if s[i..].strip_prefix("${").is_some_and(|b| b.starts_with(|c: char| word(c) && !c.is_ascii_digit()) && b.trim_start_matches(word).starts_with(['}', ':', '-', '=', '?', '+', '%', '#', '/', '^', ',', '[', '@'])) => {
                    n = param_end(&s[i..]).ok_or_else(|| format!("{} has no }}", &s[i..]))?;
                    let t = self.text(&s[i + 2..i + n - 1], &|_| false, &|is| Ok(match is { Is::Text(v) => escaped(&v, "\\\"$`}"), Is::Env(v) => format!("${{{v}}}"), Is::Shell => String::new() }))?;
                    format!("${{{t}}}")
                }
                Is::Shell => { parts.last_mut().unwrap().0.push(c); i += c.len_utf8(); continue }
            };
            parts.push((shells, true)); parts.push((String::new(), false)); i += n;
        }
        if !(parts[0].0.starts_with('/') || parts[0].0.is_empty() && parts.len() > 1) { parts[0].0.insert_str(0, pre); }
        if parts.len() == 1 { return Ok(quote(&parts[0].0)) }
        Ok(parts.into_iter().filter(|p| !p.0.is_empty()).map(|(t, shell)| if shell { format!("\"{t}\"") } else { quote(&t) }).collect())
    }
}
/// Where the `${…}` that `s` starts with ends (behind its own `}`).
fn param_end(s: &str) -> Option<usize> {
    let (mut open, mut skip) = (0, false);
    for (i, c) in s.char_indices() {
        if skip { skip = false; continue }
        match c { '\\' => skip = true, '{' if s[..i].ends_with('$') => open += 1, '}' => { open -= 1; if open == 0 { return Some(i + 1) } } _ => {} }
    }
    None
}
/// A command line another machine's Tern made: one that may still have a `${name}` in it (an older Tern put none in) is
/// filled in or refused here, as one of this machine is.
pub fn checked(root: &str, command: &str) -> String {
    if !command.contains("${") || refused(command).is_some() { return command.to_string() }
    Vars { root, set: HashSet::new() }.command(command).unwrap_or_else(|why| refusal(&why))
}

/// What stands for a task that is not run: a command that only says why and fails, so whatever would run it (a tab, a
/// chain, an older Tern) stops there. `refused` gives the reason again.
pub fn refusal(why: &str) -> String { format!("{{ echo 'Not run: {}' >&2; false; }}", why.replace('\'', "'\\''").replace('\n', " ")) }
pub fn refused(command: &str) -> Option<String> { command.strip_prefix("{ echo 'Not run: ").and_then(|c| c.strip_suffix("' >&2; false; }")).map(|w| w.replace("'\\''", "'")) }

#[cfg(test)]
mod tests {
    use super::*;
    fn vars(root: &str) -> Vars<'_> { Vars { root, set: HashSet::new() } }
    fn cmd(root: &str, c: &str) -> Result<String, String> { vars(root).command(c) }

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
    /// A name an editor defines is put in or the task is not run, wherever it stands: no shell knows it.
    #[test]
    fn an_editors_name_is_filled_in_or_refused() {
        for c in ["rm -rf ${fileDirname}/build", "bash -c 'rm -rf ${fileDirname}/build'", "rm -rf \"${file}\"", "x ${config:out.dir}/a", "x ${input:name}", "x '${command:pick}'", "x ${workspaceFolder:api}/a", "x ${projectFolder%/}", "x ${env:}", "x ${relativeFile} ${lineNumber}", "cat <<'EOF'\n${file}\nEOF", "cat <<'EOF'\n${env:A}\nEOF",
            "x \"$(cat ${selectedText})\"", "rm -rf ${file}/x && vite build --file=dist", "x --args=\"a file=1\"; rm -rf ${file}/x", "echo file; rm -rf ${file}/x", "[ \"$a\" == file ] && rm -rf ${file}/x"] {
            let e = cmd("/p", c).unwrap_err(); assert!(e.contains("${") && e.contains("Tern"), "{c}: {e}");
        }
        assert!(cmd("/", "x ${workspaceFolderBasename}").unwrap_err().contains("empty")); assert_eq!(cmd("/", "ls ${workspaceFolder}").unwrap(), "ls /");
        assert_eq!(cmd("/p", "bash -c 'rm -rf ${workspaceFolder}/build'").unwrap(), "bash -c 'rm -rf /p/build'");
        assert_eq!(cmd("/p", "a ${env:FOO} \"${env:FOO}\" '${env:FOO}/x'").unwrap(), "a ${FOO} \"${FOO}\" ''\"${FOO}\"'/x'");
    }
    /// Every other name goes to the shell as it is written, whatever the command looks like, as in a terminal.
    #[test]
    fn every_other_name_is_the_shells() {
        for c in ["echo web | read out; rm -rf ${out}/x", "A=1 \\\nout=dist; echo ${out}", "echo a && \\\nout=dist && echo ${out}", "out=My\\ Dir; echo \"${out}\"", ". ./env.sh; echo ${out}", "rm -rf ${out}/dist && vite build --out=dist", "rm -rf ${out:?}/dist", "echo ${OUT} ${out%/} ${port:-80} ${1} ${#} ${@} ${#file}", "echo ${HOME}/x $HOME ${PATH%%:*}",
            "node -e 'for (const f of [1]) console.log(`${f} ${a.b}`)'", "x $'it\\'s ${dir}' \"$HOME\"", "cat <<'EOF'\n${dir} don't\nEOF\nls", "echo \\${file} '\\${file}'", "echo ${folder", "echo it costs 5$", "echo ünï ${HOME}", "x=`echo ${out}`", "input=abc; echo ${input:0:2} ${input}"] { assert_eq!(cmd("/p", c).unwrap(), c); }
        assert_eq!(cmd("/p", "echo ${out} ${cwd}").unwrap(), "echo ${out} /p");
    }
    /// … and so is an editor's name that the command gives a value itself.
    #[test]
    fn a_name_the_command_sets_itself_is_the_shells() {
        for c in ["for file in *; do echo ${file} ${file%.js}; done", "file=web; echo ${file}", "read file; echo ${file}", "ls | while IFS= read -r a file; do echo \"${file}\"; done", "read \\\n file; echo ${file}", "export A=1 file=web && echo ${file}", "(cwd=x; echo ${cwd})", "file+=a; echo ${file}", "file[1]=a; echo ${file[1]}",
            "bash -c 'for file in *; do echo ${file}; done'", "node -e 'const cwd = 1; console.log(`${cwd}`)'", "make --x=1 file=web; echo ${file}", "while getopts ab file; do echo ${file}; done"] { assert_eq!(cmd("/p", c).unwrap(), c); }
        let c = "echo ${file}"; assert_eq!(Vars { root: "/p", set: ["file"].into() }.command(c).unwrap(), c);
    }
    /// What is put in stays one word, whatever stands around it: checked with a real shell.
    #[test]
    fn a_folder_with_signs_is_one_word_everywhere() {
        let root = "/p/it's my $HOME \"x\"";
        for (c, want) in [("printf %s \"$(printf %s ${cwd})\"", "{}"), ("printf %s `printf %s ${cwd}`", ""), ("cat <<EOF\ndon't ${cwd}\nEOF\nprintf %s ${cwd}", "don't {}\n{}"), ("cat <<'EOF'\n${cwd} $x\nEOF", "{} $x\n"), ("cat <<-A <<B\n\t'\n\tA\n${cwd}\nB\necho ${cwd}", "{}\n{}\n"),
            ("# don't\nprintf %s ${cwd}", "{}"), ("echo $((1<<2)) ${cwd}", "4 {}\n"), ("printf %s \"it's ${cwd}\"", "it's {}"), ("printf %s 'a \\'${cwd}", "a \\{}"), ("cat <<< ${cwd}", "{}\n"), ("printf %s $'it\\'s ${cwd}'", "it's {}")] {
            let o = std::process::Command::new("/bin/bash").args(["-c", &cmd(root, c).unwrap()]).output().unwrap(); assert!(o.stderr.is_empty(), "{c}: {}", String::from_utf8_lossy(&o.stderr));
            if !want.is_empty() { assert_eq!(String::from_utf8_lossy(&o.stdout), want.replace("{}", root), "{c}\n{}", cmd(root, c).unwrap()); }
        }
    }
    /// A command an older Tern on another machine sent with its `${…}` in it.
    #[test]
    fn a_command_from_another_machine_is_checked_too() {
        assert!(refused(&checked("/p", "php ${file}")).unwrap().contains("${file}")); assert_eq!(checked("/p", "ls ${workspaceFolder}/x ${HOME}"), "ls /p/x ${HOME}");
        for c in ["npm run dev", "(export port=1 file='a b'; echo ${port} ${file}\n)", refusal("no ${file}").as_str()] { assert_eq!(checked("/p", c), c); }
    }
    #[test]
    fn a_folder_or_a_value_is_one_word() {
        let v = vars("/a b"); let v = |s: &str, pre: &str| v.one(s, pre);
        assert_eq!(v("web", "/a b/").unwrap(), "'/a b/web'"); assert_eq!(v("${workspaceFolder}/web", "/a b/").unwrap(), "'/a b/web'");
        assert_eq!(v("${HOME}/x y", "/a b/").unwrap(), "\"${HOME}\"'/x y'"); assert_eq!(v("${env:OUT}", "").unwrap(), "\"${OUT}\"");
        assert_eq!(v("dev", "").unwrap(), "dev"); assert_eq!(v("", "").unwrap(), "''"); assert_eq!(v("${out}/x", "/a b/").unwrap(), "\"${out}\"/x"); assert!(v("${file}/x", "").is_err() && v("${a:-${file}}", "").is_err() && v("${a:-x", "").is_err());
        // a default works here as in a command: checked with a real shell
        for (s, want) in [("${port_of_x:-80}", "80"), ("a ${port_of_x:-b ${workspaceFolder}} d", "a b /a b d"), ("${port_of_x:-${other_x:-7}}", "7")] {
            let o = std::process::Command::new("/bin/sh").args(["-c", &format!("export V={}; printf %s \"$V\"", v(s, "").unwrap())]).output().unwrap(); assert_eq!(String::from_utf8_lossy(&o.stdout), want, "{}", v(s, "").unwrap());
        }
    }
    #[test]
    fn a_refusal_says_why_and_fails() {
        let why = "it's ${x}, `y` and $(z)"; let c = refusal(why);
        let o = std::process::Command::new("/bin/sh").args(["-c", &format!("{c} && echo went on")]).output().unwrap();
        assert!(!o.status.success() && o.stdout.is_empty()); assert_eq!(String::from_utf8_lossy(&o.stderr), format!("Not run: {why}\n"));
        assert_eq!(refused(&c).unwrap(), why); assert!(refused("npm start").is_none());
    }
}
