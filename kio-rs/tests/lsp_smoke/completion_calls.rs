use super::*;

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
    let path = dir.write("pkg/main.kio", &source(sources[0].0, sources[0].1));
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
