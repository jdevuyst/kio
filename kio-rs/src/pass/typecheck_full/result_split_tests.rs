use super::*;
use crate::codes::ProblemCode;
use crate::pass::full::FullPipeline;
use crate::pipeline::Pipeline;
use std::path::{Path, PathBuf};

fn check(source: &str) -> Result<(), String> {
    check_source(source).map_err(|e| format!("{e:?}"))
}

fn check_source(source: &str) -> Result<(), Error> {
    let parsed = crate::pass::parser::parse(source)?;
    let (modules, _) = FullPipeline::lower_package(vec![(PathBuf::from("main.kio"), parsed)], None)
        .map_err(|e| e.error)?;
    let package = Package::build(Path::new(""), modules, None).map_err(|e| e.error)?;
    package.resolve_imports().map_err(|e| e.error)?;
    package.check_in_body_resolution().map_err(|e| e.error)?;
    check_package(&package).map(|_| ()).map_err(|e| e.error)
}

fn prefix(marked: bool, required: bool, error: bool) -> String {
    let target = if required { "__Type__" } else { "." };
    let capabilities = if marked { "fills: __Fill_ctx__," } else { "" };
    let result = if marked {
        "__Checked_term__ & __Fill_ctx__"
    } else {
        "__Checked_term__"
    };
    let term = if error {
        "__macro_error__(ct, __\"implementation executed\"__(ct))"
    } else {
        "__term_unit__(ct)"
    };
    let body = if marked {
        format!("({term}, fills)")
    } else {
        term.to_owned()
    };
    let schedule = if marked { "impl(fills)" } else { "impl" };
    format!(
        "mod main; import __comptime__;
        pure fn build(ct: __Comptime__, {capabilities} _target: {target}, _unit: __Checked_term__) -> {result} {{ {body} }}
        macro produce : [R] . -> R {{ {schedule} build }}
"
    )
}

#[test]
fn ordinary_natural_result_ignores_target_then_validates_it() {
    let source = prefix(false, false, false);
    check(&format!(
        "{source}
        fn inferred() {{ let value = produce(()); value }}
        fn expected() -> . {{ produce(()) }}
        fn written() -> . {{ produce[.](()) }}"
    ))
    .unwrap();
}

#[test]
fn marked_natural_result_uses_closed_return_after_producers() {
    let source = prefix(true, false, false);
    check(&format!(
        "{source}
        fn inferred() {{ let value = produce(()); value }}
        fn expected() -> . {{ produce(()) }}
        fn written() -> . {{ produce[.](()) }}"
    ))
    .unwrap();
}

#[test]
fn result_mismatch_depends_on_the_requirement_seen_by_the_implementation() {
    for marked in [false, true] {
        for (required, expected) in [
            (false, ProblemCode::TypeError),
            (true, ProblemCode::MacroError),
        ] {
            let source = prefix(marked, required, false);
            for call in ["produce(())", "produce[Token](())"] {
                let error = check_source(&format!(
                    "{source} host type Token; fn wrong() -> Token {{ {call} }}"
                ))
                .unwrap_err();
                assert_eq!(error.code(), expected, "{source} {call}: {error:?}");
                if !required {
                    let message = &error.diagnostic().message;
                    assert!(message.contains("expected `Token`, found `.`"), "{message}");
                }
            }
        }
    }
}

#[test]
fn macro_result_checks_keep_the_callers_rigid_type_under_shadowing() {
    for marked in [false, true] {
        let required = prefix(marked, true, false);
        let mixed = prefix(marked, false, false)
            .replace("_target: .", "_a: __Type__, _target: .")
            .replace("[R] . -> R", "[A][N] A -> (A & N)");
        for extra in ["", "host type T;", "type T = .;"] {
            for (source, use_site) in [
                (&required, "fn bad[T]() -> T { produce[T](()) }"),
                (&mixed, "fn bad[T](x: T) -> T & . { produce[T][.](x) }"),
            ] {
                let error = check_source(&format!("{source} {extra} {use_site}")).unwrap_err();
                assert_eq!(
                    error.code(),
                    ProblemCode::MacroError,
                    "{source} {extra}: {error:?}"
                );
            }
        }
    }
}

