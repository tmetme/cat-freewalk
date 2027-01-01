#![cfg(windows)]

use std::{
    os::windows::io::{FromRawHandle, OwnedHandle},
    process::Command,
    time::{Duration, Instant},
};
use windows_sys::{Win32::System::Threading::CreateMutexW, core::w};

#[test]
fn running_desktop_allows_cli_but_another_gui_exits_promptly() {
    // Hold the same session marker as another installed version. A passing
    // test never opens a window and needs neither a GPU nor an existing CC.
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, w!("Local\\wang.neko-tail.cc")) };
    assert!(!handle.is_null(), "{}", std::io::Error::last_os_error());
    let _running = unsafe { OwnedHandle::from_raw_handle(handle) };

    let dir = tempfile::tempdir().unwrap();
    let command = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cat-cursor"));
        cmd.current_dir(dir.path()).env("APPDATA", dir.path());
        cmd
    };
    let help = command().arg("--help").output().unwrap();
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("--list-skins"));

    let mut second = command().spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = second.try_wait().unwrap() {
            assert!(status.success(), "duplicate GUI exited with {status}");
            break;
        }
        if Instant::now() >= deadline {
            let _ = second.kill();
            let _ = second.wait();
            panic!("second GUI process stayed alive despite an existing desktop");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
