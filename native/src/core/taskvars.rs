//! `${…}` in a project's Run tasks (0.18.1). A command goes to a shell, where a name nobody set is simply empty:
//! `rm -rf ${folder}/dist` would then be `rm -rf /dist`. So every `${name}` is one of these, or the task is not run:
//!
//! - a name Tern knows: `${projectFolder}`, and what other editors' files call it (`${workspaceFolder}`,
//!   `${workspaceRoot}`, `${cwd}`), `${workspaceFolderBasename}`, `${userHome}`, `${pathSeparator}`, `${env:NAME}`;
//!   put in as one word, whatever quotes it stands in (a folder's name may have spaces);
//! - the shell's own, left to it: a name in capitals (`${HOME}`; the shell makes nothing of it when it is not set), one set
//!   in the environment, in the task's `env` or by the command itself before it is used (`for f in …; do … ${f}`), and one
//!   with a default (`${port:-80}`).
//!
//! `\${name}` is left as written, and so are what is no variable at all (`${a.b}`) and what the shell never looks into:
//! text in single quotes (a script given to a program).
use std::collections::HashSet;

/// What `${…}` may use besides the names Tern knows.
pub struct Vars<'a> { pub root: &'a str, /** set by the task itself (its `env`) */ pub set: HashSet<&'a str> }

enum Is { /** this text */ Text(String), /** the shell's variable of this name */ Env(String), /** the shell's own: as written */ Shell, /** the shell's own, with more behind its name (`:-80}`) */ Param }
type Names = HashSet<String>;

/// A word for the shell, quoted when it must be.
pub fn quote(s: &str) -> String { if s.is_empty() || s.chars().any(|c| c.is_whitespace() || "\"'$`\\|&;<>()*?!#~{}[]".contains(c)) { format!("'{}'", s.replace('\'', "'\\''")) } else { s.to_string() } }
fn word(c: char) -> bool { c.is_ascii_alphanumeric() || c == '_' }
/// The name `s` starts with ("": none).
fn name_at(s: &str) -> &str { let n = &s[..s.find(|c| !word(c)).unwrap_or(s.len())]; if n.starts_with(|c: char| c.is_ascii_digit()) { "" } else { n } }
/// The name `s` gives a value to, when it starts with an assignment: `name=`, `name+=`, `name[i]=`.
fn assigns(s: &str) -> Option<&str> {
    let n = name_at(s); if n.is_empty() { return None }
    let r = &s[n.len()..]; let r = if r.starts_with('[') { r.split_once(']').map(|x| x.1).unwrap_or("") } else { r };
    (r.starts_with('=') || r.starts_with("+=")).then_some(n)
}
/// Text inside for a string in double quotes.
fn in_double(v: &str, more: &str) -> String { let mut out = String::new(); for c in v.chars() { if "\\\"$`".contains(c) || more.contains(c) { out.push('\\'); } out.push(c); } out }
/// Whether a script in single quotes has a variable of this name itself (`const cwd = …`): then it is the script's.
fn scripts_own(script: &str, name: &str) -> bool {
    script.match_indices(name).any(|(i, _)| !script[..i].ends_with(|c| word(c) || c == '$' || c == '{') && { let r = script[i + name.len()..].trim_start(); r.starts_with('=') && !r.starts_with("==") })
}

