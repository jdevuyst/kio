//! Inference diagnostics locate mismatched and unresolved types in the source.

#![cfg(all(feature = "surface", feature = "cli"))]

mod support;

use std::{fs, process::Command};
use support::test_binary;
use tempfile::TempDir;

fn check(source: &str) -> (i32, String) {
    let fixture = TempDir::new().unwrap();
    fs::create_dir(fixture.path().join("src")).unwrap();
    fs::write(
        fixture.path().join("probe.pkg.kio"),
        "pkg probe;\nbridge { main; control; types; }\n",
    )
    .unwrap();
    fs::write(
        fixture.path().join("src/control.kio"),
        include_str!("../../test-data/poc/macros/workdir/src/control.kio"),
    )
    .unwrap();
    fs::write(
        fixture.path().join("src/types.kio"),
        include_str!("../../test-data/poc/macros/workdir/src/types.kio"),
    )
    .unwrap();
    fs::write(fixture.path().join("src/main.kio"), source).unwrap();
    let output = Command::new(test_binary!("kio"))
        .args(["check", "--no-cache"])
        .current_dir(fixture.path())
        .output()
        .unwrap();
    assert!(output.stdout.is_empty());
    (
        output.status.code().unwrap(),
        String::from_utf8(output.stderr).unwrap().replace('\\', "/"),
    )
}

#[test]
fn independent_results_report_the_incoming_expression_as_found() {
    for (first, second) in [("Left", "Right"), ("Right", "Left")] {
        let first_value = first.to_ascii_lowercase();
        let second_value = second.to_ascii_lowercase();
        let source = format!(
            "mod main;\nimport types {{ type Bool }}\nimport control {{ macro if }}\nhost type Left;\nhost type Right;\nhost fn left() -> Left;\nhost fn right() -> Right;\nfn caller(c: Bool) {{ let result = if(c) {{ {first_value}() }} else {{ {second_value}() }}; () }}\n"
        );
        let (status, stderr) = check(&source);
        assert_eq!(status, 14, "{stderr}");
        assert!(
            stderr.contains(&format!("expected `{first}`, found `{second}`")),
            "{stderr}"
        );
        let line = source.lines().last().unwrap();
        let column = line.rfind(&format!("{second_value}()")).unwrap() + 1;
        let line_number = source.lines().count();
        assert!(
            stderr.starts_with(&format!(
                "src/main.kio:{line_number}:{column}: error[type-error]:"
            )),
            "{stderr}"
        );
        assert!(
            stderr.contains(&format!("expected `{first}` because of this")),
            "{stderr}"
        );
    }
}

#[test]
fn ordinary_shared_arguments_keep_their_directional_requirement() {
    for (arguments, expected, found) in [("(), W.mk(())", ".", "W"), ("W.mk(()), ()", "W", ".")] {
        let source = format!(
            "mod main;\ntype {{ W: . {{ mk; get; }} }};\nfn same[A](a: A, b: A) -> A {{ a }}\nfn caller() {{ let result = same({arguments}); () }}\n"
        );
        let (status, stderr) = check(&source);
        assert_eq!(status, 14, "{stderr}");
        assert!(
            stderr.contains(&format!("expected `{expected}`, found `{found}`")),
            "{stderr}"
        );
        let line = source.lines().last().unwrap();
        let first_column = line.find("same(").unwrap() + "same(".len();
        let second_column = first_column + arguments.split_once(", ").unwrap().0.len() + 2;
        assert!(
            stderr.starts_with(&format!(
                "src/main.kio:4:{}: error[type-error]:",
                second_column + 1
            )),
            "{stderr}"
        );
        let cause = stderr
            .lines()
            .find(|line| line.ends_with(&format!("expected `{expected}` because of this")))
            .unwrap_or_else(|| panic!("missing expected-type source: {stderr}"));
        assert!(
            cause.starts_with(&format!("  | {}-", " ".repeat(first_column))),
            "{stderr}"
        );
    }
}

#[test]
fn matching_results_and_arguments_remain_valid() {
    for source in [
        "mod main;\nimport types { type Bool }\nimport control { macro if }\nhost type Left;\nhost fn left() -> Left;\nfn caller(c: Bool) { let result = if(c) { left() } else { left() }; () }\n",
        "mod main;\nfn same[A](a: A, b: A) -> A { a }\nfn caller() { same((), ()) }\n",
    ] {
        let (status, stderr) = check(source);
        assert_eq!(status, 0, "{stderr}");
    }
}

#[test]
fn unresolved_call_results_point_to_the_parameter_that_needs_a_type() {
    for (expression, parameter, owner, span) in [
        ("one(Item.mk(make()))", "Payload", "Item", "Item.mk(make())"),
        (
            r#"one(Item.mk("text"))"#,
            "Payload",
            "Item",
            r#"Item.mk("text")"#,
        ),
        (
            "one(Item.mk(Item.mk(make())))",
            "Payload",
            "Item",
            "Item.mk(make())",
        ),
        ("one(make())", "Source", "one", "one(make())"),
    ] {
        let source = format!(
            "mod main;\nhost type String role(str);\nhost fn make[Created]() -> Created;\n\
             type {{ Item[Payload]: Payload {{ mk; get }} }}\n\
             fn one[Source](_value: Source) -> String {{ make[String]() }}\n\
             fn read() -> String {{\n  {expression}\n}}\n"
        );
        let (status, stderr) = check(&source);
        assert_eq!(status, 14, "{stderr}");
        let column = 3 + expression.find(span).unwrap();
        assert!(
            stderr.starts_with(&format!(
                "src/main.kio:7:{column}: error[type-error]: cannot infer type argument `{parameter}` for `{owner}`"
            )),
            "{stderr}"
        );
        let caret = format!("| {}{}\n", " ".repeat(column - 1), "^".repeat(span.len()));
        assert!(stderr.contains(&caret), "{stderr}");
    }
}

#[test]
fn unresolved_call_identifies_the_declaration_in_a_nested_expression() {
    for call in ["choose(1, inner(2))", "choose(1, inner[_](2))"] {
        let source = format!(
            "mod main;\nfn inner[Value](x: Value) -> Value {{ x }}\nfn choose[Element](first: Element, _other: Element) -> Element {{ first }}\nfn demo() {{ let x = {call}; () }}\n"
        );
        let (status, message) = check(&source);
        assert_eq!(status, 14, "{message}");
        assert!(
            message.contains("cannot infer type argument `Value` for `inner`"),
            "{message}"
        );
        assert!(message.contains("2 | fn inner[Value]"), "{message}");
        assert!(message.contains("------- declared here"), "{message}");
    }
}
