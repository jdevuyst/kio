use kio_ci::plan::{CaseKey, Resolved, Runner, Selection};
use kio_ci::toolchain::{
    Baseline, CATALOG, Catalog, Endpoint, Environment, Execution, Host, Installation, Origin,
    Support,
};

fn tool(host: &'static str, version: &str, origin: Origin) -> Installation {
    Installation {
        host,
        version: version.parse().unwrap(),
        origin,
    }
}

fn env(search: &str) -> Environment {
    Environment {
        program: "compiler".into(),
        search: search.into(),
        variables: Default::default(),
    }
}

fn path(search: &str) -> Origin {
    Origin::Local(env(search))
}

fn local(host: &'static str, version: &str) -> Installation {
    tool(host, version, path("bin"))
}

fn pin(host: &'static str, version: &str, id: &'static str) -> Installation {
    tool(
        host,
        version,
        Origin::Verified {
            id,
            environment: env("verified"),
        },
    )
}

fn key(seed: u32, relative_name: &str) -> CaseKey<'_> {
    CaseKey {
        scope: "checks/orchestrators/golden-tests",
        phase: "regular",
        corpus: "goldens",
        relative_name,
        seed,
    }
}

fn resolve<'a>(args: &[&str], tools: &'a [Installation]) -> Result<Resolved<'a>, String> {
    Selection::parse(&CATALOG, args)?.resolve(tools)
}

fn rows(plan: &Resolved<'_>, case: &CaseKey<'_>) -> Vec<String> {
    plan.ordinary_case(case, |_| true)
        .unwrap()
        .into_iter()
        .map(|row| {
            let version = match row.runner {
                Runner::QuickJs => "embedded".to_owned(),
                Runner::Tool(t) => t.version.to_string(),
            };
            format!("{}/{}/{}", row.host, row.baseline, version)
        })
        .collect()
}

#[test]
fn named_requests_are_checked_before_drawing_and_never_substituted() {
    let tools = [
        local("swift", "6.4.2"),
        local("swift", "6.4"),
        local("rust", "1.100.1"),
    ];
    let err = resolve(&["--impls=rust,swift@6.4.1"], &tools).unwrap_err();
    assert!(err.contains("swift/v6_4") && err.contains("6.4.1"), "{err}");
    let plan = resolve(&["--impls=swift@6.4.0"], &tools).unwrap();
    assert_eq!(rows(&plan, &key(0, "case")), ["swift/v6_4/6.4"]);
    assert!(
        plan.ordinary_case(&key(0, "case"), |h| h == "rust")
            .is_none()
    );
    assert!(resolve(&["--impls=rust", "--impl-version=upper"], &tools).is_err());
}

#[test]
fn swift_uses_one_pin_for_both_endpoints_and_skips_older_local_tools() {
    let swift = Catalog(std::slice::from_ref(CATALOG.get("swift").unwrap()));
    let tools = [local("swift", "6.3.3"), local("swift", "6.4")];
    let choose = Selection::parse(&swift, &[]).unwrap();
    assert!(choose.resolve(&tools[..1]).is_err());
    let plan = choose.resolve(&tools).unwrap();
    for seed in 0..16 {
        assert_eq!(rows(&plan, &key(seed, "case")), ["swift/v6_4/6.4"]);
    }
    let pinned = Selection::parse(&swift, &["--pinned-impls", "--impl-version=both"]).unwrap();
    let installed = [pin("swift", "6.4", "development")];
    assert_eq!(pinned.ordinary_pins().len(), 1);
    assert_eq!(
        rows(&pinned.resolve(&installed).unwrap(), &key(0, "case")),
        ["swift/v6_4/6.4"]
    );
}

#[test]
fn mixed_requests_keep_exact_versions_fixed_and_expand_only_eligible_hosts() {
    let tools = [
        local("swift", "6.4.1"),
        local("swift", "6.4"),
        pin("rust", "1.100.0", "rust1_100"),
        pin("rust", "1.100.1", "development"),
    ];
    let plan = resolve(
        &[
            "--impls=swift@6.4.1,rust",
            "--all-impls",
            "--impl-version=both",
        ],
        &tools,
    )
    .unwrap();
    let case = key(123, "case");
    assert_eq!(
        rows(&plan, &case),
        [
            "swift/v6_4/6.4.1",
            "rust/v1_100/1.100.0",
            "rust/v1_100/1.100.1"
        ]
    );
    let swift = plan.ordinary_case(&case, |h| h == "swift").unwrap();
    assert_eq!(swift.len(), 1);
    assert_eq!(swift[0].host, "swift");
}