/// Where a word stands in a command, as far as it tells which names the shell gets a value for.
#[derive(Clone, Copy, PartialEq)]
enum At { /** the command itself comes, or an assignment before it */ Start, /** its arguments */ Args, /** after for, select */ For, /** after export, local, declare… */ Declare, /** after read (true: the next word belongs to an option) */ Read(bool), /** after getopts: this many words before the name */ Skip(u8), /** after function: its name */ Function }
/// Commands up to a closing sign: the whole line, `( … )`, `$( … )`, or between backquotes.
struct Cmds { close: Option<char>, /** what has a value here so far */ set: Names, at: At, /** assigned before a command (`a=1 b=2`): kept when no command follows */ before: Vec<String>, /** named by for, read, export… */ named: Vec<String>, word: bool, empty: bool }
impl Cmds {
    fn new(close: Option<char>, set: Names) -> Cmds { Cmds { close, set, at: At::Start, before: vec![], named: vec![], word: true, empty: true } }
    /// The command ended. `here`: in this shell (not a part of a pipe, nor in the background), so what it set stays.
    fn end(&mut self, here: bool) {
        if here { if self.at == At::Start { self.set.extend(self.before.drain(..)); } self.set.extend(self.named.drain(..)); }
        self.before.clear(); self.named.clear(); self.at = At::Start; self.word = true;
    }
    /// A word begins with `s`.
    fn begins(&mut self, s: &str) {
        self.word = false;
        let bare = &s[..s.find(|c: char| c.is_whitespace() || ";&|()<>`".contains(c)).unwrap_or(s.len())];
        self.at = match self.at {
            At::Start => match bare {
                "if" | "then" | "elif" | "else" | "do" | "while" | "until" | "!" | "{" | "}" | "fi" | "done" | "esac" | "time" | "builtin" | "command" => At::Start,
                "for" | "select" => At::For, "function" => At::Function,
                "export" | "local" | "declare" | "readonly" | "typeset" | "let" => At::Declare,
                "read" | "mapfile" | "readarray" => At::Read(false), "getopts" => At::Skip(1),
                _ => match assigns(s) { Some(n) => { self.before.push(n.to_string()); At::Start } None => At::Args },
            },
            At::For => { let n = name_at(bare); if !n.is_empty() { self.named.push(n.to_string()); } At::Args }
            At::Declare => { if let Some(n) = assigns(s) { self.named.push(n.to_string()); } At::Declare }
            At::Read(true) => At::Read(false),
            At::Read(false) if bare.starts_with('-') => At::Read(bare.ends_with(['p', 't', 'n', 'N', 'd', 'u', 'i'])),
            At::Read(false) => { let n = name_at(bare); if !n.is_empty() && n == bare { self.named.push(n.to_string()); } At::Read(false) }
            At::Skip(0) => { let n = name_at(bare); if !n.is_empty() { self.named.push(n.to_string()); } At::Args }
            At::Skip(n) => At::Skip(n - 1),
            At::Function => At::Start,
            At::Args => At::Args,
        };
    }
}
enum In { Cmds(Cmds), Double, /** `$(( … ))`, `(( … ))`: how many brackets are open */ Sum(usize) }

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
    /// The `${…}` that `s` starts with, where the shell has `set`: what it is, and its length (0: none, the `$` is only
    /// text).
    fn at(&self, s: &str, set: &Names) -> Result<(Is, usize), String> {
        let Some(body) = s.strip_prefix("${") else { return Ok((Is::Shell, 0)) };
        let mine = |n: &str| self.set.contains(n) || set.contains(n);
        let whole = |n: usize| body[n..].find('}').map(|i| n + i + 3).unwrap_or(s.len());
        if body.starts_with("/}") { return Ok((Is::Text("/".into()), 4)) }
        let name = &body[..body.find(|c| !word(c)).unwrap_or(body.len())]; let rest = &body[name.len()..];
        // `${1}`, `${#list}`, `${@}`: the shell's
        if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) { return Ok((Is::Shell, 0)) }
        let no = |s: &str| Err(format!("{s} is not a name Tern knows"));
        if rest.starts_with('}') {
            if mine(name) { return Ok((Is::Shell, name.len() + 3)) }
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
        if mine(name) || self.known(name).is_none() && (gives || !name.contains(|c: char| c.is_ascii_lowercase()) || std::env::var_os(name).is_some()) { return Ok((Is::Param, 0)) }
        no(&s[..whole(name.len())])
    }
    /// Text the shell puts its variables into, but no quotes: a here-document, what stands in double quotes.
    fn text(&self, s: &str, set: &Names, more: &str) -> Result<String, String> {
        let (mut out, mut i) = (String::new(), 0);
        while let Some(c) = s[i..].chars().next() {
            if c == '\\' { out.push(c); i += 1; if let Some(n) = s[i..].chars().next() { out.push(n); i += n.len_utf8(); } continue }
            let (is, n) = if c == '$' { self.at(&s[i..], set)? } else { (Is::Shell, 0) };
            match is {
                Is::Shell | Is::Param => { let n = n.max(c.len_utf8()); out.push_str(&s[i..i + n]); i += n; continue }
                Is::Text(v) => out.push_str(&in_double(&v, more)), Is::Env(v) => { out.push_str("${"); out.push_str(&v); out.push('}'); }
            }
            i += n;
        }
        Ok(out)
    }
    /// Text the shell leaves alone (single quotes, a here-document with its end in quotes): Tern's own names are put in, as
    /// `put` writes them; anything else is the text's own (a script's `${n}`).
    fn verbatim(&self, s: &str, put: impl Fn(Is) -> String) -> String {
        let (mut out, mut i) = (String::new(), 0);
        while let Some(c) = s[i..].chars().next() {
            if c == '$' { if let Ok((is @ (Is::Text(_) | Is::Env(_)), n)) = self.at(&s[i..], &Names::new()) { if !scripts_own(s, name_at(&s[i + 2..])) { out.push_str(&put(is)); i += n; continue } } }
            out.push(c); i += c.len_utf8();
        }
        out
    }
    /// A command with its `${…}` put in. It is read as a shell reads it, as far as it takes to know which names have a
    /// value where they are used: only what really gives one counts (`x=…` as a command, `export x=…`, `for x in`, `read x`), not
    /// `--x=…` or `make x=…`, and only from there on, in the same shell.
    pub fn command(&self, s: &str) -> Result<String, String> {
        let (mut out, mut i) = (String::with_capacity(s.len()), 0);
        let mut on: Vec<In> = vec![In::Cmds(Cmds::new(None, Names::new()))];
        let mut docs: Vec<(String, bool, bool)> = vec![]; // (here-documents begun on this line: the end, in quotes, `<<-`)
        let none = Names::new();
        while let Some(c) = s[i..].chars().next() {
            let rest = &s[i..];
            let set = on.iter().rev().find_map(|x| if let In::Cmds(c) = x { Some(&c.set) } else { None }).unwrap_or(&none);
            if c == '\\' { if let Some(In::Cmds(k)) = on.last_mut() { k.word = false; k.empty = false; if k.at == At::Start { k.at = At::Args; } } out.push(c); i += 1; if let Some(n) = s[i..].chars().next() { out.push(n); i += n.len_utf8(); } continue }
            // `$'…'` is a string outside double quotes only
            let plain = !matches!(on.last(), Some(In::Double));
            if c == '$' && !(plain && rest.starts_with("$'")) {
                let double = matches!(on.last(), Some(In::Double));
                let (is, n) = self.at(rest, set)?;
                if let Some(In::Cmds(k)) = on.last_mut() { if k.word { k.begins(rest); } k.empty = false; }
                match is {
                    Is::Shell | Is::Param if n == 0 => {
                        if rest.starts_with("$((") { out.push_str("$(("); i += 3; on.push(In::Sum(2)); }
                        else if rest.starts_with("$(") { let set = set_of(&on); out.push_str("$("); i += 2; on.push(In::Cmds(Cmds::new(Some(')'), set))); }
                        else { out.push('$'); i += 1; }
                        continue
                    }
                    Is::Shell | Is::Param => out.push_str(&rest[..n]),
                    Is::Text(v) => out.push_str(&if double { in_double(&v, "") } else { quote(&v) }),
                    Is::Env(v) => { out.push_str("${"); out.push_str(&v); out.push('}'); }
                }
                i += n; continue
            }
            match on.last_mut() {
                Some(In::Double) => match c {
                    '"' => { on.pop(); }
                    '`' => { let set = set_of(&on); on.push(In::Cmds(Cmds::new(Some('`'), set))); }
                    _ => {}
                },
                Some(In::Sum(open)) => {
                    match c { '(' => *open += 1, ')' => *open -= 1, _ => {} }
                    let done = *open == 0;
                    // (`((i = 0))` gives i a value)
                    if word(c) && !s[..i].ends_with(word) { let n = name_at(rest); let r = rest[n.len()..].trim_start(); if !n.is_empty() && r.starts_with('=') && !r.starts_with("==") { let n = n.to_string(); if let Some(In::Cmds(k)) = on.iter_mut().rev().find(|x| matches!(x, In::Cmds(_))) { k.named.push(n); } } }
                    if done { on.pop(); }
                }
                Some(In::Cmds(k)) => {
                    let (empty, close) = (std::mem::replace(&mut k.empty, false), k.close);
                    if Some(c) == close { on.pop(); if let Some(In::Cmds(k)) = on.last_mut() { if c == ')' && empty { k.at = At::Start; k.word = true; } } out.push(c); i += 1; continue }
                    match c {
                        '\'' | '$' => {
                            let from = if c == '$' { 2 } else { 1 }; if k.word { k.begins(rest); }
                            // to its end: in `$'…'` a backslash takes the next sign with it
                            let mut n = from; let mut skip = false; let mut closed = false;
                            for x in rest[from..].chars() { n += x.len_utf8(); if skip { skip = false; continue } match x { '\\' if c == '$' => skip = true, '\'' => { closed = true; break } _ => {} } }
                            let inner = &rest[from..n - closed as usize]; let ansi = c == '$';
                            out.push_str(&rest[..from]);
                            out.push_str(&self.verbatim(inner, |is| match is {
                                Is::Text(v) if ansi => v.replace('\\', "\\\\").replace('\'', "\\'"), Is::Text(v) => v.replace('\'', "'\\''"),
                                Is::Env(v) => format!("'\"${{{v}}}\"{}'", if ansi { "$" } else { "" }), _ => String::new() }));
                            if closed { out.push('\''); }
                            i += n; continue
                        }
                        '"' => { if k.word { k.begins(rest); } on.push(In::Double); }
                        '`' => { if k.word { k.begins(rest); } let set = set_of(&on); on.push(In::Cmds(Cmds::new(Some('`'), set))); }
                        '#' if k.word => {
                            // a note to the line's end, where quotes are only signs. (Its names are looked at: a shell a person types in
                            // may take it for words.)
                            let n = rest.find('\n').unwrap_or(rest.len()); let note = self.text(&rest[..n], &k.set, "")?;
                            out.push_str(&note); i += n; continue
                        }
                        '\n' => {
                            k.end(true); out.push(c); i += 1;
                            let set = k.set.clone();
                            for (end, quoted, dash) in docs.drain(..) {
                                let from = i;
                                loop {
                                    let line = &s[i..s[i..].find('\n').map(|n| i + n).unwrap_or(s.len())];
                                    if (if dash { line.trim_start_matches('\t') } else { line }) == end || i + line.len() >= s.len() {
                                        let ends = (if dash { line.trim_start_matches('\t') } else { line }) == end;
                                        let body = &s[from..if ends { i } else { s.len() }];
                                        out.push_str(&if quoted { self.verbatim(body, |is| match is { Is::Text(v) => v, Is::Env(v) => format!("${{{v}}}"), _ => String::new() }) } else { self.text(body, &set, "")? });
                                        if ends { out.push_str(line); } i += line.len(); break
                                    }
                                    i += line.len() + 1;
                                }
                                if s[i..].starts_with('\n') { out.push('\n'); i += 1; }
                            }
                            continue
                        }
                        ';' => k.end(true),
                        '|' if !s[..i].ends_with('>') => { let or = rest.starts_with("||"); k.end(or); if or { out.push('|'); i += 1; } }
                        '&' if !s[..i].ends_with(['>', '<']) && !rest.starts_with("&>") => { let and = rest.starts_with("&&"); k.end(and); if and { out.push('&'); i += 1; } }
                        '<' if rest.starts_with("<<<") => { out.push_str("<<<"); i += 3; k.word = false; continue }
                        '<' if rest.starts_with("<<") => {
                            let dash = rest[2..].starts_with('-'); let from = 2 + dash as usize; let from = from + (rest[from..].len() - rest[from..].trim_start_matches([' ', '\t']).len());
                            let n = from + rest[from..].find(|c: char| c.is_whitespace() || ";&|()<>".contains(c)).unwrap_or(rest.len() - from);
                            let raw = &rest[from..n]; let end: String = raw.chars().filter(|c| !"'\"\\".contains(*c)).collect();
                            if !end.is_empty() { docs.push((end, raw.contains(['\'', '"', '\\']), dash)); }
                            out.push_str(&rest[..n]); i += n; k.word = false; continue
                        }
                        '(' if rest.starts_with("((") => { out.push_str("(("); i += 2; if k.word { k.at = At::Args; k.word = false; } on.push(In::Sum(2)); continue }
                        '(' => { let set = k.set.clone(); on.push(In::Cmds(Cmds::new(Some(')'), set))); }
                        // (a pattern of `case`: its commands come)
                        ')' => k.end(false),
                        c if c.is_whitespace() => k.word = true,
                        _ => if k.word { k.begins(rest); },
                    }
                }
                None => {}
            }
            out.push(c); i += c.len_utf8();
        }
        Ok(out)
    }
    /// A folder or a value of `env` as one word of the shell, where it has `set`: `pre` before it when it is no absolute
    /// path.
    pub fn one(&self, s: &str, pre: &str, set: &Names) -> Result<String, String> {
        // (text, whether it is the shell's variable)
        let (mut parts, mut i): (Vec<(String, bool)>, usize) = (vec![(String::new(), false)], 0);
        while let Some(c) = s[i..].chars().next() {
            let (is, n) = if c == '$' { self.at(&s[i..], set)? } else { (Is::Shell, 0) };
            let shells = |parts: &mut Vec<(String, bool)>, t: String| { parts.push((t, true)); parts.push((String::new(), false)); };
            match is {
                Is::Shell if n == 0 => { parts.last_mut().unwrap().0.push(c); i += c.len_utf8(); continue }
                Is::Text(v) => parts.last_mut().unwrap().0.push_str(&v),
                Is::Shell => shells(&mut parts, s[i..i + n].to_string()),
                Is::Env(v) => shells(&mut parts, format!("${{{v}}}")),
                // `${port:-80}`: to its own `}`, with what stands in it
                Is::Param => {
                    let Some(n) = param_end(&s[i..]) else { return Err(format!("{} has no }}", &s[i..])) };
                    let t = self.text(&s[i + 2..i + n - 1], set, "}")?; shells(&mut parts, format!("${{{t}}}")); i += n; continue
                }
            }
            i += n;
        }
        if !(parts[0].0.starts_with('/') || parts[0].0.is_empty() && parts.len() > 1) { parts[0].0.insert_str(0, pre); }
        if parts.len() == 1 { return Ok(quote(&parts[0].0)) }
        Ok(parts.into_iter().filter(|p| !p.0.is_empty()).map(|(t, shell)| if shell { format!("\"{t}\"") } else { quote(&t) }).collect())
    }
}
/// What has a value in the commands `on` is in.
fn set_of(on: &[In]) -> Names { on.iter().rev().find_map(|x| if let In::Cmds(c) = x { Some(c.set.clone()) } else { None }).unwrap_or_default() }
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
    #[test]
    fn a_name_nobody_knows_is_never_run_as_empty() {
        for c in ["rm -rf ${workspaceFoldr}/dist", "rm -rf \"${file}\"", "x ${config:out.dir}/a", "x ${input:name}", "x ${command:pick}", "x ${workspaceFolder:api}/a", "x ${projectFolder%/}", "x ${out%/}", "x ${env:}", "echo ${dirs}; dir=1", "echo ${folder"] {
            let e = cmd("/p", c); if c == "echo ${folder" { assert_eq!(e.unwrap(), c, "not closed: the shell says so itself"); continue }
            let e = e.unwrap_err(); assert!(e.contains("${") && e.contains("Tern"), "{c}: {e}");
        }
    }
    /// (0.18.1, review) What looks like an assignment and is none, one that comes too late, and one of another shell: the
    /// name is empty where it is used (`rm -rf ${out}/dist` was `rm -rf /dist`).
    #[test]
    fn only_what_really_sets_a_name_before_it_is_used_counts() {
        for c in ["rm -rf ${out}/dist && vite build --out=dist", "rm -rf ${dir}/x && make dir=build", "rm -rf ${dir}/x; dir=web", "make dir=build; rm -rf ${dir}/x", "vite build --out=dist; rm -rf ${out}/x",
            "dir=web rm -rf ${dir}/x", "(out=web); rm -rf ${out}/x", "out=web | cat; rm -rf ${out}/x", "out=web & rm -rf ${out}/x", "echo \"$(out=web)\"; rm -rf ${out}/x", "echo 'out=web'; rm -rf ${out}/x", "echo out=web; rm -rf ${out}/x",
            "cat <<EOF\nout=web\nEOF\nrm -rf ${out}/x", "cat <<EOF\ndon't\nEOF\nrm -rf ${out}/x", "# don't\nrm -rf ${out}/x", "echo x # out=web\nrm -rf ${out}/x", "read -p out name; rm -rf ${out}/x", "echo \"it's\"; rm -rf ${out}/x", "cat <<EOF\n${out}\nEOF", "x=`echo ${out}`", "export out; rm -rf ${out}/x"] {
            assert!(cmd("/p", c).is_err(), "would run with an empty name: {c}\n{:?}", cmd("/p", c));
        }
        for c in ["out=web; rm -rf ${out}/x", "out=web && rm -rf ${out}/x", "a=1 out=web\nrm -rf \"${out}/x\"", "export A=1 out=web; echo ${out}", "local out=web; echo ${out}", "if true; then out=a; else out=b; fi; echo ${out}", "out=$(date +%s); echo ${out}", "out=`date`; echo \"$(echo ${out})\"", "list=(a b); echo ${list[@]}",
            "out=x; (cd a; echo ${out}) | cat 2>&1; echo ${out}", "f() { local n=1; echo ${n}; }; f", "case $1 in a) out=1;; *) out=2;; esac; echo ${out}", "for ((i=0; i<3; i++)); do echo ${i} $((1<<2)); done", "n=0; while IFS= read -r line; do echo ${line} ${n}; done < x", "while getopts ab opt; do echo ${opt}; done", "out=x cat <<EOF\n${HOME}\nEOF\nout=y; echo ${out}", "echo a &> log; out=1; echo ${out}", "read -r a b; echo ${a}${b}"] { assert_eq!(cmd("/p", c).unwrap(), c); }
    }
    /// (0.18.1, review) The shell never looks into single quotes: a script's own `${…}` there is the script's.
    #[test]
    fn what_stands_in_single_quotes_is_the_scripts() {
        for c in ["node -e 'for (const f of [1]) console.log(`${f}`)'", "node -e 'const cwd = 1; console.log(`${cwd}`)'", "x '${dir}'", "x $'it\\'s ${dir}' \"$HOME\"", "cat <<'EOF'\n${dir} don't\nEOF\nls", "bash -c 'for f in *; do echo ${f}; done'"] { assert_eq!(cmd("/p", c).unwrap(), c); }
        assert_eq!(cmd("/p", "node -e 'run(`${workspaceFolder}/x`)'").unwrap(), "node -e 'run(`/p/x`)'"); assert_eq!(cmd("/a b", "cat <<EOF\n${projectFolder}\nEOF").unwrap(), "cat <<EOF\n/a b\nEOF");
        assert!(cmd("/p", "x '${a}' ${a}").is_err(), "and only there");
    }
    /// A command an older Tern on another machine sent with its `${…}` in it.
    #[test]
    fn a_command_from_another_machine_is_checked_too() {
        assert!(refused(&checked("/p", "php ${file}")).unwrap().contains("${file}")); assert_eq!(checked("/p", "ls ${workspaceFolder}/x ${HOME}"), "ls /p/x ${HOME}");
        for c in ["npm run dev", "(export port=1; echo ${port}\n)", refusal("no ${x}").as_str()] { assert_eq!(checked("/p", c), c); }
    }
    /// The shell's own stay as they are written.
    #[test]
    fn the_shells_own_variables_still_work() {
        for c in ["echo ${HOME}/x $HOME ${PATH%%:*}", "for f in *.js; do echo ${f} ${f%.js}; done", "v=$(cat VERSION); echo ${v}", "cat x | while read -r name; do echo \"${name}\"; done", "echo ${port:-80} ${1} ${#} ${@}", "echo \\${file}", "node -e 'console.log(`${a.b}`)'", "node -e 'const n = 1; console.log(`${n}`)'", "echo it costs 5$", "echo ünï ${HOME}"] { assert_eq!(cmd("/p", c).unwrap(), c); }
        let c = "echo ${mode}"; assert_eq!(Vars { root: "/p", set: ["mode"].into() }.command(c).unwrap(), c);
        assert_eq!(cmd("/p", "a ${env:FOO} \"${env:FOO}\" '${env:FOO}/x'").unwrap(), "a ${FOO} \"${FOO}\" ''\"${FOO}\"'/x'");
    }
    #[test]
    fn a_folder_or_a_value_is_one_word() {
        let v = vars("/a b"); let v = |s: &str, pre: &str| v.one(s, pre, &Names::new());
        assert_eq!(v("web", "/a b/").unwrap(), "'/a b/web'"); assert_eq!(v("${workspaceFolder}/web", "/a b/").unwrap(), "'/a b/web'");
        assert_eq!(v("${HOME}/x y", "/a b/").unwrap(), "\"${HOME}\"'/x y'"); assert_eq!(v("${env:OUT}", "").unwrap(), "\"${OUT}\"");
        assert_eq!(v("dev", "").unwrap(), "dev"); assert_eq!(v("", "").unwrap(), "''"); assert!(v("${nope}/x", "").is_err() && v("${a:-${nope}}", "").is_err() && v("${a:-x", "").is_err());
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
