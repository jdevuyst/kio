use std::collections::BTreeMap;

struct WorkRequest {
    package_root: PathBuf,
    focus: Option<FocusedAnalysis>,
    snapshot: Snapshot,
}

fn view(id: &SnapshotIdGen, version: i32, path: &str, generation: u64, linked: bool) -> Snapshot {
    Snapshot::new(id.next(), BTreeMap::from([(1, version)]))
        .with_source_identities(BTreeMap::from([(
            1,
            crate::snapshot::SourceIdentity {
                path: path.into(),
                link_target: linked.then(|| "/other.kio".into()),
            },
        )]))
        .with_editor_revision(generation)
}

pub fn check() {
    let ids = SnapshotIdGen::new();
    let default_focus = || FocusedAnalysis {
        uri: 1,
        file_path: "/a/m.kio".into(),
    };
    let initial = WorkRequest {
        package_root: "/a".into(),
        focus: Some(default_focus()),
        snapshot: view(&ids, 1, "/a/m.kio", 1, false),
    };
    for combination in 0u32..512 {
        let differs = |bit: u32| combination & (1u32 << bit) != 0u32;
        let token = CancellationToken::new();
        if differs(0) {
            token.cancel();
        }
        let entry = CancellationEntry {
            token,
            package_root: initial.package_root.clone(),
            focus: initial.focus.clone(),
            foreground_view: (!differs(1)).then(|| initial.snapshot.clone()),
        };
        let request = WorkRequest {
            package_root: if differs(2) { "/b" } else { "/a" }.into(),
            focus: if differs(3) {
                None
            } else {
                let mut focus = default_focus();
                if differs(4) {
                    focus.uri = 2;
                }
                Some(focus)
            },
            snapshot: view(
                &ids,
                if differs(5) { 2 } else { 1 },
                if differs(6) { "/a/n.kio" } else { "/a/m.kio" },
                if differs(7) { 2 } else { 1 },
                differs(8),
            ),
        };
        // Any actual changed dimension invalidates admission under this lease.
        assert_eq!(
            entry.covers_foreground_request(&request),
            combination == 0,
            "foreground lease disagrees with the scope/view cases at {combination}"
        );
        assert_eq!(
            requests_substitute(&initial, &request),
            combination & 0b11100 == 0,
            "substitution disagrees with the scope cases at {combination}"
        );
    }
    println!("512 extracted LSP scope and editor-view cases passed");
}