#[test]
fn only_non_strict_sampling_can_fall_back_to_the_upper_pin() {
    let rust = Catalog(std::slice::from_ref(CATALOG.get("rust").unwrap()));
    let upper = [
        pin("rust", "1.100.1", "development"),
        local("rust", "1.100.0"),
    ];
    let lower = [pin("rust", "1.100.0", "rust1_100")];
    for pool in ["--impls=rust", "--discover-impls"] {
        let selection = Selection::parse(&rust, &[pool, "--impl-version=sample"]).unwrap();
        let plan = selection.resolve(&upper).unwrap();
        assert_eq!(rows(&plan, &key(0, "case")), ["rust/v1_100/1.100.1"]);
        assert_eq!(plan.notices.len(), 1);
        assert!(plan.notices[0].contains("rust1_100"));
        assert!(
            selection
                .resolve(&lower)
                .unwrap_err()
                .contains("development")
        );
    }
    let strict = Selection::parse(&rust, &["--pinned-impls"]).unwrap();
    assert!(strict.resolve(&upper).unwrap_err().contains("rust1_100"));
    for policy in ["--impl-version=lower", "--impl-version=both"] {
        let automatic = Selection::parse(&rust, &[policy]).unwrap();
        let err = automatic.resolve(&upper).unwrap_err();
        assert!(
            err.contains("skipping rust") && err.contains("no available"),
            "{err}"
        );
        let named = resolve(&[policy, "--impls=rust"], &upper).unwrap_err();
        assert!(named.contains("rust1_100") && !named.contains("skipping"));
    }
}

#[test]
fn independent_js_clients_need_node_even_when_the_edition_is_fixed() {
    let args = ["--impls=js@es2020"];
    let protocol = Selection::parse(&CATALOG, &args).unwrap();
    assert_eq!(
        rows(&protocol.resolve(&[]).unwrap(), &key(0, "one")),
        ["js/es2020/embedded"]
    );
    let clients = protocol.for_host_clients();
    assert!(clients.resolve(&[]).is_err());
    assert!(clients.resolve(&[local("js", "14.21.3")]).is_err());
    let local_tools = [local("js", "24.24.0")];
    assert_eq!(
        rows(&clients.resolve(&local_tools).unwrap(), &key(0, "one")),
        ["js/es2020/24.24.0"]
    );
    let pinned = Selection::parse(&CATALOG, &["--impls=js", "--impl-version=both"])
        .unwrap()
        .for_host_clients();
    let tools = [
        pin("js", "14.21.3", "node14"),
        pin("js", "24.24.0", "development"),
    ];
    assert_eq!(
        rows(&pinned.resolve(&tools).unwrap(), &key(0, "one")),
        ["js/es2020/24.24.0"]
    );
}

#[test]
fn a_locked_runtime_does_not_multiply_by_node_versions() {
    let tools = [
        pin("ts", "5.0.4", "typescript5_0"),
        pin("ts", "6.0.3", "development"),
        pin("rust", "1.100.1", "development"),
    ];
    let plan = resolve(&["--all-impls", "--impl-version=both"], &tools).unwrap();
    assert!(plan.notices.iter().any(|msg| msg.contains("skipping rust")));
    assert_eq!(plan.hosts().collect::<Vec<_>>(), ["js", "ts"]);
    assert_eq!(
        rows(&plan, &key(0, "case")),
        ["js/es2020/embedded", "ts/v5_0/5.0.4", "ts/v5_0/6.0.3"]
    );
    assert!(resolve(&["--impls=ts@5.0.4"], &[local("js", "5.0.4")]).is_err());
}

#[test]
fn a_ceiling_is_a_separate_pin_from_the_latest_release() {
    static MULTI: Catalog = Catalog(&[Host {
        name: "test",
        runner_cache: None,
        latest: "latest",
        baselines: &[
            Baseline {
                name: "old",
                execution: Execution::Compiler(Support {
                    floor: Endpoint {
                        line: &[1],
                        environment: "one",
                    },
                    ceiling: Some(Endpoint {
                        line: &[3],
                        environment: "three",
                    }),
                }),
            },
            Baseline {
                name: "new",
                execution: Execution::Compiler(Support::from_floor(&[4], "four")),
            },
        ],
    }]);
    let pins = [
        pin("test", "1", "one"),
        pin("test", "3.9", "three"),
        pin("test", "4.1.0", "four"),
        pin("test", "4.1", "latest"),
    ];
    let selection = Selection::parse(&MULTI, &["--impl-version=both"]).unwrap();
    let case = key(1, "case");
    assert_eq!(
        rows(&selection.resolve(&pins).unwrap(), &case),
        ["test/old/1", "test/old/3.9", "test/new/4.1"]
    );
    assert!(selection.resolve(&pins[..3]).is_err());
    let local_tools = [local("test", "4.1"), local("test", "2.8")];
    let auto = Selection::parse(&MULTI, &[]).unwrap();
    assert!(auto.resolve(&local_tools[..1]).is_err());
    assert_eq!(
        rows(&auto.resolve(&local_tools).unwrap(), &case),
        ["test/old/2.8", "test/new/4.1"]
    );
    let exact = Selection::parse(&MULTI, &["--impls=test@4.1"]).unwrap();
    assert_eq!(
        rows(&exact.resolve(&local_tools).unwrap(), &case),
        ["test/new/4.1"]
    );
}

