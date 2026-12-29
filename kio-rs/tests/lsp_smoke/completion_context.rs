use super::*;

fn open_change_and_complete(kind: &str, marked: &str) -> Value {
    let cursor = marked.find('|').expect("completion marker");
    let source = marked.replacen('|', "", 1);
    let dir = TempDir::new("completion-context-protocol");
    dir.write("outer.pkg.kio", "pkg outer;\n");
    let path = if kind.is_empty() {
        dir.write("workspace/src/app.kio", &source)
    } else {
        dir.write(&format!("workspace/app{kind}.kio"), &source)
    };
    if kind != ".pkg" {
        dir.write("workspace/app.pkg.kio", "pkg app;\n");
    }
    let root = dir.path().join("workspace");
    let workspace = root.as_path();
    let uri = path_to_file_uri(&path);
    let (line, character) = source_position(&source, cursor);
    let (mut lsp, stderr_rx) =
        LspProcess::spawn_with_env_and_captured_stderr(&[("KIO_DEBUG_TIMING", "lsp")]);
    lsp.initialize(&path_to_file_uri(workspace));
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );
    lsp.send_notification(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": uri, "version": 2 },
            "contentChanges": [{ "text": source }],
        }),
    );
    let result = send_completion(&mut lsp, &uri, line, character);
    assert_eq!(lsp.shutdown(), 0);
    assert_scheduled_root(stderr_rx, workspace);
    result
}

pub(super) fn assert_scheduled_root(stderr_rx: Receiver<String>, workspace: &Path) {
    let stderr = stderr_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("LSP stderr after shutdown");
    let expected = fs::canonicalize(workspace).expect("canonical workspace");
    let schedules: Vec<_> = stderr
        .lines()
        .filter(|line| line.starts_with("lsp-timing: schedule "))
        .collect();
    assert!(!schedules.is_empty(), "missing analysis schedule: {stderr}");
    for line in schedules {
        let package = line
            .split_once(" package=")
            .and_then(|(_, rest)| rest.rsplit_once(" overlays="))
            .map(|(package, _)| Path::new(package))
            .expect("scheduled package root");
        assert_eq!(package, expected, "analysis escaped workspace: {line}");
    }
}

fn exact_labels(result: &Value) -> Vec<&str> {
    assert_eq!(
        result.get("isIncomplete").and_then(Value::as_bool),
        Some(false)
    );
    let mut labels = completion_labels(result);
    labels.sort_unstable();
    labels
}

#[test]
fn lsp_grouped_reference_prefixes_keep_callable_completion() {
    for tail in [
        "op _ + _ { impl ((hel|",
        "macro inspect : . { impl(hel|",
        "macro inspect : . { impl(fills) ((hel|",
        "macro inspect : . { impl ((|",
        "macro inspect : . { captures ((hel|",
        "op_var [] { foldl ((hel|",
        "op_var [] { foldl ((helper)) ((hel|",
        "op_var [] { foldl helper helper; finalize ((hel|",
        "rec((hel|",
        "fn run(x: .) { x.>((hel|",
    ] {
        let source = format!("mod app; pure fn helper() {{ () }}\n{tail}");
        let completion = open_change_and_complete("", &source);
        assert!(
            completion_labels(&completion).contains(&"helper"),
            "{tail}: {completion}"
        );
    }
    let completion = open_change_and_complete(
        "",
        "mod app; pure fn fills() { () }\nmacro inspect : . { impl(fi|",
    );
    assert!(
        completion_labels(&completion).contains(&"fills"),
        "{completion}"
    );
}

#[test]
fn lsp_type_only_completion_keeps_binder_positions_and_scopes_distinct() {
    for (tail, expected) in [
        ("fn fresh[|", vec![]),
        ("fn fresh[A|", vec![]),
        ("fn fresh[A] -> |", vec!["A", "Existing"]),
        ("fn fresh() { let lambda = .[|", vec![]),
        ("fn fresh() { let lambda = .[B|", vec![]),
        ("fn fresh() { let lambda = .[B] -> |", vec!["B", "Existing"]),
        (
            "fn fresh() { let lambda = .[B] { .(value: |",
            vec!["B", "Existing"],
        ),
    ] {
        let source = format!("mod app;\npub type Existing = .;\n{tail}");
        let completion = open_change_and_complete("", &source);
        assert_eq!(exact_labels(&completion), expected, "{tail}: {completion}");
    }
}

