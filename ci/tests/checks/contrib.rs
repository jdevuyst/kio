//! Only checked-in, reviewed contributions can be run. Exercise the
//! file contract and plan using temporary repositories without a compiler.
use super::{Project, fs};

fn corpus() -> Project {
    let p = Project::new();
    p.put("test-data/contrib/README.md", "");
    p
}

fn example(p: &Project, name: &str, mode: &str) {
    for (path, text) in [
        ("README.md", ""),
        ("expected.stdout", ""),
        ("expected.stderr", ""),
        ("expected.exit", "0\n"),
        (mode, ""),
        ("workdir/demo.pkg.kio", "build {\n target js {\n }\n}\n"),
    ] {
        p.put(&format!("test-data/contrib/{name}/{path}"), text);
    }
}

#[test]
fn sample_preserves_all_sources_and_named_source_needs_no_host() {
    let p = corpus();
    assert!(
        p.test(&["run", "contrib", "--no-history"], 0)
            .contains("no cases")
    );
    p.test(&["preview", "contrib/missing-1"], 2);
    for n in 0..12 {
        example(&p, &format!("author-name-{n}"), "run.args");
    }
    let plan = p.test(
        &["preview", "contrib", "--impls=js", "--case-seed=examples"],
        0,
    );
    assert_eq!(
        plan.matches("compare direct and Kio′ output").count(),
        10,
        "{plan}"
    );
    assert_eq!(plan.matches("kio fmt --check").count(), 12);
    assert!(!plan.contains("dep fetch"));
    assert!(!plan.contains("check dependency trees"));
    assert_eq!(
        p.test(
            &[
                "preview",
                "contrib",
                "--impls=js@es2020",
                "--case-coverage=contrib:3"
            ],
            0
        )
        .matches("compare direct and Kio′ output")
        .count(),
        3
    );
    let plan = p.test(&["preview", "contrib/author-name-1/source"], 0);
    assert!(plan.contains("check compiler warnings"));
    assert!(!plan.contains("Host pool"));
    p.test(
        &[
            "preview",
            "contrib/author-name-1",
            "contrib/author-name-1/source",
        ],
        2,
    );
}

#[test]
fn checked_contribution_scripts_use_the_reviewed_case_only() {
    let p = corpus();
    example(&p, "author-1", "run.sh");
    example(&p, "author-2", "run.sh");
    p.put("test-data/contrib/author-1/run.sh", "echo hello\n");
    p.put(
        "test-data/contrib/author-2/run.sh",
        "# ROUTING: case-binary\nexit 0\n",
    );
    let args = ["preview", "contrib/author-1", "--impls=js"];
    let plan = p.test(&args, 0);
    assert!(
        plan.contains("Brush run.sh (js)") && plan.contains("check IS_KIO_PRIME"),
        "{plan}"
    );
    assert!(!plan.contains("author-2"));
    let frontend = p.test(
        &[
            "preview",
            "contrib/author-2",
            "--pinned-impls",
            "--all-impls",
        ],
        0,
    );
    assert!(
        frontend.contains("Brush run.sh") && !frontend.contains("author-1"),
        "{frontend}"
    );
    p.put("test-data/contrib/author-1/run.sh", "if then\n");
    p.test(&args, 2);
}

#[test]
fn reproducers_stay_in_the_sample_but_do_not_get_source_checks() {
    let p = corpus();
    example(&p, "author-1", "run.args");
    for n in 2..=4 {
        example(&p, &format!("author-{n}"), "run.args");
        p.put(&format!("test-data/contrib/author-{n}/KNOWN_FAILING"), "");
    }
    let preview = |code| {
        p.test(
            &["preview", "contrib", "--sample-cases=1", "--impls=js"],
            code,
        )
    };
    let text = preview(0);
    assert_eq!(text.matches("KNOWN_FAILING").count(), 3, "{text}");
    assert_eq!(text.matches("kio fmt --check").count(), 1, "{text}");
    let selected = p.test(&["preview", "contrib/author-1", "--impls=js"], 0);
    assert!(!selected.contains("author-2"));
    p.test(&["preview", "contrib/author-2/source"], 2);
    p.put("test-data/contrib/author-2/KNOWN_FAILING", "typo");
    assert!(preview(2).contains("empty marker"));
}

