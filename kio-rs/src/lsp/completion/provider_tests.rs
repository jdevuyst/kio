use super::*;
use crate::lsp::snapshot::{Snapshot, SnapshotIdGen};
use crate::lsp::state::ServerState;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

const PROVIDER: &str = "mod provider; pub macro choose : (. & .) -> . { block product; block product fallback; impl build }";
const CONSUMER: &str = "mod app; import provider {macro choose} fn run() { choose { () } ";

struct Fixture {
    _directory: tempfile::TempDir,
    root: PathBuf,
    provider_path: PathBuf,
    provider_uri: Uri,
    consumer_uri: Uri,
    state: ServerState,
}

impl Fixture {
    fn new(duplicate_catalog: bool) -> Self {
        Self::with_provider_state(duplicate_catalog, true)
    }

    fn with_provider_state(duplicate_catalog: bool, provider_open: bool) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(directory.path()).unwrap();
        let provider_path = root.join("provider.kio");
        let consumer_path = root.join("app.kio");
        let provider_uri = crate::lsp::diagnostics::path_to_uri(&provider_path, &root).unwrap();
        let consumer_uri = crate::lsp::diagnostics::path_to_uri(&consumer_path, &root).unwrap();
        std::fs::write(&provider_path, PROVIDER).unwrap();
        let sources = HashMap::from([
            (provider_path.clone(), PROVIDER.to_owned()),
            (consumer_path.clone(), CONSUMER.to_owned()),
        ]);
        let mut file_to_module = BTreeMap::from([
            (provider_path.clone(), "provider".to_owned()),
            (consumer_path.clone(), "app".to_owned()),
        ]);
        if duplicate_catalog {
            file_to_module.insert(root.join("other/provider.kio"), "provider".to_owned());
        }
        let analysis = LspAnalysis {
            position_index: crate::pass::typecheck_full::PositionIndex::new(),
            file_to_module,
            import_aliases: Default::default(),
            sources,
            root_package_lowered: crate::pass::resolve::Package::from_parts(BTreeMap::new(), None),
            warnings: Vec::new(),
        };
        let mut state = ServerState::new();
        let mut versions = BTreeMap::from([(consumer_uri.clone(), 1)]);
        let mut source_paths = BTreeMap::from([(consumer_uri.clone(), consumer_path)]);
        if provider_open {
            state.open(provider_uri.clone(), PROVIDER.into(), 1);
            versions.insert(provider_uri.clone(), 1);
            source_paths.insert(provider_uri.clone(), provider_path.clone());
        }
        state.open(consumer_uri.clone(), CONSUMER.into(), 1);
        state.store_analysis(
            &root,
            Snapshot::new(SnapshotIdGen::new().next(), versions).with_source_paths(source_paths),
            analysis,
        );
        Self {
            _directory: directory,
            root,
            provider_path,
            provider_uri,
            consumer_uri,
            state,
        }
    }

    fn labels(&self) -> Vec<String> {
        handle_completion_request(
            &self.consumer_uri,
            &Position::new(0, CONSUMER.len() as u32),
            Some(&self.root),
            &self.state,
            None,
        )
        .unwrap()
        .list
        .items
        .into_iter()
        .map(|item| item.label)
        .collect()
    }

    fn signature(&self) -> Option<String> {
        handle_block_signature_request(
            &self.consumer_uri,
            &Position::new(0, CONSUMER.len() as u32),
            Some(&self.root),
            &self.state,
        )
        .map(|help| help.signatures[0].label.clone())
    }

    fn replace_provider(&mut self, source: &str) {
        self.state.open(self.provider_uri.clone(), source.into(), 2);
    }
}

#[test]
fn ufcs_tracks_a_type_only_provider_and_its_current_alias_body() {
    let mut fixture = Fixture::new(false);
    let source = "mod app; import provider {type First; type Second} host type Local; host fn take_first(x: First) -> Local; host fn take_second(x: Second) -> Local; fn run(x: First) { let _ = x.>";
    fixture
        .state
        .open(fixture.consumer_uri.clone(), source.to_owned(), 2);
    let choices = |fixture: &Fixture| {
        handle_completion_request(
            &fixture.consumer_uri,
            &Position::new(0, source.len() as u32),
            Some(&fixture.root),
            &fixture.state,
            None,
        )
        .unwrap()
        .list
        .items
        .into_iter()
        .map(|i| i.label)
        .collect::<Vec<_>>()
    };
    fixture.replace_provider("mod provider; host type First; host type Second;");
    let separate = choices(&fixture);
    assert!(separate.iter().any(|n| n == "take_first"));
    assert!(!separate.iter().any(|n| n == "take_second"));
    fixture.state.open(
        fixture.provider_uri.clone(),
        "mod provider; host type First; pub type Second = First;".into(),
        3,
    );
    let aliased = choices(&fixture);
    assert!(aliased.iter().any(|n| n == "take_first"));
    assert!(aliased.iter().any(|n| n == "take_second"));
}

