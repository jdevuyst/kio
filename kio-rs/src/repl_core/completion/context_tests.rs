use super::*;

#[test]
fn ufcs_checks_the_written_stage_in_prompt_scope() {
    let names = NameSet {
        current_module_src: Some(
            concat!(
                "mod app; host type A; host type B; pub type Alias = A; ",
                "host fn get_a() -> A; host fn get_b() -> B; ",
                "host fn take_a(x: Alias) -> B; host fn take_b(x: B) -> A; ",
                "host fn first(x: A, y: B) -> A; host fn last(x: B, y: A) -> A; ",
                "fn same[T](x: T, y: T) -> T { x }"
            )
            .to_owned(),
        ),
        ..Default::default()
    };
    let cases: &[(&str, &[&str], &[&str])] = &[
        ("get_a().>|", &["take_a", "first"], &["take_b", "last"]),
        (
            ":normalize get_a().>>|",
            &["take_a", "last"],
            &["take_b", "first"],
        ),
        ("get_a().>fi|zz(get_b())", &["first"], &[]),
        ("get_a().>fi|zz(get_a())", &[], &["first"]),
        ("get_a().>sa|zz(get_a())", &["same"], &[]),
        ("get_a().>sa|zz(get_b())", &[], &["same"]),
        ("get_a().>take_a.>|", &["take_b"], &["take_a"]),
        (".(get_a: . -> B) { get_a().>|", &["take_b"], &["take_a"]),
        (".(take_a: B -> B) { get_a().>|", &["first"], &["take_a"]),
        ("mystery.>|", &["first", "last", "take_a", "take_b"], &[]),
    ];
    for (marked, accepted, rejected) in cases {
        let cursor = marked.find('|').unwrap();
        let input = marked.replace('|', "");
        let result = complete(&names, &AstScopeProvider::new(&names), &input, cursor);
        for &name in *accepted {
            assert!(
                result.candidates.iter().any(|c| c.label == name),
                "{marked} missing {name}: {result:?}"
            );
        }
        for &name in *rejected {
            assert!(
                !result.candidates.iter().any(|c| c.label == name),
                "{marked} offered {name}: {result:?}"
            );
        }
    }
}

#[test]
fn ufcs_does_not_identify_fragment_declarations_by_saved_offsets() {
    let prefix = "mod app; host type A; host type B; host fn get_a() -> A; host fn get_b() -> B; ";
    let saved = "fn take(x: B) { () } fn get() -> B { get_b() }";
    let edited = "fn take(x: A) { () } fn get() -> A { get_a() }";
    let names = NameSet {
        current_module_src: Some(format!("{prefix}{saved} fn only_a(x: A) {{ () }}")),
        ..Default::default()
    };
    // The prompt can contain several items while editing, even though Enter
    // accepts a single declaration. Both fragment spans match saved ones.
    let fragment = format!("{}{edited} ", " ".repeat(prefix.len()));
    let later = format!("}} {edited}");
    for (input, label) in [
        ("fn inspect(x: A) { x.>ta", "take"),
        ("fn inspect() { get().>on", "only_a"),
    ] {
        for (before, after, expected) in [
            ("", "", false),
            (fragment.as_str(), "", true),
            ("", later.as_str(), false),
        ] {
            let text = format!("{before}{input}{after}");
            let pos = before.len() + input.len();
            let result = complete(&names, &AstScopeProvider::new(&names), &text, pos);
            assert_eq!(
                result.candidates.iter().any(|c| c.label == label),
                expected,
                "{text} {label}: {result:?}"
            );
        }
    }
}

