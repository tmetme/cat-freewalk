use std::process::Command;

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn automatic_language_honors_system_order_and_manual_override() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    for (languages, preference, usage) in [
        ("fr:ja-JP:en", "auto", "使い方"),
        ("zh-Hans:ja", "auto", "用法"),
        ("fr:de", "auto", "Usage"),
        ("ja", "en", "Usage"),
    ] {
        std::fs::write(&config, format!("[display]\nlanguage = '{preference}'")).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_cat-cursor"));
        #[cfg(target_os = "macos")]
        command
            .arg("-AppleLanguages")
            .arg(format!("({})", languages.replace(':', ",")));
        #[cfg(target_os = "linux")]
        command
            .env("LANGUAGE", languages)
            .env("LC_ALL", "C")
            .env_remove("LC_MESSAGES")
            .env_remove("LANG");
        let output = command
            .current_dir(dir.path())
            .arg("--help")
            .output()
            .unwrap();
        assert!(output.status.success());
        let help = String::from_utf8(output.stdout).unwrap();
        assert!(help.contains(usage), "{languages} / {preference}: {help}");
    }
}

#[test]
fn help_uses_the_config_language_in_either_argument_order() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("语言 設定.toml");
    for (tag, usage) in [("ja-JP", "使い方"), ("en", "Usage"), ("zh-CN", "用法")] {
        let source = format!("[display]\nlanguage = \"{tag}\"\n");
        std::fs::write(&config, &source).unwrap();
        for args in [
            ["--help", "--config", "语言 設定.toml"],
            ["-c", "语言 設定.toml", "-h"],
        ] {
            let output = Command::new(env!("CARGO_BIN_EXE_cat-cursor"))
                .current_dir(dir.path())
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success());
            let help = String::from_utf8(output.stdout).unwrap();
            assert!(help.starts_with("Custom Cursor (CC)"), "{help}");
            assert!(help.contains("cat-cursor [--config"), "{help}");
            assert!(help.contains(usage), "{help}");
            let debug = match tag {
                "ja-JP" => "トラブルシューティング",
                "en" => "Troubleshooting",
                _ => "排错模式",
            };
            assert!(
                help.lines()
                    .any(|line| line.contains("--debug") && line.contains(debug)),
                "{help}"
            );
            let default_skin = match tag {
                "ja-JP" => "メインクーン（シャオイエ）",
                "en" => "Maine Coon (Shaoye)",
                _ => "缅因猫（少爷）",
            };
            assert!(help.contains(default_skin), "{help}");
            assert!(
                help.contains("--config")
                    && help.contains("zh-CN")
                    && help.contains("ja")
                    && help.contains("en")
            );
            assert_eq!(std::fs::read_to_string(&config).unwrap(), source);
        }
    }
}

#[test]
fn cli_names_neko_tail_in_help_and_when_publication_requires_login() {
    let temp = tempfile::tempdir().unwrap();
    let skin = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/galleon-cel");
    for (tag, login, account) in [
        ("zh-CN", "登录猫尾", "猫尾账号"),
        ("ja", "猫尾にログイン", "猫尾アカウント"),
        ("en", "Sign in to Neko Tail", "Neko Tail account"),
    ] {
        let config = temp.path().join("test.toml");
        std::fs::write(&config, format!("[display]\nlanguage='{tag}'")).unwrap();
        let command = || {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_cat-cursor"));
            cmd.current_dir(temp.path())
                .env("HOME", temp.path())
                .env("APPDATA", temp.path())
                .arg("--config")
                .arg(&config);
            cmd
        };
        let help = command().arg("--help").output().unwrap();
        assert!(help.status.success());
        let help = String::from_utf8(help.stdout).unwrap();
        assert!(help.contains(login) && help.contains(account), "{help}");
        assert!(!help.to_lowercase().contains("heron"));
        let publish = command().arg("--publish-skin").arg(&skin).output().unwrap();
        assert!(!publish.status.success());
        let message = String::from_utf8(publish.stderr).unwrap();
        assert!(message.contains(login), "{message}");
        assert!(!message.to_lowercase().contains("heron"));
    }
}