#[test]
fn required_results_wait_even_when_implementation_ignores_target() {
    for marked in [false, true] {
        let source = prefix(marked, true, true);
        let absent = check(&format!(
            "{source} fn absent() {{ let value = produce(()); value }}"
        ))
        .unwrap_err();
        assert!(absent.contains("cannot infer"), "{absent}");
        assert!(!absent.contains("implementation executed"), "{absent}");
        let present = check(&format!("{source} fn present() -> . {{ produce(()) }}")).unwrap_err();
        assert!(present.contains("implementation executed"), "{present}");
        let accepted = prefix(marked, true, false);
        check(&format!(
            "{accepted} fn present() -> . {{ produce(()) }} fn written() {{ produce[.](()) }}"
        ))
        .unwrap();
    }
}

#[test]
fn natural_eligibility_follows_alias_expansion_and_lexical_binders() {
    let declarations = "mod main; import __comptime__;
        type Ignore[T] = .; type { Box[T]: . { mk; get } }";
    let implementation = "pure fn build(ct: __Comptime__, _result: ., _value: __Checked_term__) -> __Checked_term__ { __term_unit__(ct) }";
    for signature in [
        "[R] Ignore[R] -> R",
        "[R] ([R] R -> R) -> R",
        "[*F] . -> F[.]",
    ] {
        check(&format!(
            "{declarations} {implementation} macro produce : {signature} {{ impl build }}"
        ))
        .unwrap();
    }
    for signature in [
        "[R] R -> R",
        "[R] Box[R] -> R",
        "[R] . -> .",
        "[R] ([A] R -> A) -> R",
        "[*F] F[.] -> .",
    ] {
        let error = check(&format!(
            "{declarations} {implementation} macro produce : {signature} {{ impl build }}"
        ))
        .unwrap_err();
        assert!(
            error.contains("ABI expects") && !error.contains("value parameters"),
            "{signature}: {error}"
        );
    }
    check(&format!(
        "{declarations} {implementation} macro produce : [R] Ignore[R] -> R {{ impl build }} fn run() {{ let value = produce(()); value }}"
    )).unwrap();
}

#[test]
fn optional_result_transport_is_rejected_in_both_schedules() {
    for marked in [false, true] {
        let source = prefix(marked, false, false).replace("_target: .", "_target: __Type__ | .");
        let error = check(&source).unwrap_err();
        assert!(
            error.contains("ABI expects") && !error.contains("value parameters"),
            "{error}"
        );
    }
}