#[test]
fn ufcs_does_not_read_saved_imports_through_fragment_aliases() {
    let prefix = "mod app; ";
    let names = NameSet {
        current_module_src: Some(format!(
            "{prefix}import old as q; fn only_unit(x: .) {{ x }}"
        )),
        expression_provider_sources: std::collections::BTreeMap::from([(
            "old".into(),
            Arc::from("mod old; pub fn get() -> . & . { ((), ()) }"),
        )]),
        ..Default::default()
    };
    let fragment = format!("{}import alt as q; ", " ".repeat(prefix.len()));
    for (before, saved) in [("", true), (fragment.as_str(), false), ("", true)] {
        for (call, label, expected) in [("q.get().>on", "only_unit", !saved), ("q.", "get", saved)]
        {
            let input = format!("{before}fn inspect() {{ {call}");
            let result = complete(&names, &AstScopeProvider::new(&names), &input, input.len());
            assert_eq!(
                result.candidates.iter().any(|c| c.label == label),
                expected,
                "{input} {label}: {result:?}"
            );
        }
        #[cfg(feature = "repl")]
        {
            let input = format!("{before}fn inspect() {{ q.get(()) }}");
            let pos = input.find("q.get").unwrap() + "q.get".len();
            let scope = AstScopeProvider::new(&names).prompt_scope(&input, pos);
            assert_eq!(
                scope.iter().any(|item| item.label == "get"),
                saved,
                "{input}"
            );
        }
    }
}

#[test]
fn ufcs_uses_prompt_values_without_their_initializer_functions() {
    use crate::repl_core::{Prompt, commands::parse_command, highlight::Palette};
    let root = std::path::PathBuf::from("/kio-repl-tests/ufcs-values");
    let files = std::collections::BTreeMap::from([
        (
            root.join("demo.pkg.kio"),
            "pkg demo; bridge { demo/**; }".to_owned(),
        ),
        (root.join("src/demo/main.kio"), "mod demo/main;".to_owned()),
    ]);
    let mut session = Session::new_in_memory(root, files);
    session
        .refresh()
        .unwrap_or_else(|e| panic!("{}", e.primary_error().error.diag().1));
    let mut prompt = Prompt::default();
    let offers = |names: &NameSet, input: &str, label: &str, expected: bool| {
        let response = complete(names, &AstScopeProvider::new(names), input, input.len());
        assert_eq!(
            response.candidates.iter().any(|c| c.label == label),
            expected,
            "{input} {label}: {response:?}"
        );
    };
    offers(&NameSet::default(), ".(x: .) { ().>", "x", false);
    for (lines, qualified) in [
        (
            &[
                "fn consume(x: .) { x }",
                "let single = ();",
                "let both = ((), ());",
                "let unary = .(x: .) { x };",
            ][..],
            false,
        ),
        (
            &[
                ":enter demo/main",
                "import __scratch__ as s;",
                "let single = ((), ());",
            ][..],
            true,
        ),
    ] {
        for &input in lines {
            let response =
                parse_command(input)
                    .unwrap()
                    .run(&mut session, &mut prompt, Palette::plain());
            assert!(
                !response.output.contains("error"),
                "{input}: {}",
                response.output
            );
        }
        let names = NameSet::from_session(prompt.scope(&session));
        let qualifier = if qualified { "s." } else { "" };
        for (receiver, accepts) in [("single", true), ("both", false)] {
            let input = format!("{qualifier}{receiver}.>{qualifier}");
            offers(&names, &input, "consume", accepts);
            offers(&names, &input, "unary", accepts);
            offers(&names, &input, "single", false);
        }
        if qualified {
            offers(&names, "single.>s.", "consume", false);
        }
    }
}

#[test]
fn ufcs_keeps_unavailable_imports_and_uses_the_current_provider() {
    let mut names = NameSet {
        current_module_src: Some(
            "mod app; import lib as ext; import lib {fn consume as selected}".to_owned(),
        ),
        ..Default::default()
    };
    for (annotation, eligible) in [(None, true), (Some(". -> ."), false), (Some("."), true)] {
        if let Some(annotation) = annotation {
            names.expression_provider_sources.insert(
                "lib".to_owned(),
                Arc::from(format!(
                    "mod lib; pub fn consume(x: {annotation}) -> . {{ () }}"
                )),
            );
        }
        let input = "().>sel";
        let result = complete(&names, &AstScopeProvider::new(&names), input, input.len());
        assert_eq!(
            result.candidates.iter().any(|c| c.label == "selected"),
            eligible,
            "{annotation:?}: {result:?}"
        );
        if annotation.is_some() {
            let input = "().>ext.con";
            let result = complete(&names, &AstScopeProvider::new(&names), input, input.len());
            assert_eq!(
                result.candidates.iter().any(|c| c.label == "consume"),
                eligible,
                "{annotation:?}: {result:?}"
            );
        }
    }
}

