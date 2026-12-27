use super::*;

#[test]
fn completion_uses_the_selected_operator_handler_at_each_operand() {
    let dir = TempDir::new("completion-operator-operands");
    dir.write_pkg_root_package();
    let provider = |delayed: &str| {
        format!(
            "mod pkg/ops; pub host type A; pub host type B;
         pub host fn pick(left: B, right: . -> {delayed}) -> A;
         pub op _ @@ ._ {{ impl pick }}
         pub fn seed(value: B) -> B {{ value }}
         pub fn step(_element: A, acc: B) -> B {{ acc }}
         pub op_var [* *] {{ foldr1 step seed }}"
        )
    };
    let provider_a = provider("A");
    let owner = dir.write("src/pkg/ops.kio", &provider_a);
    let owner_uri = path_to_file_uri(&owner);
    let header="mod pkg/main; import pkg/ops {type A; type B; op _ @@ ._ as _ %% ._; op_var [* *] as [# #]}
        fn keep[T](_left: B, right: . -> T) -> T { right() }
        op _ ++ ._ { impl keep }
        fn end[T](value: T) -> T {value}
        fn next[T](_left:T, right:T) -> T {right}
        op_var [% %] { foldr1 next end }
        fn run(candidate_a:A,candidate_b:B) -> A { ";
    let initial = format!("{header}candidate_a }}");
    let file = dir.write("src/pkg/main.kio", &initial);
    let uri = path_to_file_uri(&file);
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    open_and_wait_for_analysis(&mut lsp, &owner_uri, &provider_a);
    open_and_wait_for_analysis(&mut lsp, &uri, &initial);
    let mut version = 1;
    let cases: &[(&str, &[&str])] = &[
        ("candidate_b %% candidate_?wrong", &["candidate_a"]),
        (
            "let _ = [# candidate_?wrong, candidate_b #]; candidate_a",
            &["candidate_a"],
        ),
        (
            "let _ = [# candidate_a, candidate_?wrong #]; candidate_a",
            &["candidate_b"],
        ),
        (
            "let _ = [# candidate_a, ? #]; candidate_a",
            &["candidate_b"],
        ),
        ("candidate_b ++ candidate_?wrong", &["candidate_a"]),
        (
            "let _ = candidate_b ++ candidate_?wrong; candidate_a",
            &["candidate_a", "candidate_b"],
        ),
        (
            "let _ = [% candidate_?wrong, candidate_b %]; candidate_a",
            &["candidate_b"],
        ),
        (
            "let _ = [% candidate_?wrong %]; candidate_a",
            &["candidate_a", "candidate_b"],
        ),
    ];
    for (marked, expected) in cases {
        let text = format!("{header}{marked} }}");
        let offset = text.find('?').unwrap();
        let source = text.replace('?', "");
        version += 1;
        send_full_text_change(&mut lsp, &uri, version, &source);
        let (line, column) = source_position(&source, offset);
        let result = send_completion(&mut lsp, &uri, line, column);
        let actual: Vec<_> = completion_labels(&result)
            .into_iter()
            .filter(|s| s.starts_with("candidate_"))
            .collect();
        assert_eq!(&actual, expected, "{marked}: {result}");
        let wanted = expected[0];
        let item = result["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["label"] == wanted)
            .unwrap();
        let applied = apply_lsp_text_edits(&source, std::slice::from_ref(&item["textEdit"]));
        assert_eq!(
            applied,
            if marked.contains("wrong") {
                source.replace("candidate_wrong", wanted)
            } else {
                text.replace('?', wanted)
            }
        );
        version += 1;
        send_full_text_change(&mut lsp, &uri, version, &applied);
        let diagnostics = wait_for_publish_version(&mut lsp, &uri, i64::from(version));
        assert!(
            !diagnostics["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["severity"] == 1),
            "{marked}: {diagnostics}"
        );
    }

    let tested = format!("{header}candidate_b %% candidate_a }}");
    version += 1;
    send_full_text_change(&mut lsp, &uri, version, &tested);
    let (line, column) = source_position(&tested, tested.rfind("candidate_a").unwrap());
    for (provider_version, ty, wanted) in [(2, "B", "candidate_b"), (3, "A", "candidate_a")] {
        send_full_text_change(&mut lsp, &owner_uri, provider_version, &provider(ty));
        let result = send_completion(&mut lsp, &uri, line, column);
        let actual: Vec<_> = completion_labels(&result)
            .into_iter()
            .filter(|s| s.starts_with("candidate_"))
            .collect();
        assert_eq!(actual, [wanted], "{ty}: {result}");

        // Reopen the same two buffers without any of the previous versions.
        // The provider on disk still says A throughout both requests.
        let mut fresh = LspProcess::spawn();
        fresh.initialize(&path_to_file_uri(dir.path()));
        open_and_wait_for_analysis(&mut fresh, &owner_uri, &provider(ty));
        open_and_wait_for_analysis(&mut fresh, &uri, &tested);
        let baseline = send_completion(&mut fresh, &uri, line, column);
        let sorted = |response: &Value| {
            let mut labels: Vec<_> = completion_labels(response)
                .into_iter()
                .map(str::to_owned)
                .collect();
            labels.sort();
            labels
        };
        assert_eq!(sorted(&result), sorted(&baseline), "provider returns {ty}");
        assert_eq!(fresh.shutdown(), 0);
    }
    assert_eq!(lsp.shutdown(), 0);
}