#[test]
fn current_provider_header_does_not_require_current_typed_facts() {
    let mut fixture = Fixture::new(false);
    assert_eq!(fixture.labels(), ["fallback"]);
    fixture.replace_provider(&PROVIDER.replace("fallback", "alternate"));
    assert_eq!(fixture.labels(), ["alternate"]);
    assert!(
        fixture
            .signature()
            .unwrap()
            .contains("alternate: product block")
    );
    let sources = CompletionSources {
        local: None,
        catalog: fixture.state.analysis_for_file(&fixture.provider_path),
        declarations: fixture
            .state
            .declarations_for_file(Some(&fixture.provider_path), None),
        state: Some(&fixture.state),
    };
    assert!(sources.provider("provider").is_some());
    assert_eq!(
        std::fs::read_to_string(&fixture.provider_path).unwrap(),
        PROVIDER
    );
}

#[test]
fn provider_name_enumeration_authenticates_known_paths_without_catalog_rescans() {
    let mut fixture = Fixture::new(false);
    let mut catalog = BTreeMap::new();
    let mut expected = Vec::new();
    for index in 0..16 {
        let name = format!("provider_n{index:02}");
        let path = fixture.root.join(format!("{name}.kio"));
        std::fs::write(&path, format!("mod {name}; pub fn chosen() {{ () }}")).unwrap();
        catalog.insert(path, name.clone());
        expected.push(name);
    }
    fixture
        .state
        .store_declarations(&fixture.root, Some(catalog));
    let sources = CompletionSources {
        local: None,
        catalog: None,
        declarations: fixture
            .state
            .declarations_for_file(None, Some(&fixture.root)),
        state: Some(&fixture.state),
    };
    COMPLETION_PROVIDER_READS.with(|reads| reads.borrow_mut().clear());
    let (names, incomplete) = sources.provider_names().unwrap();
    assert_eq!(names, expected);
    assert!(!incomplete);
    COMPLETION_PROVIDER_READS.with(|reads| assert!(reads.borrow().is_empty()));
    assert!(sources.provider("provider_n00").is_some());
    COMPLETION_PROVIDER_READS.with(|reads| assert_eq!(*reads.borrow(), ["provider_n00"]));
}

#[test]
fn duplicate_provider_declarations_are_unavailable_before_visibility_filtering() {
    for second_visibility in ["pub ", ""] {
        let mut fixture = Fixture::new(false);
        fixture.replace_provider(&format!(
            "mod provider; pub fn chosen() {{ () }} {second_visibility}fn chosen(value: .) {{ value }}"
        ));
        let sources = CompletionSources {
            local: None,
            catalog: None,
            declarations: fixture
                .state
                .declarations_for_file(Some(&fixture.provider_path), None),
            state: Some(&fixture.state),
        };
        assert!(sources.provider("provider").is_none());
        for consumer in [
            "mod app; import provider {",
            "mod app; import provider as p; fn run() { p.",
        ] {
            fixture
                .state
                .open(fixture.consumer_uri.clone(), consumer.into(), 2);
            let result = handle_completion_request(
                &fixture.consumer_uri,
                &Position::new(0, consumer.len() as u32),
                Some(&fixture.root),
                &fixture.state,
                None,
            )
            .unwrap()
            .list;
            assert!(result.is_incomplete, "{consumer}");
            if consumer.contains("import provider {") {
                assert!(
                    result
                        .items
                        .iter()
                        .all(|item| item.kind == Some(CompletionItemKind::KEYWORD)),
                    "{consumer}"
                );
            } else {
                assert!(result.items.is_empty(), "{consumer}");
            }
        }
    }
}

#[test]
fn provider_declaration_identity_checks_ordinary_nominal_names() {
    let directory = tempfile::tempdir().unwrap();
    let path = std::fs::canonicalize(directory.path())
        .unwrap()
        .join("provider.kio");
    for visibility in ["pub ", ""] {
        let source = format!(
            "mod provider; pub type {{ Field: .; Other: .; }}; {visibility}type Field = Other;"
        );
        assert!(CompletionSources::parse_provider(&path, "provider", &source).is_none());
    }
    for declarations in [
        "pub type Original = { Field: .; }; pub type Reused = Field; pub fn field() { () }",
        "pub type Field = { Entry: .; };",
        "pub type { Other: .; }; pub type Field = Other; pub fn field() { () }",
    ] {
        let source = format!("mod provider; {declarations}");
        assert!(
            CompletionSources::parse_provider(&path, "provider", &source).is_some(),
            "{declarations}"
        );
    }
}

