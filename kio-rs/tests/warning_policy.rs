//! Warning identities, invocation-local selection and process status.
#![cfg(all(feature = "surface", feature = "prime", feature = "cli"))]

mod support;

use std::fs;
use std::path::Path;
use std::process::Command;
use support::test_binary;
use tempfile::TempDir;

fn kio(binary: &Path, root: &Path, args: &[&str], status: i32) -> String {
    let output = Command::new(binary)
        .current_dir(root)
        .env_remove("KIO_DEBUG_CORPUS_WARNING_REPORT")
        .args(args)
        .output()
        .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(status), "{args:?}\n{stderr}");
    stderr
}

#[test]
fn check_filters_raw_findings_from_the_cold_and_warm_package() {
    for binary in [test_binary!("kio"), test_binary!("kio-prime")] {
        let work = TempDir::new().unwrap();
        let root = work.path();
        fs::create_dir(root.join("src")).unwrap();
        fs::write(
            root.join("app.pkg.kio"),
            "pkg app; build { cache \"out/cache\"; } bridge { main; }\n",
        )
        .unwrap();
        fs::write(
            root.join("src/provider.kio"),
            "mod provider; pub fn helper() -> . { () }\n",
        )
        .unwrap();
        fs::write(root.join("src/main.kio"), "mod main; import provider {fn helper} fn dead() -> . { () } pub fn go(arg: .) -> . { () }\n").unwrap();

        let check = |args: &[&str], status| kio(&binary, root, args, status);
        // The first cache record is written by a filtered invocation.
        let shown = check(&["check", "--ignore-warning", "unused-import"], 0);
        assert!(shown.contains("warning[unused-binding]:"), "{shown}");
        assert!(
            shown.contains("warning[unused-private-declaration]:"),
            "{shown}"
        );
        assert!(!shown.contains("warning[unused-import]:"), "{shown}");
        for (command, status) in [(&["check"][..], 0), (&["check", "--deny-warnings"][..], 90)] {
            let shown = check(command, status);
            assert!(shown.contains("warning[unused-import]:"), "{shown}");
        }
        let mixed = check(
            &[
                "check",
                "--deny-warnings",
                "--ignore-warning",
                "unused-binding",
                "--ignore-warning",
                "unused-import",
            ],
            90,
        );
        assert!(
            mixed.contains("warning[unused-private-declaration]:"),
            "{mixed}"
        );
        assert!(!mixed.contains("warning[unused-binding]:"), "{mixed}");
        let hidden = [
            "check",
            "--ignore-warning",
            "unused-binding",
            "--deny-warnings",
            "--ignore-warning",
            "unused-private-declaration",
            "--ignore-warning",
            "unused-import",
            "--ignore-warning",
            "unused-import",
        ];
        let report = root.join("findings.jsonl");
        let output = Command::new(&binary)
            .current_dir(root)
            .args(hidden)
            .env("KIO_DEBUG_CORPUS_WARNING_REPORT", &report)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert!(
            !String::from_utf8(output.stderr)
                .unwrap()
                .contains("warning[")
        );
        let raw: serde_json::Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
        assert_eq!(raw["warnings"].as_array().unwrap().len(), 3, "{raw}");

        fs::write(
            root.join("src/main.kio"),
            "mod main; host type T; pub fn broken() -> T { () }\n",
        )
        .unwrap();
        let error = check(&hidden, 14);
        assert!(error.contains("type mismatch"), "{error}");
    }
}

#[test]
fn unknown_warning_links_to_the_offline_and_online_code_index() {
    let root = TempDir::new().unwrap();
    let path = "docs/codes/README.md";
    let link = format!(
        "kio manual cat {path} ({}/{path})",
        kio_lang::KIO_DOCS_BASE_URL
    );
    for binary in [test_binary!("kio"), test_binary!("kio-prime")] {
        let error = kio(
            &binary,
            root.path(),
            &["check", "--ignore-warning", "unused-improt"],
            2,
        );
        assert!(error.contains(&link), "{error}");
    }
}

