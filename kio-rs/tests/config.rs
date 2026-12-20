//! Configuration is independent of the package and safe to inspect before setup.
#![cfg(all(feature = "surface", feature = "cli"))]

mod support;

use std::process::Command;
use support::test_binary;

#[test]
fn config_path_is_a_single_absolute_path() {
    let result = Command::new(test_binary!("kio"))
        .args(["config", "path"])
        .output()
        .unwrap();
    assert!(result.status.success());
    assert!(result.stderr.is_empty());
    let result = String::from_utf8(result.stdout).unwrap();
    let path = std::path::Path::new(result.trim_end());
    assert!(path.is_absolute());
    assert!(path.ends_with("kio/settings.toml"));
    assert_eq!(result.lines().count(), 1);
}

#[test]
fn config_help_and_usage_are_separate_from_settings() {
    for args in [
        vec![],
        vec!["show", "extra"],
        vec!["write"],
        vec!["path", "--linger"],
    ] {
        let output = Command::new(test_binary!("kio"))
            .arg("config")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(
            String::from_utf8(output.stderr)
                .unwrap()
                .contains("config <path|show>")
        );
    }
    let output = Command::new(test_binary!("kio"))
        .args(["config", "--help"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("kio manual cat docs/guides/settings.md")
    );
}

// Windows obtains known folders from the OS. Changing HOME there cannot
// isolate a write to settings.toml from the developer's real profile.
#[cfg(unix)]
#[test]
fn config_reads_the_user_file_and_never_creates_it() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let invoke = |args: &[&str]| {
        Command::new(test_binary!("kio"))
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home.join("xdg config"))
            .env("XDG_CACHE_HOME", home.join("xdg cache"))
            .env_remove("KIO_CACHE_HOME")
            .current_dir(home)
            .args(args)
            .output()
            .unwrap()
    };
    let (config, cache) = if cfg!(target_os = "macos") {
        ("Library/Application Support", "Library/Caches")
    } else {
        ("xdg config", "xdg cache")
    };
    let path = home.join(config).join("kio/settings.toml");
    let expected = format!("{}\n", path.display());
    let default = invoke(&["config", "show"]);
    assert!(default.status.success());
    assert_eq!(default.stdout, b"linger.idle_timeout = \"10m\"\n");
    assert!(default.stderr.is_empty());
    assert_eq!(invoke(&["config", "path"]).stdout, expected.as_bytes());
    assert!(!path.parent().unwrap().exists());

    let deps = invoke(&["cache", "path", "dep"]);
    assert!(deps.status.success(), "{deps:?}");
    assert_eq!(
        deps.stdout,
        format!("{}\n", home.join(cache).join("kio/git-deps").display()).as_bytes()
    );

    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "linger.idle_timeout = '30s'\n").unwrap();
    assert_eq!(
        invoke(&["config", "show"]).stdout,
        b"linger.idle_timeout = \"30s\"\n"
    );
    std::fs::write(&path, "linger.idle_timeout = '3.4'\n").unwrap();
    let invalid = invoke(&["config", "show"]);
    assert_eq!(invalid.status.code(), Some(2));
    assert!(invalid.stdout.is_empty());
    let diagnostic = String::from_utf8(invalid.stderr).unwrap();
    assert!(diagnostic.contains("settings.toml:1"), "{diagnostic}");
    assert!(diagnostic.contains("positive whole number"), "{diagnostic}");
    assert_eq!(invoke(&["config", "path"]).stdout, expected.as_bytes());
    assert!(invoke(&["--help"]).status.success());
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "linger.idle_timeout = '3.4'\n"
    );
}