#[test]
fn invalid_current_provider_headers_never_fall_back_to_old_labels() {
    for source in [
        "mod renamed;",
        "mod nested/provider;",
        "mod provider;",
        "module",
        &PROVIDER.replace("pub macro", "macro"),
        &PROVIDER.replace("macro choose", "macro renamed"),
        &format!(
            "{PROVIDER} {}",
            PROVIDER.strip_prefix("mod provider;").unwrap()
        ),
        &PROVIDER.replace("block product;", "block product fallback;"),
    ] {
        let mut fixture = Fixture::new(false);
        fixture.replace_provider(source);
        assert!(fixture.labels().is_empty(), "{source}");
        assert!(fixture.signature().is_none(), "{source}");
    }
    let mut fixture = Fixture::new(true);
    fixture.replace_provider(&PROVIDER.replace("fallback", "alternate"));
    assert!(fixture.labels().is_empty());
    assert!(fixture.signature().is_none());
}

#[cfg(unix)]
#[test]
fn linked_provider_uses_the_current_buffer_under_its_package_name() {
    let mut fixture = Fixture::new(false);
    let target = fixture.root.join("origin.txt");
    std::fs::rename(&fixture.provider_path, &target).unwrap();
    std::os::unix::fs::symlink(&target, &fixture.provider_path).unwrap();
    fixture.replace_provider(&PROVIDER.replace("fallback", "fresh"));
    assert_eq!(fixture.labels(), ["fresh"]);
    let other = crate::lsp::diagnostics::path_to_uri(&target, &fixture.root).unwrap();
    fixture.state.open(other, PROVIDER.into(), 1);
    assert!(fixture.labels().is_empty());
}

#[test]
fn provider_header_uses_one_canonical_overlay_and_rejects_alias_ambiguity() {
    let mut fixture = Fixture::new(false);
    let alias: Uri = fixture
        .provider_uri
        .as_str()
        .replace("provider.kio", "%70rovider.kio")
        .parse()
        .unwrap();
    assert_ne!(alias, fixture.provider_uri);
    assert_eq!(
        crate::lsp::util::uri_to_canonical(&alias),
        Some(fixture.provider_path.clone())
    );
    fixture.state.close(&fixture.provider_uri);
    fixture
        .state
        .open(alias.clone(), PROVIDER.replace("fallback", "alternate"), 1);
    assert_eq!(fixture.labels(), ["alternate"]);
    fixture
        .state
        .open(fixture.provider_uri.clone(), PROVIDER.into(), 2);
    assert!(fixture.labels().is_empty());
    assert!(fixture.signature().is_none());
    fixture.state.close(&fixture.provider_uri);
    fixture.state.open(alias, "mod renamed;".into(), 2);
    assert!(fixture.labels().is_empty());
}

#[test]
fn provider_header_close_reopen_keeps_disk_freshness_boundary() {
    let mut fixture = Fixture::new(false);
    fixture.replace_provider(&PROVIDER.replace("fallback", "alternate"));
    assert_eq!(fixture.labels(), ["alternate"]);
    fixture.state.close(&fixture.provider_uri);
    assert_eq!(fixture.labels(), ["fallback"]);
    fixture.replace_provider(&PROVIDER.replace("fallback", "reopened"));
    assert_eq!(fixture.labels(), ["reopened"]);
    fixture.state.close(&fixture.provider_uri);
    assert_eq!(fixture.labels(), ["fallback"]);

    let mut fixture = Fixture::with_provider_state(false, false);
    assert_eq!(fixture.labels(), ["fallback"]);
    std::fs::write(
        &fixture.provider_path,
        PROVIDER.replace("fallback", "disk_label"),
    )
    .unwrap();
    assert_eq!(fixture.labels(), ["disk_label"]);
    std::fs::remove_file(&fixture.provider_path).unwrap();
    assert!(fixture.labels().is_empty());
    fixture.replace_provider(&PROVIDER.replace("fallback", "unsaved"));
    assert_eq!(fixture.labels(), ["unsaved"]);
}

#[cfg(unix)]
#[test]
fn provider_header_validates_the_original_overlay_file_context() {
    let mut fixture = Fixture::new(false);
    let alias_path = fixture.root.join("alias.kio");
    std::os::unix::fs::symlink(&fixture.provider_path, &alias_path).unwrap();
    let alias = crate::lsp::diagnostics::path_to_uri(&alias_path, &fixture.root).unwrap();
    assert_eq!(
        crate::lsp::util::uri_to_canonical(&alias),
        Some(fixture.provider_path.clone())
    );
    fixture.state.close(&fixture.provider_uri);
    fixture
        .state
        .open(alias, PROVIDER.replace("fallback", "alternate"), 1);
    assert!(fixture.labels().is_empty());
    assert!(fixture.signature().is_none());
}
