use super::*;

#[test]
fn configuration_fields_publish_shared_value_descriptions() {
    let dir = TempDir::new("configuration-field-details");
    dir.write("app.pkg.kio", "pkg app;\n");
    dir.write("app.kio", "mod app;\n");
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let mut cases = vec![
        (
            ".pkg",
            "pkg app; build { ".to_owned(),
            vec![
                ("cache", Some("() | String")),
                ("docs", None),
                ("target", None),
            ],
        ),
        (
            ".pkg",
            "pkg app; build { docs { ".to_owned(),
            vec![
                ("html", Some("() | String")),
                ("md", Some("String")),
                ("md_out", Some("() | String")),
                ("support", Some("String")),
            ],
        ),
        (
            ".dep",
            "dep app; source { ".to_owned(),
            vec![
                ("git", Some("String")),
                ("path", Some("() | String")),
                ("ref", Some("String")),
            ],
        ),
        (
            ".lock",
            "lock app; resolved { ".to_owned(),
            vec![
                ("commit", Some("String")),
                ("git", Some("String")),
                ("path", Some("() | String")),
                ("ref", Some("String")),
                ("sig", Some("String")),
            ],
        ),
    ];
    for target in [
        "go",
        "haskell",
        "java",
        "js",
        "kio-prime",
        "python",
        "rust",
        "swift",
        "ts",
    ] {
        let mut expected = vec![("out", Some("String"))];
        if target != "kio-prime" {
            expected.push(("naming", None));
            expected.push(("output", Some("package | source")));
            if matches!(target, "js" | "ts" | "python") {
                expected.push(("runtime_checks", Some("() | host_boundary")));
            }
            let fields: &[&str] = match target {
                "js" | "ts" => &["package"],
                "rust" => &["crate", "package"],
                "go" | "haskell" => &["module", "package"],
                "python" => &["distribution", "package"],
                "java" => &["artifact", "package"],
                "swift" => &["module", "product"],
                _ => unreachable!(),
            };
            cases.push((
                ".pkg",
                format!("pkg app; build {{ target {target} {{ naming {{ "),
                fields.iter().map(|name| (*name, Some("String"))).collect(),
            ));
            expected.push((
                "baseline",
                Some(match target {
                    "js" => "latest | es2020",
                    "ts" => "latest | v5_0",
                    "python" => "latest | v3_10",
                    "rust" => "latest | v1_100",
                    "go" => "latest | v1_27",
                    "java" => "latest | v21",
                    "swift" => "latest | v6_3",
                    "haskell" => "latest | ghc9_10",
                    _ => unreachable!(),
                }),
            ));
        }
        if target == "rust" {
            expected.push(("thread_safety", Some("() | send | sync | send_sync")));
        }
        cases.push((
            ".pkg",
            format!("pkg app; build {{ target {target} {{ "),
            expected,
        ));
    }
    for (kind, source, expected) in cases {
        let uri = path_to_file_uri(&dir.path().join(format!("app{kind}.kio")));
        lsp.send_notification("textDocument/didOpen", json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 1, "text": source}}));
        let result = send_completion(&mut lsp, &uri, 0, source.len() as u64);
        let mut labels = completion_labels(&result);
        labels.sort_unstable();
        let mut expected_labels = expected.iter().map(|(label, _)| *label).collect::<Vec<_>>();
        expected_labels.sort_unstable();
        assert_eq!(labels, expected_labels, "{source}: {result}");
        for (label, detail) in expected {
            let item = result["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["label"] == label)
                .unwrap();
            assert_eq!(item["kind"], 14, "{source}: {item}");
            assert_eq!(item["detail"].as_str(), detail, "{source}: {item}");
            let default = match label {
                "cache" | "runtime_checks" | "thread_safety" | "path" => Some("()"),
                "baseline" => detail.unwrap().rsplit(" | ").next(),
                "output" => Some("package"),
                "md_out" => Some("\"out/docs-md/\""),
                "html" => Some("\"out/docs/\""),
                "artifact" | "crate" | "distribution" | "module" | "package" | "product" => {
                    Some("derived from the Kio package name")
                }
                _ => None,
            };
            assert_eq!(
                item["documentation"].as_str(),
                default
                    .map(|default| format!("Default: {default}"))
                    .as_deref(),
                "{source}: {item}"
            );
            assert_eq!(item["textEdit"]["newText"], label, "{source}: {item}");
        }
        lsp.send_notification(
            "textDocument/didClose",
            json!({"textDocument": {"uri": uri}}),
        );
    }
    let uri = path_to_file_uri(&dir.path().join("app.pkg.kio"));
    lsp.send_notification("textDocument/didOpen", json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 100, "text": "pkg app;\n"}}));
    wait_for_analysis_event(&lsp.analysis_events, &uri, 100);
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn configuration_field_hover_tracks_owner_overlay_and_parse_validity() {
    let dir = TempDir::new("configuration-field-hover");
    dir.write("app.kio", "mod app;\nfn naming() { () }\n");
    let disk = "pkg app; build { target kio-prime { out \"out\" } }";
    let uri = path_to_file_uri(&dir.write("app.pkg.kio", disk));
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let cases = [
        (
            "pkg app; build { target js { out \"out\"; baseline ((latest)) } }",
            "baseline",
            Some("latest | es2020"),
        ),
        (
            "pkg app; build { target js { out \"out\"; output source } }",
            "output",
            Some("package | source"),
        ),
        (
            "pkg app; build { target ts { out \"out\"; runtime_checks host_boundary } }",
            "runtime_checks",
            Some("() | host_boundary"),
        ),
        (
            "pkg app; build { target js { out \"out\"; naming { package ((\"demo\")) } } }",
            "package",
            Some("String"),
        ),
        (
            "pkg app; build { cache (()); docs { md \"docs\"; md_out \"out-md\"; html \"out-html\"; support \"assets\" } }",
            "cache",
            Some("() | String"),
        ),
        (
            "pkg app; build { docs { md \"docs\"; md_out \"out-md\"; html \"out-html\"; support \"assets\" } }",
            "md_out",
            Some("() | String"),
        ),
        (
            "pkg app; build { target kio-prime { out \"out\"; naming { package \"literal\" } } }",
            "package",
            None,
        ),
        (
            "pkg other; build { target js { out \"out\"; naming { package \"demo\" } } }",
            "package",
            None,
        ),
        (
            "pkg app; build { target js { out \"out\"; naming { package (",
            "package",
            None,
        ),
        (
            "pkg app; build { target js { out \"naming\" } }",
            "naming",
            None,
        ),
        (
            "pkg app; build { target js { out \"out\"; // naming\n } }",
            "naming",
            None,
        ),
    ];
    lsp.send_notification("textDocument/didOpen", json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 1, "text": cases[0].0}}));
    for (index, (source, key, expected)) in cases.iter().enumerate() {
        send_full_text_change(&mut lsp, &uri, index as i32 + 2, source);
        let offset = source.find(key).unwrap();
        let (line, character) = source_position(source, offset + 1);
        let hover = send_hover(&mut lsp, &uri, line, character);
        if let Some(expected) = expected {
            assert_eq!(
                hover["contents"]["value"],
                match *key {
                    "package" => format!(
                        "Configuration value: `{expected}`\n\nDefault: derived from the Kio package name"
                    ),
                    "baseline" => format!("Configuration value: `{expected}`\n\nDefault: `es2020`"),
                    "output" => format!("Configuration value: `{expected}`\n\nDefault: `package`"),
                    "md_out" =>
                        format!("Configuration value: `{expected}`\n\nDefault: `\"out/docs-md/\"`"),
                    _ => format!("Configuration value: `{expected}`\n\nDefault: `()`"),
                },
                "{source}: {hover}"
            );
            assert_eq!(
                hover_range(&hover),
                (0, offset as u64, 0, (offset + key.len()) as u64)
            );
        } else {
            assert!(hover.is_null(), "{source}: {hover}");
        }
    }
    send_full_text_change(&mut lsp, &uri, 20, disk);
    wait_for_analysis_event(&lsp.analysis_events, &uri, 20);
    lsp.send_notification(
        "textDocument/didClose",
        json!({"textDocument": {"uri": uri}}),
    );
    let offset = disk.find("out").unwrap();
    assert!(send_hover(&mut lsp, &uri, 0, offset as u64 + 1).is_null());
    lsp.send_notification(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 30, "text": disk}}),
    );
    assert_eq!(
        send_hover(&mut lsp, &uri, 0, offset as u64 + 1)["contents"]["value"],
        "Configuration value: `String`"
    );
    lsp.send_notification(
        "textDocument/didClose",
        json!({"textDocument": {"uri": uri}}),
    );
    for (kind, source, key) in [
        (
            "dep",
            "dep app; source { git \"https://example.invalid/dep\"; ref \"main\"; path ((())) }",
            "path",
        ),
        (
            "lock",
            "lock app; resolved { git \"https://example.invalid/dep\"; ref \"main\"; path (); commit \"abc\"; sig \"digest\" }",
            "path",
        ),
    ] {
        let uri = path_to_file_uri(&dir.path().join(format!("app.{kind}.kio")));
        lsp.send_notification("textDocument/didOpen", json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 1, "text": source}}));
        let offset = source.find(key).unwrap();
        assert_eq!(
            send_hover(&mut lsp, &uri, 0, offset as u64 + 1)["contents"]["value"],
            "Configuration value: `() | String`\n\nDefault: `()`"
        );
        lsp.send_notification(
            "textDocument/didClose",
            json!({"textDocument": {"uri": uri}}),
        );
    }
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn configuration_value_choices_insert_defaults_and_named_modes() {
    let dir = TempDir::new("configuration-value-choices");
    dir.write("app.pkg.kio", "pkg app;\n");
    dir.write("app.kio", "mod app;\n");
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let cases = vec![
        (".pkg", "pkg app; build { cache | }".to_owned(), vec!["()"], "() | String"),
        (".pkg", "pkg app; build { docs { md \"docs\"; md_out | } }".to_owned(), vec!["\"out/docs-md/\"", "()"], "() | String"),
        (".pkg", "pkg app; build { docs { md \"docs\"; html ((|)) } }".to_owned(), vec!["\"out/docs/\"", "()"], "() | String"),
        (".pkg", "pkg app; build { target rust { out \"out\"; thread_safety | } }".to_owned(), vec!["()", "send", "send_sync", "sync"], "() | send | sync | send_sync"),
        (".pkg", "pkg app; build { target rust { out \"out\"; thread_safety ((|)) } }".to_owned(), vec!["()", "send", "send_sync", "sync"], "() | send | sync | send_sync"),
        (".pkg", "pkg app; build { target python { out \"out\"; runtime_checks | } }".to_owned(), vec!["()", "host_boundary"], "() | host_boundary"),
        (".pkg", "pkg app; build { target js { out \"out\"; output ((|)) } }".to_owned(), vec!["package", "source"], "package | source"),
        (".pkg", "pkg app; build { target kio-prime { out \"out\"; output | } }".to_owned(), vec![], ""),
        (".pkg", "pkg app; build { target js { out \"out\"; baseline ((|)) } }".to_owned(), vec!["es2020", "latest"], "latest | es2020"),
        (".pkg", "pkg app; build { target ts { out \"out\"; baseline | } }".to_owned(), vec!["latest", "v5_0"], "latest | v5_0"),
        (".pkg", "pkg app; build { target rust { out \"out\"; baseline | } }".to_owned(), vec!["latest", "v1_100"], "latest | v1_100"),
        (".pkg", "pkg app; build { target kio-prime { out \"out\"; baseline | } }".to_owned(), vec![], ""),
        (".dep", "dep app; source { git \"https://example.invalid/dep\"; ref \"main\"; path | }".to_owned(), vec!["()"], "() | String"),
        (".lock", "lock app; resolved { git \"https://example.invalid/dep\"; ref \"main\"; commit \"abc\"; sig \"digest\"; path | }".to_owned(), vec!["()"], "() | String"),
        (".pkg", "pkg app; build { target js { out | } }".to_owned(), vec![], "String"),
        (".pkg", "pkg app; build { target js { naming { package ((|)) } } }".to_owned(), vec![], "String"),
        (".pkg", "pkg app; build { target rust { naming { crate | } } }".to_owned(), vec![], "String"),
        (".pkg", "pkg app; build { docs { md | } }".to_owned(), vec![], "String"),
        (".pkg", "pkg app; build { target rust { out \"out\"; thread_safety \"se|nd\" } }".to_owned(), vec![], ""),
        (".pkg", "pkg app; build { target rust { out \"out\"; thread_safety // se|nd\n } }".to_owned(), vec![], ""),
    ];
    for (index, (kind, marked, expected, description)) in cases.iter().enumerate() {
        let uri = path_to_file_uri(&dir.path().join(format!("app{kind}.kio")));
        let cursor = marked.find('|').unwrap();
        let source = marked.replacen('|', "", 1);
        lsp.send_notification("textDocument/didOpen", json!({"textDocument": {"uri": uri, "languageId": "kio", "version": index + 1, "text": source}}));
        let (line, character) = source_position(&source, cursor);
        let result = send_completion(&mut lsp, &uri, line, character);
        assert_eq!(completion_labels(&result), *expected, "{marked}: {result}");
        for item in result["items"].as_array().unwrap() {
            assert_eq!(item["detail"], *description, "{marked}: {item}");
            let label = item["label"].as_str().unwrap();
            assert_eq!(
                item["kind"],
                if label.starts_with('(') || label.starts_with('"') {
                    12
                } else {
                    20
                },
                "{item}"
            );
            let inserted = apply_lsp_text_edits(&source, &[item["textEdit"].clone()]);
            insertion_parses(kind, &inserted)
                .unwrap_or_else(|error| panic!("{marked}: {item}: {inserted}: {error}"));
        }
        lsp.send_notification(
            "textDocument/didClose",
            json!({"textDocument": {"uri": uri}}),
        );
    }
    // Replace the entire started mode, retaining the same closed choices.
    let marked = "pkg app; build { target rust { out \"out\"; thread_safety se|nd_sync } }";
    let cursor = marked.find('|').unwrap();
    let source = marked.replacen('|', "", 1);
    let uri = path_to_file_uri(&dir.path().join("app.pkg.kio"));
    lsp.send_notification(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 1, "text": source}}),
    );
    let result = send_completion(&mut lsp, &uri, 0, cursor as u64);
    for item in result["items"].as_array().unwrap() {
        let inserted = apply_lsp_text_edits(&source, &[item["textEdit"].clone()]);
        assert!(!inserted.contains("sync_sync"), "{item}: {inserted}");
        insertion_parses(".pkg", &inserted).expect("complete replacement remains a field value");
    }
    assert_eq!(
        completion_labels(&result),
        ["()", "send", "send_sync", "sync"]
    );
    send_full_text_change(&mut lsp, &uri, 100, &source);
    wait_for_analysis_event(&lsp.analysis_events, &uri, 100);
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn capture_completion_offers_bare_types_and_values_but_value_only_members() {
    let dir = TempDir::new("capture-role-completion");
    dir.write("app.pkg.kio", "pkg app;\n");
    dir.write(
        "other.kio",
        "mod other; pub type Foo = .; pub pure fn helper() { () }\n",
    );
    let initial = "mod app; import other as m;\n";
    let uri = path_to_file_uri(&dir.write("app.kio", initial));
    let head = "mod app; import other as m; type Foo = .; type _Foo = .; pure fn helper() { () } macro form: . -> . { ";
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    open_and_wait_for_analysis(&mut lsp, &uri, initial);
    lsp.send_notification(
        "textDocument/didClose",
        json!({"textDocument": {"uri": uri}}),
    );
    for (index, tail) in [
        "captures |; impl helper }",
        "captures (|); impl helper }",
        "captures ((|)); impl helper }",
        "captures (((Fo|o))); impl helper }",
        "captures (helper, |); impl helper }",
        "captures (helper, ((|))); impl helper }",
        "captures ((m.|)); impl helper }",
    ]
    .iter()
    .enumerate()
    {
        let marked = format!("{head}{tail}");
        let cursor = marked.find('|').unwrap();
        let source = marked.replacen('|', "", 1);
        lsp.send_notification("textDocument/didOpen", json!({"textDocument": {"uri": uri, "languageId": "kio", "version": index + 1, "text": source}}));
        let result = send_completion(&mut lsp, &uri, 0, cursor as u64);
        let expected = if tail.contains("m.") {
            vec!["helper"]
        } else {
            vec!["Foo", "_Foo", "helper", "m"]
        };
        assert_eq!(completion_labels(&result), expected, "{marked}: {result}");
        for item in result["items"].as_array().unwrap() {
            let inserted = apply_lsp_text_edits(&source, &[item["textEdit"].clone()]);
            insertion_parses("", &inserted).expect("capture candidate creates accepted syntax");
        }
        lsp.send_notification(
            "textDocument/didClose",
            json!({"textDocument": {"uri": uri}}),
        );
    }
    assert!(insertion_parses("", &format!("{head}captures m.Foo; impl helper }}")).is_err());
    assert_eq!(lsp.shutdown(), 0);
}