#[test]
fn known_failures_need_a_completed_mismatch_and_reject_a_stale_marker() {
    let p = corpus();
    example(&p, "author-1", "run.sh");
    p.put("test-data/contrib/author-1/KNOWN_FAILING", "");
    let bin = env!("CARGO_BIN_EXE_kio-ci");
    let run = |script: &str, code| {
        p.put("test-data/contrib/author-1/run.sh", script);
        let out = p
            .command(bin)
            .args([
                "test",
                "run",
                "--impls=js",
                "--no-history",
                "contrib/author-1",
            ])
            .env("KIO_BIN", bin)
            .env("KIO_RUNNER", bin)
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.status.code(), Some(code), "{text}");
        text
    };
    assert!(run("exit 1\n", 0).contains("warning: KNOWN_FAILING reproduced"));
    assert!(run("echo wrong\n", 0).contains("KNOWN_FAILING"));
    assert!(run("exit 0\n", 1).contains("remove the marker"));
    assert!(run("exit 127\n", 1).contains("127"));
    p.put("test-data/contrib/author-1/expected.stderr.grep", "[\n");
    fs::remove_file(p.0.join("test-data/contrib/author-1/expected.stderr")).unwrap();
    assert!(run("exit 1\n", 1).contains("git grep failed"));
}

#[test]
fn contribution_layout_is_checked_even_outside_named_cases() {
    let p = corpus();
    example(&p, "author-1", "run.args");
    example(&p, "author-2", "run.test-only");
    let plan = |code| p.test(&["preview", "contrib/author-1", "--impls=js"], code);
    assert!(plan(2).contains("equiv law"));
    let put = |file: &str, text: &str| p.put(&format!("test-data/contrib/author-2/{file}"), text);
    put("workdir/laws.kio", "equiv law { () == () }");
    assert!(plan(2).contains("equiv law"));
    put("workdir/src/example/nested.pkg.kio", "pkg nested;");
    put("workdir/src/example/src/law.kio", "equiv law { () == () }");
    assert!(plan(2).contains("equiv law"));
    put("workdir/src/example/src/io.kio", "read_ascii_line ()");
    put("workdir/io.kio", "read_ascii_line ()");
    put("workdir/src/out/laws.kio", "equiv law { () == () }");
    plan(0);
    // The inventory above checks the root's own laws. Selecting the library
    // for a host build additionally requires exactly one package in the case.
    let library = ["preview", "contrib/author-2", "--impls=js"];
    assert!(p.test(&library, 2).contains("one top-level package"));
    fs::remove_dir_all(p.0.join("test-data/contrib/author-2/workdir/src/example")).unwrap();
    let lib = p.test(&library, 0);
    assert!(
        lib.contains("kio test") && lib.contains("kio build js"),
        "{lib}"
    );
    for (file, text, message) in [
        ("extra", "", "unexpected entry"),
        ("workdir/nested/dep.dep.kio", "", "self-contained"),
        ("workdir/out/invalid.dep.kio", "", "self-contained"),
        ("workdir/host.py", "", "regular .kio source"),
        (
            "workdir/src/out/io.kio",
            "read_ascii_line ()",
            "input.stdin",
        ),
        ("run.check-only", "", "unexpected entry"),
        ("run.sh", "exit 1", "multiple execution files"),
        ("workdir/out/expected.exit", "0", "unexpected case root"),
    ] {
        put(file, text);
        let reason = plan(2);
        assert!(reason.contains(message), "{file}: {reason}");
        fs::remove_file(p.0.join("test-data/contrib/author-2").join(file)).unwrap();
    }
    for marker in ["run.test-only", "IS_KIO_PRIME"] {
        put(marker, "\n");
        let error = plan(2);
        assert!(error.contains(marker) && error.contains("empty"), "{error}");
        put(marker, "");
        plan(0);
    }
    put("expected.stdout", "unexpected");
    assert!(plan(2).contains("empty expected.stdout"));
    put("expected.stdout", "");
    put("expected.exit", "00");
    assert!(plan(2).contains("exactly 0"));
    put("expected.exit", "0");
    put("workdir/out/local.o", "local");
    plan(0);
    example(&p, "Bad-name", "run.args");
    assert!(plan(2).contains("github-username"));
}

#[cfg(unix)]
#[test]
fn contribution_links_are_rejected_before_loading_scripts() {
    let p = corpus();
    example(&p, "contributor-1", "run.args");
    let dir = p.0.join("test-data/contrib/contributor-1");
    std::os::unix::fs::symlink("missing", dir.join("run.sh")).unwrap();
    assert!(p.test(&["list", "contrib"], 2).contains("unexpected entry"));
    fs::remove_file(dir.join("run.sh")).unwrap();
    std::os::unix::fs::symlink("missing", dir.join("workdir/module.kio")).unwrap();
    assert!(
        p.test(&["list", "contrib"], 2)
            .contains("regular .kio source")
    );
}