#[test]
fn duplicate_paths_do_not_reweight_a_version_or_a_backend() {
    let tools = [
        local("swift", "6.4"),
        local("swift", "6.4.1"),
        tool("swift", "6.4.0", path("second")),
    ];
    let args = ["--impls=js,swift"];
    let a = resolve(&args, &tools).unwrap();
    let b = resolve(&args, &tools[..2]).unwrap();
    let c = resolve(&args, &tools[..1]).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..64 {
        let case = key(seed, "case");
        assert_eq!(rows(&a, &case), rows(&b, &case));
        let only = |plan: &Resolved<'_>| {
            plan.ordinary_case(&case, |_| true)
                .unwrap()
                .pop()
                .unwrap()
                .host
        };
        assert_eq!(only(&a), only(&c));
        let selected = a.ordinary_case(&case, |_| true).unwrap();
        if let Runner::Tool(t) = selected[0].runner {
            assert_eq!(t.origin, path("bin"));
        }
        seen.extend(rows(&a, &case));
    }
    assert_eq!(seen.len(), 3);
}

#[test]
fn distinct_utf8_names_and_corpora_have_independent_draws() {
    let tools = [
        pin("rust", "1.100.0", "rust1_100"),
        pin("rust", "1.100.1", "development"),
    ];
    let plan = resolve(&["--impls=rust", "--impl-version=sample"], &tools).unwrap();
    let draws = |name: &str, corpus: &str| {
        (0..32)
            .map(|seed| {
                rows(
                    &plan,
                    &CaseKey {
                        corpus,
                        ..key(seed, name)
                    },
                )
            })
            .collect::<Vec<_>>()
    };
    assert_ne!(draws("café", "goldens"), draws("cafè", "goldens"));
    assert_ne!(draws("café", "goldens"), draws("café", "castles"));
}

#[test]
fn replay_is_stable_for_the_same_inputs() {
    let tools = [
        pin("swift", "6.4", "development"),
        pin("rust", "1.100.0", "rust1_100"),
        pin("rust", "1.100.1", "development"),
    ];
    let plan = resolve(&["--impls=js,swift,rust", "--impl-version=sample"], &tools).unwrap();
    // Independent reference calculation over the UTF-8 fields and seed.
    for (seed, name, want) in [
        (0, "foo", "rust/v1_100/1.100.0"),
        (7, "naïve", "rust/v1_100/1.100.0"),
        (7, "cafè", "rust/v1_100/1.100.1"),
        (42, "foo", "js/es2020/embedded"),
        (42, "naïve", "swift/v6_4/6.4"),
        (u32::MAX, "naïve", "js/es2020/embedded"),
        (u32::MAX, "space here", "swift/v6_4/6.4"),
    ] {
        assert_eq!(
            rows(&plan, &key(seed, &format!("00_success/{name}"))),
            [want],
            "{seed}/{name}"
        );
    }
}

#[test]
fn pins_are_required_once_per_environment_only_for_unversioned_external_tools() {
    let pins = |args: &[&str]| {
        Selection::parse(&CATALOG, args)
            .unwrap()
            .ordinary_pins()
            .into_iter()
            .map(|p| (p.host, p.id))
            .collect::<Vec<_>>()
    };
    assert!(pins(&[]).is_empty());
    assert_eq!(
        pins(&[
            "--impls=js@es2020,swift@6.4,rust,java",
            "--impl-version=both"
        ]),
        [
            ("java", "development"),
            ("rust", "development"),
            ("rust", "rust1_100")
        ]
    );
    assert_eq!(
        pins(&["--impls=ts", "--impl-version=lower"]),
        [("ts", "typescript5_0")]
    );
    assert_eq!(
        pins(&["--impls=ts", "--impl-version=upper"]),
        [("ts", "development")]
    );
    assert_eq!(
        pins(&["--impls=js,ts", "--impl-version=sample"]),
        [("ts", "development"), ("ts", "typescript5_0")]
    );
}
