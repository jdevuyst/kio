use super::*;

#[test]
fn doc_link_notes_point_to_the_surviving_reference_for_each_warning() {
    let dir = TempDir::new("unused-doc-link-locations");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../test-data/goldens/00_success/check_unused_documented_functions/workdir");
    let modules = [
        ("src/main.kio", 6, "unused-private-declaration"),
        ("src/main/guide.kio", 2, "unused-import"),
        ("src/main/first.kio", 1, "unused-scoped-declaration"),
        ("src/main/second.kio", 1, "unused-scoped-declaration"),
        ("src/main/decoy.kio", 1, "unused-scoped-declaration"),
    ];
    for file in modules
        .map(|(file, _, _)| file)
        .into_iter()
        .chain(["sample.pkg.kio"])
    {
        dir.write(file, &fs::read_to_string(fixture.join(file)).unwrap());
    }

    let main_uri = path_to_file_uri(&dir.path().join("src/main.kio"));
    let guide_uri = path_to_file_uri(&dir.path().join("src/main/guide.kio"));
    let mut lsp = LspProcess::spawn();
    lsp.initialize_with_capabilities(
        &path_to_file_uri(dir.path()),
        json!({"textDocument": {"publishDiagnostics": {"relatedInformation": true}}}),
    );
    let mut notes = Vec::new();
    for (file, warning_count, expected_code) in modules {
        let path = dir.path().join(file);
        let uri = path_to_file_uri(&path);
        lsp.send_notification(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 1, "text": fs::read_to_string(path).unwrap()}}),
        );
        let publish = wait_for_publish_version(&mut lsp, &uri, 1);
        let diagnostics = publish["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), warning_count, "{publish}");
        for warning in diagnostics {
            assert_eq!(warning["severity"], 2, "{publish}");
            assert_eq!(warning["code"], expected_code, "{publish}");
            for entry in warning["relatedInformation"]
                .as_array()
                .into_iter()
                .flatten()
            {
                let location = &entry["location"];
                notes.push((
                    file,
                    warning["range"]["start"]["line"].as_u64().unwrap() + 1,
                    location["uri"].as_str().unwrap().to_owned(),
                    location["range"]["start"]["line"].as_u64().unwrap() + 1,
                ));
            }
        }
    }
    assert_eq!(lsp.shutdown(), 0);
    notes.sort_unstable();
    assert_eq!(
        notes,
        [
            ("src/main.kio", 3, main_uri, 16),
            ("src/main/first.kio", 3, guide_uri.clone(), 6),
            ("src/main/guide.kio", 3, guide_uri.clone(), 6),
            ("src/main/guide.kio", 4, guide_uri.clone(), 7),
            ("src/main/second.kio", 3, guide_uri, 7),
        ]
    );
}
