use super::*;

fn definition(lsp: &mut LspProcess, uri: &str, source: &str) -> Value {
    let (line, character) = source_position(source, source.find("apply(())").unwrap());
    let id = lsp.send_request(
        "textDocument/definition",
        json!({
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": character },
        }),
    );
    let response = lsp.recv_matching(|v| v["id"] == id);
    response.get("result").expect("definition response").clone()
}

#[test]
fn nested_manifest_rechecks_the_previous_package() {
    let dir = TempDir::new("nested-manifest");
    dir.write("app.pkg.kio", "pkg app; bridge { main; }");
    let provider = "mod group/item; pub fn apply(x: .) -> . { x }";
    let provider_uri = path_to_file_uri(&dir.write("src/group/item.kio", provider));
    let source = "mod main; import group/item {fn apply} pub fn run() { apply(()) }";
    let uri = path_to_file_uri(&dir.write("src/main.kio", source));
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    open_and_wait_for_analysis(&mut lsp, &uri, source);
    assert_eq!(definition(&mut lsp, &uri, source)["uri"], provider_uri);

    let manifest = "pkg inner;";
    let nested = dir.write("src/group/inner.pkg.kio", manifest);
    let nested_uri = path_to_file_uri(&nested);
    open_and_wait_for_analysis(&mut lsp, &nested_uri, manifest);
    let diagnostics = wait_for_publish_version(&mut lsp, &uri, 1);
    assert!(
        diagnostics["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| {
                d["severity"] == 1 && d["message"].as_str().unwrap().contains("group/item")
            }),
        "{diagnostics}"
    );
    assert!(definition(&mut lsp, &uri, source).is_null());

    fs::remove_file(nested).unwrap();
    lsp.send_notification(
        "textDocument/didClose",
        json!({"textDocument": {"uri": nested_uri}}),
    );
    assert_eq!(
        wait_for_publish_version(&mut lsp, &uri, 1)["diagnostics"],
        json!([])
    );
    assert_eq!(definition(&mut lsp, &uri, source)["uri"], provider_uri);
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn parent_edits_preserve_independent_nested_signatures() {
    let dir = TempDir::new("independent-signatures");
    dir.write("app.pkg.kio", "pkg app;");
    let outer = "mod outer;";
    let outer_uri = path_to_file_uri(&dir.write("src/outer.kio", outer));
    let nested = dir.write("sub/sub.pkg.kio", "pkg sub; bridge { main; }");
    let source = "mod main; fn apply(x: .) -> . { x } pub fn run() { apply(()) }";
    let uri = path_to_file_uri(&dir.write("sub/src/main.kio", source));
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    open_and_wait_for_analysis(&mut lsp, &uri, source);
    let (line, character) =
        source_position(source, source.find("apply(())").unwrap() + "apply(".len());
    let before = send_signature_help(&mut lsp, &uri, line, character);
    assert!(before.to_string().contains("fn apply"), "{before}");
    open_and_wait_for_analysis(&mut lsp, &outer_uri, outer);
    assert_eq!(send_signature_help(&mut lsp, &uri, line, character), before);
    assert_eq!(definition(&mut lsp, &uri, source)["uri"], uri);

    fs::remove_file(nested).unwrap();
    send_full_text_change(&mut lsp, &outer_uri, 2, "mod outer;\n");
    wait_for_analysis_event(&lsp.analysis_events, &outer_uri, 2);
    assert!(send_signature_help(&mut lsp, &uri, line, character).is_null());
    assert!(definition(&mut lsp, &uri, source).is_null());
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn new_nested_consumer_completes_only_its_package_providers() {
    let dir = TempDir::new("nested-providers");
    dir.write("app.pkg.kio", "pkg app;");
    let outer = "mod outer;";
    let outer_uri = path_to_file_uri(&dir.write("src/outer.kio", outer));
    dir.write("sub/sub.pkg.kio", "pkg sub;");
    let inner = "mod inner;";
    let inner_uri = path_to_file_uri(&dir.write("sub/src/inner.kio", inner));
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    open_and_wait_for_analysis(&mut lsp, &outer_uri, outer);

    let uri = path_to_file_uri(&dir.path().join("sub/src/consumer.kio"));
    let source = "mod consumer; import ";
    lsp.send_notification(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 1, "text": source}}),
    );
    // Only disk-backed overlays have an analysis version. Wait for the
    // provider's analysis while the new consumer is still unsaved.
    open_and_wait_for_analysis(&mut lsp, &inner_uri, inner);
    let completion = send_completion(&mut lsp, &uri, 0, source.len() as u64);
    let labels = completion_labels(&completion);
    assert!(
        labels.contains(&"inner") && !labels.contains(&"outer"),
        "{labels:?}"
    );
    assert_eq!(lsp.shutdown(), 0);
}

