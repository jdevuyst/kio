use super::*;

fn open(dir: &TempDir, source: &str) -> (LspProcess, String) {
    dir.write_pkg_root_package();
    let file = dir.write("src/pkg/main.kio", source);
    let uri = path_to_file_uri(&file);
    let mut lsp = LspProcess::spawn();
    lsp.initialize_with_capabilities(
        &path_to_file_uri(dir.path()),
        json!({"textDocument": {"publishDiagnostics": {"codeDescriptionSupport": true}}}),
    );
    lsp.send_notification(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 1, "text": source}}),
    );
    (lsp, uri)
}

fn assert_warning_range(diagnostic: &Value, source: &str, name: &str) {
    let (start_line, start_character, end_line, end_character) =
        source_range(source, source.find(name).unwrap(), name.len());
    assert_eq!(
        diagnostic["range"],
        json!({
            "start": {"line": start_line, "character": start_character},
            "end": {"line": end_line, "character": end_character},
        })
    );
    assert_eq!(diagnostic["severity"], 2);
    assert_eq!(diagnostic["tags"], json!([1]));
}

#[test]
fn selective_import_removal_is_exact_and_rechecks_cleanly() {
    let dir = TempDir::new("unused-source-import");
    dir.write(
        "src/pkg/provider.kio",
        "mod pkg/provider; pub fn used() -> . { () } pub fn unused() -> . { () }",
    );
    let source =
        "mod pkg/main;\nimport pkg/provider {fn used; fn unused}\npub fn run() -> . { used() }\n";
    let (mut lsp, uri) = open(&dir, source);
    let publish = wait_for_publish_version(&mut lsp, &uri, 1);
    let diagnostics = publish["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1, "{publish}");
    assert_warning_range(&diagnostics[0], source, "fn unused");
    assert_eq!(diagnostics[0]["code"], "unused-import");
    assert_eq!(
        diagnostics[0]["codeDescription"]["href"],
        format!(
            "{}/docs/codes/entries/unused-import.md",
            kio_lang::KIO_DOCS_BASE_URL
        )
    );
    let check = Command::new(test_binary!("kio"))
        .arg("check")
        .current_dir(dir.path())
        .output()
        .expect("check the same unused import in the CLI");
    assert!(check.status.success());
    assert!(String::from_utf8_lossy(&check.stderr).contains("warning[unused-import]:"));
    let response = send_code_action(&mut lsp, &uri, &diagnostics[0]);
    let actions = response["result"].as_array().unwrap();
    assert_eq!(actions.len(), 1, "{response}");
    assert_eq!(actions[0]["title"], "Remove unused import");
    assert_eq!(actions[0]["kind"], "quickfix");
    let (edits, version) = action_edits_for_uri(&actions[0], &uri);
    assert_eq!(version, Some(1));
    let repaired = apply_lsp_text_edits(source, edits);
    assert_eq!(repaired, source.replace("; fn unused", ""));
    send_full_text_change(&mut lsp, &uri, 2, &repaired);
    let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
    assert_eq!(cleared["diagnostics"], json!([]), "{cleared}");
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn selective_import_removal_preserves_kind_name_comment() {
    let dir = TempDir::new("unused-source-import-comment");
    dir.write(
        "src/pkg/provider.kio",
        "mod pkg/provider; pub fn used() -> . { () } pub fn unused() -> . { () }",
    );
    let source = "mod pkg/main;\nimport pkg/provider {fn used; fn // keep\n unused}\npub fn run() -> . { used() }\n";
    let (mut lsp, uri) = open(&dir, source);
    let published = wait_for_publish_version(&mut lsp, &uri, 1);
    let diagnostic = published["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|diagnostic| diagnostic["message"] == "unused import")
        .unwrap_or_else(|| panic!("{published}"));
    let response = send_code_action(&mut lsp, &uri, diagnostic);
    assert!(
        response["result"]
            .as_array()
            .unwrap()
            .iter()
            .all(|action| action["title"] != "Remove unused import"),
        "{response}"
    );
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn private_removal_owns_docs_and_allows_a_new_unused_import_warning() {
    let dir = TempDir::new("unused-source-private");
    dir.write(
        "src/pkg/provider.kio",
        "mod pkg/provider; pub fn used() -> . { () }",
    );
    let owned =
        "/// Attached declaration documentation.\nfn dead() -> . { let local = (); used() }\n";
    let source = format!(
        "mod pkg/main;\nimport pkg/provider {{fn used}}\n// Preserve this independent comment.\n\n{owned}pub fn run() -> . {{ () }}\n"
    );
    let (mut lsp, uri) = open(&dir, &source);
    let publish = wait_for_publish_version(&mut lsp, &uri, 1);
    let diagnostics = publish["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 2, "{publish}");
    let private = diagnostics
        .iter()
        .find(|diagnostic| {
            diagnostic["message"] == "private function `dead` is unused by package code"
        })
        .expect("private declaration warning");
    assert_warning_range(private, &source, "dead");
    let local = diagnostics
        .iter()
        .find(|diagnostic| diagnostic["message"] == "unused binding `local`")
        .expect("unchanged local warning");
    assert!(local.get("tags").is_none());
    let response = send_code_action(&mut lsp, &uri, private);
    let actions = response["result"].as_array().unwrap();
    assert_eq!(actions.len(), 1, "{response}");
    assert_eq!(
        actions[0]["title"],
        "Remove transitively unused private function"
    );
    let (edits, version) = action_edits_for_uri(&actions[0], &uri);
    assert_eq!(version, Some(1));
    let repaired = apply_lsp_text_edits(&source, edits);
    assert_eq!(repaired, source.replace(owned, ""));
    send_full_text_change(&mut lsp, &uri, 2, &repaired);
    let follow_on = wait_for_publish_version(&mut lsp, &uri, 2);
    let diagnostics = follow_on["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1, "{follow_on}");
    assert_eq!(diagnostics[0]["message"], "unused import");
    assert_eq!(diagnostics[0]["severity"], 2);
    let response = send_code_action(&mut lsp, &uri, &diagnostics[0]);
    let actions = response["result"].as_array().unwrap();
    assert_eq!(actions.len(), 1, "{response}");
    let (edits, _) = action_edits_for_uri(&actions[0], &uri);
    let repaired = apply_lsp_text_edits(&repaired, edits);
    send_full_text_change(&mut lsp, &uri, 3, &repaired);
    let cleared = wait_for_publish_version(&mut lsp, &uri, 3);
    assert_eq!(cleared["diagnostics"], json!([]), "{cleared}");
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn surviving_checked_docs_protect_only_the_removals_they_need() {
    let dir = TempDir::new("unused-source-surviving-docs");
    let source = concat!(
        "mod pkg/main;\n",
        "import pkg as alias;\n",
        "fn called() { () }\n",
        "fn linked() { () }\n",
        "fn embedded() { () }\n",
        "fn ignored() { () }\n",
        "fn overridden() { () }\n",
        "/// ```kio {@}\n/// owned()\n/// ```\nfn owned() { () }\n",
        "/// See [`linked`], [`@signature embedded`] and [`alias.run`].\n",
        "/// See [`overridden`].\n/// [overridden]: /elsewhere\n",
        "/// ```kio {@}\n/// called()\n/// ```\n",
        "/// ```kio {ignore}\n/// ignored()\n/// ```\n",
        "pub fn live() { () }\n",
    );
    let (mut lsp, uri) = open(&dir, source);
    let publish = wait_for_publish_version(&mut lsp, &uri, 1);
    let warnings = publish["diagnostics"].as_array().unwrap();
    assert_eq!(warnings.len(), 7, "{publish}");
    for (line, allowed) in [
        (1, false),
        (2, false),
        (3, false),
        (4, false),
        (5, true),
        (6, true),
        (10, true),
    ] {
        let warning = warnings
            .iter()
            .find(|d| d["range"]["start"]["line"] == line)
            .unwrap();
        let response = send_code_action(&mut lsp, &uri, warning);
        assert_eq!(
            !response["result"].as_array().unwrap().is_empty(),
            allowed,
            "line {line}: {response}"
        );
    }
    let response = send_code_actions_for_kind(&mut lsp, &uri, warnings, "source.fixAll");
    let actions = response["result"].as_array().unwrap();
    assert_eq!(actions.len(), 1, "{response}");
    let (edits, _) = action_edits_for_uri(&actions[0], &uri);
    let expected = source
        .replace("fn ignored() { () }\n", "")
        .replace("fn overridden() { () }\n", "")
        .replace(
            "/// ```kio {@}\n/// owned()\n/// ```\nfn owned() { () }\n",
            "",
        );
    assert_eq!(apply_lsp_text_edits(source, edits), expected);
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn fix_all_can_remove_a_helper_together_with_its_only_documentation_caller() {
    let helper = "fn helper() { () }\n";
    let owner = "/// ```kio {@}\n/// helper()\n/// ```\nfn owner() { () }\n";
    let survivor = "/// See [`protected`].\npub fn live() { () }\n";
    for (first, second) in [(helper, owner), (owner, helper)] {
        for (protected_body, fixed_body, count) in
            [("()", "()", 3), ("let x = (); ()", "let _x = (); ()", 4)]
        {
            let dir = TempDir::new("unused-doc-fix-all-surviving-owner");
            let source = format!(
                "mod pkg/main;\nfn protected() {{ {protected_body} }}\n{first}{second}{survivor}"
            );
            let expected = format!("mod pkg/main;\nfn protected() {{ {fixed_body} }}\n{survivor}");
            let (mut lsp, uri) = open(&dir, &source);
            let publish = wait_for_publish_version(&mut lsp, &uri, 1);
            let warnings = publish["diagnostics"].as_array().unwrap();
            assert_eq!(warnings.len(), count, "{publish}");
            for context in [
                json!({"diagnostics": warnings}),
                json!({"diagnostics": warnings, "only": ["source.fixAll"]}),
            ] {
                let id = lsp.send_request("textDocument/codeAction", json!({"textDocument": {"uri": uri}, "range": warnings[0]["range"], "context": context}));
                let response = lsp.recv_matching(|v| v["id"].as_i64() == Some(id));
                let fix_all = response["result"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|action| action["kind"] == "source.fixAll")
                    .unwrap_or_else(|| panic!("{response}"));
                let (edits, _) = action_edits_for_uri(fix_all, &uri);
                assert_eq!(apply_lsp_text_edits(&source, edits), expected, "{source}");
            }
            assert_eq!(lsp.shutdown(), 0);
        }
    }
}

#[test]
fn removing_a_doc_dependency_cannot_substitute_another_expected_rejection() {
    let dir = TempDir::new("unused-source-expected-rejection");
    let source = "mod pkg/main;\nfn helper() { () }\nfn spare() { () }\npub fn live() { () }\n";
    let (mut lsp, uri) = open(&dir, source);
    let _ = wait_for_publish_version(&mut lsp, &uri, 1);
    let overlay = source.replace(
        "pub fn live",
        "/// ```kio {@ check_exit_code=13}\n/// helper(); missing()\n/// ```\npub fn live",
    );
    send_full_text_change(&mut lsp, &uri, 2, &overlay);
    let publish = wait_for_publish_version(&mut lsp, &uri, 2);
    let warnings = publish["diagnostics"].as_array().unwrap();
    assert_eq!(warnings.len(), 2, "{publish}");
    let helper = send_code_action(&mut lsp, &uri, &warnings[0]);
    assert_eq!(helper["result"], json!([]), "{helper}");
    let spare = send_code_action(&mut lsp, &uri, &warnings[1]);
    assert_eq!(spare["result"].as_array().unwrap().len(), 1, "{spare}");
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn expected_missing_provider_in_the_kiodoc_harness_protects_the_import() {
    let dir = TempDir::new("unused-doc-example-package");
    dir.write(
        "src/pkg/provider.kio",
        "mod pkg/provider; pub fn run() { () }",
    );
    let source = "mod pkg/main;\nimport pkg/provider as alias;\n/// ```kio {@ check_exit_code=12}\n/// ()\n/// ```\npub fn live() { () }\n";
    let (mut lsp, uri) = open(&dir, source);
    let publish = wait_for_publish_version(&mut lsp, &uri, 1);
    let warnings = publish["diagnostics"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{publish}");
    let response = send_code_action(&mut lsp, &uri, &warnings[0]);
    assert_eq!(response["result"], json!([]), "{response}");
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn fix_all_keeps_a_protected_declaration_and_applies_compatible_nested_and_sibling_fixes() {
    let dir = TempDir::new("unused-doc-fix-all-overlap");
    let source = "mod pkg/main;\nfn keep() { let x = (); () }\nfn spare() { () }\n/// See [`keep`].\npub fn live() { () }\n";
    let (mut lsp, uri) = open(&dir, source);
    let publish = wait_for_publish_version(&mut lsp, &uri, 1);
    let warnings = publish["diagnostics"].as_array().unwrap();
    assert_eq!(warnings.len(), 3, "{publish}");
    let response = send_code_actions_for_kind(&mut lsp, &uri, warnings, "source.fixAll");
    let actions = response["result"].as_array().unwrap();
    assert_eq!(actions.len(), 1, "{response}");
    let (edits, _) = action_edits_for_uri(&actions[0], &uri);
    assert_eq!(
        apply_lsp_text_edits(source, edits),
        source
            .replace("let x", "let _x")
            .replace("fn spare() { () }\n", "")
    );
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn forged_unused_removal_cannot_delete_a_public_declaration() {
    let dir = TempDir::new("unused-source-forged-removal");
    let source = "mod pkg/main;\nfn dead() -> . { () }\npub fn live() -> . { () }\n";
    let (mut lsp, uri) = open(&dir, source);
    let publish = wait_for_publish_version(&mut lsp, &uri, 1);
    let diagnostics = publish["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1, "{publish}");
    let original = &diagnostics[0];
    let valid = send_code_action(&mut lsp, &uri, original);
    assert_eq!(valid["result"].as_array().unwrap().len(), 1, "{valid}");

    let mut mislabeled = original.clone();
    mislabeled["code"] = json!("unused-import");
    let response = send_code_action(&mut lsp, &uri, &mislabeled);
    assert_eq!(response["result"], json!([]), "{response}");

    let mut forged = original.clone();
    forged["data"]["fixes"][0]["edits"][0]["range"]["end"] = json!({"line": 3, "character": 0});
    let response = send_code_action(&mut lsp, &uri, &forged);
    assert_eq!(response["result"], json!([]), "{response}");
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn forged_unused_fix_all_cannot_delete_an_intervening_public_declaration() {
    let dir = TempDir::new("unused-source-forged-fix-all");
    let source = "mod pkg/main;\nfn first() -> . { () }\npub fn live() -> . { () }\nfn second() -> . { () }\n";
    let (mut lsp, uri) = open(&dir, source);
    let publish = wait_for_publish_version(&mut lsp, &uri, 1);
    let diagnostics = publish["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 2, "{publish}");
    let valid = send_code_actions_for_kind(&mut lsp, &uri, diagnostics, "source.fixAll");
    assert_eq!(valid["result"].as_array().unwrap().len(), 1, "{valid}");
    let (edits, _) = action_edits_for_uri(&valid["result"][0], &uri);
    assert_eq!(
        apply_lsp_text_edits(source, edits),
        "mod pkg/main;\npub fn live() -> . { () }\n"
    );
    let mut forged = diagnostics.clone();
    let first = forged
        .iter_mut()
        .find(|warning| warning["range"]["start"]["line"] == 1)
        .unwrap();
    first["data"]["fixes"][0]["edits"][0]["range"]["end"] = json!({"line": 3, "character": 0});
    let response = send_code_actions_for_kind(&mut lsp, &uri, &forged, "source.fixAll");
    assert_eq!(response["result"], json!([]), "{response}");
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn private_function_removal_owns_its_optional_separator_but_not_comments() {
    for (declaration, retained) in [
        ("fn dead() -> . { () }\r\n", ""),
        ("fn dead() -> . { () };\r\n", ""),
        (
            "fn dead() -> . { () } // keep between\r\n; // keep after\r\n",
            " // keep between\r\n // keep after\r\n",
        ),
    ] {
        let dir = TempDir::new("unused-source-optional-separator");
        let source = format!("mod pkg/main;\r\n{declaration}pub fn live() -> . {{ () }}\r\n");
        let (mut lsp, uri) = open(&dir, &source);
        let publish = wait_for_publish_version(&mut lsp, &uri, 1);
        let diagnostics = publish["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), 1, "{publish}");
        let response = send_code_action(&mut lsp, &uri, &diagnostics[0]);
        let actions = response["result"].as_array().unwrap();
        assert_eq!(actions.len(), 1, "{declaration}: {response}");
        let (edits, _) = action_edits_for_uri(&actions[0], &uri);
        let repaired = apply_lsp_text_edits(&source, edits);
        assert_eq!(repaired, source.replace(declaration, retained));
        send_full_text_change(&mut lsp, &uri, 2, &repaired);
        let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
        assert_eq!(cleared["diagnostics"], json!([]), "{cleared}");
        assert_eq!(lsp.shutdown(), 0);
    }
}

#[test]
fn private_type_removal_preserves_the_explicit_underscore_opt_out() {
    let dir = TempDir::new("unused-source-private-type");
    let owned = "/// Attached private type documentation.\ntype Dead = .;\n";
    let source = format!("mod pkg/main;\n{owned}type _Kept = .;\npub fn run() -> . {{ () }}\n");
    let (mut lsp, uri) = open(&dir, &source);
    let publish = wait_for_publish_version(&mut lsp, &uri, 1);
    let diagnostics = publish["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1, "{publish}");
    assert_warning_range(&diagnostics[0], &source, "Dead");
    let response = send_code_action(&mut lsp, &uri, &diagnostics[0]);
    let actions = response["result"].as_array().unwrap();
    assert_eq!(actions.len(), 1, "{response}");
    assert_eq!(
        actions[0]["title"],
        "Remove transitively unused private type"
    );
    let (edits, _) = action_edits_for_uri(&actions[0], &uri);
    let repaired = apply_lsp_text_edits(&source, edits);
    assert_eq!(repaired, source.replace(owned, ""));
    send_full_text_change(&mut lsp, &uri, 2, &repaired);
    let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
    assert_eq!(cleared["diagnostics"], json!([]), "{cleared}");
    assert_eq!(lsp.shutdown(), 0);
}
