//! Login items are per-user. Never use an executable or URL from skin data.
use crate::skins::Result;
#[cfg(not(windows))]
use std::{fs, path::PathBuf};
use std::{path::Path, process::Command};

pub fn open(target: &std::ffi::OsStr) -> Result<()> {
    #[cfg(target_os = "macos")]
    let mut c = Command::new("/usr/bin/open");
    #[cfg(target_os = "linux")]
    let mut c = Command::new("xdg-open");
    #[cfg(windows)]
    let mut c = {
        let mut c = Command::new("rundll32.exe");
        c.arg("url.dll,FileProtocolHandler");
        c
    };
    c.arg(target).spawn()?;
    Ok(())
}

#[cfg(not(windows))]
fn login_file() -> Result<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME").ok_or("HOME not set")?);
    #[cfg(target_os = "macos")]
    let file = home.join("Library/LaunchAgents/wang.neko-tail.cat-cursor.plist");
    #[cfg(target_os = "linux")]
    let file = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".config"))
        .join("autostart/cat-cursor.desktop");
    Ok(file)
}

#[cfg(any(target_os = "macos", test))]
fn launch_agent(args: &[String]) -> String {
    let arguments = args
        .iter()
        .map(|s| {
            format!(
                "<string>{}</string>",
                s.replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;")
            )
        })
        .collect::<String>();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>Label</key><string>wang.neko-tail.cat-cursor</string>
<key>ProgramArguments</key><array>{arguments}</array>
<key>RunAtLoad</key><true/>
</dict></plist>
"#
    )
}

#[cfg(any(target_os = "linux", test))]
fn xdg_entry(args: &[String]) -> String {
    let command = args
        .iter()
        .map(|s| {
            let quoted = s
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('$', "\\$")
                .replace(char::from(96), "\\\u{60}")
                .replace('%', "%%");
            format!("\"{}\"", quoted.replace('\\', "\\\\"))
        })
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "[Desktop Entry]\nType=Application\nName=Custom Cursor\nExec={command}\nTerminal=false\n"
    )
}

#[cfg(windows)]
fn registry(action: &str) -> Command {
    use std::os::windows::process::CommandExt;
    let mut c = Command::new("reg.exe");
    c.creation_flags(0x08000000).args([
        action,
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
        "/v",
        "CatCursor",
    ]);
    c
}

pub fn login_enabled() -> bool {
    #[cfg(windows)]
    {
        registry("query").output().is_ok_and(|o| o.status.success())
    }
    #[cfg(not(windows))]
    {
        login_file().is_ok_and(|f| f.is_file())
    }
}

pub fn set_login(enable: bool, config: Option<&Path>) -> Result<()> {
    let path_string = |p: &Path| -> Result<String> {
        let p = std::path::absolute(p)?;
        let s = p.to_str().ok_or("Non-UTF8 login path")?;
        if s.chars().any(char::is_control) {
            return Err("Invalid login path".into());
        }
        Ok(s.to_owned())
    };
    let mut args = vec![path_string(&std::env::current_exe()?)?];
    if let Some(p) = config {
        args.extend(["--config".into(), path_string(p)?]);
    }
    #[cfg(not(windows))]
    {
        let file = login_file()?;
        if !enable {
            if file.exists() {
                fs::remove_file(file)?;
            }
            return Ok(());
        }
        #[cfg(target_os = "macos")]
        let body = launch_agent(&args);
        #[cfg(target_os = "linux")]
        let body = xdg_entry(&args);
        crate::skins::write_atomic(&file, body.as_bytes())?;
    }
    #[cfg(windows)]
    {
        let mut c = registry(if enable { "add" } else { "delete" });
        if enable {
            let line = args
                .iter()
                .map(|s| format!("\"{s}\""))
                .collect::<Vec<_>>()
                .join(" ");
            c.args(["/t", "REG_SZ", "/d", &line]);
        }
        if !c.arg("/f").output()?.status.success() {
            return Err("Cannot edit login item".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn login_arguments_stay_separate_and_escaped() {
        let args = [
            "/home/user/A & B/cc".into(),
            "--config".into(),
            "/home/user/<test> 50%.toml".into(),
        ];
        let xml = launch_agent(&args);
        assert!(xml.contains(
            "A &amp; B/cc</string><string>--config</string><string>/home/user/&lt;test&gt;"
        ));
        let entry = xdg_entry(&args);
        assert!(
            entry.contains(r#""/home/user/A & B/cc" "--config" "/home/user/<test> 50%%.toml""#)
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn login_toggle_round_trips_in_an_isolated_home() {
        const GUARD: &str = "CC_LOGIN_TEST_ISOLATED_HOME";
        if let Some(path) = std::env::var_os(GUARD) {
            let home = PathBuf::from(path);
            assert_eq!(Some(home.as_os_str()), std::env::var_os("HOME").as_deref());
            assert_eq!(
                login_file().unwrap(),
                home.join("Library/LaunchAgents/wang.neko-tail.cat-cursor.plist")
            );
            assert!(!login_enabled());
            set_login(true, Some(Path::new("test file & cfg.toml"))).unwrap();
            assert!(login_enabled());
            let plist = login_file().unwrap();
            assert!(
                Command::new("/usr/bin/plutil")
                    .arg("-lint")
                    .arg(&plist)
                    .status()
                    .unwrap()
                    .success()
            );
            assert!(
                fs::read_to_string(&plist)
                    .unwrap()
                    .contains("test file &amp; cfg.toml")
            );
            set_login(false, None).unwrap();
            assert!(!login_enabled());
            return;
        }
        let home = tempfile::tempdir().unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "desktop::tests::login_toggle_round_trips_in_an_isolated_home",
            ])
            .env(GUARD, home.path())
            .env("HOME", home.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert!(home.path().join("Library/LaunchAgents").is_dir());
    }
}
