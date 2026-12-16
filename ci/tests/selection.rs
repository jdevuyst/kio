use kio_ci::plan::{Breadth, Policy, Pool, Selection, Versions};
use kio_ci::toolchain::CATALOG;

#[test]
fn names_and_policies_do_not_depend_on_flag_order() {
    let mut args = [
        "--impls=swift@6.4.0,rust",
        "--impl-version=both",
        "--all-impls",
    ];
    for _ in 0..3 {
        args.rotate_left(1);
        let selection = Selection::parse(&CATALOG, &args).unwrap();
        assert_eq!(selection.pool, Pool::Named);
        assert_eq!(selection.breadth, Breadth::All);
        let hosts = &selection.requests;
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].host.name, "swift");
        assert_eq!(hosts[0].versions, Versions::Exact("6.4.0".parse().unwrap()));
        assert_eq!(hosts[1].host.name, "rust");
        assert_eq!(hosts[1].versions, Versions::Policy(Policy::Both));
    }
}

#[test]
fn default_draw_and_pool_are_independent() {
    let d = Selection::parse(&CATALOG, &[]).unwrap();
    assert_eq!((d.pool, d.breadth), (Pool::Discover, Breadth::Sample));
    let s = Selection::parse(&CATALOG, &["--impls=rust", "--all-impls"]).unwrap();
    assert_eq!(s.requests.len(), 1);
    assert_eq!(s.breadth, Breadth::All);
    let pins = Selection::parse(&CATALOG, &["--pinned-impls"]).unwrap();
    assert_eq!(pins.breadth, Breadth::Sample);
    assert_eq!(pins.requests.len(), CATALOG.hosts().count());
}

#[test]
fn conflicting_and_impossible_requests_fail_before_discovery() {
    for args in [
        vec!["--impls=swift", "--discover-impls"],
        vec!["--impls=rust", "--pinned-impls"],
        vec!["--sample-impls", "--all-impls"],
        vec!["--pinned-impls", "--impl-version=any"],
        vec!["--impls=swift@6.4.0,rust@1.100.1", "--impl-version=both"],
        vec!["--impls=swift@6.3.3"],
        vec!["--impls=rust@"],
        vec!["--impls=swift@6.4.0@6.4.1"],
        vec!["--impls=rust,"],
        vec!["--impls=rust,rust"],
        vec!["--impls="],
        vec!["--impl-version=all"],
    ] {
        assert!(Selection::parse(&CATALOG, &args).is_err(), "{args:?}");
        let reversed = args.into_iter().rev().collect::<Vec<_>>();
        assert!(
            Selection::parse(&CATALOG, &reversed).is_err(),
            "{reversed:?}"
        );
    }
}

#[test]
fn js_selects_an_edition_and_ts_selects_a_checker() {
    let plan = Selection::parse(
        &CATALOG,
        &["--impls=js@es2020,ts@5.0.4,rust", "--impl-version=both"],
    )
    .unwrap();
    let js = &plan.requests[0];
    let ts = &plan.requests[1];
    assert_eq!(js.versions, Versions::Edition("es2020"));
    assert_eq!(ts.versions, Versions::Exact("5.0.4".parse().unwrap()));
    assert_eq!(plan.requests[2].versions, Versions::Policy(Policy::Both));
    let runtime = js
        .baselines()
        .next()
        .unwrap()
        .execution
        .javascript()
        .unwrap();
    assert!(std::ptr::eq(
        runtime,
        ts.baselines()
            .next()
            .unwrap()
            .execution
            .javascript()
            .unwrap()
    ));
    for arg in [
        "--impls=js@14.21.3",
        "--impls=js@es2019",
        "--impls=ts@4.9.5",
    ] {
        assert!(Selection::parse(&CATALOG, &[arg]).is_err(), "{arg}");
    }
}
