use super::*;

#[test]
fn lsp_protocol_import_completion_checks_the_resulting_local_binding() {
    let dir = TempDir::new("completion-import-bindings");
    dir.write_pkg_root_package();
    dir.write(
        "src/pkg/api.kio",
        r#"mod pkg/api;
import __comptime__;
pub fn foo(x: .) -> . { x }
pub fn bar(x: ., _y: .) -> . { x }
pub type { Left: .; Right: .; }
pub lit one = 1;
pub lit two = 2;
pure fn implementation(_ct: __Comptime__, value: __Checked_term__) -> __Checked_term__ { value }
pub macro expand : . -> . { impl implementation }
pub macro other : . -> . { impl implementation }
pub op + _ { impl foo }
pub op _ + _ { impl bar }
pub op _ % __ { impl bar }
pub op_macro ! _ { impl expand }
pub op_var [* *] { foldr1 bar foo }
pub op_var [# #] { foldr1 bar foo }
"#,
    );
    let initial = "mod pkg/main; import pkg/api {fn foo}";
    let uri = path_to_file_uri(&dir.write("src/pkg/main.kio", initial));
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    open_and_wait_for_analysis(&mut lsp, &uri, initial);
    let mut version = 1;
    // The bars delimit the selector subject. Only that span may change.
    let cases: &[(&str, &[&str])] = &[
        ("import pkg/api {fn |foo|; fn bar}", &["foo"]),
        ("import pkg/api {fn |foo|; fn bar as mine}", &["bar", "foo"]),
        ("import pkg/api {fn |foo|; fn foo as bar}", &["foo"]),
        ("import pkg/api {fn bar; fn |foo|}", &["foo"]),
        ("import pkg/api {fn bar; fn |foo| as mine}", &["bar", "foo"]),
        (
            "import pkg/api {fn |foo|} import pkg/api {fn bar}",
            &["foo"],
        ),
        (
            "import pkg/api {fn bar} import pkg/api {fn |foo|}",
            &["foo"],
        ),
        ("import pkg/api {fn |missing|} fn bar() { () }", &["foo"]),
        (
            "import pkg/api {fn |foo|} fn user(bar: .) { bar }",
            &["bar", "foo"],
        ),
        ("import pkg/api {fn |foo|} import pkg/api as bar;", &["foo"]),
        ("import pkg/api {type |Left|; type Right}", &["Left"]),
        ("import pkg/api {lit |one|} fn two() { () }", &["one"]),
        (
            "import pkg/api {macro |expand|} fn other() { () }",
            &["expand"],
        ),
        (
            "import pkg/api {op |_ + _|} fn pair(x: ., _y: .) -> . { x } op _ % _ { impl pair }",
            &["+ _", "_ + _"],
        ),
        ("import pkg/api {op |_ + _| as _ ~ _; op _ + _}", &["_ + _"]),
        ("import pkg/api {op_var |[* *]|; op_var [# #]}", &["[* *]"]),
        (
            "import pkg/api {op_var |[* *]| as [@ @]; op_var [* *]}",
            &["[# #]", "[* *]"],
        ),
        (
            "import pkg/api {op_macro |! _|} fn id(x: .) -> . { x } op ! _ { impl id }",
            &[],
        ),
        ("import pkg/api {fn |foo| as mine; fn bar as mine}", &[]),
    ];
    for &(marked, expected) in cases {
        let (before, rest) = marked.split_once('|').unwrap();
        let (subject, after) = rest.split_once('|').unwrap();
        let prefix = format!("mod pkg/main; {before}");
        let source = format!("{prefix}{subject}{after}");
        version += 1;
        send_full_text_change(&mut lsp, &uri, version, &source);
        let (line, character) = source_position(&source, prefix.len());
        let result = send_completion(&mut lsp, &uri, line, character);
        assert_eq!(result["isIncomplete"], false, "{marked}: {result}");
        assert_eq!(completion_labels(&result), expected, "{marked}: {result}");
        for item in result["items"].as_array().unwrap() {
            let label = item["label"].as_str().unwrap();
            let applied = apply_lsp_text_edits(&source, std::slice::from_ref(&item["textEdit"]));
            assert_eq!(applied, format!("{prefix}{label}{after}"), "{marked}");
            if applied != source {
                version += 1;
                send_full_text_change(&mut lsp, &uri, version, &applied);
                let published = wait_for_publish_version(&mut lsp, &uri, i64::from(version));
                assert!(
                    !published["diagnostics"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|d| d["severity"] == 1),
                    "{applied}: {published}"
                );
            }
        }
    }
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_protocol_completion_argument_slot_follows_its_delimiter() {
    let dir = TempDir::new("completion-public-call-head");
    dir.write_pkg_root_package();
    let sources = [
        ("fn identity(value: .) -> . { value }", "identity"),
        ("fn identity[A](value: A) -> A { value }", "identity"),
        ("fn identity[A](value: A) -> A { value }", "identity[Item]"),
        ("fn identity(value: .) -> . { value }", "missing"),
    ];
    let source = |declaration: &str, callee: &str| {
        format!(
            "mod pkg/main; type Item = .; {declaration} pub fn run(value: .) -> . {{ {callee}(value) }}"
        )
    };
    let path = dir.write("src/pkg/main.kio", &source(sources[0].0, sources[0].1));
    let uri = path_to_file_uri(&path);
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    for (index, (declaration, callee)) in sources.into_iter().enumerate() {
        let text = source(declaration, callee);
        let version = index as i64 + 1;
        if index == 0 {
            lsp.send_notification("textDocument/didOpen", json!({
                "textDocument": { "uri": uri, "languageId": "kio", "version": version, "text": text },
            }));
        } else {
            lsp.send_notification(
                "textDocument/didChange",
                json!({
                    "textDocument": { "uri": uri, "version": version },
                    "contentChanges": [{ "text": text }],
                }),
            );
        }
        let start = text.rfind("(value)").expect("call argument") + 1;
        let (line, character) = source_position(&text, start);
        let result = send_completion(&mut lsp, &uri, line, character);
        assert!(!completion_labels(&result).contains(&"Item"), "{result}");
        assert_eq!(result["isIncomplete"], false, "{result}");
        if let Some(start) = text.rfind("[Item]") {
            let (line, character) = source_position(&text, start + 1);
            let types = send_completion(&mut lsp, &uri, line, character);
            assert!(completion_labels(&types).contains(&"Item"), "{types}");
            assert!(!completion_labels(&types).contains(&"value"), "{types}");
        }
        let value = result["items"]
            .as_array()
            .expect("items")
            .iter()
            .find(|item| item["label"] == "value")
            .expect("value argument candidate");
        assert_eq!(
            value["textEdit"]["range"],
            json!({
                "start": { "line": line, "character": character },
                "end": { "line": line, "character": character + 5 },
            })
        );
    }
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_protocol_selected_completion_requires_the_written_import_kind() {
    let dir = TempDir::new("completion-selector-kind");
    dir.write_pkg_root_package();
    let provider = "mod pkg/api;\n/// Selected function.\npub fn selected() -> . { () }";
    let source =
        "mod pkg/main; import pkg/api {fn selected as chosen} pub fn run() -> . { chosen() }";
    let api = path_to_file_uri(&dir.write("src/pkg/api.kio", provider));
    let uri = path_to_file_uri(&dir.write("src/pkg/main.kio", source));
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    open_and_wait_for_analysis(&mut lsp, &uri, source);
    let (line, character) = source_position(source, source.rfind("chosen").unwrap() + 2);
    let baseline = send_completion(&mut lsp, &uri, line, character);
    let item = &baseline["items"][0];
    assert_eq!(completion_labels(&baseline), ["chosen"]);
    assert_eq!(baseline["isIncomplete"], false);
    assert_eq!(item["kind"], 3);
    assert_eq!(item["documentation"]["value"], "Selected function.");
    assert_eq!(
        apply_lsp_text_edits(source, std::slice::from_ref(&item["textEdit"])),
        source
    );

    lsp.send_notification(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": api, "languageId": "kio", "version": 1, "text":
            "mod pkg/api;\n/// Unrelated literal.\npub lit selected = \"x\";"}}),
    );
    let different = send_completion(&mut lsp, &uri, line, character);
    assert!(completion_labels(&different).is_empty(), "{different}");
    send_full_text_change(&mut lsp, &api, 2, "mod pkg/api; pub fn selected(");
    let partial = send_completion(&mut lsp, &uri, line, character);
    assert_eq!(completion_labels(&partial), ["chosen"]);
    assert_eq!(partial["isIncomplete"], true);
    assert!(partial["items"][0]["detail"].is_null());
    assert!(partial["items"][0]["documentation"].is_null());
    lsp.send_notification(
        "textDocument/didClose",
        json!({"textDocument": {"uri": api}}),
    );
    let closed = send_completion(&mut lsp, &uri, line, character);
    assert_eq!(closed, baseline);
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_protocol_selected_completion_checks_import_kind_before_argument_filtering() {
    let dir = TempDir::new("completion-imported-argument");
    dir.write_pkg_root_package();
    let provider = concat!(
        "mod pkg/api; import __comptime__; ",
        "pure fn implementation(_ct: __Comptime__, value: __Checked_term__) -> __Checked_term__ { value } ",
        "pub macro selected : . -> . { impl implementation }",
    );
    let source = concat!(
        "mod pkg/main; import pkg/api {macro selected as chosen} ",
        "pub fn run(pick_unit: ., pick_pair: . & .) -> . { chosen(pick_unit) }",
    );
    let api = path_to_file_uri(&dir.write("src/pkg/api.kio", provider));
    let uri = path_to_file_uri(&dir.write("src/pkg/main.kio", source));
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    open_and_wait_for_analysis(&mut lsp, &uri, source);
    let start = source.rfind("pick_unit").unwrap();
    let (line, character) = source_position(source, start + 5);
    let check_arguments = |lsp: &mut LspProcess, expected: &[&str]| {
        let result = send_completion(lsp, &uri, line, character);
        assert_eq!(completion_labels(&result), expected);
        assert_eq!(result["isIncomplete"], false);
        for (item, label) in result["items"].as_array().unwrap().iter().zip(expected) {
            assert_eq!(item["kind"], 6);
            let mut applied = source.to_owned();
            applied.replace_range(start..start + "pick_unit".len(), label);
            assert_eq!(
                apply_lsp_text_edits(source, std::slice::from_ref(&item["textEdit"])),
                applied
            );
        }
    };
    check_arguments(&mut lsp, &["pick_unit"]);

    // A function cannot supply the argument type of the selected macro.
    lsp.send_notification(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": api, "languageId": "kio", "version": 1, "text":
            "mod pkg/api; pub fn selected(_value: . & .) -> . { () }"}}),
    );
    check_arguments(&mut lsp, &["pick_pair", "pick_unit"]);
    send_full_text_change(&mut lsp, &api, 2, "mod pkg/api;");
    check_arguments(&mut lsp, &["pick_pair", "pick_unit"]);
    lsp.send_notification(
        "textDocument/didClose",
        json!({"textDocument": {"uri": api}}),
    );
    check_arguments(&mut lsp, &["pick_unit"]);
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_protocol_completion_filters_values_by_the_current_checking_position() {
    let dir = TempDir::new("completion-expected-value");
    dir.write_pkg_root_package();
    let provider = "mod pkg/api; host type A; host type B; host fn accept(x: A) -> A;";
    let api = dir.write("src/pkg/api.kio", provider);
    let header = "mod pkg/main; import pkg/api as api; import pkg/api {type A; type B}
        pure fn identity[T](x: T) -> T { x }
        host fn accept(x: A) -> A;
        host fn callback(f: A -> A) -> A;
        host fn packed(first: B, rest: B & A) -> A;
        pure fn first[T](left: T, _right: T) -> T { left }
        pure fn mapped[T](value: T, callback: T -> T) -> T { callback(value) }
        host fn choose[T]() -> T;
        host fn fixed_b() -> B;
        pub fn run(pick_a: A, pick_b: B, pick_aa: A -> A, pick_bb: B -> B,
                   pick_unit: ., pick_ba: B & A) -> A { ";
    let initial = format!("{header}pick_a }}");
    let path = dir.write("src/pkg/main.kio", &initial);
    let uri = path_to_file_uri(&path);
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    open_and_wait_for_analysis(&mut lsp, &path_to_file_uri(&api), provider);
    open_and_wait_for_analysis(&mut lsp, &uri, &initial);

    // Each request replaces a currently unresolved name; no synthesized type
    // for that name can be used to decide which replacements are eligible.
    let any = &[
        "pick_a",
        "pick_aa",
        "pick_b",
        "pick_ba",
        "pick_bb",
        "pick_unit",
    ];
    let cases: &[(&str, &[&str], &str)] = &[
        ("pick_?unused", &["pick_a"], "pick_a"),
        ("accept(pick_?unused)", &["pick_a"], "pick_a"),
        ("api.accept(pick_?unused)", &["pick_a"], "pick_a"),
        ("identity[A](pick_?unused)", &["pick_a"], "pick_a"),
        ("identity(pick_?unused)", &["pick_a"], "pick_a"),
        ("let _ = first(?, pick_b); pick_a", &["pick_b"], "pick_b"),
        ("let _ = first(?, fixed_b()); pick_a", &["pick_b"], "pick_b"),
        (
            "let _ = first(pick_a, pick_?unused); pick_a",
            &["pick_a"],
            "pick_a",
        ),
        (
            "let _ = first(pick_?unused, fixed_b()); pick_a",
            &["pick_b"],
            "pick_b",
        ),
        ("first(pick_?unused, choose())", &["pick_a"], "pick_a"),
        (
            "let _ = first(pick_?unused, choose()); pick_a",
            any,
            "pick_b",
        ),
        (
            "let _ = mapped(pick_?unused, .(x) { x }); pick_a",
            any,
            "pick_b",
        ),
        (
            "let _ = mapped(pick_?unused, .(x: B) { x }); pick_a",
            &["pick_b"],
            "pick_b",
        ),
        (
            "let _ = first(identity(pick_?unused), pick_b); pick_a",
            &["pick_b"],
            "pick_b",
        ),
        (
            "let _ = first((pick_a, pick_?unused), (pick_a, pick_b)); pick_a",
            &["pick_b"],
            "pick_b",
        ),
        ("let .(x: A) = pick_?unused; x", &["pick_a"], "pick_a"),
        ("callback(pick_?unused)", &["pick_aa"], "pick_aa"),
        ("callback(.(x: A) { pick_?unused })", &["pick_a"], "pick_a"),
        ("pick_?unused; pick_a", &["pick_unit"], "pick_unit"),
        ("pick_?unused(pick_a)", &["pick_aa"], "pick_aa"),
        ("packed(pick_b, pick_?unused)", &["pick_ba"], "pick_ba"),
        (
            "packed(pick_b, (pick_?unused, pick_a))",
            &["pick_b"],
            "pick_b",
        ),
        (
            "packed(pick_b, pick_b, pick_?unused)",
            &["pick_a"],
            "pick_a",
        ),
        (
            "let .(x: B, y: A) = pick_?unused; y",
            &["pick_ba"],
            "pick_ba",
        ),
        ("let _ = pick_?unused; pick_a", any, "pick_b"),
    ];
    let mut version = 1;
    for (body, expected, replacement) in cases {
        let marked = format!("{header}{body} }}");
        let offset = marked.find('?').unwrap();
        let source = marked.replace('?', "");
        version += 1;
        send_full_text_change(&mut lsp, &uri, version, &source);
        let (line, character) = source_position(&source, offset);
        let result = send_completion(&mut lsp, &uri, line, character);
        let mut choices: Vec<_> = completion_labels(&result)
            .into_iter()
            .filter(|label| label.starts_with("pick_"))
            .collect();
        choices.sort_unstable();
        assert_eq!(&choices, expected, "{body}: {result}");
        let item = result["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["label"] == *replacement)
            .unwrap();
        let applied = apply_lsp_text_edits(&source, std::slice::from_ref(&item["textEdit"]));
        let marked_atom = if marked.contains("pick_?unused") {
            "pick_?unused"
        } else {
            "?"
        };
        assert_eq!(applied, marked.replacen(marked_atom, replacement, 1));
        version += 1;
        send_full_text_change(&mut lsp, &uri, version, &applied);
        let diagnostics = wait_for_publish_version(&mut lsp, &uri, i64::from(version));
        assert!(
            !diagnostics["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|diagnostic| diagnostic["severity"] == 1),
            "{body}: {diagnostics}"
        );
    }
    for (body, name, eligible) in [
        ("accept(?missing(pick_b))", "identity", false),
        ("accept(?missing(pick_a))", "identity", true),
        ("let _ = ?missing(pick_a, pick_b); pick_a", "first", false),
        ("let _ = ?missing(pick_b, pick_b); pick_a", "first", true),
        ("accept(?missing(pick_bb)(pick_a))", "identity", false),
        ("accept(?missing(pick_aa)(pick_a))", "identity", true),
        ("accept(?missing(choose()))", "identity", true),
        ("accept(?missing(pick_b, choose()))", "first", false),
        ("accept(?missing(choose(), pick_a))", "first", true),
        (
            "let _ = ?missing((pick_b, choose()), (pick_b, pick_a)); pick_a",
            "first",
            true,
        ),
        (
            "let _ = ?missing((pick_a, choose()), (pick_b, pick_a)); pick_a",
            "first",
            false,
        ),
    ] {
        let marked = format!("{header}{body} }}");
        let offset = marked.find('?').unwrap();
        let source = marked.replace('?', "");
        version += 1;
        send_full_text_change(&mut lsp, &uri, version, &source);
        let (line, character) = source_position(&source, offset);
        let result = send_completion(&mut lsp, &uri, line, character);
        let item = result["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["label"] == name);
        assert_eq!(item.is_some(), eligible, "{body}: {result}");
        if let Some(item) = item {
            let applied = apply_lsp_text_edits(&source, std::slice::from_ref(&item["textEdit"]));
            assert_eq!(applied, source.replace("missing", name));
            version += 1;
            send_full_text_change(&mut lsp, &uri, version, &applied);
            let diagnostics = wait_for_publish_version(&mut lsp, &uri, i64::from(version));
            assert!(
                !diagnostics["diagnostics"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|d| d["severity"] == 1),
                "{body}: {diagnostics}"
            );
        }
    }
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_protocol_completion_keeps_macro_invocations_and_existing_arguments() {
    let dir = TempDir::new("completion-macro-value");
    dir.write_pkg_root_package();
    let header = "mod pkg/main; import __comptime__;
        host type A; host type B;
        pure fn quote_term(_ct: __Comptime__, input: __Checked_term__) -> __Checked_term__ { input }
        pure fn quote_typed(_ct: __Comptime__, _ty: __Type__, input: __Checked_term__) -> __Checked_term__ { input }
        pure fn second_term(ct: __Comptime__, input: __Checked_term__) -> __Checked_term__ {
            __intrinsic_snd__(ct, __term_type__(ct, input), input) }
        macro with_a : (A & A) -> A { block product; impl second_term }
        macro with_b : (B & A) -> A { block product; impl second_term }
        macro plain : A -> A { impl quote_term }
        macro generic : [T] T -> T { impl quote_typed }
        macro braced : A -> A { block product; impl quote_term }
        host fn wants_callback(f: A -> A) -> A;
        pub fn run(a: A, b: B) -> A { ";
    let initial = format!("{header}a }}");
    let file = dir.write("src/pkg/main.kio", &initial);
    let uri = path_to_file_uri(&file);
    for snippets in [false, true] {
        let mut lsp = LspProcess::spawn();
        lsp.initialize_with_capabilities(
            &path_to_file_uri(dir.path()),
            json!({
                "textDocument": {"completion": {"completionItem": {"snippetSupport": snippets}}}
            }),
        );
        open_and_wait_for_analysis(&mut lsp, &uri, &initial);
        let mut version = 1;
        for (body, name, eligible, scaffold) in [
            ("wants_callback(?missing)", "plain", false, false),
            ("wants_callback(?missing[A])", "generic", true, false),
            ("?missing(a)", "plain", true, false),
            ("?missing(a)", "braced", true, false),
            ("?missing { a }", "braced", true, false),
            ("?missing { a }", "plain", false, false),
            ("a.>?missing { a }", "with_a", true, false),
            ("a.>?missing { a }", "with_b", false, false),
            ("b.>?missing { a }", "with_b", true, false),
            ("?missing { a }.<a", "with_b", false, false),
            ("?missing", "braced", snippets, true),
            ("wants_callback(?missing)", "braced", false, false),
        ] {
            let marked = format!("{header}{body} }}");
            let offset = marked.find('?').unwrap();
            let source = marked.replace('?', "");
            version += 1;
            send_full_text_change(&mut lsp, &uri, version, &source);
            let (line, character) = source_position(&source, offset);
            let result = send_completion(&mut lsp, &uri, line, character);
            let item = result["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["label"] == name);
            assert_eq!(
                item.is_some(),
                eligible,
                "{snippets} {body} {name}: {result}"
            );
            let Some(item) = item else {
                continue;
            };
            let mut edit = item["textEdit"].clone();
            if scaffold {
                assert_eq!(item["insertTextFormat"], 2);
                edit["newText"] = json!(
                    edit["newText"]
                        .as_str()
                        .unwrap()
                        .replace("${1}", "")
                        .replace("${2}", "a")
                        .replace("$0", "")
                );
            } else {
                assert_eq!(edit["newText"], name);
            }
            let applied = apply_lsp_text_edits(&source, std::slice::from_ref(&edit));
            version += 1;
            send_full_text_change(&mut lsp, &uri, version, &applied);
            let diagnostics = wait_for_publish_version(&mut lsp, &uri, i64::from(version));
            assert!(
                !diagnostics["diagnostics"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|diagnostic| diagnostic["severity"] == 1),
                "{body}: {diagnostics}"
            );
        }
        assert_eq!(lsp.shutdown(), 0);
    }
}

#[test]
fn lsp_protocol_completion_projects_trailing_block_arguments() {
    let dir = TempDir::new("completion-projected-block-values");
    dir.write_pkg_root_package();
    let header = "mod pkg/main; import __comptime__;
        host type A; host type B;
        pure fn keep(_ct: __Comptime__, input: __Checked_term__) -> __Checked_term__ { input }
        pure fn make_unit(ct: __Comptime__, _input: __Checked_term__) -> __Checked_term__ { __term_unit__(ct) }
        pure fn second(ct: __Comptime__, input: __Checked_term__) -> __Checked_term__ {
            __intrinsic_snd__(ct, __term_type__(ct, input), input) }
        macro tail : (B & A) -> A { block product; impl second }
        macro pair : (A & B) -> (A & B) { block product; impl keep }
        macro thunk : (. -> A) -> . { block thunk; impl make_unit }
        macro either : (B & A) -> A { block product; block product last; impl second }";
    let source = |body: &str, ret: &str| {
        format!("{header} fn run(pick_a:A, pick_b:B, pick_unit:.) -> {ret} {{ {body} }}")
    };
    let initial = source("pick_a", "A");
    let file = dir.write("src/pkg/main.kio", &initial);
    let uri = path_to_file_uri(&file);
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    open_and_wait_for_analysis(&mut lsp, &uri, &initial);
    let mut version = 1;
    for (body, ret, wanted) in [
        ("tail(?missing) { pick_a }", "A", "pick_b"),
        ("tail(pick_b) { ?missing }", "A", "pick_a"),
        ("pair { pick_a; ?missing }", "A & B", "pick_b"),
        ("thunk { ?missing }", ".", "pick_a"),
        ("thunk { ?missing; pick_a }", ".", "pick_unit"),
        ("thunk { let x = pick_b; ?missing }", ".", "pick_a"),
        ("either { pick_b } last { ?missing }", "A", "pick_a"),
        ("?missing.>tail { pick_a }", "A", "pick_b"),
        ("tail { pick_a }.<?missing", "A", "pick_b"),
    ] {
        let marked = source(body, ret);
        let offset = marked.find('?').unwrap();
        let text = marked.replace('?', "");
        version += 1;
        send_full_text_change(&mut lsp, &uri, version, &text);
        let (line, character) = source_position(&text, offset);
        let result = send_completion(&mut lsp, &uri, line, character);
        let choices: Vec<_> = completion_labels(&result)
            .into_iter()
            .filter(|label| label.starts_with("pick_"))
            .collect();
        assert_eq!(choices, [wanted], "{body}: {result}");
        let item = result["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["label"] == wanted)
            .unwrap();
        let applied = apply_lsp_text_edits(&text, std::slice::from_ref(&item["textEdit"]));
        assert_eq!(applied, text.replace("missing", wanted));
        version += 1;
        send_full_text_change(&mut lsp, &uri, version, &applied);
        let diagnostics = wait_for_publish_version(&mut lsp, &uri, i64::from(version));
        assert!(
            !diagnostics["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["severity"] == 1),
            "{body}: {diagnostics}"
        );
    }
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_protocol_sequence_binding_completion_uses_the_continuation() {
    let dir = TempDir::new("completion-sequence-source");
    dir.write_pkg_root_package();
    let sequence = include_str!("../../../test-data/poc/macros/workdir/src/sequence.kio");
    dir.write(
        "src/pkg/sequence.kio",
        &sequence.replace("mod sequence;", "mod pkg/sequence;"),
    );
    let source = |body: &str| {
        format!(
            "mod pkg/main;
        import pkg/sequence {{ macro do }};
        host type A; host type B;
        type {{ Box[T]: T {{ mk; get }} }}
        fn pack[T](v:T) -> Box[T] {{ Box.mk(v) }}
        fn join[X][Y](v:Box[X], k:X -> Box[Y]) -> Box[Y] {{ k(Box.get(v)) }}
        fn run(a:A, pick_a:Box[A], pick_b:Box[B], pick_unit:.) -> Box[A] {{
            do(join) {{ {body} }}
        }}"
        )
    };
    let initial = source("pack(a)");
    let file = dir.write("src/pkg/main.kio", &initial);
    let uri = path_to_file_uri(&file);
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    open_and_wait_for_analysis(&mut lsp, &uri, &initial);
    let mut version = 1;
    for (body, wanted) in [
        ("let v <- ?missing; pack(v)", &["pick_a"][..]),
        ("let v <- ?missing; pack(a)", &["pick_a", "pick_b"]),
        ("let v <- ?missing; let x = v; pack(x)", &["pick_a"]),
        ("let .(v: B) <- ?missing; pack(a)", &["pick_b"]),
        ("let v <- ?; pack(v)", &["pick_a"]),
    ] {
        let marked = source(body);
        let offset = marked.find('?').unwrap();
        let text = marked.replace('?', "");
        version += 1;
        send_full_text_change(&mut lsp, &uri, version, &text);
        let (line, character) = source_position(&text, offset);
        let result = send_completion(&mut lsp, &uri, line, character);
        let mut choices: Vec<_> = completion_labels(&result)
            .into_iter()
            .filter(|name| name.starts_with("pick_"))
            .collect();
        choices.sort_unstable();
        assert_eq!(choices, wanted, "{body}");
        for label in wanted {
            let item = result["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["label"] == *label)
                .unwrap();
            let applied = apply_lsp_text_edits(&text, std::slice::from_ref(&item["textEdit"]));
            assert_eq!(
                applied,
                marked.replace("?missing", label).replace('?', label)
            );
            version += 1;
            send_full_text_change(&mut lsp, &uri, version, &applied);
            let diagnostics = wait_for_publish_version(&mut lsp, &uri, version.into());
            assert!(
                !diagnostics["diagnostics"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|d| d["severity"] == 1),
                "{body} with {label}: {diagnostics}"
            );
        }
    }
    assert_eq!(lsp.shutdown(), 0);
}
