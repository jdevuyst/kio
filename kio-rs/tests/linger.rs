//! A saved-file session must only reuse analysis of inputs it still sees.
#![cfg(all(feature = "cli", feature = "surface", any(unix, windows)))]

mod support;

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use support::test_binary;

fn invoke(binary: &Path, root: &Path, arguments: &[&str], input: &str) -> Output {
    let mut child = Command::new(binary)
        .current_dir(root)
        .args(arguments)
        .env("KIO_DEBUG_LINGER", "1")
        .env_remove("KIO_DEBUG_TYPED_CACHE_ROOT")
        .env_remove("KIO_DEBUG_WRITE_TYPED_CACHE")
        .env("TERM", "dumb")
        .env("NO_COLOR", "1")
        .env_remove("KIO_DEBUG_CORPUS_WARNING_REPORT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if !input.is_empty() {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
    }
    child.wait_with_output().unwrap()
}

fn trace(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr)
        .lines()
        .filter(|l| l.starts_with("linger "))
        .collect::<Vec<_>>()
        .join("\n")
}

fn compare(root: &Path, args: &[&str], input: &str) -> Output {
    let fresh = invoke(&test_binary!("kio"), root, args, input);
    assert!(trace(&fresh).is_empty());
    let mut flags = args.to_vec();
    flags.push("--linger=30s");
    let warm = invoke(&test_binary!("kio"), root, &flags, input);
    let messages = |out: &Output| {
        String::from_utf8_lossy(&out.stderr)
            .split_inclusive('\n')
            .filter(|line| !line.starts_with("linger "))
            .collect::<String>()
    };
    assert_eq!(
        warm.status.code(),
        fresh.status.code(),
        "{warm:?} vs {fresh:?}"
    );
    assert_eq!(warm.stdout, fresh.stdout);
    assert_eq!(messages(&warm), messages(&fresh));
    warm
}

fn package() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("pkg.pkg.kio"),
        "pkg pkg;\nbuild { cache \"out/.kio-cache/\"; }\nbridge { pkg }\n",
    )
    .unwrap();
    fs::write(
        root.path().join("pkg.kio"),
        "mod pkg;\npub fn run() -> . { () }\n",
    )
    .unwrap();
    root
}

#[test]
fn timing_views_report_only_the_current_check() {
    let dir = package();
    let root = dir.path();
    let timed = |view: &str| {
        let result = invoke(
            &test_binary!("kio"),
            root,
            &["check", "--linger=30s", view],
            "",
        );
        assert!(result.status.success(), "{result:?}");
        String::from_utf8(result.stderr).unwrap()
    };
    let first = timed("--timings");
    assert!(first.contains("1 checked, 0 reused"), "{first}");
    let second = timed("--timings=modules");
    assert!(
        second.contains("session + package cache  pkg.kio"),
        "{second}"
    );
    assert!(second.contains("0 checked, 1 reused"), "{second}");
    assert!(second.contains("--no-cache and omit --linger"), "{second}");
    fs::write(
        root.join("pkg.kio"),
        "mod pkg;\npub fn changed() -> . { () }\n",
    )
    .unwrap();
    let edited = timed("--timings=modules");
    assert!(edited.contains("1 checked, 0 reused"), "{edited}");
    assert!(!edited.contains("session + package cache"));
    let plain = invoke(&test_binary!("kio"), root, &["check", "--linger"], "");
    assert!(trace(&plain).contains("package hit"), "{plain:?}");
    assert!(!String::from_utf8_lossy(&plain.stderr).contains("Check timings"));

    fs::write(root.join("pkg.kio"), "mod pkg;\npub fn broken( {").unwrap();
    let reference = invoke(&test_binary!("kio"), root, &["check"], "");
    assert!(!reference.status.success());
    for view in ["--timings", "--timings=modules", "--timings=macros"] {
        let failed = invoke(&test_binary!("kio"), root, &["check", view, "--linger"], "");
        assert_eq!(failed.status.code(), reference.status.code());
        assert_eq!(failed.stdout, reference.stdout);
        let stderr = String::from_utf8(failed.stderr).unwrap();
        let (errors, _) = stderr
            .split_once("\nCheck timings")
            .expect("failed checks also report time");
        let messages = errors
            .split_inclusive('\n')
            .filter(|s| !s.starts_with("linger "))
            .collect::<String>();
        assert_eq!(messages.as_bytes(), reference.stderr);
    }
}