#[test]
fn block_ufcs_labels_complete_before_the_receiver_suffix() {
    let source = "mod provider; pub macro choose : (. & . & .) -> . { block product; block product otherwise; impl implementation }";
    let mut names = NameSet {
        current_module_src: Some("mod app; import provider {macro choose}".to_owned()),
        expression_provider_sources: std::collections::BTreeMap::from([(
            "provider".to_owned(),
            Arc::from(source),
        )]),
        ..Default::default()
    };
    for input in [
        "().>choose { () } oth { () }",
        "().>>choose { () } oth { () }",
        "choose { () } oth { () }.<<()",
        "choose { () } oth { () }.<()",
    ] {
        let cursor = input.find(" oth ").unwrap() + 4;
        let result = complete(&names, &AstScopeProvider::new(&names), input, cursor);
        assert_eq!(
            result
                .candidates
                .iter()
                .map(|candidate| candidate.label.as_str())
                .collect::<Vec<_>>(),
            vec!["otherwise"],
            "{input}: {result:?}"
        );
    }
    names.expression_provider_sources.insert(
        "provider".to_owned(),
        Arc::from(source.replace("otherwise;", "alternate;")),
    );
    let input = "choose { () } alt { () }.<()";
    let cursor = input.find(" alt ").unwrap() + 4;
    let result = complete(&names, &AstScopeProvider::new(&names), input, cursor);
    assert_eq!(
        result
            .candidates
            .iter()
            .map(|candidate| candidate.label.as_str())
            .collect::<Vec<_>>(),
        vec!["alternate"],
        "{result:?}"
    );
}

#[test]
fn neutral_block_labels_use_only_the_current_selected_header() {
    let source = "mod provider; pub macro choose : (. & .) -> . { block product; block product otherwise; impl implementation }";
    let mut names = NameSet {
        current_module_src: Some("mod app; import provider {macro choose}".to_owned()),
        expression_provider_sources: std::collections::BTreeMap::from([(
            "provider".to_owned(),
            Arc::from(source),
        )]),
        ..Default::default()
    };
    for (input, expected) in [
        ("choose { () } oth", vec!["otherwise"]),
        ("choose { () } otherwise { () } ", vec![]),
        ("unknown { () } oth", vec![]),
    ] {
        let completion = complete(&names, &AstScopeProvider::new(&names), input, input.len());
        assert_eq!(
            completion
                .candidates
                .iter()
                .map(|candidate| candidate.label.as_str())
                .collect::<Vec<_>>(),
            expected,
            "{input}: {completion:?}"
        );
    }
    names.expression_provider_sources.insert(
        "provider".to_owned(),
        Arc::from(source.replace("product otherwise;", "product alternate;")),
    );
    let input = "choose { () } ";
    let completion = complete(&names, &AstScopeProvider::new(&names), input, input.len());
    assert_eq!(
        completion
            .candidates
            .iter()
            .map(|candidate| candidate.label.as_str())
            .collect::<Vec<_>>(),
        vec!["alternate"]
    );
    names.expression_provider_sources.clear();
    assert!(
        complete(&names, &AstScopeProvider::new(&names), input, input.len())
            .candidates
            .is_empty()
    );
}

fn names() -> NameSet {
    NameSet {
        current_module_src: Some(
            "mod app; type Item = .; fn identity[A](x: A) -> A { x }".to_owned(),
        ),
        ..Default::default()
    }
}

#[test]
fn declaration_body_finds_its_parameter_before_the_closing_brace() {
    let names = names();
    let provider = AstScopeProvider::new(&names);
    for input in [
        "fn helper(local_name: .) { loc",
        "pub pure fn helper(local_name: .) { identity(loc",
    ] {
        let result = complete(&names, &provider, input, input.len());
        assert!(
            result.candidates.iter().any(|c| c.label == "local_name"),
            "{input}: {result:?}"
        );
        assert_eq!(input.get(result.replace), Some("loc"));
    }
}

