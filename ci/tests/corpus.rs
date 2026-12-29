mod support;
use kio_ci::corpus::{Baselines, Body, Case, Coverage, Index, Mode, Routing, Shape, Targets};
use std::{fs, path::PathBuf};

struct Fixture(PathBuf);
const HOST: &str = "build {\n  target js {\n  };\n  target (ts, foo) {\n  };\n}\n";

impl Fixture {
    fn new(mode: &str) -> Self {
        let path = support::directory("kio ci corpus");
        let f = Self(path.canonicalize().unwrap());
        f.put("expected.exit", "0\n");
        f.put(mode, "");
        f
    }

    fn put(&self, relative: &str, text: &str) {
        let path = self.0.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn inspect(&self) -> Result<Case, String> {
        Index::scan(&self.0)
            .unwrap()
            .inspect(&self.0, Routing::AllowFrontend)
    }

    fn error(&self, text: &str) {
        let e = self.inspect().unwrap_err();
        assert!(e.contains(text), "{e}");
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn only_ordinary_successes_with_a_single_manifest_can_vary() {
    for mode in ["run.args", "COMPARE_KIO_PRIME"] {
        let f = Fixture::new(mode);
        f.put("workdir/app.pkg.kio", HOST);
        for dir in ["out", "target", ".hidden", "deep/generated"] {
            f.put(&format!("workdir/{dir}/other.pkg.kio"), "");
        }
        f.put("workdir/deep/generated/.kio-generated", "");
        let c = f.inspect().unwrap();
        assert_eq!(c.baselines, Baselines::Vary);
        assert_eq!(c.shape, Shape::Exact("app".into()));
        assert_eq!(c.targets, Targets::Named(vec!["js".into(), "ts".into()]));
        assert!(c.targets.includes("ts") && !c.targets.includes("java"));
        f.put("expected.exit", "11\n");
        if mode == "run.args" {
            assert_eq!(f.inspect().unwrap().baselines, Baselines::Preserve);
        } else {
            f.error("COMPARE_KIO_PRIME");
        }
        f.put("expected.exit", "0\r\n");
        for flag in ["FIXED_BASELINE", "KNOWN_FAILING"] {
            f.put(flag, "");
            let c = f.inspect().unwrap();
            assert_eq!(c.baselines, Baselines::Preserve);
            assert_eq!(c.known_failing, flag == "KNOWN_FAILING");
            fs::remove_file(f.0.join(flag)).unwrap();
        }
    }
}

#[test]
fn comparison_requires_a_successful_host_target_and_can_accompany_a_program() {
    let marker = "COMPARE_KIO_PRIME";
    let f = Fixture::new(marker);
    let manifest = "workdir/app.pkg.kio";
    f.put(manifest, HOST);
    let comparison = f.inspect().unwrap();
    assert_eq!(comparison.mode, Mode::ComparePrime);
    assert!(comparison.compare_prime);
    f.put("run.args", "--protocol hello");
    let program = f.inspect().unwrap();
    assert_eq!(program.mode, Mode::Arguments);
    assert!(program.compare_prime);
    f.put(marker, "typo");
    f.error("empty");
    f.put(marker, "");
    f.put("expected.exit", "40");
    f.error(marker);
    f.put("expected.exit", "0");
    f.put(manifest, "build {\n target kio-prime {\n }\n}\n");
    f.error(marker);
    f.put(manifest, HOST);
    fs::remove_file(f.0.join("run.args")).unwrap();
    for other in ["run.test-only", "run.check-only", "run.sh"] {
        f.put(other, "");
        f.error(marker);
        fs::remove_file(f.0.join(other)).unwrap();
    }
    f.put("NO_BUILD_BLOCK", "");
    f.error(marker);
    Fixture::new("run.build").error("unknown execution file");
}

#[test]
fn every_execution_file_excludes_every_other_one() {
    let modes = [
        "run.args",
        "run.check-only",
        "run.test-only",
        "run.doc-check",
        "run.observe",
        "run.sh",
    ];
    for (i, name) in modes.iter().enumerate() {
        let f = Fixture::new(name);
        f.put("workdir/app.pkg.kio", HOST);
        f.put("case.txt", "Why this case would fail if we missed a step.");
        for other in modes[i + 1..].iter().chain(["run.chek-only"].iter()) {
            f.put(other, "");
            f.error("multiple execution files");
            fs::remove_file(f.0.join(other)).unwrap();
        }
        fs::remove_file(f.0.join(name)).unwrap();
        fs::create_dir(f.0.join(name)).unwrap();
        f.error("regular file");
        fs::remove_dir(f.0.join(name)).unwrap();
        f.error("no execution file");
    }
    let f = Fixture::new("run.chek-only");
    f.error("unknown execution file");
    let f = Fixture::new("run.doc-check");
    f.put("run.doc-check", "false");
    f.error("must be empty");
}

#[test]
fn package_source_directories_do_not_hide_nested_manifests() {
    for prefix in ["src/out", "src/target", "deps/remapped/lib/out"] {
        let f = Fixture::new("run.args");
        f.put("workdir/app.pkg.kio", HOST);
        f.put("workdir/lib.dep.kio", "dep lib;");
        f.put("workdir/out/other.pkg.kio", HOST);
        assert_eq!(f.inspect().unwrap().shape, Shape::Exact("app".into()));
        f.put(&format!("workdir/{prefix}/nested.pkg.kio"), HOST);
        f.error("Multiple");
    }
}

#[test]
fn bad_execution_contracts_cannot_silently_disappear() {
    let f = Fixture::new("run.args");
    f.error("regular top-level");
    f.put("workdir/nested/lib.pkg.kio", HOST);
    f.error("Nested");
    f.put("workdir/app.pkg.kio", HOST);
    f.error("Multiple");
    f.put("run.check-only", "");
    f.error("multiple execution files");
    fs::remove_file(f.0.join("run.args")).unwrap();
    f.put("run.check-only", "x");
    f.error("must be empty");
    fs::remove_file(f.0.join("run.check-only")).unwrap();
    f.error("no execution file");
    f.put("run.chek-only", "");
    f.error("unknown execution file");
    f.put("run.check-only", "");
    f.error("multiple execution files");
}

#[test]
fn routed_scripts_must_declare_their_mode_in_the_header() {
    let f = Fixture::new("run.sh");
    f.put("workdir/app.pkg.kio", HOST);
    for (prefix, expected) in [
        ("#!/bin/sh\n\n".into(), Mode::CompilerScript),
        ("#\n".repeat(39), Mode::CompilerScript),
        ("#\n".repeat(40), Mode::HostScript),
        ("echo active\n".into(), Mode::HostScript),
    ] {
        f.put("run.sh", &format!("{prefix}# ROUTING: case-binary\n"));
        let c = f.inspect().unwrap();
        assert_eq!(c.mode, expected);
        assert_eq!(c.baselines, Baselines::Preserve);
        assert_eq!(
            Index::scan(&f.0)
                .unwrap()
                .inspect(&f.0, Routing::HostsRequired)
                .is_err(),
            expected.frontend()
        );
    }
}

#[test]
fn rejection_without_artifact_keeps_the_frontend_verdict() {
    let f = Fixture::new("run.check-only");
    assert!(f.inspect().unwrap().without_artifact());
    f.put("workdir/app.pkg.kio", "");
    for status in [0, 10, 11, 12, 13, 14, 15, 16, 20, 30, 40] {
        f.put("expected.exit", &format!("{status}\n"));
        let case = f.inspect().unwrap();
        assert_eq!(case.without_artifact(), status != 0 && status != 40);
        assert_eq!(case.mode, Mode::CheckOnly);
        assert_eq!(case.targets, Targets::Named(vec![]));
    }
    f.put("expected.exit", "0\n40\n");
    f.error("invalid expected.exit");
}

#[test]
fn missing_and_deliberately_unknown_targets_are_distinct() {
    let f = Fixture::new("run.sh");
    f.put("workdir/app.pkg.kio", "pkg app;\n");
    f.error("missing build targets");
    f.put("NO_BUILD_BLOCK", "");
    assert_eq!(f.inspect().unwrap().targets, Targets::Any);
    f.put("UNKNOWN_BUILD_TARGET", "");
    f.error("expected.exit 40");
    f.put("expected.exit", "40");
    f.error("missing build targets");
    f.put(
        "workdir/app.pkg.kio",
        "build {\n ;target absent {\n };\n}\n",
    );
    assert_eq!(f.inspect().unwrap().targets, Targets::Any);
}

#[test]
fn incomplete_peer_cannot_disappear_before_sampling() {
    let fixtures = Fixture::new("run.sh");
    let suite = fixtures.0.join("goldens");
    fixtures.put("goldens/00_success/kept/expected.exit", "0");
    fixtures.put("goldens/00_success/kept/run.args", "");
    // A script or expected file inside an existing case is private input.
    fixtures.put("goldens/00_success/kept/workdir/run.sh", "");
    fixtures.put("goldens/00_success/kept/workdir/host/expected.stdout", "");
    assert_eq!(Index::scan(&suite).unwrap().paths().count(), 1);
    for name in [
        "run.args",
        "run.check-only",
        "expected.stdout",
        "expected.stderr.ignore",
        "case.txt",
    ] {
        let relative = format!("goldens/00_success/lost/{name}");
        fixtures.put(&relative, "");
        let error = Index::scan(&suite)
            .err()
            .expect("missing expected.exit silently hid a case");
        let reason = error.to_string();
        assert!(
            reason.contains("lost") && reason.contains("expected.exit"),
            "{reason}"
        );
        fs::remove_file(fixtures.0.join(relative)).unwrap();
    }
    let lost = suite.join("00_success/lost");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("../kept/expected.exit", lost.join("expected.exit")).unwrap();
        assert!(Index::scan(&suite).is_err());
        fs::remove_file(lost.join("expected.exit")).unwrap();
    }
    fs::create_dir(lost.join("workdir")).unwrap();
    assert!(Index::scan(&suite).is_err());
}

#[test]
fn scan_finds_nested_cases_in_order_before_validating_a_selection() {
    let f = Fixture::new("run.sh");
    f.put("workdir/sub/expected.exit", "0");
    f.put("workdir/sub/workdir/lib.pkg.kio", HOST);
    f.put("workdir/app.pkg.kio", HOST);
    let index = Index::scan(&f.0).unwrap();
    let sub = f.0.join("workdir/sub");
    assert_eq!(
        index.paths().collect::<Vec<_>>(),
        [f.0.as_path(), sub.as_path()]
    );
    assert_eq!(
        index.inspect(&f.0, Routing::AllowFrontend).unwrap().shape,
        Shape::Exact("app".into())
    );
    assert!(index.inspect(&sub, Routing::AllowFrontend).is_err());
}

#[test]
fn ordering_uses_the_portable_name_including_separators() {
    let f = Fixture::new("run.sh");
    f.put("a/x/expected.exit", "0");
    f.put("a-other/expected.exit", "0");
    let index = Index::scan(&f.0).unwrap();
    assert_eq!(
        index.paths().collect::<Vec<_>>(),
        [f.0.clone(), f.0.join("a-other"), f.0.join("a/x")]
    );
}

#[cfg(unix)]
#[test]
fn a_linked_source_is_never_a_rewrite_candidate() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new("run.observe");
    f.put("src/lib.pkg.kio", HOST);
    let work = f.0.join("workdir");
    symlink("src", &work).unwrap();
    let case = f.inspect().unwrap();
    assert_eq!(case.shape, Shape::WorkdirSymlink);
    assert_eq!(case.baselines, Baselines::Preserve);
    fs::remove_file(&work).unwrap();
    fs::create_dir(&work).unwrap();
    symlink("../src/lib.pkg.kio", work.join("lib.pkg.kio")).unwrap();
    symlink("../missing", work.join("absent.pkg.kio")).unwrap();
    symlink("../src", work.join("dir.pkg.kio")).unwrap();
    symlink("..", work.join("cycle")).unwrap();
    assert_eq!(f.inspect().unwrap().shape, Shape::Symlink);
}

fn groups() -> Fixture {
    let f = Fixture::new("run.sh");
    for name in ["other", "flat", "b/β", "b/ø", "a/y", "a/x", "a/nested/z"] {
        for (file, text) in [
            ("expected.exit", "0"),
            ("run.args", ""),
            ("workdir/app.pkg.kio", HOST),
        ] {
            f.put(&format!("cases/{name}/{file}"), text);
        }
    }
    f.put("cases/a/nested/z/KNOWN_FAILING", "");
    f
}

fn one(seed: &str) -> Coverage<'_> {
    Coverage::Sample {
        per_bucket: 1.try_into().unwrap(),
        seed,
    }
}