struct ClosedCase {
    kind: &'static str,
    prefix: String,
    choices: Vec<(String, String)>,
    incomplete: bool,
}

fn closed_cases() -> Vec<ClosedCase> {
    let mut cases = Vec::new();
    let mut add = |kind, prefix: &str, choices: &[(&str, &str)]| {
        cases.push(ClosedCase {
            kind,
            prefix: prefix.to_owned(),
            choices: choices
                .iter()
                .map(|(name, tail)| ((*name).to_owned(), (*tail).to_owned()))
                .collect(),
            incomplete: false,
        });
    };
    // Grammar sections: module declarations, host declarations, and surface items.
    let declarations = [
        ("macro", " make: . { impl run; };"),
        ("equiv", " same() { (); () }"),
        ("fn", " run() { () }"),
        ("host", " type A;"),
        ("import", " __intrinsics__;"),
        ("lit", " one = 1;"),
        ("op", " ~ _ { impl run; };"),
        ("op_macro", " ~ _ { impl run; };"),
        ("pub", " fn run() { () }"),
        ("pure", " fn run() { () }"),
        ("rec", "(loop) fn run() { () }"),
        ("type", " A = .;"),
        ("op_var", " [* *] { foldr step base; };"),
    ];
    add("", "", &[("mod", " app;")]);
    add("", "mod app; ", &declarations);
    add(
        "",
        "mod app; pub ",
        &declarations
            .iter()
            .copied()
            .filter(|(name, _)| !["pub", "equiv", "import"].contains(name))
            .collect::<Vec<_>>(),
    );
    add(
        "",
        "mod app; pure ",
        &[("fn", " run() { () }"), ("pub", " fn run() { () }")],
    );
    add("", "mod app; pub pure ", &[("fn", " run() { () }")]);
    add("", "mod app; pure pub ", &[("fn", " run() { () }")]);
    add(
        "",
        "mod app; host ",
        &[("fn", " run() -> .;"), ("pub", " type A;"), ("type", " A;")],
    );
    add(
        "",
        "mod app; host pub ",
        &[("fn", " run() -> .;"), ("type", " A;")],
    );
    add(
        "",
        "mod app; pub host ",
        &[("fn", " run() -> .;"), ("type", " A;")],
    );
    add(
        "",
        "mod app; type Prior = .; ",
        &declarations
            .iter()
            .copied()
            .filter(|(name, _)| *name != "import")
            .collect::<Vec<_>>(),
    );
    for visibility in ["", "pub "] {
        add(
            "",
            &format!("mod app; {visibility}rec "),
            &[("type", " { A: A { mk; get; }; };")],
        );
    }
    add(
        "",
        "mod app; rec { ",
        &[
            ("pub", " type A = B; type { B: A { mk; get; }; }; }"),
            ("type", " A = B; type { B: A { mk; get; }; }; }"),
        ],
    );
    add(
        "",
        "mod app; rec { pub ",
        &[("type", " A = B; type { B: A { mk; get; }; }; }")],
    );
    add(
        "",
        "mod app; rec(loop) { ",
        &[("fn", " run() { () } }"), ("pub", " fn run() { () } }")],
    );
    add(
        "",
        "mod app; rec(loop) { pub ",
        &[("fn", " run() { () } }")],
    );
    add("", "mod app; import dep/api ", &[("as", " api;")]);
    add("", "mod app; host type A ", &[("role", "(str);")]);
    add("", "mod app; host type A[T] ", &[]);
    add(
        "",
        "mod app; host type A role(",
        &[
            ("bool", ");"),
            ("f32", ");"),
            ("f64", ");"),
            ("i8", ");"),
            ("i16", ");"),
            ("i32", ");"),
            ("i64", ");"),
            ("i128", ");"),
            ("str", ");"),
            ("u8", ");"),
            ("u16", ");"),
            ("u32", ");"),
            ("u64", ");"),
            ("u128", ");"),
        ],
    );
    add(
        "",
        "mod app; type { A: . { ",
        &[
            ("mk", "; get; }; };"),
            ("get", "; mk; }; };"),
            ("pub", " mk; get; }; };"),
        ],
    );
    add(
        "",
        "mod app; type { A: . { pub ",
        &[("mk", "; get; }; };"), ("get", "; mk; }; };")],
    );
    add(
        "",
        "mod app; type { A: . { mk; ",
        &[("get", "; }; };"), ("pub", " get; }; };")],
    );
    add(
        "",
        "mod app; type { A: . { get; ",
        &[("mk", "; }; };"), ("pub", " mk; }; };")],
    );
    add("", "mod app; type { A: . { get; pub ", &[("mk", "; }; };")]);
    add("", "mod app; type { A: . { mk; get; ", &[]);
    add(
        "",
        "mod app; macro make: . -> . { ",
        &[
            ("captures", " (run); impl run; };"),
            ("impl", " run; };"),
            ("block", " product; impl run; };"),
        ],
    );
    add(
        "",
        "mod app; macro make: . -> . { captures (run); ",
        &[("impl", " run; };"), ("block", " product; impl run; };")],
    );
    add(
        "",
        "mod app; macro make: . { impl(",
        &[("fills", ") run; };")],
    );
    add(
        "",
        "mod app; macro make: . -> . { impl run; ",
        &[("captures", " (run); };"), ("block", " product; };")],
    );
    add(
        "",
        "mod app; macro make: [A] A -> . { block ",
        &[
            ("product", "; impl run; };"),
            ("thunk", "; impl run; };"),
            ("sequence", "; impl run; };"),
        ],
    );
    add("", "mod app; macro make: . -> . { block product ", &[]);
    add("", "mod app; op ~ _ { ", &[("impl", " run; };")]);
    add("", "mod app; op ~ _ { impl run; ", &[]);
    add(
        "",
        "mod app; op_var [* *] { ",
        &[
            ("foldl", " step base; };"),
            ("foldl1", " step seed; };"),
            ("foldr", " step base; };"),
            ("foldr1", " step seed; };"),
            ("finalize", " finish; foldr step base; };"),
        ],
    );
    add(
        "",
        "mod app; op_var [* *] { finalize finish; ",
        &[
            ("foldl", " step base; };"),
            ("foldl1", " step seed; };"),
            ("foldr", " step base; };"),
            ("foldr1", " step seed; };"),
        ],
    );
    for mode in ["foldl", "foldl1", "foldr", "foldr1"] {
        add(
            "",
            &format!("mod app; op_var [* *] {{ {mode} step base; "),
            &[("finalize", " finish; };")],
        );
        add(
            "",
            &format!("mod app; op_var [* *] {{ {mode} step base; finalize finish; "),
            &[],
        );
    }
    add(
        "",
        "mod app; macro choose : (. & .) -> . { block product; block product otherwise; impl implementation } fn run() { choose { () } ",
        &[("otherwise", " { () } }")],
    );
    add(
        "",
        "mod app; import dep/api {type Entry ",
        &[("as", " Local}")],
    );
    add("", "mod app; fn run() { recur(", &[]);
    add(
        "",
        "mod app; rec(loop) fn run(x: .) { recur(",
        &[("cont", ") run(x) }")],
    );
    add(
        "",
        "mod app; rec(loop) fn run[A](x: A) { recur(",
        &[("cont", ") run(x) }"), ("poly", ") run(x) }")],
    );
    add(
        "",
        "mod app; rec(loop) fn run[A](x: A) { recur(cont, ",
        &[("poly", ") run(x) }")],
    );
    add(
        "",
        "mod app; rec(loop) fn run[A](x: A) { recur(poly, ",
        &[("cont", ") run(x) }")],
    );
    add(
        "",
        "mod app; rec(loop) fn run[A](x: A) { recur(poly, cont, ",
        &[],
    );
    add(
        "",
        "mod app; rec(loop) fn run[A](x: A) { .(y: A) { recur(",
        &[("escape", ") run(x) } }"), ("poly", ") run(x) } }")],
    );

    // Package and backend key contracts. Values are ordinary valid field values;
    // each target cohort has its own independently spelled expected vocabulary.
    add(".pkg", "", &[("pkg", " app;")]);
    add(
        ".pkg",
        "pkg app; ",
        &[("bridge", " { app; }"), ("build", " { cache (); }")],
    );
    add(".pkg", "pkg app; build {} ", &[("bridge", " { app; }")]);
    add(
        ".pkg",
        "pkg app; bridge { app; } ",
        &[("build", " { cache (); }")],
    );
    add(
        ".pkg",
        "pkg app; build { ",
        &[
            ("cache", " (); }"),
            ("docs", " { md \"docs\"; } }"),
            ("target", " rust {} }"),
        ],
    );
    add(
        ".pkg",
        "pkg app; build { cache (); ",
        &[("docs", " { md \"docs\"; } }"), ("target", " rust {} }")],
    );
    add(
        ".pkg",
        "pkg app; build { docs { md \"docs\"; }; ",
        &[("cache", " (); }"), ("target", " rust {} }")],
    );
    add(
        ".pkg",
        "pkg app; build { target rust {}; ",
        &[
            ("cache", " (); }"),
            ("docs", " { md \"docs\"; } }"),
            ("target", " js {} }"),
        ],
    );
    add(
        ".pkg",
        "pkg app; build { target ",
        &[
            ("go", " {} }"),
            ("haskell", " {} }"),
            ("java", " {} }"),
            ("js", " {} }"),
            ("kio-prime", " {} }"),
            ("python", " {} }"),
            ("rust", " {} }"),
            ("swift", " {} }"),
            ("ts", " {} }"),
        ],
    );
    for target in [
        "go",
        "haskell",
        "java",
        "js",
        "kio-prime",
        "python",
        "rust",
        "swift",
        "ts",
    ] {
        let mut keys = vec![("out", " \"out\"; } }")];
        if target != "kio-prime" {
            keys.push(("naming", " {} } }"));
            keys.push(("baseline", " () } }"));
            keys.push(("output", " source } }"));
            if matches!(target, "js" | "ts" | "python") {
                keys.push(("runtime_checks", " host_boundary } }"));
            }
        }
        if target == "rust" {
            keys.push(("thread_safety", " send; } }"));
        }
        add(
            ".pkg",
            &format!("pkg app; build {{ target {target} {{ "),
            &keys,
        );
        keys.retain(|(name, _)| *name != "out");
        add(
            ".pkg",
            &format!("pkg app; build {{ target {target} {{ out \"out\"; "),
            &keys,
        );
    }
    add(
        ".pkg",
        "pkg app; build { target rust { naming { ",
        &[
            ("crate", " \"native\" } } }"),
            ("package", " \"cargo-package\" } } }"),
        ],
    );
    add(
        ".pkg",
        "pkg app; build { docs { ",
        &[
            ("md", " \"docs\"; } }"),
            ("support", " \"assets\"; md \"docs\"; } }"),
            ("md_out", " \"out\"; md \"docs\"; } }"),
            ("html", " \"html\"; md \"docs\"; } }"),
        ],
    );
    add(
        ".pkg",
        "pkg app; build { docs { md \"docs\"; ",
        &[
            ("support", " \"assets\"; } }"),
            ("md_out", " \"out\"; } }"),
            ("html", " \"html\"; } }"),
        ],
    );
    add(
        ".pkg",
        "pkg app; build { docs { md \"docs\"; md_out \"out\"; html \"html\"; support \"assets\"; ",
        &[("support", " \"images\"; } }")],
    );

    // Dependency source alternatives and once-only lock fields.
    add(
        ".dep",
        "",
        &[("dep", " app; source { path \"dep.pkg.kio\"; }")],
    );
    add(
        ".dep",
        "dep app; ",
        &[
            ("source", " { path \"dep.pkg.kio\"; }"),
            (
                "rehost",
                " dep/api to local/api; source { path \"dep.pkg.kio\"; }",
            ),
            (
                "retype",
                " dep/api.A to local/api.A; source { path \"dep.pkg.kio\"; }",
            ),
        ],
    );
    add(
        ".dep",
        "dep app; source { ",
        &[
            ("path", " \"dep.pkg.kio\"; }"),
            ("git", " \"https://example.invalid/dep\"; ref \"main\"; }"),
            ("ref", " \"main\"; git \"https://example.invalid/dep\"; }"),
        ],
    );
    add(
        ".dep",
        "dep app; source { path \"dep.pkg.kio\"; ",
        &[
            ("git", " \"https://example.invalid/dep\"; ref \"main\"; }"),
            ("ref", " \"main\"; git \"https://example.invalid/dep\"; }"),
        ],
    );
    add(
        ".dep",
        "dep app; source { git \"https://example.invalid/dep\"; ",
        &[
            ("path", " \"dep.pkg.kio\"; ref \"main\"; }"),
            ("ref", " \"main\"; }"),
        ],
    );
    add(
        ".dep",
        "dep app; source { ref \"main\"; ",
        &[
            ("git", " \"https://example.invalid/dep\"; }"),
            (
                "path",
                " \"dep.pkg.kio\"; git \"https://example.invalid/dep\"; }",
            ),
        ],
    );
    add(
        ".dep",
        "dep app; source { git \"https://example.invalid/dep\"; ref \"main\"; ",
        &[("path", " \"dep.pkg.kio\"; }")],
    );
    add(
        ".dep",
        "dep app; source { git \"https://example.invalid/dep\"; path \"dep.pkg.kio\"; ",
        &[("ref", " \"main\"; }")],
    );
    add(
        ".dep",
        "dep app; source { ref \"main\"; path \"dep.pkg.kio\"; ",
        &[("git", " \"https://example.invalid/dep\"; }")],
    );
    add(
        ".dep",
        "dep app; source { git \"https://example.invalid/dep\"; ref \"main\"; path \"dep.pkg.kio\"; ",
        &[],
    );
    add(
        ".dep",
        "dep app; source { path \"dep.pkg.kio\"; } ",
        &[
            ("rehost", " dep/api to local/api;"),
            ("retype", " dep/api.A to local/api.A;"),
        ],
    );
    add(
        ".dep",
        "dep app; source { path \"dep.pkg.kio\"; } rehost dep/api ",
        &[("to", " local/api;")],
    );
    add(
        ".dep",
        "dep app; source { path \"dep.pkg.kio\"; } retype dep/api.A ",
        &[("to", " local/api.A;")],
    );
    let lock_tail =
        " { git \"https://example.invalid/dep\"; ref \"main\"; commit \"abc\"; sig \"digest\"; }";
    add(
        ".lock",
        "",
        &[("lock", &format!(" app; resolved{lock_tail}"))],
    );
    add(".lock", "lock app; ", &[("resolved", lock_tail)]);
    let lock_keys = ["git", "ref", "commit", "sig", "path"];
    for mask in 0..(1 << lock_keys.len()) {
        let mut prefix = "lock app; resolved { ".to_owned();
        for (index, key) in lock_keys.iter().enumerate() {
            if mask & (1 << index) != 0 {
                prefix.push_str(&format!("{key} \"value\"; "));
            }
        }
        let remaining_required: Vec<_> = lock_keys[..4]
            .iter()
            .enumerate()
            .filter_map(|(index, key)| (mask & (1 << index) == 0).then_some(*key))
            .collect();
        let mut tails: Vec<_> = remaining_required
            .iter()
            .map(|selected| {
                let mut tail = " \"value\"; ".to_owned();
                for key in &remaining_required {
                    if key != selected {
                        tail.push_str(&format!("{key} \"value\"; "));
                    }
                }
                tail.push('}');
                (*selected, tail)
            })
            .collect();
        if mask & (1 << 4) == 0 {
            let mut tail = " \"dep.pkg.kio\"; ".to_owned();
            for key in &remaining_required {
                tail.push_str(&format!("{key} \"value\"; "));
            }
            tail.push('}');
            tails.push(("path", tail));
        }
        add(
            ".lock",
            &prefix,
            &tails
                .iter()
                .map(|(key, tail)| (*key, tail.as_str()))
                .collect::<Vec<_>>(),
        );
    }

    // Signature changelog occupancy and its restricted declaration grammar.
    add(".sig", "", &[("sig", " app v(1);")]);
    add(".sig", "sig app ", &[("v", "(1);")]);
    add(
        ".sig",
        "sig app v(1); ",
        &[(
            "v",
            "(1) { nonbreaking { add { mod api { pub fn run() -> .; } } } }",
        )],
    );
    add(
        ".sig",
        "sig app v(1); v(1) { ",
        &[
            (
                "with",
                " { mod api { pub type A = .; } }; nonbreaking { add { api.A; } } }",
            ),
            ("breaking", " { add { mod api { pub fn run() -> .; } } } }"),
            (
                "nonbreaking",
                " { add { mod api { pub fn run() -> .; } } } }",
            ),
        ],
    );
    add(
        ".sig",
        "sig app v(1); v(1) { with { ",
        &[(
            "mod",
            " api { pub type A = .; } }; nonbreaking { add { api.A; } } }",
        )],
    );
    add(
        ".sig",
        "sig app v(1); v(1) { with { mod api { rec { ",
        &[
            (
                "pub",
                " type A = B; type { B: A { mk; get; }; }; } } }; nonbreaking { add { api.A; } } }",
            ),
            (
                "type",
                " A = B; type { B: A { mk; get; }; }; } } }; nonbreaking { add { api.A; } } }",
            ),
        ],
    );
    add(
        ".sig",
        "sig app v(1); v(1) { with { mod api { pub type A = .; } }; ",
        &[
            ("breaking", " { add { api.A; } } }"),
            ("nonbreaking", " { add { api.A; } } }"),
        ],
    );
    add(
        ".sig",
        "sig app v(1); v(1) { breaking { add { mod api { pub type A = .; } } }; ",
        &[
            ("with", " { mod api { pub type A = .; } } }"),
            ("nonbreaking", " { add { mod api { pub type B = .; } } } }"),
        ],
    );
    add(
        ".sig",
        "sig app v(1); v(1) { nonbreaking { add { mod api { pub type A = .; } } }; ",
        &[
            ("with", " { mod api { pub type A = .; } } }"),
            ("breaking", " { add { mod api { pub type B = .; } } } }"),
        ],
    );
    add(
        ".sig",
        "sig app v(1); v(1) { breaking { ",
        &[
            ("add", " { mod api { pub fn run() -> .; } } } }"),
            ("modify", " { mod api { pub fn run() -> .; } } } }"),
            ("remove", " { api.run; } } }"),
        ],
    );
    add(
        ".sig",
        "sig app v(1); v(1) { breaking { add { mod api { pub type A = .; } }; ",
        &[
            ("modify", " { mod api { pub type B = .; } } } }"),
            ("remove", " { api.run; } } }"),
        ],
    );
    add(
        ".sig",
        "sig app v(1); v(1) { breaking { modify { mod api { pub type A = .; } }; ",
        &[
            ("add", " { mod api { pub type B = .; } } } }"),
            ("remove", " { api.run; } } }"),
        ],
    );
    add(
        ".sig",
        "sig app v(1); v(1) { breaking { remove { api.run; }; ",
        &[
            ("add", " { mod api { pub type A = .; } } } }"),
            ("modify", " { mod api { pub type B = .; } } } }"),
        ],
    );
    add(
        ".sig",
        "sig app v(1); v(1) { breaking { add { ",
        &[("mod", " api { pub fn run() -> .; } } } }")],
    );
    add(
        ".sig",
        "sig app v(1); v(1) { breaking { modify { ",
        &[("mod", " api { pub fn run() -> .; } } } }")],
    );
    add(".sig", "sig app v(1); v(1) { breaking { remove { ", &[]);
    add(
        ".sig",
        "sig app v(1); v(1) { breaking { add { mod api { ",
        &[
            ("host", " type A; } } } }"),
            ("import", " __intrinsics__; pub fn run() -> .; } } } }"),
            ("pub", " fn run() -> .; } } } }"),
            ("pure", " pub fn run() -> .; } } } }"),
            ("type", " A = .; } } } }"),
        ],
    );
    // A signature operation's module path comes from the open FQN catalog. Its
    // `module` keyword and replacement range remain exact; only these heads
    // advertise an incomplete result.
    for prefix in [
        "sig app v(1); v(1) { breaking { add { ",
        "sig app v(1); v(1) { breaking { modify { ",
        "sig app v(1); v(1) { breaking { remove { ",
    ] {
        cases
            .iter_mut()
            .find(|case| case.kind == ".sig" && case.prefix == prefix)
            .expect("signature operation completion case")
            .incomplete = true;
    }
    cases
}

