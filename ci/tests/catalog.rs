//! Validate the catalog used by provisioning and host selection.
use kio_ci::toolchain::{CATALOG, Endpoint, Execution, Version};
use std::collections::BTreeSet;

fn release(endpoint: &Endpoint) -> String {
    assert!(!endpoint.line.is_empty());
    endpoint
        .line
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(".")
}

#[test]
fn each_generation_has_a_unique_name_and_well_formed_endpoints() {
    let mut backends = BTreeSet::new();
    for host in CATALOG.hosts() {
        assert!(
            backends.insert(host.name),
            "duplicate backend {}",
            host.name
        );
        let mut names = BTreeSet::new();
        let mut kind = None;
        for baseline in host.baselines {
            let range = baseline.execution.host_tool();
            let role = match &baseline.execution {
                Execution::QuickJs(_) => "locked-quickjs",
                Execution::CheckedQuickJs { .. } => "checker-and-locked-quickjs",
                Execution::Compiler(_) => "compiler",
                Execution::Interpreter(_) => "interpreter",
                Execution::CompilerAndRuntime(_) => "compiler-and-runtime",
            };
            assert_ne!(baseline.name, "latest");
            assert!(
                names.insert(baseline.name),
                "duplicate {}/{}",
                host.name,
                baseline.name
            );
            let minimum: Version = release(&range.floor).parse().unwrap();
            assert!(
                range.accepts(&minimum),
                "invalid range for {}/{}",
                host.name,
                baseline.name
            );
            assert_eq!(*kind.get_or_insert(role), role);
            assert!(!range.floor.environment.is_empty());
            if let Some(cap) = &range.ceiling {
                let maximum: Version = release(cap).parse().unwrap();
                assert!(!cap.environment.is_empty());
                assert!(range.accepts(&maximum));
                assert_eq!(range.upper(host.latest), cap.environment);
            } else {
                assert_eq!(range.upper(host.latest), host.latest);
            }
        }
        assert!(!host.latest.is_empty());
        assert!(kind.is_some(), "missing baseline for {}", host.name);
    }
}