#[test]
fn unknown_error_numeric_and_missing_selectors_fail_before_output_or_mutation() {
    let root = TempDir::new().unwrap();
    fs::create_dir(root.path().join("src")).unwrap();
    fs::write(
        root.path().join("app.pkg.kio"),
        "pkg app; build { target kio-prime { out \"output\"; } } bridge { main; }\n",
    )
    .unwrap();
    fs::write(
        root.path().join("src/main.kio"),
        "mod main; pub fn go() -> . { () }\n",
    )
    .unwrap();
    for binary in [test_binary!("kio"), test_binary!("kio-prime")] {
        for (command, value) in [
            ("check", "unused-improt"),
            ("build", "14"),
            ("sig", "type-error"),
            ("dep", "--no-cache"),
        ] {
            let mut args = vec![command];
            if command == "sig" {
                args.push("stage");
            }
            if command == "dep" {
                args.push("update");
            }
            args.extend(["--ignore-warning", value]);
            let error = kio(&binary, root.path(), &args, 2);
            assert!(error.contains(value), "{error}");
        }
        let error = kio(&binary, root.path(), &["check", "--ignore-warning"], 2);
        assert!(error.contains("warning keyword"), "{error}");
        assert!(!root.path().join("output").exists());
        assert!(!root.path().join("app.sig.kio").exists());
    }
}

#[test]
fn cache_write_failure_can_be_selected_without_losing_other_findings() {
    for binary in [test_binary!("kio"), test_binary!("kio-prime")] {
        let work = TempDir::new().unwrap();
        let root = work.path();
        fs::create_dir(root.join("src")).unwrap();
        fs::write(
            root.join("app.pkg.kio"),
            "pkg app; build { cache \"out/cache\"; } bridge { main; }\n",
        )
        .unwrap();
        fs::write(
            root.join("src/main.kio"),
            "mod main; pub fn go() -> . { () }\n",
        )
        .unwrap();
        // The cache itself opens, but its per-package directory cannot be created.
        fs::create_dir_all(root.join("out/cache/package-check")).unwrap();
        fs::write(root.join("out/cache/package-check/app"), "file").unwrap();
        let warning = kio(&binary, root, &["check", "--deny-warnings"], 90);
        assert!(
            warning.contains("warning[cache-write-failed]:"),
            "{warning}"
        );
        let ignored = kio(
            &binary,
            root,
            &[
                "check",
                "--deny-warnings",
                "--ignore-warning",
                "cache-write-failed",
            ],
            0,
        );
        assert!(!ignored.contains("warning["), "{ignored}");
    }
}

#[test]
fn signature_warnings_remain_independent_of_status_and_recording() {
    for binary in [test_binary!("kio"), test_binary!("kio-prime")] {
        let work = TempDir::new().unwrap();
        let root = work.path();
        fs::create_dir(root.join("src")).unwrap();
        fs::write(root.join("app.pkg.kio"), "pkg app; bridge { main; }\n").unwrap();
        let module = root.join("src/main.kio");
        let baseline = "mod main; pub fn serve() -> . { () }\n";
        fs::write(&module, baseline).unwrap();
        let run = |args: &[&str], status| kio(&binary, root, args, status);
        run(&["sig", "stage"], 0);
        run(&["sig", "commit"], 0);
        fs::write(&module, format!("{baseline}pub fn temp() -> . {{ () }}\n")).unwrap();
        run(&["sig", "stage"], 0);
        fs::write(&module, baseline).unwrap();
        let stage = run(&["sig", "stage", "--stdout"], 0);
        assert!(
            stage.contains("warning[signature-draft-net-zero]:"),
            "{stage}"
        );
        let quiet = run(
            &[
                "sig",
                "stage",
                "--ignore-warning",
                "signature-draft-net-zero",
            ],
            0,
        );
        assert!(!quiet.contains("warning["), "{quiet}");
        fs::write(&module, "mod main;\n").unwrap();
        let warning = run(&["check", "--deny-warnings"], 90);
        assert!(
            warning.contains("warning[unrecorded-signature-break]:"),
            "{warning}"
        );
        run(
            &[
                "check",
                "--deny-warnings",
                "--ignore-warning",
                "unrecorded-signature-break",
            ],
            0,
        );
        run(
            &[
                "sig",
                "status",
                "--ignore-warning",
                "unrecorded-signature-break",
            ],
            80,
        );
    }
}

