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
    let plan = p.test(&["preview", "contrib/author-name-1", "--lint-only"], 0);
    assert!(plan.contains("contrib/author-name-1 [lint]\t"));
    assert!(plan.contains("check compiler warnings"));
    assert!(!plan.contains("Host pool"));
    p.test(
        &[
            "preview",
            "contrib/author-name-1",
            "--lint-only",
            "--also-lint",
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
    assert!(
        text.lines()
            .filter(|l| l.contains("KNOWN_FAILING"))
            .all(|l| !l.contains("compare direct")),
        "{text}"
    );
    assert_eq!(text.matches("kio fmt --check").count(), 1, "{text}");
    let selected = p.test(&["preview", "contrib/author-1", "--impls=js"], 0);
    assert!(!selected.contains("author-2"));
    p.test(&["preview", "contrib/author-2", "--lint-only"], 2);
    p.put("test-data/contrib/author-2/KNOWN_FAILING", "typo");
    assert!(preview(2).contains("empty marker"));
}

#[cfg(unix)]
#[test]
fn a_program_reproducer_can_fail_before_it_has_any_output_to_compare() {
    use std::os::unix::fs::PermissionsExt;
    let p = corpus();
    example(&p, "author-1", "run.args");
    p.put("test-data/contrib/author-1/KNOWN_FAILING", "");
    let compiler = p.0.join("compiler");
    fs::write(
        &compiler,
        "#!/bin/sh\ntest \"$*\" = test || exit 127\nexit 1\n",
    )
    .unwrap();
    fs::set_permissions(&compiler, fs::Permissions::from_mode(0o755)).unwrap();
    let bin = env!("CARGO_BIN_EXE_kio-ci");
    let result = p
        .command(bin)
        .args([
            "test",
            "run",
            "--no-history",
            "--impls=js",
            "contrib/author-1",
        ])
        .env("KIO_BIN", &compiler)
        .env("KIO_RUNNER", bin)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(
        result.status.success() && text.contains("KNOWN_FAILING reproduced"),
        "{text}"
    );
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

#[cfg(unix)]
#[test]
fn a_law_reproducer_needs_a_compiler_failure_and_cannot_pass_on_a_stale_report() {
    use std::os::unix::fs::PermissionsExt;
    let p = corpus();
    example(&p, "author-1", "run.test-only");
    let put = |file: &str, text: &str| p.put(&format!("test-data/contrib/author-1/{file}"), text);
    put(
        "workdir/src/one.kio",
        "mod one;\nequiv unit() { (); (); }\n",
    );
    put("KNOWN_FAILING", "");
    put("expected.stdout", "pass equiv unit\n");
    let fake = p.0.join("fake");
    let trial = |test: &str, code| {
        fs::write(
            &fake,
            format!("#!/bin/sh\nset -eu\ntest \"$*\" = test || exit 127\n{test}\n"),
        )
        .unwrap();
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
        let out = p
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .env("KIO_BIN", &fake)
            .args(["test", "run", "contrib/author-1", "--no-history"])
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
    let early = trial("exit 50", 0);
    assert!(
        early.contains("kio test") && !early.contains("kio build"),
        "{early}"
    );
    assert!(trial("echo pass equiv unit", 1).contains("remove the marker"));
    assert!(trial("echo pass equiv other", 1).contains("stdout"));
    fs::remove_file(p.0.join("test-data/contrib/author-1/expected.stderr")).unwrap();
    put("expected.stderr.grep", "[\n");
    assert!(trial("exit 50", 1).contains("git grep failed"));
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
    put(
        "workdir/src/label.kio",
        "// read_ascii_line()\nfn label() { \"read_ascii_line()\" }\nfn try_read_ascii_line() {}",
    );
    plan(0);
    for reader in [
        "fn get() { log(\"// \"); io.read_ascii_line() }",
        "host fn read_ascii_line\n  () -> String;",
    ] {
        p.put("test-data/contrib/author-1/workdir/src/reader.kio", reader);
        assert!(plan(2).contains("input.stdin"));
    }
    p.put(
        "test-data/contrib/author-1/workdir/src/reader.kio",
        "mod reader;",
    );
    put("workdir/src/reader.kio", "host fn read_ascii_line();");
    plan(0);
    // The inventory above checks the root's own laws. Selecting the library
    // for execution additionally requires exactly one package in the case.
    let library = ["preview", "contrib/author-2", "--impls=js"];
    assert!(p.test(&library, 2).contains("one top-level package"));
    fs::remove_dir_all(p.0.join("test-data/contrib/author-2/workdir/src/example")).unwrap();
    put("workdir/demo.pkg.kio", "pkg demo;");
    let lib = p.test(&library, 0);
    assert!(
        lib.contains("kio test") && !lib.contains("kio build"),
        "{lib}"
    );
    for (file, text, message) in [
        ("extra", "", "unexpected entry"),
        ("workdir/nested/dep.dep.kio", "", "self-contained"),
        ("workdir/out/invalid.dep.kio", "", "self-contained"),
        ("workdir/host.py", "", "regular .kio source"),
        ("input.stdin", "unused", "input.stdin"),
        ("IS_KIO_PRIME", "", "IS_KIO_PRIME"),
        ("run.check-only", "", "unexpected entry"),
        ("run.build", "", "unexpected entry"),
        ("COMPARE_KIO_PRIME", "", "unexpected entry"),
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
        if marker == "IS_KIO_PRIME" {
            fs::remove_file(p.0.join("test-data/contrib/author-2/IS_KIO_PRIME")).unwrap();
        } else {
            put(marker, "");
        }
        plan(0);
    }
    put("workdir/demo.pkg.kio", "build {\n target js {\n }\n}\n");
    let with_target = p.test(&library, 0);
    assert!(
        with_target.contains("kio test") && !with_target.contains("kio build"),
        "{with_target}"
    );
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