fn dependency(dir: &TempDir, provider: &str) -> (PathBuf, String) {
    dir.write("app.pkg.kio", "pkg app; bridge { main; }");
    let declaration = dir.write(
        "dep.dep.kio",
        "dep dep; source { path \"../dep/dep.pkg.kio\"; }",
    );
    let provider_uri = path_to_file_uri(&dir.write("deps/remapped/dep/api.kio", provider));
    (declaration, provider_uri)
}

#[test]
fn removed_dependency_retracts_definition_after_failed_check() {
    let dir = TempDir::new("removed-dependency");
    let (declaration, provider_uri) =
        dependency(&dir, "mod dep/api; pub fn apply(x: .) -> . { x }");
    let source = "mod main; import dep/api {fn apply} pub fn run() { apply(()) }";
    let uri = path_to_file_uri(&dir.write("src/main.kio", source));
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    open_and_wait_for_analysis(&mut lsp, &uri, source);
    assert_eq!(definition(&mut lsp, &uri, source)["uri"], provider_uri);

    fs::remove_file(declaration).unwrap();
    lsp.send_notification(
        "textDocument/didSave",
        json!({"textDocument": {"uri": uri}}),
    );
    wait_for_analysis_event(&lsp.analysis_events, &uri, 1);
    let diagnostics = wait_for_publish_version(&mut lsp, &uri, 1);
    assert!(
        diagnostics["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["severity"] == 1),
        "{diagnostics}"
    );
    assert!(definition(&mut lsp, &uri, source).is_null());
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn removed_dependency_retracts_focused_definition_after_clean_check() {
    check_focused_removal(false);
}

#[test]
fn removed_dependency_retracts_focus_after_interrupted_discovery() {
    check_focused_removal(true);
}

fn check_focused_removal(interrupt_discovery: bool) {
    let dir = TempDir::new("removed-focused-dependency");
    let source = "mod dep/api; fn apply(x: .) -> . { x } pub fn run() { apply(()) }";
    let (declaration, uri) = dependency(&dir, source);
    dir.write("src/main.kio", "mod main; pub fn bad() -> . { 1 }");
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    open_and_wait_for_analysis(&mut lsp, &uri, source);
    assert!(definition(&mut lsp, &uri, source).is_null());
    wait_for_scheduled_analysis(&lsp.analysis_events, &uri, 1, "foreground", "focused");
    assert_eq!(definition(&mut lsp, &uri, source)["uri"], uri);

    if interrupt_discovery {
        dir.write("src/main.kio", "mod ;");
        lsp.send_notification(
            "textDocument/didSave",
            json!({"textDocument": {"uri": uri}}),
        );
        wait_for_analysis_event(&lsp.analysis_events, &uri, 1);
    }

    fs::remove_file(declaration).unwrap();
    let main = "mod main; pub fn run() { () }";
    let main_uri = path_to_file_uri(&dir.write("src/main.kio", main));
    open_and_wait_for_analysis(&mut lsp, &main_uri, main);
    assert_eq!(
        wait_for_publish_version(&mut lsp, &main_uri, 1)["diagnostics"],
        json!([])
    );
    assert!(definition(&mut lsp, &uri, source).is_null());
    assert_eq!(lsp.shutdown(), 0);
}