#[test]
fn mixed_result_modes_preserve_required_readiness_and_validation() {
    for marked in [false, true] {
        let capabilities = if marked { "fills: __Fill_ctx__," } else { "" };
        let result = if marked {
            "__Checked_term__ & __Fill_ctx__"
        } else {
            "__Checked_term__"
        };
        let term = "__intrinsic_pair__(ct, __term_unit__(ct), __term_unit__(ct))";
        let body = if marked {
            format!("({term}, fills)")
        } else {
            term.to_owned()
        };
        let schedule = if marked { "impl(fills)" } else { "impl" };
        let source = format!("mod main; import __comptime__;
            pure fn build(ct: __Comptime__, {capabilities} _natural: ., _required: __Type__, _unit: __Checked_term__) -> {result} {{ {body} }}
            macro produce : [N][R] . -> (N & R) {{ {schedule} build }}");
        check(&format!(
            "{source} fn run() {{ let value = produce[_][.](()); let _ = value; () }}"
        ))
        .unwrap();
        let missing = check(&format!(
            "{source} fn run() {{ let value = produce[_][_](()); let _ = value; () }}"
        ))
        .unwrap_err();
        assert!(missing.contains("cannot infer"), "{missing}");
        for (args, expected) in [
            ("[_][Token]", ProblemCode::MacroError),
            ("[.][Token]", ProblemCode::MacroError),
            ("[Token][.]", ProblemCode::TypeError),
        ] {
            for context in ["host type Token; fn run()", "fn run[Token]()"] {
                let error = check_source(&format!(
                    "{source} {context} {{ let _value = produce{args}(()); () }}"
                ))
                .unwrap_err();
                assert_eq!(
                    error.code(),
                    expected,
                    "{source} {context} {args}: {error:?}"
                );
            }
        }
    }
}

#[test]
fn repeated_natural_result_must_admit_one_consistent_type() {
    for marked in [false, true] {
        let source = prefix(marked, false, false).replace(". -> R", ". -> (R & R)");
        let unit = "__term_unit__(ct)";
        let pair = format!("__intrinsic_pair__(ct, {unit}, {unit})");
        for (right, expected) in [
            (unit, ProblemCode::TypeError),
            (pair.as_str(), ProblemCode::MacroError),
        ] {
            let implementation =
                source.replace(unit, &format!("__intrinsic_pair__(ct, {unit}, {right})"));
            let error = check_source(&format!(
                "{implementation} host type Token; fn bad() {{ let _value = produce[Token](()); () }}"
            ))
            .unwrap_err();
            assert_eq!(error.code(), expected, "{implementation}: {error:?}");
        }
    }
}

#[test]
fn natural_binder_cannot_change_the_fixed_result_shape() {
    for marked in [false, true] {
        let source = prefix(marked, false, false).replace(". -> R", ". -> (R & .)");
        for call in ["produce(())", "produce[.](())"] {
            let error = check_source(&format!("{source} fn run() {{ let _value = {call}; () }}"))
                .unwrap_err();
            assert_eq!(
                error.code(),
                ProblemCode::MacroError,
                "{source} {call}: {error:?}"
            );
        }
    }
}

#[test]
fn invalid_result_uses_the_callers_type_names_for_both_types() {
    for (schedule, fills, result, body) in [
        ("impl", "", "__Checked_term__", "value"),
        (
            "impl(fills)",
            "fills: __Fill_ctx__,",
            "__Checked_term__ & __Fill_ctx__",
            "(value, fills)",
        ),
    ] {
        let provider = format!(
            "mod provider; import __comptime__;
             pub host type Token;
             pub host fn token() -> Token;
             pure fn build(_ct: __Comptime__, {fills} _a: __Type__, _t: __Type__,
                 value: __Checked_term__) -> {result} {{ {body} }}
             pub macro bad : [A][T] A -> T {{ {schedule} build }}"
        );
        let caller = "mod main; import provider {type Token as Supplied; fn token; macro bad}
            host type Token;
            fn wrong() -> Token { bad[_][Token](token()) }";
        let error = super::tests::check_package_sources(&[&provider, caller]).unwrap_err();
        assert_eq!(error.code(), ProblemCode::MacroError, "{error:?}");
        let message = &error.diagnostic().message;
        assert!(message.contains("produced `Supplied`"), "{message}");
        assert!(message.contains("requires `Token`"), "{message}");
    }
}

#[test]
fn residual_alias_binder_shadows_a_consumed_macro_argument() {
    for (schedule, fills, result) in [
        ("impl", "", "__Checked_term__"),
        (
            "impl(fills)",
            "fills: __Fill_ctx__,",
            "__Checked_term__ & __Fill_ctx__",
        ),
    ] {
        let program = |term: &str| {
            let body = if fills.is_empty() {
                term.to_owned()
            } else {
                format!("({term}, fills)")
            };
            format!(
                "mod main; import __comptime__;
                type Id = [A] A -> A;
                pure fn build(ct: __Comptime__, {fills} _a: __Type__, _u: __Checked_term__,
                    _b: __Type__, value: __Checked_term__) -> {result} {{ {body} }}
                macro produce : [A] A -> Id {{ {schedule} build }}
                fn partial() -> [B] B -> B {{ produce[.](()) }}"
            )
        };
        check(&program("value")).unwrap();
        let error = check_source(&program("__term_unit__(ct)")).unwrap_err();
        assert_eq!(
            error.code(),
            ProblemCode::MacroError,
            "{schedule}: {error:?}"
        );
        let message = &error.diagnostic().message;
        assert!(message.contains("requires `A`"), "{message}");
    }
}

#[test]
fn unconsumed_result_binder_is_rigid_inside_a_returned_function() {
    for (schedule, fills, result, body) in [
        ("impl", "", "__Checked_term__", "__term_unit__(ct)"),
        (
            "impl(fills)",
            "fills: __Fill_ctx__,",
            "__Checked_term__ & __Fill_ctx__",
            "(__term_unit__(ct), fills)",
        ),
    ] {
        let source = format!(
            "mod main; import __comptime__;
            pure fn build(ct: __Comptime__, {fills} _u: __Checked_term__, _natural: .,
                _v: __Checked_term__) -> {result} {{ {body} }}
            macro produce : . -> [A] . -> A {{ {schedule} build }}"
        );
        let partial = check_source(&format!(
            "{source} fn partial() -> [B] . -> B {{ produce(()) }}"
        ))
        .unwrap_err();
        assert_eq!(partial.code(), ProblemCode::MacroError, "{partial:?}");
        assert!(
            partial.diagnostic().message.contains("requires `A`"),
            "{partial:?}"
        );
        let applied = check_source(&format!(
            "{source} host type Token; fn full() -> Token {{ produce(())[Token](()) }}"
        ))
        .unwrap_err();
        assert_eq!(applied.code(), ProblemCode::TypeError, "{applied:?}");
    }
}

#[test]
fn natural_result_preserves_residual_input_binders_and_values() {
    for marked in [false, true] {
        let capabilities = if marked { "fills: __Fill_ctx__," } else { "" };
        let result = if marked {
            "__Checked_term__ & __Fill_ctx__"
        } else {
            "__Checked_term__"
        };
        let body = if marked {
            "(__term_unit__(ct), fills)"
        } else {
            "__term_unit__(ct)"
        };
        let schedule = if marked { "impl(fills)" } else { "impl" };
        let source = format!("mod main; import __comptime__;
            pure fn build(ct: __Comptime__, {capabilities} _natural: ., _unit: __Checked_term__, _input: __Type__, _second: __Checked_term__) -> {result} {{ {body} }}");
        check(&format!(
            "{source}
            macro produce : [R] . -> [A] A -> R {{ {schedule} build }}
            fn partial() -> [A] A -> . {{ produce[.](()) }}
            fn run() {{ partial()[.](()) }}"
        ))
        .unwrap();
        let error = check_source(&format!(
            "{source}
            macro produce : [R] . -> [A] A -> (R & A) {{ {schedule} build }}
            fn partial() -> [A] A -> (. & A) {{ produce[.](()) }}"
        ))
        .unwrap_err();
        assert_eq!(error.code(), ProblemCode::MacroError, "{error:?}");
        let message = &error.diagnostic().message;
        assert!(message.contains("requires `R & A`"), "{message}");
        let conflict = source
            .replace("_second: __Checked_term__", "second: __Checked_term__")
            .replace(
                "__term_unit__(ct)",
                "__intrinsic_pair__(ct, __term_unit__(ct), second)",
            );
        let error = check_source(&format!(
            "{conflict}
            host type Token;
            macro produce : [R] . -> [A] A -> (R & A) {{ {schedule} build }}
            fn partial() -> [B] B -> (Token & B) {{ produce[Token](()) }}"
        ))
        .unwrap_err();
        assert_eq!(error.code(), ProblemCode::TypeError, "{error:?}");
        assert!(
            error
                .diagnostic()
                .message
                .contains("expected `Token & A`, found `. & A`"),
            "{error:?}"
        );

        let provider = format!(
            "{}
            pub type Tail[R] = [A] A -> (R & A);
            pub macro produce : [R] . -> Tail[R] {{ {schedule} build }}",
            conflict.replace("mod main;", "mod provider;")
        );
        let caller = "mod main; import provider { macro produce }
            host type Token;
            fn partial[A]() -> [B] B -> (Token & B) { produce[Token](()) }";
        let error = super::tests::check_package_sources(&[&provider, caller]).unwrap_err();
        assert_eq!(error.code(), ProblemCode::TypeError, "{error:?}");
        assert!(
            error.diagnostic().message.contains("expected `Token & A`"),
            "{error:?}"
        );
        assert!(error.diagnostic().secondary().is_empty(), "{error:?}");

        // A remaining value parameter need not introduce a type parameter.
        for expression in ["produce[Token](())", "produce[Token](())(())"] {
            let provider = format!(
                "{}
                pub macro produce : [R] . -> . -> (R & .) {{ {schedule} build }}",
                conflict
                    .replace("mod main;", "mod provider;")
                    .replace("_input: __Type__, ", "")
            );
            let caller = format!(
                "mod main; import provider {{ macro produce }}
                host type Token;
                fn run() {{ let _value = {expression}; () }}"
            );
            let error = super::tests::check_package_sources(&[&provider, &caller]).unwrap_err();
            assert_eq!(error.code(), ProblemCode::TypeError, "{error:?}");
            assert!(
                error.diagnostic().message.contains("expected `Token & .`"),
                "{error:?}"
            );
            for label in error.diagnostic().secondary() {
                assert_eq!(
                    label.file.as_deref(),
                    Some(Path::new("provider.kio")),
                    "{error:?}"
                );
                assert!(
                    provider[label.span.start as usize..label.span.end as usize].contains("R & ."),
                    "{error:?}"
                );
            }
        }
    }
}

#[test]
fn whole_result_fill_is_immutable_and_discarded_entries_have_no_effect() {
    let prefix = "mod main; import __comptime__;
        type { Token: . { mk; get } }
        pure fn build(ct: __Comptime__, fills: __Fill_ctx__, _result: ., _unit: __Checked_term__) -> (__Checked_term__ & __Fill_ctx__) {
            let appended = __fill_result__(ct, fills, __reflect_type__(ct)[Token]);
            (__term_unit__(ct), RETURNED)
        }
        macro produce : [R] . -> R { impl(fills) build }
        fn witness() { let value = produce(()); value }";
    check(&prefix.replace("RETURNED", "fills")).unwrap();
    let error = check(&prefix.replace("RETURNED", "appended")).unwrap_err();
    assert!(error.contains("type mismatch"), "{error}");
}

fn whole_result_common_prefix() -> &'static str {
    "mod main; import __comptime__; import __intrinsics__;
     pure fn build(ct: __Comptime__, fills: __Fill_ctx__,
                   _a: __Type__, first: __Checked_term__,
                   _b: __Type__, second: __Checked_term__, _result: .)
         -> (__Checked_term__ & __Fill_ctx__) {
       let left = __term_call__(ct, __term_type__(ct, first), first, __term_unit__(ct));
       let right = __term_call__(ct, __term_type__(ct, second), second, __term_unit__(ct));
       let one = __fill_result__(ct, fills, __term_type__(ct, left));
       let both = __fill_result__(ct, one, __term_type__(ct, right));
       (left, both)
     }
     macro common : [A] A -> [B] B -> [R] R { impl(fills) build }
     fn known(_u: .) -> (. | .) { __right__(()) }"
}

#[test]
fn whole_result_fill_preserves_context_and_symmetric_candidate_producers() {
    let prefix = whole_result_common_prefix();
    for call in [
        "common(.(_u: .) { __left__(()) })(known)",
        "common(known)(.(_u: .) { __left__(()) })",
    ] {
        check(&format!(
            "{prefix} fn witness() {{ let result = {call}; let .(confirmed: . | .) = result; () }}"
        ))
        .unwrap();
    }
    check(&format!("{prefix} fn witness() -> (. | .) {{ common(.(_u: .) {{ __left__(()) }})(.(_u: .) {{ __right__(()) }}) }}")).unwrap();
    let open_call = "common(.(_u: .) { __left__(()) })(.(_u: .) { __left__(()) })";
    let at_stage = |brackets: &str| {
        check(&format!(
            "{prefix} fn witness() {{ let result = {open_call}{brackets}; let _ = result; () }}"
        ))
    };
    assert!(at_stage("").is_err());
    let missing = at_stage("[_]").unwrap_err();
    assert!(missing.contains("cannot infer type argument"), "{missing}");
    at_stage("[. | .]").unwrap();
}

#[test]
fn whole_result_fill_does_not_skip_an_ignored_candidate_body() {
    let prefix = whole_result_common_prefix().replace("(left, both)", "(__term_unit__(ct), both)");
    let error = check(&format!(
        "{prefix}
        type {{ Token: . {{ mk; get }} }}
        fn witness() {{ common(.(_u: .) -> . {{ () }})(.(_u: .) -> . {{ Token.mk(()) }}) }}"
    ))
    .unwrap_err();
    assert!(
        error.contains("type mismatch") && error.contains("Token"),
        "{error}"
    );
}

#[test]
fn whole_result_fill_and_destination_fills_share_one_result_relation() {
    for reverse in [false, true] {
        for conflict in [false, true] {
            let candidate = if conflict {
                "__reflect_type__(ct)[Token]"
            } else {
                "__type_unit__(ct)"
            };
            let relations = if reverse {
                format!(
                    "__fill__(ct, __fill_result__(ct, fills, {candidate}), target, __type_unit__(ct))"
                )
            } else {
                format!(
                    "__fill_result__(ct, __fill__(ct, fills, target, __type_unit__(ct)), {candidate})"
                )
            };
            let source = format!("mod main; import __comptime__;
                type {{ Token: . {{ mk; get }} }}
                pure fn build(ct: __Comptime__, fills: __Fill_ctx__, target: __Type__, callback: __Checked_term__)
                    -> (__Checked_term__ & __Fill_ctx__) {{
                    (__term_call__(ct, __term_type__(ct, callback), callback, __term_unit__(ct)), {relations})
                }}
                macro mixed : [R] (. -> R) -> R {{ impl(fills) build }}
                fn witness() {{ let value = mixed(.(_u: .) {{ () }}); value }}");
            let result = check(&source);
            if conflict {
                let error = result.unwrap_err();
                assert!(error.contains("type mismatch"), "{error}");
            } else {
                result.unwrap();
            }
        }
    }
}

#[test]
fn whole_result_fill_uses_the_terminal_type_beneath_residual_binders() {
    check("mod main; import __comptime__;
        pure fn build(ct: __Comptime__, fills: __Fill_ctx__, _result: ., _unit: __Checked_term__, _input: __Type__, _value: __Checked_term__)
            -> (__Checked_term__ & __Fill_ctx__) {
            (__term_unit__(ct), __fill_result__(ct, fills, __type_unit__(ct)))
        }
        macro produce : [R] . -> [A] A -> R { impl(fills) build }
        fn partial() -> [A] A -> . { produce[.](()) }
        fn witness() { partial()[.](()) }").unwrap();
    check("mod main; import __comptime__;
        pure fn build(ct: __Comptime__, fills: __Fill_ctx__, _result: ., _unit: __Checked_term__, _input: __Type__, value: __Checked_term__)
            -> (__Checked_term__ & __Fill_ctx__) {
            let pair = __intrinsic_pair__(ct, __term_unit__(ct), value);
            (pair, __fill_result__(ct, fills, __term_type__(ct, pair)))
        }
        macro produce : [R] . -> [A] A -> (R & A) { impl(fills) build }
        fn partial() -> [A] A -> (. & A) { produce[.](()) }
        fn witness() { let _ = partial()[.](()); () }").unwrap();
}

#[test]
fn whole_result_fill_preserves_rigid_higher_kind_and_forall_candidates() {
    check("mod main; import __comptime__;
        pure fn build(ct: __Comptime__, fills: __Fill_ctx__, _input: __Type__, value: __Checked_term__, _result: .)
            -> (__Checked_term__ & __Fill_ctx__) {
            (value, __fill_result__(ct, fills, __term_type__(ct, value)))
        }
        macro pass : [T] T -> [R] R { impl(fills) build }
        fn rigid[A](value: A) -> A { pass(value) }
        fn higher[*F][A](value: F[A]) -> F[A] { pass(value) }
        fn product[A](value: A) -> (A & .) { pass((value, ())) }
        fn id[T](value: T) -> T { value }
        fn scheme() -> [T] T -> T { pass(id)[_] }").unwrap();
}

#[test]
fn a_projected_fill_can_solve_the_input_of_an_unconstrained_outer_call() {
    let source = r#"mod main;
import __comptime__;
pure fn expand(ct: __Comptime__, fills: __Fill_ctx__, target: __Type__, callback: __Checked_term__) -> (__Checked_term__ & __Fill_ctx__) {
    let fills0 = __fill_result__(ct, fills, __type_arrow__(ct, __type_unit__(ct), __type_unit__(ct)));
OBSERVE
    (__term_call__(ct, __term_type__(ct, callback), callback, __term_unit__(ct)), fills0)
}
macro choose : [T] (. -> T) -> T { impl(fills) expand }
pure fn run(ct: __Comptime__, f: __Fill_ctx__, _t: __Type__, callback: __Checked_term__) -> (__Checked_term__ & __Fill_ctx__) {
    (__term_call__(ct, __term_type__(ct, callback), callback, __term_unit__(ct)), f)
}
macro apply : [T] (. -> T) -> T { impl(fills) run }
pure fn relate(ct: __Comptime__, f: __Fill_ctx__, _t: __Type__, callback: __Checked_term__) -> (__Checked_term__ & __Fill_ctx__) {
    let v = __term_call__(ct, __term_type__(ct, callback), callback, __term_unit__(ct));
    (v, __fill_result__(ct, f, __term_type__(ct, v)))
}
macro linked : [T] (. -> T) -> T { impl(fills) relate }
fn same[A](a: A, _b: A) -> A { a }
fn keep[T](a: T) -> T { a }
fn witness() -> . -> . { let f = keep(choose(.{ .(x) { x } })); f }
"#;
    let call = "choose(.{ .(x) { x } })";
    for arg in [
        call.to_owned(),
        format!("keep({call})"),
        format!("keep[_]({call})"),
        format!("same({call}, {call})"),
        format!("apply(.{{ keep({call}) }})"),
        format!("linked(.{{ keep({call}) }})"),
    ] {
        let nested = source.replace(call, &arg);
        check_source(&nested.replace("OBSERVE", "")).unwrap_or_else(|e| panic!("{arg}: {e:?}"));
        let strict = nested.replace("OBSERVE", "let _view = __type_view__(ct, target);");
        let error = check_source(&strict).unwrap_err();
        assert!(
            matches!(&error, Error::Macro(d) if d.message.contains("inspected unresolved type information")),
            "{arg}: {error:?}"
        );
    }
}

#[test]
fn boolean_intrinsics_receive_their_expected_carrier_through_calls() {
    let source = r#"mod main;
import __intrinsics__;
host type Flag role(bool);
host type Other role(bool);
type Op = (Flag & (. -> Flag)) -> Flag;
fn known() -> Op { __and__[Flag] }
host fn make[T]() -> T;
fn take[B](_op: (B & (. -> B)) -> B) -> B { make() }
fn result[R](_op: (Flag & (. -> Flag)) -> R) -> R { make() }
fn thunk[B](_op: (B & (. -> Flag)) -> B) -> B { make() }
fn output[B](_op: (B & (. -> B)) -> Flag) -> B { make() }
fn packet[P](_op: P -> Flag) -> P { make() }
fn conflict[B](_op: (B & (. -> Other)) -> Flag) -> B { make() }
fn keep[T](a: T) -> T { a }
fn pick[T](a: T, _b: T) -> T { a }
"#;
    for op in ["__and__", "__or__", "__and__[_]", "__or__[_]"] {
        check_source(&format!(
            "{source} fn anchored() -> Flag {{ take({op}) }}
            fn result_from_op() -> Flag {{ let y = result({op}); y }}
            fn from_thunk() -> Flag {{ let y = thunk({op}); y }}
            fn from_output() -> Flag {{ let y = output({op}); y }}
            fn from_result_only() -> Flag & (. -> Flag) {{ let y = packet({op}); y }}"
        ))
        .unwrap();
        for expr in [
            format!("keep({op})"),
            format!("keep(keep({op}))"),
            format!("let f = pick(known(),keep({op})); f"),
            format!("let f = pick(keep({op}),known()); f"),
        ] {
            check_source(&format!("{source} fn demo() -> Op {{ {expr} }}"))
                .unwrap_or_else(|e| panic!("{expr}: {e:?}"));
        }
        for expr in [
            format!("let f = keep({op}); f"),
            format!("let _ = conflict({op}); known()"),
            format!("keep({}[Other])", op.trim_end_matches("[_]")),
        ] {
            assert!(
                matches!(
                    check_source(&format!("{source} fn demo() -> Op {{ {expr} }}")),
                    Err(Error::Type(_))
                ),
                "{expr}"
            );
        }
    }
}

#[test]
fn boolean_holes_can_share_a_generic_result_with_another_operand() {
    let source = r#"mod main;
import __intrinsics__;
host type Flag role(bool);
type Branch = [X] (Flag & (. -> X) & (. -> X)) -> X;
fn known() -> Branch { __if_then_else__[Flag] }
fn keep[T](a: T) -> T { a }
fn pick[T](a: T, _b: T) -> T { a }
"#;
    for op in ["__if_then_else__", "__if_then_else__[_]"] {
        for expr in [
            format!("pick(known(),keep({op}))"),
            format!("pick(keep({op}),known())"),
        ] {
            check_source(&format!(
                "{source} fn demo() -> Branch {{ let f = {expr}; f }}"
            ))
            .unwrap_or_else(|e| panic!("{expr}: {e:?}"));
        }
    }
}
