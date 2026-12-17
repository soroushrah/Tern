//! The `tern` shell command (`tern .` opens the current folder, like `code .`). The installer puts it in /usr/local/bin;
//! Tern menu → Install 'tern' Command… does the same (asking for the password when that folder is not writable).
use std::process::Command;

pub const SCRIPT: &str = include_str!("../../../scripts/tern");
pub const DEST: &str = "/usr/local/bin/tern";

pub fn install() -> Result<String, String> {
    if !cfg!(target_os = "macos") { return Err("The tern command is installed with the macOS app".into()) }
    use std::os::unix::fs::PermissionsExt;
    let direct = std::fs::create_dir_all("/usr/local/bin").and_then(|_| std::fs::write(DEST, SCRIPT)).and_then(|_| std::fs::set_permissions(DEST, std::fs::Permissions::from_mode(0o755)));
    if direct.is_ok() { return Ok(DEST.into()) }
    let tmp = std::env::temp_dir().join(format!("tern-cli-{}", std::process::id()));
    std::fs::write(&tmp, SCRIPT).map_err(|e| e.to_string())?;
    let sh = format!("mkdir -p /usr/local/bin && cp '{0}' {1} && chmod 755 {1}", tmp.display(), DEST);
    let out = Command::new("/usr/bin/osascript").args(["-e", &format!("do shell script \"{sh}\" with administrator privileges with prompt \"Tern wants to install the 'tern' command.\"")]).output().map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&tmp);
    if out.status.success() { Ok(DEST.into()) } else { Err("Installing the tern command was cancelled or failed".into()) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_script_opens_folders_and_files_in_tern() {
        assert!(super::SCRIPT.starts_with("#!/bin/sh") && super::SCRIPT.contains("open -a Tern"));
        // no argument = the current folder; a missing path is an error
        let d = std::env::temp_dir().join(format!("tern-cli-test-{}", std::process::id())); std::fs::create_dir_all(&d).unwrap();
        let f = d.join("tern"); std::fs::write(&f, super::SCRIPT.replace("open -a Tern", "echo")).unwrap();
        let run = |args: &[&str]| { let o = std::process::Command::new("/bin/sh").arg(&f).args(args).current_dir(&d).output().unwrap(); (o.status.success(), String::from_utf8_lossy(&o.stdout).trim().to_string()) };
        let real = d.canonicalize().unwrap().to_string_lossy().to_string();
        assert_eq!(run(&[]), (true, real.clone()));
        assert_eq!(run(&["tern"]), (true, format!("{real}/tern")));
        assert!(!run(&["nope"]).0);
        let _ = std::fs::remove_dir_all(&d);
    }
}