fn insertion_parses(kind: &str, source: &str) -> Result<(), String> {
    use kio_lang::pass::parser;
    let result = match kind {
        "" => parser::parse(source).map(|_| ()),
        ".pkg" => parser::parse_package_file(source, Some("app")).map(|_| ()),
        ".dep" => parser::parse_dependency_file(source, Some("app")).map(|_| ()),
        ".lock" => parser::parse_lock_file(source, Some("app")).map(|_| ()),
        ".sig" => parser::parse_signature_file(source, Some("app")).map(|_| ()),
        _ => unreachable!("test file kind"),
    };
    result.map_err(|error| format!("{error:?}"))
}

#[test]
fn lsp_protocol_closed_choices_insert_and_retract_across_real_edits() {
    let dir = TempDir::new("completion-closed-edits");
    dir.write("outer.pkg.kio", "pkg outer;\n");
    let mut uris = std::collections::BTreeMap::new();
    for kind in ["", ".pkg", ".dep", ".lock", ".sig"] {
        let uri = path_to_file_uri(&dir.write(&format!("workspace/app{kind}.kio"), ""));
        uris.insert(kind, uri);
    }
    let workspace = dir.path().join("workspace");
    let (mut lsp, stderr_rx) =
        LspProcess::spawn_with_env_and_captured_stderr(&[("KIO_DEBUG_TIMING", "lsp")]);
    lsp.initialize(&path_to_file_uri(&workspace));
    for kind in ["", ".pkg", ".dep", ".lock", ".sig"] {
        let uri = &uris[kind];
        lsp.send_notification(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 1, "text": ""}}),
        );
    }
    let cases = closed_cases();
    let mut failures = Vec::new();
    // Reversing the same states restores choices retracted by earlier edits.
    for (index, case) in cases.iter().chain(cases.iter().rev()).enumerate() {
        let uri = &uris[case.kind];
        lsp.send_notification("textDocument/didChange", json!({"textDocument": {"uri": uri, "version": index + 2}, "contentChanges": [{"text": case.prefix}]}));
        let (line, character) = source_position(&case.prefix, case.prefix.len());
        let result = send_completion(&mut lsp, uri, line, character);
        let mut actual = completion_labels(&result);
        actual.sort_unstable();
        let mut expected: Vec<_> = case.choices.iter().map(|(name, _)| name.as_str()).collect();
        expected.sort_unstable();
        if actual != expected || result["isIncomplete"] != case.incomplete {
            failures.push(format!(
                "{} {:?}: expected {expected:?}, actual {actual:?}, incomplete {}",
                case.kind, case.prefix, result["isIncomplete"]
            ));
        }
        if index >= cases.len() {
            continue;
        }
        for (label, tail) in &case.choices {
            let witness = format!("{}{label}{tail}", case.prefix);
            if let Err(error) = insertion_parses(case.kind, &witness) {
                failures.push(format!("expected grammar witness {witness:?}: {error}"));
            }
            let item = result["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["label"] == *label);
            let Some(item) = item else {
                continue;
            };
            let edit = &item["textEdit"];
            if !case.prefix.contains("recur(") {
                assert_eq!(edit["newText"], *label);
                assert_eq!(edit["range"]["start"]["line"], 0);
                assert_eq!(edit["range"]["end"]["line"], 0);
                let start = edit["range"]["start"]["character"].as_u64().unwrap() as usize;
                let end = edit["range"]["end"]["character"].as_u64().unwrap() as usize;
                let eof = case.prefix.encode_utf16().count();
                assert_eq!(
                    (start, end),
                    (eof, eof),
                    "{} {:?}: {label}",
                    case.kind,
                    case.prefix
                );
            }
            let mut inserted = apply_lsp_text_edits(&case.prefix, std::slice::from_ref(edit));
            inserted.push_str(tail);
            if let Err(error) = insertion_parses(case.kind, &inserted) {
                failures.push(format!("insertion {inserted:?}: {error}"));
            }
        }
    }
    assert_eq!(lsp.shutdown(), 0);
    super::completion_context::assert_scheduled_root(stderr_rx, &workspace);
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn lsp_recursive_annotations_replace_canonically_on_current_overlays() {
    let dir = TempDir::new("completion-recursive-annotations");
    dir.write_pkg_root_package();
    dir.write(
        "pkg.kio",
        "mod pkg; host fn drive[S][R](step: ((S -> R) & S) -> (S | R), state: S) -> R; host fn retain(callback: . -> .) -> .;\n",
    );
    let path = dir.write("pkg/main.kio", "");
    let uri = path_to_file_uri(&path);
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    lsp.send_notification(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 1, "text": ""}}),
    );
    let cases = [
        (
            "|",
            vec!["escape", "poly"],
            Some(("escape", "escape")),
            "(x)",
        ),
        (
            "cont, |",
            vec!["escape", "poly"],
            Some(("escape", "escape")),
            "(x)",
        ),
        (
            "poly, cont, es|capex",
            vec!["escape"],
            Some(("escape", "poly, escape")),
            "[A & A]((x, x))",
        ),
        (
            "escape, |",
            vec!["poly"],
            Some(("poly", "poly, escape")),
            "[A & A]((x, x))",
        ),
        (
            "cont, // 😀 keep\n es|cape",
            vec!["escape", "poly"],
            Some(("escape", " // 😀 keep\n escape")),
            "(x)",
        ),
        (
            "cont,\n |",
            vec!["escape", "poly"],
            Some(("escape", "\n escape")),
            "(x)",
        ),
        (
            "|,\n escape",
            vec!["poly"],
            Some(("poly", "poly, escape\n ")),
            "[A & A]((x, x))",
        ),
        (
            "|, escape",
            vec!["poly"],
            Some(("poly", "poly, escape")),
            "[A & A]((x, x))",
        ),
        ("poly, escape, |", vec![], None, "[A & A]((x, x))"),
        ("es|capex, unknown", vec![], None, "(x)"),
        ("es|capex, // keep\n unknown", vec![], None, "(x)"),
    ];
    let mut version = 1;
    for (annotations, expected, selected, args) in cases.iter().chain(cases.iter().rev()) {
        let marked = format!(
            "mod pkg/main; import pkg as host; rec(host.drive) {{ fn again[A](x: A) -> . {{ recur again(x) }}; pub fn capture[A](x: A) -> . {{ host.retain(.() -> . {{ recur({annotations}) again{args} }}) }} }}"
        );
        let cursor = marked.find('|').unwrap();
        let source = marked.replacen('|', "", 1);
        version += 1;
        send_full_text_change(&mut lsp, &uri, version, &source);
        let (line, character) = source_position(&source, cursor);
        let response = send_completion(&mut lsp, &uri, line, character);
        let mut actual = completion_labels(&response);
        actual.sort_unstable();
        assert_eq!(&actual, expected, "{source}: {response}");
        if let Some((label, canonical)) = selected {
            let item = response["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["label"] == *label)
                .unwrap();
            assert_eq!(
                item["textEdit"]["range"]["start"]["line"],
                item["textEdit"]["range"]["end"]["line"]
            );
            let mut edits = vec![item["textEdit"].clone()];
            if let Some(additional) = item["additionalTextEdits"].as_array() {
                edits.extend(additional.iter().cloned());
            }
            let applied = apply_lsp_text_edits(&source, &edits);
            assert_eq!(
                applied,
                marked.replace(annotations, canonical),
                "{response}"
            );
            // Clean analysis publishes only when retracting an earlier diagnostic.
            let sentinel = format!("{applied}\nfn broken() -> Missing {{ () }}");
            version += 1;
            send_full_text_change(&mut lsp, &uri, version, &sentinel);
            let rejected = wait_for_publish_version(&mut lsp, &uri, i64::from(version));
            assert!(!rejected["diagnostics"].as_array().unwrap().is_empty());
            version += 1;
            send_full_text_change(&mut lsp, &uri, version, &applied);
            let diagnostics = wait_for_publish_version(&mut lsp, &uri, i64::from(version));
            assert_eq!(
                diagnostics["diagnostics"],
                json!([]),
                "{applied}: {diagnostics}"
            );
        }
    }
    lsp.send_notification(
        "textDocument/didClose",
        json!({"textDocument": {"uri": uri}}),
    );
    let source = "mod pkg/main; fn ordinary() { recur(";
    lsp.send_notification("textDocument/didOpen", json!({"textDocument": {"uri": uri, "languageId": "kio", "version": version + 1, "text": source}}));
    wait_for_publish_version(&mut lsp, &uri, i64::from(version + 1));
    let response = send_completion(&mut lsp, &uri, 0, source.len() as u64);
    assert!(completion_labels(&response).is_empty(), "{response}");
    assert_eq!(lsp.shutdown(), 0);
}