#[test]
fn hiding_a_dependency_update_warning_never_authorizes_a_break() {
    for binary in [test_binary!("kio"), test_binary!("kio-prime")] {
        let work = TempDir::new().unwrap();
        let provider = work.path().join("provider");
        fs::create_dir_all(provider.join("src")).unwrap();
        let run = |cwd: &Path, args: &[&str], status| {
            let output = Command::new(&binary)
                .current_dir(cwd)
                .args(args)
                .env("KIO_CACHE_HOME", work.path().join("cache"))
                .output()
                .unwrap();
            let stderr = String::from_utf8(output.stderr).unwrap();
            assert_eq!(output.status.code(), Some(status), "{args:?}\n{stderr}");
            stderr
        };
        let git = |args: &[&str]| {
            let result = Command::new("git")
                .current_dir(&provider)
                .args([
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(result.status.success(), "git {args:?}: {result:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        fs::write(provider.join("lib.pkg.kio"), "pkg lib; bridge { api; }\n").unwrap();
        let source = provider.join("src/api.kio");
        fs::write(
            &source,
            "mod api; pub fn first() -> . { () } pub fn second() -> . { () }\n",
        )
        .unwrap();
        run(&provider, &["sig", "stage"], 0);
        run(&provider, &["sig", "commit"], 0);
        git(&["add", "src/api.kio", "lib.pkg.kio", "lib.sig.kio"]);
        git(&["commit", "-qm", "Initial exports"]);

        let consumers = [work.path().join("show"), work.path().join("ignore")];
        // Use forward slashes even on Windows, where backslashes in a Kio string are escapes.
        let url = provider
            .to_str()
            .unwrap()
            .replace('\\', "/")
            .replace('"', "\\\"");
        for consumer in &consumers {
            fs::create_dir(consumer).unwrap();
            fs::write(consumer.join("app.pkg.kio"), "pkg app;\n").unwrap();
            fs::write(
                consumer.join("lib.dep.kio"),
                format!("dep lib; source {{ git \"{url}\"; ref \"main\"; }}\n"),
            )
            .unwrap();
            run(consumer, &["dep", "fetch"], 0);
        }

        fs::write(&source, "mod api; pub fn first() -> . { () }\n").unwrap();
        run(&provider, &["sig", "stage", "--force"], 0);
        run(&provider, &["sig", "commit"], 0);
        git(&["commit", "-qam", "Remove second export"]);
        let ignored = &consumers[1];
        let lock = ignored.join("lib.lock.kio");
        let before = fs::read(&lock).unwrap();
        run(
            ignored,
            &[
                "dep",
                "update",
                "--ignore-warning",
                "breaking-dependency-update",
            ],
            30,
        );
        assert_eq!(fs::read(&lock).unwrap(), before);
        let shown = run(&consumers[0], &["dep", "update", "--allow-breaking"], 0);
        assert!(
            shown.contains("warning[breaking-dependency-update]:"),
            "{shown}"
        );
        let hidden = run(
            ignored,
            &[
                "dep",
                "update",
                "--ignore-warning",
                "breaking-dependency-update",
                "--allow-breaking",
            ],
            0,
        );
        assert!(!hidden.contains("warning["), "{hidden}");
        assert_eq!(
            fs::read(&lock).unwrap(),
            fs::read(consumers[0].join("lib.lock.kio")).unwrap()
        );
        assert_ne!(fs::read(&lock).unwrap(), before);
    }
}