#[test]
fn parser_context_repl_suppresses_literals_and_binders() {
    let names = names();
    let provider = AstScopeProvider::new(&names);
    for input in ["\"id", ".t", "123", ".(id", ".(x: .) { let id", "// id"] {
        let result = complete(&names, &provider, input, input.len());
        assert!(
            result.candidates.is_empty(),
            "{input}: {:?}",
            result.candidates
        );
    }
}

#[test]
fn parser_context_repl_incomplete_expression_carriers_keep_real_bindings() {
    let names = NameSet {
        current_module_src: Some("mod app; fn identity(x: .) -> . { x } fn add(x: ., y: .) { x } op _ + __ { impl add; };".to_owned()),
        ..Default::default()
    };
    let provider = AstScopeProvider::new(&names);
    for input in ["1 + id", "identity(id", "(1, ", "f(a, b", ".(y: .) { y.>id"] {
        let candidates = provider.in_scope(input, input.len());
        assert!(
            candidates
                .iter()
                .any(|candidate| candidate.label == "identity"),
            "{input}: {candidates:?}; context {:?}",
            crate::pass::parser::probe_tooling(input, None, Some(input.len() as u32), None)
                .facts
                .cursor
        );
    }
    assert!(provider.in_scope("}}}", 3).is_empty());
}

#[test]
fn parser_context_repl_routes_namespaces_and_preserves_case() {
    let names = names();
    let provider = AstScopeProvider::new(&names);
    for (input, included, excluded) in [
        (".(x: I", "Item", "identity"),
        ("identity[I", "Item", "identity"),
        ("identity(i", "identity", "Item"),
        (".(local: .) { lo", "local", "Item"),
    ] {
        let result = complete(&names, &provider, input, input.len());
        let labels: Vec<_> = result
            .candidates
            .iter()
            .map(|candidate| candidate.label.as_str())
            .collect();
        assert!(
            labels.contains(&included),
            "{input}: {labels:?}; context {:?}",
            crate::pass::parser::probe_tooling(input, None, Some(input.len() as u32), None)
                .facts
                .cursor
        );
        assert!(!labels.contains(&excluded), "{input}: {labels:?}");
    }
}

#[test]
fn parser_context_repl_namespace_follows_the_typed_name_head() {
    let names = names();
    let input = "identity[IT";
    let result = complete(&names, &AstScopeProvider::new(&names), input, input.len());
    let labels: Vec<_> = result
        .candidates
        .iter()
        .map(|candidate| candidate.label.as_str())
        .collect();
    assert!(labels.contains(&"Item"), "{labels:?}");
    assert!(!labels.contains(&"identity"), "{labels:?}");
    assert!(language_match("_", "_Item").is_some());
    assert!(language_match("_", "_identity").is_some());
}

