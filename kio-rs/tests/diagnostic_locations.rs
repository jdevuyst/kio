//! Diagnostic source locations and declaration ownership through the compiler CLI.

#![cfg(all(feature = "surface", feature = "prime", feature = "cli"))]

mod support;

use std::{fs, path::Path, process::Command};
use support::test_binary;

use tempfile::TempDir;

#[test]
fn tabbed_type_mismatch_excerpts_align_without_changing_source_columns() {
    for binary in [test_binary!("kio"), test_binary!("kio-prime")] {
        for (annotation, body, expected_column) in [("W", "\t()", 2), ("\tW", " \t\t()", 4)] {
            let fixture = TempDir::new().expect("create diagnostic fixture");
            fs::write(
                fixture.path().join("probe.pkg.kio"),
                "pkg probe;\nbridge { main; }\n",
            )
            .unwrap();
            fs::write(
                fixture.path().join("main.kio"),
                format!(
                    "mod main;\ntype {{ W: . {{ mk; get; }} }};\nfn caller() -> {annotation} {{\n{body}\n}}\n"
                ),
            ).unwrap();
            let output = Command::new(&binary)
                .args(["check", "--no-cache"])
                .current_dir(fixture.path())
                .output()
                .expect("run compiler");
            let stderr = String::from_utf8(output.stderr).expect("UTF-8 diagnostic");
            assert_eq!(output.status.code(), Some(14), "{stderr}");
            assert!(output.stdout.is_empty(), "diagnostics belong on stderr");
            assert!(!stderr.contains('\x1b'), "captured output must be plain");
            assert!(
                !stderr.contains('\t'),
                "tabs must not depend on the terminal: {stderr}"
            );
            assert!(
                stderr.contains(&format!("main.kio:4:{expected_column}: error:")),
                "{stderr}"
            );
            let lines = stderr.lines().collect::<Vec<_>>();
            let primary = lines
                .iter()
                .position(|line| line.starts_with("4 | "))
                .unwrap();
            assert_eq!(
                lines[primary].find("()"),
                lines[primary + 1].find("^^"),
                "{stderr}"
            );
            let secondary = lines
                .iter()
                .position(|line| line.starts_with("3 | "))
                .unwrap();
            assert_eq!(
                lines[secondary].find('W'),
                lines[secondary + 1].find('-'),
                "{stderr}"
            );
        }
    }
}

#[test]
fn scoped_nominal_payload_uses_belong_to_the_nested_declarations() {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    fs::create_dir(root.join("app")).unwrap();
    fs::write(
        root.join("probe.pkg.kio"),
        "pkg probe;\nbuild { target kio-prime { out \"out/prime/\"; } }\nbridge { app; }\n",
    )
    .unwrap();
    fs::write(
        root.join("app.kio"),
        "mod app;\nimport app/detail as detail;\npub fn run() -> . { let _ = detail.Live.mk(()); () }\n",
    )
    .unwrap();
    fs::write(
        root.join("app/detail.kio"),
        concat!(
            "mod app/detail;\n",
            "pub(app) type Live_payload = .;\n",
            "pub(app) type Dead_payload = .;\n",
            "pub(app) type Choice = { Live: Live_payload } | { Dead: Dead_payload };\n",
        ),
    )
    .unwrap();

    let check = |binary: &Path, dir: &Path| {
        let output = Command::new(binary)
            .args(["--no-cache", "check", "--deny-warnings"])
            .current_dir(dir)
            .output()
            .expect("check scoped nominal declarations");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(90), "{stderr}");
        assert!(output.stdout.is_empty());
        stderr
    };
    let full = test_binary!("kio");
    let stderr = check(&full, root);
    assert_eq!(
        stderr
            .lines()
            .filter(|line| line.contains(": warning: "))
            .collect::<Vec<_>>(),
        [
            "app/detail.kio:3:15: warning: scoped-public type `Dead_payload` is transitively unused",
            "app/detail.kio:4:15: warning: scoped-public type `Choice` is transitively unused",
            "app/detail.kio:4:26: warning: scoped-public projector `Live.get` is transitively unused",
            "app/detail.kio:4:51: warning: scoped-public type `Dead` is transitively unused",
            "app/detail.kio:4:51: warning: scoped-public constructor `Dead.mk` is transitively unused",
            "app/detail.kio:4:51: warning: scoped-public projector `Dead.get` is transitively unused",
        ]
    );

    let emitted = Command::new(full)
        .args(["--no-cache", "build", "kio-prime"])
        .current_dir(root)
        .output()
        .expect("emit the scoped nominal workspace");
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let prime = check(&test_binary!("kio-prime"), &root.join("out/prime"));
    let subjects = |diagnostics: &str| {
        let mut subjects: Vec<_> = diagnostics
            .lines()
            .filter_map(|line| line.split_once(": warning: "))
            .map(|(_, subject)| subject.to_owned())
            .collect();
        subjects.sort();
        subjects
    };
    assert_eq!(subjects(&prime), subjects(&stderr));
}
