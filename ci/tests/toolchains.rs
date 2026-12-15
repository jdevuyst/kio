use kio_ci::toolchain::{Baseline, CATALOG, Catalog, Endpoint, Execution, Host, Support, Version};

#[test]
fn language_ids_round_trip_for_scripts_without_inspecting_the_store() {
    let ids = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_kio-ci"))
            .args(["toolchain", "list"])
            .args(args)
            .env("KIO_TOOLCHAINS_ROOT", "invalid-relative-store")
            .output()
            .unwrap()
    };
    for selection in ["--supported-set", "--portability-set", "rust,js"] {
        let out = ids(&[selection, "--format=ids"]);
        assert!(out.status.success(), "{out:?}");
        let names = String::from_utf8(out.stdout).unwrap();
        let value = names.trim_end();
        assert_eq!(names, format!("{value}\n"));
        assert!(!value.is_empty());
        assert!(value.split(',').all(|name| CATALOG.get(name).is_some()));
        if selection == "rust,js" {
            assert_eq!(value, selection);
        }
        let again = ids(&["--format=ids", value]);
        assert!(again.status.success());
        assert_eq!(again.stdout, names.as_bytes());
    }
    for invalid in [
        "--format=ids",
        "--format=local-ids",
        "--format=other",
        "js,js",
        "unknown",
    ] {
        let out = ids(&["--format=ids", invalid]);
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
    }
}

fn version(text: &str) -> Version {
    text.parse().unwrap()
}

#[test]
fn exact_versions_tolerate_trailing_zeroes_but_never_match_a_different_patch() {
    assert_eq!(version("6.4"), version("6.4.0"));
    assert_eq!(version("1.100.0").to_string(), "1.100.0");
    assert_ne!(version("6.4"), version("6.4.1"));
    assert!(version("1.100.0") > version("1.99.9"));
    for input in [
        "", ".", "6.", ".6", "6..3", "-1", "+1", "1.*", ">=6", "1.2-beta",
    ] {
        assert!(input.parse::<Version>().is_err(), "{input}");
    }
}

#[test]
fn compatibility_bounds_include_patches_within_the_release_line() {
    let capped = Support {
        floor: Endpoint {
            line: &[1, 1],
            environment: "old",
        },
        ceiling: Some(Endpoint {
            line: &[3],
            environment: "last3",
        }),
    };
    assert!(!capped.accepts(&version("1.0.9")));
    assert!(capped.accepts(&version("1.1")));
    assert!(capped.accepts(&version("3.99.2")));
    assert!(!capped.accepts(&version("4")));
    assert_eq!(capped.upper("development"), "last3");
    let narrow = Support {
        floor: Endpoint {
            line: &[3, 0],
            environment: "start",
        },
        ceiling: Some(Endpoint {
            line: &[3, 0],
            environment: "end",
        }),
    };
    assert!(narrow.accepts(&version("3")));
    assert!(narrow.accepts(&version("3.0.7")));
    assert!(!narrow.accepts(&version("3.1")));
    let open = Support::from_floor(&[4], "fourth");
    assert_eq!(open.upper("development"), "development");
    assert!(open.accepts(&version("12.0.1")));
}

#[test]
fn every_generation_requires_its_own_declaration_in_compiler_order() {
    const ONE: Baseline = Baseline {
        name: "v1",
        execution: Execution::Compiler(Support::from_floor(&[1], "old")),
    };
    const TWO: Baseline = Baseline {
        name: "v2",
        execution: Execution::Compiler(Support::from_floor(&[2], "dev")),
    };
    let complete = Catalog(&[Host {
        name: "test",
        runner_cache: None,
        latest: "dev",
        baselines: &[ONE, TWO],
    }]);
    let missing = Catalog(&[Host {
        name: "test",
        runner_cache: None,
        latest: "dev",
        baselines: &[TWO],
    }]);
    let both = "test\tv1\t-\ntest\tv2\t-\n";
    complete.check_compiler(both).unwrap();
    let error = missing.check_compiler(both).unwrap_err();
    assert!(error.contains("v1") && error.contains("test"), "{error}");
    for bad in [
        "",
        "test\tv2\t-\ntest\tv1\t-\n",
        "test\tv1\t-\n",
        "test\tv1\t-\ntest\tv1\t-\ntest\tv2\t-\n",
        "test\tv1\t-\ntest\tv2\t-\nother\tv1\t-\n",
        "test\tv1\t-\ntest\tv2\t-\textra\n",
    ] {
        assert!(complete.check_compiler(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn checker_and_runtime_requirements_are_independent() {
    let host = CATALOG.get("ts").unwrap();
    let b = host.baselines.iter().find(|b| b.name == "v5_0").unwrap();
    let js = b.execution.javascript().unwrap();
    assert_eq!(js.edition, "es2020");
    assert!(js.node.accepts(&version("14.21.3")));
    assert!(!js.node.accepts(&version("13.9")));
    assert!(
        b.execution
            .ordinary_tool()
            .unwrap()
            .accepts(&version("5.0.4"))
    );
    assert!(!js.node.accepts(&version("5.0.4")));
    let ts_only = Catalog(std::slice::from_ref(host));
    ts_only.check_compiler("ts\tv5_0\tes2020\n").unwrap();
    assert!(ts_only.check_compiler("ts\tv5_0\tes2022\n").is_err());
}