#[test]
fn parser_context_repl_underscore_prefix_retains_the_complete_atom() {
    let names = NameSet {
        current_module_src: Some("mod app; type Item = .; type _Item = .; fn identity[A](x: A) -> A { x } fn _identity(x: .) -> . { x }".to_owned()),
        ..Default::default()
    };
    let provider = AstScopeProvider::new(&names);
    let mut failures = Vec::new();
    for (input, included, excluded, start) in [
        (".(x: _", vec!["_Item"], vec!["_identity"], 5),
        ("identity(_", vec!["_identity"], vec!["_Item"], 9),
        ("identity[_", vec!["_Item"], vec!["_identity"], 9),
    ] {
        let result = complete(&names, &provider, input, input.len());
        let labels: Vec<_> = result
            .candidates
            .iter()
            .map(|candidate| candidate.label.as_str())
            .collect();
        if included.iter().any(|name| !labels.contains(name))
            || excluded.iter().any(|name| labels.contains(name))
            || result.replace != (start..input.len())
        {
            failures.push(format!(
                "{input}: {labels:?}; replace={:?}; context={:?}",
                result.replace,
                crate::pass::parser::probe_tooling(input, None, Some(input.len() as u32), None)
                    .facts
                    .cursor
            ));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn parser_context_repl_argument_uses_the_written_delimiter() {
    let root = std::path::PathBuf::from("/kio-repl-tests/completion-call-types");
    let files = std::collections::BTreeMap::from([
        (
            root.join("app.pkg.kio"),
            "pkg app; bridge { app/**; }".to_owned(),
        ),
        (
            root.join("src/app/main.kio"),
            "mod app/main; import app/provider {fn remote} import app/provider as api; type Item = .; type { Box: . { mk; get; }; }; type Alias = Box; fn identity(x: .) -> . { x } fn choose[A](x: A) -> A { x } fn staged(value: .)[A](x: A) -> A { x }".to_owned(),
        ),
        (
            root.join("src/app/provider.kio"),
            "mod app/provider; pub fn remote(x: .) -> . { x } pub type { Box: . { pub mk; get; }; }; pub type Alias = Box; pub type { Poly[A]: A { pub mk; get; }; }; type { Secret: . { pub mk; get; }; };".to_owned(),
        ),
        (
            root.join("src/app/poly.kio"),
            "mod app/poly; type Item = .; fn identity[A](x: A) -> A { x }".to_owned(),
        ),
    ]);
    let mut session = Session::new_in_memory(root, files);
    let loaded = crate::repl_core::commands::Command::Enter("app/main".to_owned()).run(
        &mut session,
        &mut crate::repl_core::Prompt::default(),
        crate::repl_core::highlight::Palette::plain(),
    );
    assert!(
        loaded.output.contains("entered app/main"),
        "{}",
        loaded.output
    );
    let names = NameSet::from_session(&session);
    let provider = AstScopeProvider::new(&names);
    let mut failures = Vec::new();
    for (input, type_allowed) in [
        ("identity(I", false),
        ("choose(I", false),
        ("choose[I", true),
        ("choose[Item](I", false),
        ("remote(I", false),
        ("api.remote(I", false),
        ("api.Box.mk(I", false),
        ("api.Alias.mk(I", false),
        ("api.Poly.mk(I", false),
        ("api.Secret.mk(I", false),
        ("api.Box.get(I", false),
        (".(api: .) { api.Box.mk(I", false),
        ("Box.mk(I", false),
        ("Alias.mk(I", false),
        ("staged(I", false),
        ("staged((), I", false),
        ("missing(I", false),
        (".(identity: . -> .) { identity(I", false),
        (".[Box](x: Box) { Box.mk(I", false),
    ] {
        let result = complete(&names, &provider, input, input.len());
        let labels: Vec<_> = result
            .candidates
            .iter()
            .map(|item| item.label.as_str())
            .collect();
        if labels.contains(&"Item") != type_allowed {
            failures.push(format!("{input}: {labels:?}"));
        }
    }
    for command in [":t", ":type", ":pure"] {
        for (prefix, expected) in [
            ("choose[api.Bo", vec!["Box"]),
            ("missing[api.Bo", vec!["Box"]),
            ("choose[api.Box](api.Box.", vec!["mk"]),
            ("choose[api.Box.]", Vec::new()),
        ] {
            let input = format!("{command} {prefix}");
            let cursor = input.strip_suffix(']').map_or(input.len(), str::len);
            let result = complete(&names, &provider, &input, cursor);
            let actual: Vec<_> = result
                .candidates
                .iter()
                .map(|candidate| candidate.label.as_str())
                .collect();
            assert_eq!(actual, expected, "{input}");
        }
        let input = format!("{command} chse");
        let result = complete(&names, &provider, &input, input.len());
        assert!(
            result
                .candidates
                .iter()
                .any(|entry| entry.label == "choose"),
            "ordinary fuzzy name discovery moved at {input}"
        );
    }
    for argument in [
        "",
        "choice",
        "app/provider.",
        "app/",
        "app/provider.remote",
        "(+",
    ] {
        assert_eq!(
            argument_completion(
                &format!(":type {argument}"),
                ":type ".len() + argument.len()
            )
            .0,
            CompletionShape::NameOrFqn,
            "{argument}"
        );
    }
    let mut stale = names.clone();
    stale.current_module_src.as_mut().unwrap().push(' ');
    let input = "identity(I";
    assert!(
        !complete(&stale, &AstScopeProvider::new(&stale), input, input.len())
            .candidates
            .iter()
            .any(|item| item.label == "Item")
    );
    let loaded = crate::repl_core::commands::Command::Enter("app/poly".to_owned()).run(
        &mut session,
        &mut crate::repl_core::Prompt::default(),
        crate::repl_core::highlight::Palette::plain(),
    );
    assert!(
        loaded.output.contains("entered app/poly"),
        "{}",
        loaded.output
    );
    let refreshed = NameSet::from_session(&session);
    assert!(
        !complete(
            &refreshed,
            &AstScopeProvider::new(&refreshed),
            input,
            input.len()
        )
        .candidates
        .iter()
        .any(|item| item.label == "Item")
    );
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn parser_context_repl_replaces_whole_atom_without_inventing_bindings() {
    let names = names();
    let provider = AstScopeProvider::new(&names);
    let result = complete(&names, &provider, "identity", 2);
    assert_eq!(result.replace, 0..8);
    assert!(
        result
            .candidates
            .iter()
            .any(|candidate| candidate.label == "identity")
    );
    let empty = NameSet::default();
    let result = complete(&empty, &AstScopeProvider::new(&empty), "i", 1);
    assert!(result.candidates.is_empty(), "{:?}", result.candidates);
}

#[test]
fn parser_context_repl_routes_expression_operators() {
    let names = NameSet {
        current_module_src: Some("mod app; fn identity(x: .) { x } op _ + __ { impl identity; }; op ~ _ { impl identity; }; op_var [* *] { foldl identity identity; };".to_owned()),
        ..Default::default()
    };
    let provider = AstScopeProvider::new(&names);
    for (input, expected, excluded) in [
        (":normalize ", "~", "+"),
        (":normalize ", "[*", "+"),
        ("x +", "+", "identity"),
        ("~ ", "identity", "+"),
    ] {
        let result = complete(&names, &provider, input, input.len());
        let labels: Vec<_> = result
            .candidates
            .iter()
            .map(|candidate| candidate.label.as_str())
            .collect();
        assert!(labels.contains(&expected), "{input:?}: {labels:?}");
        assert!(!labels.contains(&excluded), "{input:?}: {labels:?}");
    }
}

#[test]
fn parser_context_repl_nominal_and_identity_alias_members() {
    let names = NameSet {
        current_module_src: Some("mod app; type { Box[A]: A { mk; get; }; }; type Alias[A] = Box[A]; type Partial = Box;".to_owned()),
        ..Default::default()
    };
    let provider = AstScopeProvider::new(&names);
    for input in ["Box.", "Alias."] {
        let result = complete(&names, &provider, input, input.len());
        let mut labels: Vec<_> = result
            .candidates
            .iter()
            .map(|candidate| candidate.label.as_str())
            .collect();
        labels.sort_unstable();
        assert_eq!(labels, ["get", "mk"], "{input:?}");
    }
    assert!(
        complete(&names, &provider, "Partial.", 8)
            .candidates
            .is_empty()
    );
}

#[test]
fn parser_context_repl_replaces_started_symbol_word_once() {
    let names = NameSet {
        current_module_src: Some(
            "mod app; fn choose(x: ., y: .) { x } op _ &&++ _ { impl choose; };".to_owned(),
        ),
        ..Default::default()
    };
    let input = "x &&+";
    let result = complete(&names, &AstScopeProvider::new(&names), input, input.len());
    assert_eq!(result.replace, 2..5);
    assert_eq!(
        result
            .candidates
            .iter()
            .map(|candidate| candidate.label.as_str())
            .collect::<Vec<_>>(),
        ["&&++"]
    );
}
