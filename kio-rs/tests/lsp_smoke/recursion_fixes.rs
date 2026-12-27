use super::*;

fn assert_recursion_repair(body: &str, repaired_body: &str) {
    let dir = TempDir::new("recursion-call-fix");
    dir.write_pkg_root_package();
    dir.write(
        "src/pkg.kio",
        "mod pkg; host fn drive[S][R](step: S -> (S | R), state: S) -> R;\n",
    );
    let source = format!(
        "mod pkg/main;\nimport pkg as host;\npub rec(host.drive) fn again[A](x: A) -> . {{ {body} }}\n"
    );
    let repaired = source.replace(body, repaired_body);
    let file = dir.write("src/pkg/main.kio", &source);
    let uri = path_to_file_uri(&file);
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    lsp.send_notification(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 1, "text": source}}),
    );
    let publish = wait_for_publish_version(&mut lsp, &uri, 1);
    let diagnostics = publish["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1, "{publish}");
    assert_eq!(diagnostics[0]["code"], "parse-error", "{publish}");
    let response = send_code_action(&mut lsp, &uri, &diagnostics[0]);
    let actions = response["result"].as_array().unwrap();
    assert_eq!(
        actions.len(),
        1,
        "expected one validated recursion repair: {response}"
    );
    let (edits, version) = action_edits_for_uri(&actions[0], &uri);
    assert_eq!(version, Some(1), "{response}");
    let applied = apply_lsp_text_edits(&source, edits);
    assert_eq!(applied, repaired, "{response}");
    send_full_text_change(&mut lsp, &uri, 2, &applied);
    let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
    assert_eq!(cleared["diagnostics"], json!([]), "{cleared}");
    let stale = send_code_action(&mut lsp, &uri, &diagnostics[0]);
    assert_eq!(stale["result"], json!([]), "{stale}");
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn missing_tail_marker() {
    assert_recursion_repair("again(x)", "recur again(x)");
}

#[test]
fn old_call_marker_uses_the_parser_owned_replacement() {
    assert_recursion_repair("rec again(x)", "recur again(x)");
    assert_recursion_repair(
        "let result = rec(cont) again(x); result",
        "let result = recur(cont) again(x); result",
    );
}

#[test]
fn removing_escape_retains_required_continuation_through_native_action() {
    let dir = TempDir::new("recursion-escape-cont-fix");
    dir.write_pkg_root_package();
    dir.write(
        "src/pkg.kio",
        "mod pkg; host fn drive[S][R](step: ((S -> R) & S) -> (S | R), state: S) -> R; host fn after(value: .) -> .; host fn retain(callback: . -> .) -> .;\n",
    );
    let source = "mod pkg/main; import pkg as host; rec(host.drive) { pub fn spin(value: .) -> . { host.after(recur(escape) spin(value)) }; fn saved(value: .) -> . { host.retain(.() { recur(escape) saved(value) }) } }\n";
    let repaired = source.replace("host.after(recur(escape)", "host.after(recur(cont)");
    let file = dir.write("src/pkg/main.kio", source);
    let uri = path_to_file_uri(&file);
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    lsp.send_notification(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 1, "text": source}}),
    );
    let publish = wait_for_publish_version(&mut lsp, &uri, 1);
    let diagnostics = publish["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1, "{publish}");
    let response = send_code_action(&mut lsp, &uri, &diagnostics[0]);
    let actions = response["result"].as_array().unwrap();
    assert_eq!(actions.len(), 1, "{response}");
    assert_eq!(actions[0]["title"], "Correct recursive call annotations");
    let (edits, version) = action_edits_for_uri(&actions[0], &uri);
    assert_eq!(version, Some(1), "{response}");
    let applied = apply_lsp_text_edits(source, edits);
    assert_eq!(applied, repaired, "{response}");
    send_full_text_change(&mut lsp, &uri, 2, &applied);
    let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
    assert_eq!(cleared["diagnostics"], json!([]), "{cleared}");
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn missing_marker_preserves_unicode_comments_and_tabs() {
    assert_recursion_repair(
        "// 😀 recursive call\n\tagain(x)",
        "// 😀 recursive call\n\trecur again(x)",
    );
}

#[test]
fn missing_non_tail_marker() {
    assert_recursion_repair(
        "let result = again(x); result",
        "let result = recur(cont) again(x); result",
    );
}

#[test]
fn missing_polymorphic_marker() {
    assert_recursion_repair("again[A & A]((x, x))", "recur(poly) again[A & A]((x, x))");
}

#[test]
fn missing_polymorphic_non_tail_marker() {
    assert_recursion_repair(
        "let result = again[A & A]((x, x)); result",
        "let result = recur(poly, cont) again[A & A]((x, x)); result",
    );
}

#[test]
fn mode_missing_poly() {
    assert_recursion_repair(
        "recur again[A & A]((x, x))",
        "recur(poly) again[A & A]((x, x))",
    );
}

#[test]
fn mode_missing_cont() {
    assert_recursion_repair(
        "let result = recur again(x); result",
        "let result = recur(cont) again(x); result",
    );
}

#[test]
fn mode_redundant_poly() {
    assert_recursion_repair("recur(poly) again(x)", "recur again(x)");
}

#[test]
fn mode_redundant_cont() {
    assert_recursion_repair("recur(cont) again(x)", "recur again(x)");
}

#[test]
fn mode_redundant_escape() {
    assert_recursion_repair("recur(escape) again(x)", "recur again(x)");
}

#[test]
fn mode_replace_poly_with_cont_atomically() {
    assert_recursion_repair(
        "let result = recur(poly) again(x); result",
        "let result = recur(cont) again(x); result",
    );
}

#[test]
fn mode_replace_cont_with_poly_atomically() {
    assert_recursion_repair(
        "recur(cont) again[A & A]((x, x))",
        "recur(poly) again[A & A]((x, x))",
    );
}

#[test]
fn mode_repairs_preserve_unicode_comments_and_tabs() {
    assert_recursion_repair(
        "// 😀 call\nrecur(// keep 😀\n\tpoly// keep suffix\n) again(x)",
        "// 😀 call\nrecur// keep 😀\n\t// keep suffix\n again(x)",
    );
    assert_recursion_repair(
        "let result = recur(// keep 😀\n\tpoly) again(x); result",
        "let result = recur(// keep 😀\n\tcont) again(x); result",
    );
}

#[test]
fn mode_removal_keeps_adjacent_keyword_and_callee_separate() {
    assert_recursion_repair("recur(poly)again(x)", "recur again(x)");
}

#[test]
fn mode_combined_annotations_are_repaired_without_losing_the_other_mode() {
    for (body, repaired) in [
        (
            "let result = recur(cont) again[A & A]((x, x)); result",
            "let result = recur(poly, cont) again[A & A]((x, x)); result",
        ),
        (
            "let result = recur(poly) again[A & A]((x, x)); result",
            "let result = recur(poly, cont) again[A & A]((x, x)); result",
        ),
        (
            "let result = recur again[A & A]((x, x)); result",
            "let result = recur(poly, cont) again[A & A]((x, x)); result",
        ),
        ("recur(poly, cont) again(x)", "recur  again(x)"),
        (
            "recur(poly, cont) again[A & A]((x, x))",
            "recur(poly ) again[A & A]((x, x))",
        ),
    ] {
        assert_recursion_repair(body, repaired);
    }
}

#[test]
fn mode_repairs_that_expose_other_errors_are_withheld() {
    for (capability, body) in [
        ("host.drive", "recur(poly) again(())"),
        ("absent", "recur(poly) again(x)"),
        ("host.drive", "recur(poly) again(x); recur(poly) again(x)"),
        (
            "host.drive",
            "let callback = .() -> . { recur(poly) again(x) }; callback()",
        ),
        (
            "host.drive",
            "let callback = .() -> . { recur(escape) again(x) }; callback()",
        ),
    ] {
        let source = format!(
            "mod pkg/main; import pkg as host; pub rec({capability}) fn again[A](x: A) -> . {{ {body} }}"
        );
        recursion_actions(&source, |diagnostic, response| {
            assert_eq!(
                response["result"],
                json!([]),
                "{body}: {diagnostic}; {response}"
            );
        });
    }
}

fn recursion_actions(source: &str, inspect: impl FnOnce(&Value, &Value)) {
    let dir = TempDir::new("recursion-fix-refusal");
    dir.write_pkg_root_package();
    dir.write(
        "src/pkg.kio",
        "mod pkg; host fn drive[S][R](step: S -> (S | R), state: S) -> R;\n",
    );
    let file = dir.write("src/pkg/main.kio", source);
    let uri = path_to_file_uri(&file);
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    lsp.send_notification(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 1, "text": source}}),
    );
    let publish = wait_for_publish_version(&mut lsp, &uri, 1);
    let diagnostic = &publish["diagnostics"][0];
    assert!(diagnostic.is_object(), "{publish}");
    let response = send_code_action(&mut lsp, &uri, diagnostic);
    inspect(diagnostic, &response);
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn invalid_marker_repairs_are_withheld() {
    for (capability, body) in [
        ("host.drive", "again(())"),
        ("absent", "again(x)"),
        ("host.drive", "again(x); again(x)"),
        (
            "host.drive",
            "let callback = .() -> . { again(x) }; callback()",
        ),
        (
            "host.drive",
            "let callback = .() -> . { recur(escape) again(x) }; callback()",
        ),
    ] {
        let source = format!(
            "mod pkg/main; import pkg as host; pub rec({capability}) fn again[A](x: A) -> . {{ {body} }}"
        );
        recursion_actions(&source, |diagnostic, response| {
            assert_eq!(
                response["result"],
                json!([]),
                "{body}: {diagnostic}; {response}"
            );
        });
    }
}