#[test]
fn draw_per_bucket_keeps_required_failures_and_every_compiler_check_input() {
    use Body::*;
    let f = groups();
    let index = Index::scan(&f.0.join("cases")).unwrap();
    let bodies = |coverage| {
        index
            .select(Routing::AllowFrontend, coverage, |_| true)
            .unwrap()
            .into_iter()
            .map(|e| (e.name, e.body))
            .collect::<Vec<_>>()
    };
    let all = bodies(Coverage::All);
    assert_eq!(
        all.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
        ["a/nested/z", "a/x", "a/y", "b/ø", "b/β", "flat", "other"]
    );
    assert!(all.iter().all(|(_, b)| *b == Selected));
    for (seed, expected) in [
        (
            "a seed",
            [
                RequiredFailure,
                Selected,
                Omitted,
                Selected,
                Omitted,
                Selected,
                Omitted,
            ],
        ),
        (
            "0",
            [
                Selected, Omitted, Omitted, Omitted, Selected, Omitted, Selected,
            ],
        ),
    ] {
        let sampled = bodies(one(seed));
        assert_eq!(sampled, bodies(one(seed)));
        assert_eq!(
            sampled.iter().map(|(n, _)| n).collect::<Vec<_>>(),
            all.iter().map(|(n, _)| n).collect::<Vec<_>>()
        );
        assert_eq!(
            sampled.iter().map(|(_, b)| *b).collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn choose_the_cohort_before_ranking_and_validate_omitted_bodies() {
    let f = groups();
    let index = Index::scan(&f.0.join("cases")).unwrap();
    let route = Routing::HostsRequired;
    assert!(index.select(route, one(""), |_| true).is_err());
    assert!(index.select(route, one("a seed"), |_| false).is_err());
    let entries = index
        .select(route, one("a seed"), |p| p.ends_with("a/y"))
        .unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].body, Body::Selected);
    f.put("cases/a/y/run.sh", "");
    assert!(
        index
            .select(route, one("a seed"), |_| true)
            .unwrap_err()
            .contains("multiple execution files")
    );
}

#[test]
fn named_bodies_are_exact_and_do_not_drop_known_failures() {
    let f = groups();
    let index = Index::scan(&f.0.join("cases")).unwrap();
    let select = |names: &std::collections::BTreeSet<String>| {
        index.select(Routing::HostsRequired, Coverage::Named(names), |_| true)
    };
    assert!(select(&Default::default()).is_err());
    let mut names = std::collections::BTreeSet::from(["b/β".to_owned()]);
    let entries = select(&names).unwrap();
    assert_eq!(
        entries
            .iter()
            .filter(|e| e.body != Body::Omitted)
            .map(|e| (e.name.as_str(), e.body))
            .collect::<Vec<_>>(),
        [
            ("a/nested/z", Body::RequiredFailure),
            ("b/β", Body::Selected)
        ]
    );
    names.insert("a/y".to_owned());
    assert!(
        index
            .select(Routing::HostsRequired, Coverage::Named(&names), |p| !p
                .ends_with("a/y"))
            .unwrap_err()
            .contains("a/y")
    );
    names.insert("typo".to_owned());
    assert!(select(&names).unwrap_err().contains("typo"));
}

#[test]
fn compile_only_distinguishes_checks_builds_and_exclusions() {
    use kio_ci::plan::compile::{Action::*, Exclusion::*, Route::*, route};
    let f = groups();
    f.put("cases/a/x/IS_KIO_PRIME", "");
    f.put(
        "cases/b/β/workdir/app.pkg.kio",
        "build {\n target rust {\n }\n}\n",
    );
    for (case, file, body) in [
        ("other", "run.test-only", ""),
        ("flat", "run.check-only", ""),
        ("a/y", "run.sh", "# ROUTING: case-binary\n"),
        ("b/ø", "run.sh", ""),
    ] {
        fs::remove_file(f.0.join("cases").join(case).join("run.args")).unwrap();
        f.put(&format!("cases/{case}/{file}"), body);
    }
    let index = Index::scan(&f.0.join("cases")).unwrap();
    let entries = index
        .select(Routing::AllowFrontend, Coverage::All, |_| true)
        .unwrap();
    let routes: Vec<_> = entries
        .iter()
        .map(|e| (e.name.as_str(), route(e, "js")))
        .collect();
    assert_eq!(
        routes,
        [
            ("a/nested/z", Run(TestAndBuild)),
            ("a/x", Run(Build)),
            ("a/y", Run(CompilerScript)),
            ("b/ø", Skip(NeedsHostScript)),
            ("b/β", Skip(TargetAbsent)),
            ("flat", Run(Check)),
            ("other", Run(Test))
        ]
    );
    assert_eq!(route(&entries[2], "swift"), Run(CompilerScript));
    assert_eq!(route(&entries[5], "swift"), Run(Check));
    let sample = index
        .select(Routing::AllowFrontend, one("a seed"), |_| true)
        .unwrap();
    assert_eq!(route(&sample[0], "js"), Run(TestAndBuild));
    assert_eq!(route(&sample[2], "js"), Skip(OutsideSelection));
    assert_eq!(route(&sample[3], "js"), Skip(NeedsHostScript));
    assert_eq!(
        sample
            .iter()
            .filter(|e| matches!(route(e, "js"), Run(_)))
            .count(),
        3
    );
}
