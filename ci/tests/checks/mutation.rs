use super::Project;
use std::fs;

#[test]
fn mutation_scope_is_checked_without_the_optional_cargo_plugin_or_a_shell() {
    let project = Project::new();
    let report = |arg, status| project.invoke("report", &["run", "mutation", arg], status);
    let help = report("--help", 0);
    assert!(help.contains("--equiv-validate"));
    for invalid in [
        "--timeout=-1",
        "--equiv-shard=0/0",
        "--equiv-shard=01/5",
        "--equiv-validate",
    ] {
        report(invalid, 2);
    }
    project.put(
        "ci/reports/normalizer-semantic-sources.txt",
        "src/normalization/one.rs\n",
    );
    let targets = report("--print-targets", 0);
    assert!(
        targets
            .lines()
            .any(|target| target == "src/normalization/one.rs")
    );
    assert!(targets.lines().any(|target| target == "src/prime/**"));
    assert!(report("--scope-self-test", 2).contains("missing"));
    fs::remove_file(project.0.join("ci/reports/normalizer-semantic-sources.txt")).unwrap();
    report("--print-targets", 2);
}

#[test]
fn mutation_shard_selftest_checks_the_offline_validator() {
    let p = Project::new();
    let result = p.test(
        &["run", "repo-lint/mutation-shard-selftest", "--no-history"],
        0,
    );
    assert!(
        result.contains("verified selection, receipts, outcome categories and triage"),
        "{result}"
    );
}