#[test]
fn missing_definition_guidance_does_not_choose_a_capability() {
    for modifier in ["", "pure "] {
        let source =
            format!("mod pkg/main; pub {modifier}fn again(x: .) -> . {{ recur again(x) }}");
        recursion_actions(&source, |diagnostic, response| {
            assert!(
                diagnostic["data"]["help"]
                    .as_str()
                    .unwrap()
                    .contains("where `path` names your chosen loop capability"),
                "{diagnostic}"
            );
            assert_eq!(response["result"], json!([]), "{response}");
        });
    }
    recursion_actions(
        "mod pkg/main; pub fn again(x: .) -> . { again(x) }",
        |diagnostic, _response| {
            assert!(
                diagnostic["data"]["notes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|note| note.as_str().unwrap().contains("own name is not in scope")),
                "{diagnostic}"
            );
            assert!(
                diagnostic["data"]["fixes"]
                    .as_array()
                    .is_none_or(Vec::is_empty),
                "definition must not invent a loop capability: {diagnostic}"
            );
        },
    );
}

#[test]
fn shadowed_member_names_do_not_get_recursion_repairs() {
    let dir = TempDir::new("recursion-fix-shadowing");
    dir.write_pkg_root_package();
    dir.write(
        "src/pkg.kio",
        "mod pkg; host fn drive[S][R](step: S -> (S | R), state: S) -> R;\n",
    );
    let source = "mod pkg/main; import pkg as host; pub rec(host.drive) fn again[A](x: A) -> A { let again = .(value: A) { value }; again(x) }";
    let file = dir.write("src/pkg/main.kio", source);
    let uri = path_to_file_uri(&file);
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    open_and_wait_for_analysis(&mut lsp, &uri, source);
    let position = source_position(source, source.rfind("again(x)").unwrap());
    let hover = wait_for_hover(&mut lsp, &uri, position.0, position.1);
    assert_eq!(hover_type(&hover), "A -> A", "{hover}");
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn matching_member_type_parameters_renames_only_the_bound_uses() {
    let source = "mod pkg/main; import pkg as host;\nrec(host.drive) {\n  pub fn one[Item](x: Item) -> Item { recur two(x) };\n  fn two[B](x: B) -> B { // B stays in this comment\n    x };\n}\n";
    assert_parameter_repair(
        source,
        &source.replace("two[B](x: B) -> B", "two[Item](x: Item) -> Item"),
    );
}

#[test]
fn matching_parameters_preserves_nominal_member_owners() {
    let source = "mod pkg/main; import pkg as host;
type { Fruit: . { mk; get; }; Hero: . { mk; get; }; };
rec(host.drive) {
    pub fn one[Hero]() { recur two(()) };
    fn two[Fruit]() { Fruit.get(Fruit.mk(())) }
}";
    assert_parameter_repair(source, &source.replace("two[Fruit]", "two[Hero]"));
}

fn assert_parameter_repair(source: &str, repaired: &str) {
    let dir = TempDir::new("recursion-parameter-fix");
    dir.write_pkg_root_package();
    dir.write(
        "src/pkg.kio",
        "mod pkg; host fn drive[S][R](step: S -> (S | R), state: S) -> R;\n",
    );
    let file = dir.write("src/pkg/main.kio", source);
    let uri = path_to_file_uri(&file);
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    lsp.send_notification(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 1, "text": source}}),
    );
    let publish = wait_for_publish_version(&mut lsp, &uri, 1);
    let diagnostics = publish["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1, "{publish}");
    assert_eq!(diagnostics[0]["code"], "parse-error", "{publish}");
    assert!(
        diagnostics[0]["message"]
            .as_str()
            .unwrap()
            .contains("same type parameters"),
        "{publish}"
    );
    let response = send_code_action(&mut lsp, &uri, &diagnostics[0]);
    let actions = response["result"].as_array().unwrap();
    assert_eq!(actions.len(), 1, "{response}");
    let (edits, version) = action_edits_for_uri(&actions[0], &uri);
    assert_eq!(version, Some(1), "{response}");
    let applied = apply_lsp_text_edits(source, edits);
    assert_eq!(applied, repaired, "{response}");
    send_full_text_change(&mut lsp, &uri, 2, &applied);
    let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
    assert_eq!(cleared["diagnostics"], json!([]), "{cleared}");
    let stale = send_code_action(&mut lsp, &uri, &diagnostics[0]);
    assert_eq!(stale["result"], json!([]), "{stale}");
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn recursive_parameter_rename_preserves_nominal_member_owners() {
    let source = "mod pkg/main; import pkg as host;
type { Fruit: . { mk; get; }; };
rec(host.drive) {
    pub fn one[Fruit]() { recur two(()) };
    fn two[Fruit]() { Fruit.get(Fruit.mk(())) }
}";
    let dir = TempDir::new("recursive-parameter-member-owner");
    dir.write_pkg_root_package();
    dir.write(
        "src/pkg.kio",
        "mod pkg; host fn drive[S][R](step: S -> (S | R), state: S) -> R;\n",
    );
    let file = dir.write("src/pkg/main.kio", source);
    let uri = path_to_file_uri(&file);
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    open_and_wait_for_analysis(&mut lsp, &uri, source);
    let line = source.lines().nth(4).unwrap();
    for name in ["Fruit.get", "Fruit.mk"] {
        let col = line.find(name).unwrap() as u64;
        let definition = send_definition(&mut lsp, &uri, 4, col + 1);
        assert_eq!(definition["uri"], uri, "{definition}");
        assert_eq!(
            definition["range"]["start"],
            json!({"line":1,"character":7}),
            "{definition}"
        );
    }
    let column = line.find("[Fruit]").unwrap() as u64 + 1;
    let rename = send_rename(&mut lsp, &uri, 4, column, "Item");
    let (edits, version) =
        workspace_edit_edits_for_uri(&rename["result"], &uri).unwrap_or_else(|| panic!("{rename}"));
    assert_eq!(version, Some(1), "{rename}");
    assert_eq!(edits.len(), 2, "{rename}");
    let applied = apply_lsp_text_edits(source, edits);
    assert_eq!(applied, source.replace("[Fruit]", "[Item]"));
    send_full_text_change(&mut lsp, &uri, 2, &applied);
    wait_for_analysis_event(&lsp.analysis_events, &uri, 2);
    let line = applied.lines().nth(4).unwrap();
    let col = line.find("Fruit.get").unwrap() as u64;
    let owner = send_definition(&mut lsp, &uri, 4, col + 1);
    assert_eq!(
        owner["range"]["start"],
        json!({"line":1,"character":7}),
        "{owner}"
    );
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn matching_member_parameters_refuses_a_duplicate_destination() {
    let source = "mod pkg/main; import pkg as host;
rec(host.drive) { pub fn one[A][A](x:A) -> A { recur two(x) }; fn two[B][C](x:B) -> B { x } }";
    recursion_actions(source, |diagnostic, response| {
        assert!(
            diagnostic["message"]
                .as_str()
                .unwrap()
                .contains("same type parameters"),
            "{diagnostic}"
        );
        assert!(!diagnostic["data"]["fixes"].is_array(), "{diagnostic}");
        assert_eq!(response["result"], json!([]), "{response}");
    });
}

#[test]
fn matching_member_parameters_refuses_capture_or_an_incomplete_repair() {
    for (member, produces_candidate) in [
        ("fn two[B](x: B, y: A) -> B { x }", false),
        ("fn two[B](x: [A] B -> A) -> B { () }", false),
        ("fn two[B][C](x: B) -> B { x }", false),
        ("fn two[B](x: B) -> B { () }", true),
    ] {
        let source = format!(
            "mod pkg/main; import pkg as host; type A = .; rec(host.drive) {{ pub fn one[A](x: A) -> A {{ recur two(x) }}; {member}; }}"
        );
        recursion_actions(&source, |diagnostic, response| {
            assert!(
                diagnostic["message"]
                    .as_str()
                    .unwrap()
                    .contains("same type parameters"),
                "{diagnostic}"
            );
            assert_eq!(
                diagnostic["data"]["fixes"].is_array(),
                produces_candidate,
                "{member} {diagnostic}"
            );
            assert_eq!(response["result"], json!([]), "{response}");
        });
    }
}