#[test]
fn warm_check_requires_current_sources_cache_and_options() {
    let dir = package();
    let root = dir.path();
    let first = compare(root, &["check"], "");
    assert!(first.status.success(), "{first:?}");
    assert!(trace(&first).contains("syntax miss"));
    let cached = compare(root, &["check", "--deny-warnings"], "");
    assert!(trace(&cached).contains("package hit"), "{cached:?}");
    for args in [
        &["check", "pkg"],
        &["check", "unknown"],
        &["check", "--no-cache"],
    ] {
        let full = compare(root, args, "");
        assert!(!trace(&full).contains("package hit"));
    }
    fs::create_dir(root.join("lib")).unwrap();
    let dependency = root.join("lib/helper.kio");
    fs::write(&dependency, "mod lib/helper;\npub fn id() -> . { () }\n").unwrap();
    fs::write(
        root.join("pkg.kio"),
        "mod pkg;\nimport lib/helper as helper;\npub fn run() -> . { helper.id() }\n",
    )
    .unwrap();
    let edited = compare(root, &["check"], "");
    assert!(edited.status.success(), "{edited:?}");
    assert!(!trace(&edited).contains("package hit"));
    fs::write(&dependency, "mod lib/helper;\npub fn no() -> . { () }\n").unwrap();
    let broken = compare(root, &["check"], "");
    assert!(!broken.status.success());
    assert!(trace(&broken).contains("syntax hit"));
    fs::remove_file(&dependency).unwrap();
    assert!(!compare(root, &["check"], "").status.success());
    fs::write(&dependency, "mod lib/helper;\nfn bad( {").unwrap();
    assert!(!compare(root, &["check"], "").status.success());
    fs::write(&dependency, "mod lib/helper;\npub fn id() -> . { () }\n").unwrap();
    assert!(compare(root, &["check"], "").status.success());
    fs::remove_dir_all(root.join("out/.kio-cache")).unwrap();
    let lost = invoke(&test_binary!("kio"), root, &["check", "--linger=1s"], "");
    assert!(lost.status.success());
    assert!(!trace(&lost).contains("package hit"));
}

#[cfg(feature = "repl")]
#[test]
fn check_and_repl_share_syntax_in_both_directions_but_not_prompt_state() {
    let dir = package();
    let root = dir.path();
    let first = compare(root, &["check"], "");
    assert!(first.status.success());
    let prompt = compare(root, &["repl", "pkg"], ":type run\n:quit\n");
    assert!(trace(&prompt).contains("syntax hit"));
    assert!(String::from_utf8_lossy(&prompt.stdout).contains("run :"));
    fs::write(
        root.join("pkg.kio"),
        "mod pkg;\npub fn other() -> . { () }\n",
    )
    .unwrap();
    let blank = compare(root, &["repl"], ":enter pkg\n:type other\n:quit\n");
    assert!(trace(&blank).contains("syntax miss"));
    assert!(String::from_utf8_lossy(&blank.stdout).contains("other :"));
    let replay = compare(root, &["check", "pkg"], "");
    assert!(trace(&replay).contains("syntax hit"));
    let warm = invoke(&test_binary!("kio"), root, &["check", "--linger=1s"], "");
    assert!(warm.status.success());
}

#[test]
fn concurrent_starters_join_one_session_and_an_ordinary_check_stays_out() {
    let dir = package();
    let root = dir.path();
    let sessions = std::thread::scope(|threads| {
        let start = std::sync::Arc::new(std::sync::Barrier::new(3));
        let handles = (0..3)
            .map(|_| {
                let start = start.clone();
                threads.spawn(move || {
                    start.wait();
                    let out = invoke(&test_binary!("kio"), root, &["check", "--linger=45s"], "");
                    assert!(out.status.success(), "{out:?}");
                    trace(&out).lines().next().unwrap().to_owned()
                })
            })
            .collect::<Vec<_>>();
        handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert!(sessions[0].contains("idle=45s"), "{sessions:?}");
    assert!(sessions.iter().all(|s| s == &sessions[0]), "{sessions:?}");
    let independent = invoke(&test_binary!("kio"), root, &["check"], "");
    assert!(trace(&independent).is_empty());
    let bare = invoke(&test_binary!("kio"), root, &["check", "--linger"], "");
    assert!(trace(&bare).starts_with(&sessions[0]));
    let short = invoke(&test_binary!("kio"), root, &["check", "--linger=1s"], "");
    assert!(trace(&short).contains("idle=1s"));
}

#[test]
fn bad_timeout_and_duplicates_fail_before_startup() {
    let dir = package();
    for args in [
        vec!["check", "--linger=0m"],
        vec!["check", "--linger=3"],
        vec!["check", "--linger", "--linger=1s"],
    ] {
        let out = invoke(&test_binary!("kio"), dir.path(), &args, "");
        assert_eq!(out.status.code(), Some(2));
        assert!(trace(&out).is_empty());
    }
}

#[cfg(unix)]
#[test]
fn changing_only_an_output_symlink_rechecks_the_layout() {
    let dir = package();
    let root = dir.path();
    fs::write(root.join("pkg.pkg.kio"), "pkg pkg;\nbuild { cache \"out/.kio-cache/\"; target js { out \"out/js/\"; }; target rust { out \"out/rs/\"; } }\n").unwrap();
    let good = compare(root, &["check"], "");
    assert!(good.status.success(), "{good:?}");
    fs::create_dir_all(root.join("out/js")).unwrap();
    std::os::unix::fs::symlink("js", root.join("out/rs")).unwrap();
    let conflict = compare(root, &["check"], "");
    assert!(!conflict.status.success(), "{conflict:?}");
    assert!(!trace(&conflict).contains("package hit"));
    let _ = invoke(&test_binary!("kio"), root, &["check", "--linger=1s"], "");
}