#[test]
fn lsp_protocol_neutral_block_completion_tracks_lexical_scope() {
    let mut failures = Vec::new();
    for (body, expected, forbidden) in [
        (
            "sequence(bind) { let local <- parent; |",
            vec!["local", "parent", "recur"],
            vec!["run"],
        ),
        (
            "sequence(bind) { parent; |",
            vec!["parent", "recur"],
            vec!["run"],
        ),
        (
            "sequence(bind) { let local <- parent; recur(|",
            vec!["escape", "poly"],
            vec![],
        ),
        ("sequence(bind) { parent; recur |", vec!["run"], vec![]),
        (
            "sequence(bind) { let local = parent; |",
            vec!["local", "parent", "recur"],
            vec!["run"],
        ),
        (
            "sequence(bind) { let local <- |parent; local }",
            vec!["parent", "recur"],
            vec!["local", "run"],
        ),
        (
            "let prior = sequence(bind) { let local <- parent; local }; |",
            vec!["prior", "parent", "recur"],
            vec!["local", "run"],
        ),
        ("scope { parent; |", vec!["parent", "recur"], vec!["run"]),
        (
            "sequence(bind) { .() { |",
            vec!["parent", "recur"],
            vec!["run"],
        ),
        (
            "sequence(bind) { .{ |",
            vec!["parent", "recur"],
            vec!["run"],
        ),
    ] {
        let marked = format!("mod app; rec(loop) fn run[A](parent: .) {{ {body}");
        let result = open_change_and_complete("", &marked);
        let labels = completion_labels(&result);
        if expected.iter().any(|word| !labels.contains(word))
            || forbidden.iter().any(|word| labels.contains(word))
        {
            failures.push(format!("{marked}: {labels:?}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn lsp_protocol_completion_closed_contexts_are_exact_after_open_and_change() {
    for (kind, source, expected) in [
        ("", "|", vec!["mod"]),
        (".pkg", "|", vec!["pkg"]),
        (".dep", "|", vec!["dep"]),
        (".lock", "|", vec!["lock"]),
        (".sig", "|", vec!["sig"]),
        (
            ".pkg",
            "pkg app; build { cache (); |",
            vec!["docs", "target"],
        ),
        (
            ".pkg",
            "pkg app; build { target rust {} |",
            vec!["cache", "docs", "target"],
        ),
        (".dep", "dep app; source { |", vec!["git", "path", "ref"]),
        (
            ".lock",
            "lock app; resolved { |",
            vec!["commit", "git", "path", "ref", "sig"],
        ),
        (
            ".dep",
            "dep app; source { path \"nested/app.pkg.kio\"; |",
            vec!["git", "ref"],
        ),
        (
            ".dep",
            "dep app; source { ref \"main\"; path \"nested/app.pkg.kio\"; |",
            vec!["git"],
        ),
        (
            ".dep",
            "dep app; source { git \"repo\"; ref \"main\"; |",
            vec!["path"],
        ),
        (
            ".dep",
            "dep app; source { git \"repo\"; path \"nested/app.pkg.kio\"; ref \"main\"; |",
            vec![],
        ),
        (
            ".lock",
            "lock app; resolved { path \"nested/app.pkg.kio\"; |",
            vec!["commit", "git", "ref", "sig"],
        ),
        (
            ".lock",
            "lock app; resolved { git \"repo\"; ref \"main\"; commit \"c\"; sig \"s\"; |",
            vec!["path"],
        ),
        (
            ".sig",
            "sig app v(1); v(1) { |",
            vec!["breaking", "nonbreaking", "with"],
        ),
        ("", "mod app; type { A: . { mk; |", vec!["get", "pub"]),
    ] {
        assert_eq!(
            exact_labels(&open_change_and_complete(kind, source)),
            expected,
            "{source}"
        );
    }
}

#[test]
fn lsp_protocol_completion_accounts_for_later_entries_in_the_same_list() {
    for (kind, source, expected) in [
        (".pkg", "pkg app; |build {} bridge { app; }", vec!["build"]),
        (
            ".pkg",
            "pkg app; build { cache (); |; target rust { out \"a\" } }",
            vec!["docs", "target"],
        ),
        (
            ".pkg",
            "pkg app; build { target rust { naming { ; |; package \"x\" } } }",
            vec!["crate"],
        ),
        (
            ".pkg",
            "pkg app; build { |target rust { out \"out\" }; cache (); docs { md_src \"docs\" } }",
            vec!["target"],
        ),
        (
            ".pkg",
            "pkg app; build { docs { md_src \"docs\"; |support \"assets\"; md_out \"out\" } }",
            vec!["html_out", "support"],
        ),
        (
            ".pkg",
            "pkg app; build { docs { md_src \"docs\"; |; md_out \"out\" } }",
            vec!["html_out", "support"],
        ),
        (
            ".pkg",
            "pkg app; build { docs { |; md_src \"docs\"; md_out \"out\" } }",
            vec!["html_out", "support"],
        ),
        (
            ".pkg",
            "pkg app; build { docs { md_src \"docs\"; h|t \"x\"; md_out \"out\" } }",
            vec!["html_out", "support"],
        ),
        (
            ".pkg",
            "pkg app; build { docs { |md_src \"docs\"; support \"md_out\"; html_out \"out\" } }",
            vec!["md_out", "md_src", "support"],
        ),
        (
            ".pkg",
            "pkg app; build { target rust { |output source; out \"out\"; naming {} }; target go { out \"go\"; baseline v1_25 } }",
            vec!["baseline", "output", "thread_safety"],
        ),
        (
            ".pkg",
            "pkg app; build { target rust { naming { |crate \"mine\"; package \"other\" }; out \"out\" } }",
            vec!["crate"],
        ),
        (
            ".dep",
            "dep app; |  source { git \"repo\"; ref \"main\" }",
            vec!["rehost", "retype"],
        ),
        (
            ".lock",
            "lock app; resolved { |git \"repo\"; ref \"main\"; commit \"abc\"; sig \"digest\" }",
            vec!["git", "path"],
        ),
        (
            ".sig",
            "sig app v(1); v(1) { |with { mod api { pub type A = .; } }; nonbreaking { add { api.A; } } }",
            vec!["breaking", "with"],
        ),
        (
            ".sig",
            "sig app v(1); v(1) { breaking { |add { mod api { pub type A = .; } }; remove { api.B; } } }",
            vec!["add", "modify"],
        ),
        (
            "",
            "mod app; type { A: . { p|ub mk; get; }; };",
            vec!["pub"],
        ),
        (
            "",
            "mod app; type { A: . { p|ub(app) mk; get; }; };",
            vec!["pub"],
        ),
        ("", "mod app; type { A: . { |  mk; get; }; };", vec!["pub"]),
        ("", "mod app; type { A: . { pub |mk; get; }; };", vec!["mk"]),
        (
            "",
            "mod app; type { A: . { |get; pub(app) mk; }; };",
            vec!["get", "pub"],
        ),
        (
            "",
            "mod app; macro make: . -> . { |block product; block product otherwise; captures (run); impl run; };",
            vec!["block"],
        ),
        ("", "mod app; op _ + _ { |  impl pair }", vec![]),
        ("", "mod app; op_macro ! _ { |  impl negate }", vec![]),
        ("", "mod app; op _ + _ { i|mpl pair }", vec!["impl"]),
        ("", "mod app; op_macro ! _ { i|mpl negate }", vec!["impl"]),
        (
            "",
            "mod app; op_var [* *] { |finalize finish; foldr step base; };",
            vec!["finalize"],
        ),
        (
            "",
            "mod app; op_var [* *] { |foldr step base; finalize finish; };",
            vec!["foldl", "foldl1", "foldr", "foldr1"],
        ),
    ] {
        assert_eq!(
            exact_labels(&open_change_and_complete(kind, source)),
            expected,
            "{source}"
        );
    }
}

#[test]
fn lsp_protocol_git_manifest_completion_retracts_after_real_edits() {
    for (kind, header, required) in [
        ("dep", "dep app; source", "git \"repo\"; ref \"main\";"),
        (
            "lock",
            "lock app; resolved",
            "git \"repo\"; ref \"main\"; commit \"c\"; sig \"s\";",
        ),
    ] {
        let dir = TempDir::new("git-manifest-completion-edits");
        dir.write("app.pkg.kio", "pkg app;\n");
        let initial = format!("{header} {{ {required} ");
        let path = dir.write(&format!("app.{kind}.kio"), &initial);
        let uri = path_to_file_uri(&path);
        let mut lsp = LspProcess::spawn();
        lsp.initialize(&path_to_file_uri(dir.path()));
        lsp.send_notification(
            "textDocument/didOpen",
            json!({"textDocument": {
                "uri": uri, "languageId": "kio", "version": 1, "text": format!("{initial} "),
            }}),
        );
        let path_field = "path \"nested/app.pkg.kio\"; ";
        for (index, (before, after, expected)) in [
            ("", "", vec!["path"]),
            (path_field, "", vec![]),
            ("", "", vec!["path"]),
            ("", path_field, vec![]),
            ("", "", vec!["path"]),
        ]
        .into_iter()
        .enumerate()
        {
            let prefix = format!("{initial}{before}");
            let source = format!("{prefix} {after}");
            if index > 0 {
                lsp.send_notification(
                    "textDocument/didChange",
                    json!({
                        "textDocument": {"uri": uri, "version": index + 1},
                        "contentChanges": [{"text": source}],
                    }),
                );
            }
            let (line, character) = source_position(&source, prefix.len());
            assert_eq!(
                exact_labels(&send_completion(&mut lsp, &uri, line, character)),
                expected,
                "{kind} edit {index}: {source}"
            );
        }
        assert_eq!(lsp.shutdown(), 0);
    }
    for (kind, source) in [
        (".dep", "dep app; source { path \"nested/|app.pkg.kio\"; }"),
        (".dep", "dep app; source { // pa|th\n }"),
        (
            ".lock",
            "lock app; resolved { path \"nested/|app.pkg.kio\"; }",
        ),
        (".lock", "lock app; resolved { // pa|th\n }"),
    ] {
        assert!(
            exact_labels(&open_change_and_complete(kind, source)).is_empty(),
            "{source}"
        );
    }
}

#[test]
fn lsp_protocol_completion_suppresses_non_name_contexts_after_open_and_change() {
    for source in [
        "mod app; fn earlier() { () } fn run() { \"lit|eral\" }",
        "mod app; fn earlier() { () } fn run() { 12|3 }",
        "mod app; fn earlier() { () } fn run() { .t| }",
        "mod app; fn earlier() { () } fn run() { // ear|lier\n () }",
        "mod app; fn earlier() { () } fn run(new|name: .) { () }",
        "mod app; fn earlier() { () } fn run() { let new|name = (); () }",
    ] {
        assert!(
            exact_labels(&open_change_and_complete("", source)).is_empty(),
            "{source}"
        );
    }
}

#[test]
fn lsp_protocol_completion_preserves_scope_and_recursive_identity_after_open_and_change() {
    for (source, included, excluded) in [
        (
            "mod app; fn earlier() { () } fn run(value: .) { let local = value; |",
            vec!["value", "local"],
            vec!["earlier", "run"],
        ),
        (
            "mod app; fn earlier() { () } fn run(value: .) { let local = value; let _ = |",
            vec!["earlier", "value", "local"],
            vec!["run"],
        ),
        (
            "mod app; type Earlier = .; fn run[A](value: A) -> A|",
            vec!["Earlier", "A"],
            vec!["run", "value"],
        ),
        (
            "mod app; fn run() { .(local: .) { | } }",
            vec!["local"],
            vec!["run"],
        ),
        (
            "mod app; rec(loop) fn run(value: .) -> . { recur ru|n(value) }",
            vec!["run"],
            vec!["value"],
        ),
    ] {
        let result = open_change_and_complete("", source);
        let labels = exact_labels(&result);
        for label in included {
            assert!(labels.contains(&label), "{source}: {labels:?}");
        }
        for label in excluded {
            assert!(!labels.contains(&label), "{source}: {labels:?}");
        }
    }
}

#[test]
fn lsp_protocol_named_target_completion_uses_the_header_backend() {
    for (source, expected) in [
        (
            "pkg app; build { target rust {} target (|",
            vec![
                "go",
                "haskell",
                "java",
                "js",
                "kio-prime",
                "python",
                "rust",
                "swift",
                "ts",
            ],
        ),
        (
            "pkg app; build { target (rust, \"web\") { | } }",
            vec!["baseline", "naming", "out", "output", "thread_safety"],
        ),
        (
            "pkg app; build { target (js, \"rust\") { | } }",
            vec!["baseline", "naming", "out", "output", "runtime_checks"],
        ),
        (
            "pkg app; build { target js { baseline latest; | } }",
            vec!["naming", "out", "output", "runtime_checks"],
        ),
        (
            "pkg app; build { target (rust, \"web\") { naming { | } } }",
            vec!["crate", "package"],
        ),
        (
            "pkg app; build { target js { naming { | } } }",
            vec!["package"],
        ),
        (
            "pkg app; build { target js { naming { package \"test\"; | } } }",
            vec![],
        ),
        (
            "pkg app; build { target rust { naming { crate \"native\"; | } } }",
            vec!["package"],
        ),
        (
            "pkg app; build { target rust { naming {}; | } }",
            vec!["baseline", "out", "output", "thread_safety"],
        ),
        (
            "pkg app; build { target rust { |; naming {} } }",
            vec!["baseline", "out", "output", "thread_safety"],
        ),
        (
            "pkg app; build { target rust { naming { |; crate \"native\" } } }",
            vec!["package"],
        ),
        ("pkg app; build { target kio-prime { | } }", vec!["out"]),
        (
            "pkg app; build { target kio-prime { naming { | } } }",
            vec![],
        ),
        ("pkg app; build { target (js, |", vec![]),
        ("pkg app; build { target (js, \"we|b\") {} }", vec![]),
    ] {
        let result = open_change_and_complete(".pkg", source);
        assert_eq!(exact_labels(&result), expected, "{source}");
    }
}

#[test]
fn lsp_protocol_completion_edit_replaces_the_whole_atom_after_open_and_change() {
    let source = "pkg app; build { ca|che (); }";
    let cursor = source.find('|').expect("completion marker");
    let source = source.replacen('|', "", 1);
    let result = open_change_and_complete(".pkg", "pkg app; build { ca|che (); }");
    let item = result["items"]
        .as_array()
        .expect("completion items")
        .iter()
        .find(|item| item["label"] == "cache")
        .expect("cache completion");
    let edit = &item["textEdit"];
    let range = &edit["range"];
    let start_line = range["start"]["line"].as_u64().expect("start line");
    let start_character = range["start"]["character"]
        .as_u64()
        .expect("start character");
    let end_line = range["end"]["line"].as_u64().expect("end line");
    let end_character = range["end"]["character"].as_u64().expect("end character");
    let start = source.find("cache").unwrap();
    assert_eq!((start_line, start_character), (0, start as u64));
    assert_eq!(
        (end_line, end_character),
        (0, (start + "cache".len()) as u64)
    );
    assert_eq!(&source[start..start + "cache".len()], "cache");
    assert_eq!(edit["newText"].as_str(), Some("cache"));
    assert_eq!(cursor, start + 2);
}
