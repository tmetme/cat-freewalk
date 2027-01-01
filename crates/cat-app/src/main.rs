#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
mod bubble;
mod bridge;
mod companion;
mod config;
mod desktop;
mod platform;
mod skins;
mod tray;
mod update;
mod workshop;

use std::path::PathBuf;

use cat_core::i18n::{Language, current_locale};
use cat_core::tr;
use tracing_subscriber::EnvFilter;

use crate::config::AppConfig;

#[cfg(windows)]
fn attach_console(debug: bool) {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AllocConsole, AttachConsole};

    // CLI commands can reuse the invoking terminal. Only a troubleshooting
    // launch from outside a terminal should create a new console.
    unsafe {
        if AttachConsole(ATTACH_PARENT_PROCESS) == 0 && debug {
            AllocConsole();
        }
    }
}

#[cfg(windows)]
fn desktop_instance() -> std::io::Result<Option<std::os::windows::io::OwnedHandle>> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows_sys::{
        Win32::{
            Foundation::{ERROR_ALREADY_EXISTS, GetLastError, SetLastError},
            System::Threading::{CreateMutexExW, SYNCHRONIZATION_SYNCHRONIZE},
        },
        core::w,
    };

    // Local scopes the marker to this login session. Its existence is enough:
    // never wait for another process or inherit its handle in a child.
    let (handle, error) = unsafe {
        SetLastError(0);
        let handle = CreateMutexExW(
            std::ptr::null(),
            w!("Local\\wang.neko-tail.cc"),
            0,
            SYNCHRONIZATION_SYNCHRONIZE,
        );
        (handle, GetLastError())
    };
    if handle.is_null() {
        return Err(std::io::Error::from_raw_os_error(error as i32));
    }
    // SAFETY: CreateMutexExW returned a new, valid handle even on reopening.
    let instance = unsafe { OwnedHandle::from_raw_handle(handle) };
    Ok((error != ERROR_ALREADY_EXISTS).then_some(instance))
}

fn main() {
    let mut config_arg = None;
    let mut help = false;
    let mut debug = false;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-c" | "--config") => {
                if let Some(p) = args.next() {
                    config_arg = Some(PathBuf::from(p));
                }
            }
            Some("-h" | "--help") => help = true,
            Some("--debug") => debug = true,
            Some("--check-update") => {
                #[cfg(windows)]
                attach_console(false);
                match update::check(false) {
                    Ok(Some(v)) => println!("CC {v} available"),
                    Ok(None) => println!("CC {} is current", env!("CARGO_PKG_VERSION")),
                    Err(e) => {
                        eprintln!("CC: {e}");
                        std::process::exit(1);
                    }
                }
                return;
            }
            Some(
                cmd @ ("--login" | "--logout" | "--list-skins" | "--install-skin"
                | "--validate-skin" | "--share-skin" | "--publish-skin" | "--workshop"
                | "--get-skin" | "--update-skins"),
            ) => {
                #[cfg(windows)]
                attach_console(false);
                if matches!(cmd, "--login" | "--logout" | "--publish-skin") {
                    // Account commands return before the desktop initializes its locale.
                    AppConfig::load(config_arg.as_deref());
                }
                if let Err(err) = skins::cli(cmd, &args.collect::<Vec<_>>()) {
                    eprintln!("CC: {err}");
                    std::process::exit(1);
                }
                return;
            }
            _ => {}
        }
    }

    #[cfg(windows)]
    if help || debug {
        attach_console(debug && !help);
    }

    if !help {
        let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
            let defaults = "info,wgpu_core=warn,wgpu_hal=warn,naga=warn";
            if debug {
                EnvFilter::new(format!(
                    "{defaults},cat_cursor=debug,cat_core=debug,cat_render=debug"
                ))
            } else {
                EnvFilter::new(defaults)
            }
        });
        tracing_subscriber::fmt().with_env_filter(filter).init();
    }

    let (config, resolved_path) = AppConfig::load(config_arg.as_deref());
    if help {
        print_help();
        return;
    }

    // Only GUI launches share a slot. Keep it alive through the event loop.
    #[cfg(windows)]
    let _instance = match desktop_instance() {
        Ok(Some(instance)) => instance,
        Ok(None) => {
            tracing::info!(
                "{}",
                tr!(
                    "Custom Cursor 已在运行",
                    "Custom Cursor はすでに起動しています",
                    "Custom Cursor is already running",
                )
            );
            return;
        }
        Err(err) => {
            tracing::error!(%err, "{}", tr!(
                "无法检查 Custom Cursor 是否已在运行",
                "Custom Cursor の起動状態を確認できませんでした",
                "Could not check whether Custom Cursor is already running",
            ));
            std::process::exit(1);
        }
    };

    if let Err(err) = platform::run(config, resolved_path) {
        tracing::error!(%err, "{}", tr!(
            "Custom Cursor 运行终止",
            "Custom Cursor が異常終了しました",
            "Custom Cursor stopped unexpectedly",
        ));
        std::process::exit(1);
    }
}

fn print_help() {
    let locale = current_locale();
    let description = locale.text(
        "追逐光标的桌面伙伴",
        "カーソルを追いかけるデスクトップの相棒",
        "A desktop companion that follows your pointer",
    );
    let usage = locale.text("用法", "使い方", "Usage");
    let settings = locale.text(
        "在托盘的「语言 / Language」菜单中选择语言，或在配置文件的 [display] 下设置 language。",
        "トレイの「言語 / Language」メニューまたは設定ファイルの [display] にある language で表示言語を変更できます。",
        "Choose Language in the tray menu or set language under [display] in your configuration file.",
    );
    let config = locale.text(
        "指定配置文件",
        "設定ファイルを指定",
        "Use this configuration file",
    );
    let help = locale.text("显示帮助", "ヘルプを表示", "Show help");
    let debug = locale.text(
        "排错模式，显示详细日志（Windows 下打开终端）",
        "トラブルシューティング用の詳細ログを表示（Windows ではコンソールを使用）",
        "Troubleshooting mode with detailed logs in the console",
    );
    println!(
        "Custom Cursor (CC) — {description}\n\n{usage}\n  cat-cursor [--config <config.toml>] [--debug] [--help]"
    );
    println!("\n  -c, --config <config.toml>  {config}\n  -h, --help                  {help}");
    println!("  --debug                     {debug}");
    println!("  --list-skins | --validate-skin <folder|id> | --install-skin <folder|file.ccskin>");
    println!("  --share-skin <folder|id> | --publish-skin <folder|id>");
    println!(
        "  --login                     {}",
        workshop::login_label(locale)
    );
    println!(
        "  --logout                    {}",
        workshop::logout_label(locale)
    );
    println!("  --workshop | --get-skin <id> | --update-skins | --check-update");
    let default_skin = locale.text("默认皮肤", "初期スキン", "Default skin");
    println!(
        "\n{default_skin} · {}",
        cat_core::CatCoat::default().localized_name(locale)
    );
    println!("\n{settings}");
    for language in Language::ALL {
        println!("  {:6} {}", language.code(), language.label(locale));
    }
}
