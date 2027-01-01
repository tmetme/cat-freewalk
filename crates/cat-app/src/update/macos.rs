//! Keep the signature, icon and version in sync by installing an entire signed bundle.
use super::*;
use std::{ffi::CString, os::unix::ffi::OsStrExt, process::Command};

pub(super) fn install(app: &Path, data: &[u8], version: &str) -> Result<()> {
    let work = tempfile::tempdir()?;
    let file = work.path().join("update.dmg");
    fs::write(&file, data)?;
    install_image(app, &file, version)
}

fn run(command: &mut Command) -> Result<String> {
    let output = command.output()?;
    if !output.status.success() {
        return Err(format!(
            "{} failed: {}",
            command.get_program().to_string_lossy(),
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    Ok(String::from_utf8(output.stdout)?)
}

// Only accept Developer ID signatures from the installed application's team.
// Verify the image before mounting it and the copied application before swapping.
fn verify(path: &Path, team: &str, identifier: &str) -> Result<()> {
    let requirement = format!(
        r#"=identifier "{identifier}" and anchor apple generic and certificate leaf[subject.OU] = "{team}" and certificate leaf[field.1.2.840.113635.100.6.1.13] exists"#
    );
    run(Command::new("/usr/bin/codesign")
        .args(["--verify", "--strict", "--deep", "-R", &requirement])
        .arg(path))?;
    Ok(())
}

fn copy_from_image(image: &Path, candidate: &Path) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mount = temp.path().join("volume");
    run(Command::new("/usr/bin/hdiutil")
        .args([
            "attach",
            "-readonly",
            "-quiet",
            "-nobrowse",
            "-noautoopen",
            "-mountpoint",
        ])
        .arg(&mount)
        .arg(image))?;
    let copy = run(Command::new("/usr/bin/ditto")
        .arg(mount.join("Custom Cursor.app"))
        .arg(candidate));
    run(Command::new("/usr/bin/hdiutil")
        .args(["detach", "-quiet"])
        .arg(&mount))?;
    copy.map(|_| ())
}

fn install_image(app: &Path, image: &Path, version: &str) -> Result<()> {
    if !app.symlink_metadata()?.is_dir() {
        return Err("Expected an installed application".into());
    }
    let identity = Command::new("/usr/bin/codesign")
        .args(["--display", "--verbose=4"])
        .arg(app)
        .output()?;
    let details = String::from_utf8(identity.stderr)?;
    let team = details
        .lines()
        .find_map(|s| s.strip_prefix("TeamIdentifier="))
        .filter(|s| s.len() == 10 && s.bytes().all(|c| c.is_ascii_alphanumeric()))
        .ok_or("Automatic updates require a Developer ID build")?;
    verify(app, team, "wang.neko-tail.cc")?;
    verify(image, team, "wang.neko-tail.cc.dmg")?;

    let stage = tempfile::tempdir_in(app.parent().ok_or("No application directory")?)?;
    let candidate = stage.path().join("Custom Cursor.app");
    copy_from_image(image, &candidate)?;
    verify(&candidate, team, "wang.neko-tail.cc")?;
    let found = run(Command::new("/usr/bin/plutil")
        .args(["-extract", "CCVersion", "raw", "-o", "-"])
        .arg(candidate.join("Contents/Info.plist")))?;
    if found.trim() != version
        || !candidate
            .join("Contents/MacOS/cat-cursor")
            .symlink_metadata()?
            .is_file()
    {
        return Err("Unexpected macOS application version or layout".into());
    }
    let from = CString::new(candidate.as_os_str().as_bytes())?;
    let to = CString::new(app.as_os_str().as_bytes())?;
    // SAFETY: Both pointers remain NUL-terminated for the duration of this
    // single, same-volume exchange. Failure leaves the original app in place.
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_SWAP) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Run against the signed output of scripts/macos/package.sh in a temporary location.
    #[test]
    #[ignore = "requires CC_TEST_DMG signed with Developer ID"]
    fn signed_image_replaces_the_bundle_only_when_version_and_signature_match() {
        use std::os::unix::fs::MetadataExt;
        let dmg = std::path::PathBuf::from(std::env::var_os("CC_TEST_DMG").unwrap());
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("Renamed.app");
        copy_from_image(&dmg, &app).unwrap();
        let original = app.metadata().unwrap().ino();
        let version = env!("CARGO_PKG_VERSION");
        assert!(install_image(&app, &dmg, "0.0.0").is_err());
        let bad = dir.path().join("unsigned.dmg");
        fs::copy(&dmg, &bad).unwrap();
        assert!(
            Command::new("/usr/bin/codesign")
                .args([
                    "--force",
                    "--sign",
                    "-",
                    "--identifier",
                    "wang.neko-tail.cc.dmg"
                ])
                .arg(&bad)
                .status()
                .unwrap()
                .success()
        );
        assert!(install_image(&app, &bad, version).is_err());
        assert_eq!(app.metadata().unwrap().ino(), original);
        install(&app, &fs::read(&dmg).unwrap(), version).unwrap();
        assert_ne!(app.metadata().unwrap().ino(), original);
        assert!(
            Command::new("/usr/bin/codesign")
                .args(["--verify", "--strict", "--deep"])
                .arg(&app)
                .status()
                .unwrap()
                .success()
        );
    }
}
