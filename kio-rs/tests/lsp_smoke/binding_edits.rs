use super::*;

fn start(dir: &TempDir, uri: &str, source: &str) -> LspProcess {
    let mut server = LspProcess::spawn();
    server.initialize(&path_to_file_uri(dir.path()));
    open_and_wait_for_analysis(&mut server, uri, source);
    server
}

fn rename_helper(server: &mut LspProcess, uri: &str) -> Value {
    let response = send_rename(server, uri, 2, 22, "compute");
    assert!(response.get("error").is_none(), "{response}");
    response["result"].clone()
}

fn check_edits(result: &Value, expected: &[(&str, usize)]) {
    let changes = result["documentChanges"]
        .as_array()
        .expect("document changes");
    assert_eq!(changes.len(), expected.len(), "{result}");
    for (uri, count) in expected {
        let change = changes
            .iter()
            .find(|change| change["textDocument"]["uri"] == *uri)
            .unwrap_or_else(|| panic!("missing {uri} in {result}"));
        let edits = change["edits"].as_array().unwrap();
        assert_eq!(edits.len(), *count, "{change}");
        assert!(edits.iter().all(|edit| edit["newText"] == "compute"));
    }
}

#[test]
fn rename_rechecks_disk_modules_that_previously_had_no_uses() {
    check_use_added(true);
}

#[test]
fn rename_rechecks_package_membership() {
    check_use_added(false);
}

fn check_use_added(existing: bool) {
    let dir = TempDir::new("rename-new-use");
    dir.write_pkg_root_package();
    let source = "mod pkg/main;\nimport pkg/lib {fn helper}\npub fn run() -> . { helper() }\n";
    let main = path_to_file_uri(&dir.write("pkg/main.kio", source));
    let lib = path_to_file_uri(&dir.write("pkg/lib.kio", "mod pkg/lib;\npub fn helper() { () }\n"));
    if existing {
        dir.write("pkg/other.kio", "mod pkg/other;\npub fn use_it() { () }\n");
    }
    let mut live = start(&dir, &main, source);
    check_edits(&rename_helper(&mut live, &main), &[(&main, 2), (&lib, 1)]);

    // No editor notification. The original edit targets still match byte for byte.
    let other = path_to_file_uri(&dir.write(
        "pkg/other.kio",
        "mod pkg/other;\nimport pkg/lib {fn helper}\npub fn use_it() { helper() }\n",
    ));
    let actual = rename_helper(&mut live, &main);
    let mut fresh = start(&dir, &main, source);
    let expected = rename_helper(&mut fresh, &main);
    check_edits(&expected, &[(&main, 2), (&lib, 1), (&other, 2)]);
    assert!(actual.is_null(), "stale edits: {actual}");
    assert_eq!(live.shutdown(), 0);
    assert_eq!(fresh.shutdown(), 0);
}

#[test]
fn rename_rechecks_closed_provider_when_importer_is_unchanged() {
    let dir = TempDir::new("rename-provider");
    dir.write_pkg_root_package();
    let source = "mod pkg/main;\nimport pkg/lib {fn helper}\npub fn run() -> . { helper() }\n";
    let main = path_to_file_uri(&dir.write("pkg/main.kio", source));
    let lib = path_to_file_uri(&dir.write("pkg/lib.kio", "mod pkg/lib;\npub fn helper() { () }\n"));
    let mut live = start(&dir, &main, source);
    check_edits(&rename_helper(&mut live, &main), &[(&main, 2), (&lib, 1)]);
    dir.write("pkg/lib.kio", "mod pkg/lib;\n\npub fn helper() { () }\n");
    let actual = rename_helper(&mut live, &main);
    assert!(actual.is_null(), "{actual}");
    let mut fresh = start(&dir, &main, source);
    let expected = rename_helper(&mut fresh, &main);
    check_edits(&expected, &[(&main, 2), (&lib, 1)]);
    let provider = expected["documentChanges"]
        .as_array()
        .unwrap()
        .iter()
        .find(|change| change["textDocument"]["uri"] == lib)
        .unwrap();
    assert_eq!(provider["edits"][0]["range"]["start"]["line"], 2);
    assert_eq!(live.shutdown(), 0);
    assert_eq!(fresh.shutdown(), 0);
}

