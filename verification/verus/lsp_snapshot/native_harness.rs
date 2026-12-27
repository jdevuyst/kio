#![allow(dead_code)]

extern crate self as lsp_types;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub type Uri = u8;
mod owner;
mod snapshot;
use snapshot::{Snapshot, SnapshotId, SourceIdentity};

const CONSUMER: Uri = 0;
const PROVIDER: Uri = 1;
const CONSUMER_PATH: &str = "/pkg/consumer/use.kio";
const PROVIDER_PATH: &str = "/pkg/provider/value.kio";
const OTHER_PATH: &str = "/elsewhere/value.kio";

struct OpenDocument {
    text: String,
    version: i32,
}
struct Manifest {
    file_path: PathBuf,
}
struct Package(Option<Manifest>);
impl Package {
    fn package_file(&self) -> Option<&Manifest> {
        self.0.as_ref()
    }
}
struct LspAnalysis {
    root_package_lowered: Package,
    sources: BTreeMap<PathBuf, String>,
}
struct StoredAnalysis {
    snapshot: Snapshot,
    analysis: LspAnalysis,
}
struct ServerState {
    documents: BTreeMap<Uri, OpenDocument>,
    latest_scheduled: BTreeMap<PathBuf, SnapshotId>,
}

#[derive(Debug, Clone, Copy)]
enum Provider {
    Absent,
    Unresolved,
    AnalyzedPath,
    LinkedPath,
    UnanalyzedPath,
}

impl Provider {
    fn path(self) -> Option<SourceIdentity> {
        match self {
            Self::AnalyzedPath => Some(PathBuf::from(PROVIDER_PATH).into()),
            Self::LinkedPath => Some(SourceIdentity {
                path: PROVIDER_PATH.into(),
                link_target: Some(OTHER_PATH.into()),
            }),
            Self::UnanalyzedPath => Some(PathBuf::from(OTHER_PATH).into()),
            Self::Absent | Self::Unresolved => None,
        }
    }

    fn is_open(self) -> bool {
        !matches!(self, Self::Absent)
    }
}

const PROVIDERS: [Provider; 5] = [
    Provider::Absent,
    Provider::Unresolved,
    Provider::AnalyzedPath,
    Provider::LinkedPath,
    Provider::UnanalyzedPath,
];
const ROOTS: [Option<&str>; 5] = [
    None,
    Some("/pkg"),
    Some("/pkg/provider"),
    Some("/pkg/provide"),
    Some("/"),
];

fn check(
    captured: Provider,
    live: Provider,
    consumer_same_text: bool,
    versions: (i32, i32),
    same_text: bool,
    scheduling: (usize, bool),
    ids: (u64, u64),
) {
    let (captured_version, live_version) = versions;
    let (snapshot_id, scheduled_id) = ids;
    let (scheduled_root, declared) = scheduling;
    let mut versions = BTreeMap::from([(CONSUMER, 5)]);
    let mut paths = BTreeMap::from([(CONSUMER, PathBuf::from(CONSUMER_PATH).into())]);
    if captured.is_open() {
        versions.insert(PROVIDER, captured_version);
    }
    if let Some(path) = captured.path() {
        paths.insert(PROVIDER, path);
    }
    let entry = StoredAnalysis {
        snapshot: Snapshot::new(SnapshotId::from_pilot(snapshot_id), versions)
            .with_source_identities(paths),
        analysis: LspAnalysis {
            root_package_lowered: Package(declared.then(|| Manifest {
                file_path: "/pkg/sample.pkg.kio".into(),
            })),
            sources: BTreeMap::from([
                (CONSUMER_PATH.into(), "consumer".to_owned()),
                (PROVIDER_PATH.into(), "provider".to_owned()),
            ]),
        },
    };
    let mut state = ServerState {
        documents: BTreeMap::from([(
            CONSUMER,
            OpenDocument {
                text: if consumer_same_text {
                    "consumer"
                } else {
                    "CONSUMER"
                }
                .to_owned(),
                version: 5,
            },
        )]),
        latest_scheduled: BTreeMap::new(),
    };
    if live.is_open() {
        state.documents.insert(
            PROVIDER,
            OpenDocument {
                text: if same_text { "provider" } else { "PROVIDER" }.to_owned(),
                version: live_version,
            },
        );
    }
    if let Some(root) = ROOTS[scheduled_root] {
        let id = SnapshotId::from_pilot(scheduled_id);
        state.latest_scheduled.insert(root.into(), id);
    }
    let mut open = BTreeMap::from([(
        &CONSUMER,
        (
            &state.documents[&CONSUMER],
            Some(PathBuf::from(CONSUMER_PATH).into()),
        ),
    )]);
    if live.is_open() {
        open.insert(&PROVIDER, (&state.documents[&PROVIDER], live.path()));
    }
    let actual = state.entry_sources_are_current(&entry, &CONSUMER, &open);

    // Independent case table for the bounded source universe. A live overlay
    // newly appears on the provider's analyzed path only in the second arm.
    let same_version = captured_version == live_version;
    let provider_compatible = match (captured, live) {
        (Provider::Unresolved, _) => false,
        (Provider::AnalyzedPath, Provider::AnalyzedPath)
        | (Provider::LinkedPath, Provider::LinkedPath) => same_version && same_text,
        (Provider::AnalyzedPath | Provider::LinkedPath, _)
        | (_, Provider::AnalyzedPath | Provider::LinkedPath) => false,
        _ => true,
    };
    let scheduled_after = scheduled_id > snapshot_id;
    // An ancestor may own a loose tree, but a declared package is independent.
    let old_analysis = scheduled_after
        && (matches!(scheduled_root, 1 | 2) || (scheduled_root == 4 && !declared));
    let expected = consumer_same_text && provider_compatible && !old_analysis;
    #[cfg(not(kani))]
    if actual != expected {
        eprintln!(
            "captured={captured:?} live={live:?} same_version={same_version} same_text={same_text} root={scheduled_root} scheduled_after={scheduled_after}"
        );
    }
    assert_eq!(
        actual, expected,
        "retained metadata disagrees with the source-authority cases"
    );
}

fn main() {
    for captured in PROVIDERS {
        for live in PROVIDERS {
            for same_version in [false, true] {
                for same_text in [false, true] {
                    for root in 0..ROOTS.len() {
                        for scheduled_after in [false, true] {
                            let versions = if same_version {
                                (i32::MIN, i32::MIN)
                            } else {
                                (i32::MIN, i32::MAX)
                            };
                            let ids = if scheduled_after {
                                (0, u64::MAX)
                            } else {
                                (u64::MAX, u64::MAX)
                            };
                            for consumer_same_text in [false, true] {
                                for declared in [false, true] {
                                    check(
                                        captured,
                                        live,
                                        consumer_same_text,
                                        versions,
                                        same_text,
                                        (root, declared),
                                        ids,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