#[test]
fn rename_after_supplementary_character_preserves_text_and_version() {
    let dir = TempDir::new("rename-utf16");
    dir.write_pkg_root_package();
    let source = "mod pkg/main;\r\nhost type Text role(str);\r\npub fn run(x: .) -> Text & . { (\"😀\", x) }\r\n";
    let uri = path_to_file_uri(&dir.write("pkg/main.kio", "mod pkg/main;\n"));
    let mut lsp = start(&dir, &uri, source);
    let (line, col) = source_position(source, source.rfind('x').unwrap());
    let definition = send_definition(&mut lsp, &uri, line, col);
    assert_eq!(definition_uri(&definition), uri);
    assert_eq!(definition_start(&definition), (2, 11));
    let response = send_rename(&mut lsp, &uri, line, col, "item");
    let change = &response["result"]["documentChanges"][0];
    assert_eq!(change["textDocument"]["version"], 1, "{response}");
    let applied = apply_lsp_text_edits(source, change["edits"].as_array().unwrap());
    assert_eq!(
        applied,
        source.replace("x:", "item:").replace(", x)", ", item)")
    );
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn rename_refuses_capture_by_inner_local() {
    let dir = TempDir::new("rename-capture");
    dir.write_pkg_root_package();
    let source = "mod pkg/main;\npub fn run(x: .) -> . & . { let y = (); (x, y) }\n";
    let uri = path_to_file_uri(&dir.write("pkg/main.kio", source));
    let mut lsp = start(&dir, &uri, source);
    let response = send_rename(&mut lsp, &uri, 1, 11, "y");
    assert_eq!(response["error"]["code"], -32803, "{response}");
    assert!(
        response["error"]["message"]
            .as_str()
            .unwrap()
            .contains("conflict")
    );
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn alias_definition_follows_provider_while_edits_and_references_stay_local() {
    let dir = TempDir::new("alias-identity");
    dir.write_pkg_root_package();
    let provider =
        path_to_file_uri(&dir.write("pkg/lib.kio", "mod pkg/lib;\npub fn helper() { () }\n"));
    let source = concat!(
        "mod pkg/main;\n",
        "import pkg/lib {fn helper as local}\n",
        "pub fn run() { local(); local() }\n",
        "pub fn another(local: .) { local }\n",
    );
    let main = path_to_file_uri(&dir.write("pkg/main.kio", source));
    let mut live = start(&dir, &main, source);
    let origins = send_definition(&mut live, &main, 1, 21);
    assert_eq!(definition_uri(&origins), provider);
    let uses = send_definition(&mut live, &main, 2, 17);
    assert_eq!(definition_uri(&uses), provider);
    assert_eq!(definition_start(&uses), definition_start(&origins));
    for include in [true, false] {
        let id = live.send_request(
            "textDocument/references",
            json!({
                "textDocument": { "uri": main },
                "position": { "line": 2, "character": 17 },
                "context": { "includeDeclaration": include },
            }),
        );
        let reply = live.recv_matching(|v| v["id"] == id);
        let mut found = reply["result"]
            .as_array()
            .expect("alias references")
            .iter()
            .map(|loc| {
                assert_eq!(definition_uri(loc), main);
                definition_start(loc)
            })
            .collect::<Vec<_>>();
        found.sort_unstable();
        let mut expected = vec![(2, 15), (2, 24)];
        if include {
            expected.insert(0, (1, 29));
        }
        assert_eq!(found, expected);
    }
    let result = send_rename(&mut live, &main, 2, 17, "invoke");
    let changes = result["result"]["documentChanges"].as_array().unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["textDocument"]["uri"], main);
    let edited = apply_lsp_text_edits(source, changes[0]["edits"].as_array().unwrap());
    assert_eq!(edited, source.replacen("local", "invoke", 3));
    send_full_text_change(&mut live, &main, 2, &edited);
    wait_for_analysis_event(&live.analysis_events, &main, 2);
    assert_eq!(send_definition(&mut live, &main, 2, 17), uses);
    assert_eq!(
        definition_start(&send_definition(&mut live, &main, 3, 29)),
        (3, 15)
    );
    assert_eq!(live.shutdown(), 0);
}
