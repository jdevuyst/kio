//! Imported signature requirements through full and Prime compiler CLIs.

#![cfg(all(feature = "surface", feature = "prime", feature = "cli"))]

mod support;

use std::{fs, path::Path, process::Command};
use support::test_binary;
use tempfile::TempDir;

fn check_control(binary: &Path, source: &str) -> String {
    let fixture = TempDir::new().unwrap();
    fs::create_dir(fixture.path().join("src")).unwrap();
    fs::write(
        fixture.path().join("probe.pkg.kio"),
        "pkg probe;\nbridge { main; }\n",
    )
    .unwrap();
    fs::write(
        fixture.path().join("src/provider.kio"),
        concat!(
            "mod provider;\n",
            "pub type { W: . { pub mk; pub get; }; };\n",
            "pub fn take(value: W) -> . { () }\n",
            "pub fn poly[A](value: W) -> . { () }\n",
            "pub fn pass[A](value: A) -> A { value }\n",
            "pub fn later(value: .) -> W -> . { .(x: W) -> . { () } }\n",
        ),
    )
    .unwrap();
    fs::write(fixture.path().join("src/main.kio"), source).unwrap();
    let output = Command::new(binary)
        .args(["check", "--no-cache"])
        .current_dir(fixture.path())
        .output()
        .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap().replace('\\', "/");
    assert_eq!(output.status.code(), Some(14), "{stderr}");
    stderr
}

#[test]
fn imported_parameter_mismatch_names_the_signature_file_not_the_type_definition() {
    for binary in [test_binary!("kio"), test_binary!("kio-prime")] {
        for (import, body) in [
            ("import provider as p;", "p.take(())"),
            ("import provider as p;", "let f = p.take; f(())"),
            ("import provider { fn take }", "let f = take; f(())"),
        ] {
            let fixture = TempDir::new().unwrap();
            fs::create_dir(fixture.path().join("src")).unwrap();
            fs::write(
                fixture.path().join("probe.pkg.kio"),
                "pkg probe;\nbridge { main; }\n",
            )
            .unwrap();
            fs::write(
                fixture.path().join("src/origin.kio"),
                "mod origin;\npub type { W: . { pub mk; pub get; }; };\n",
            )
            .unwrap();
            let provider = "mod provider;\nimport origin as o;\npub type W = o.W;\n\npub fn take(value: W) -> . { () }\n";
            fs::write(fixture.path().join("src/provider.kio"), provider).unwrap();
            fs::write(fixture.path().join("src/main.kio"), format!("mod main;\n{import}\n// Caller-only padding makes a foreign annotation offset land on unrelated source text instead of the declaration.\nfn caller() -> . {{ {body} }}\n")).unwrap();
            let output = Command::new(&binary)
                .args(["check", "--no-cache"])
                .current_dir(fixture.path())
                .output()
                .unwrap();
            let stderr = String::from_utf8(output.stderr).unwrap().replace('\\', "/");
            assert_eq!(output.status.code(), Some(14), "{stderr}");
            assert!(output.stdout.is_empty());
            assert!(stderr.contains("--> src/provider.kio:5:20"), "{stderr}");
            assert!(stderr.contains("pub fn take(value: W)"), "{stderr}");
            assert!(!stderr.contains("Caller-only padding"), "{stderr}");
            assert!(
                !stderr.contains("--> src/origin.kio:"),
                "the nominal definition did not establish this requirement: {stderr}"
            );
        }
    }
}

#[test]
fn imported_requirement_sites_do_not_replace_local_or_argument_internal_constraints() {
    for (binary, body) in [
        (test_binary!("kio"), "let .(f: p.W -> .) = p.take; f(())"),
        (test_binary!("kio"), "p.take(local(()))"),
        (
            test_binary!("kio"),
            "let f = p.pass[p.W -> .](p.take); f(())",
        ),
        (test_binary!("kio-prime"), "p.take(local(()))"),
        (
            test_binary!("kio-prime"),
            "let f = p.pass[p.W -> .](p.take); f(())",
        ),
    ] {
        let source = format!(
            "mod main;\nimport provider as p;\nfn local(value: . -> .) -> p.W {{ p.W.mk(()) }}\nfn caller() -> . {{ {body} }}\n"
        );
        let stderr = check_control(&binary, &source);
        assert!(
            !stderr.contains("--> src/provider.kio:"),
            "a local constraint must not be attributed to the imported callee: {stderr}"
        );
        assert!(
            stderr.contains("because of this"),
            "the useful known context must remain: {stderr}"
        );
    }
}

#[test]
fn imported_requirement_site_survives_a_written_residual_function_layer() {
    for binary in [test_binary!("kio"), test_binary!("kio-prime")] {
        let stderr = check_control(
            &binary,
            "mod main;\nimport provider as p;\n// Caller padding makes a foreign source span visibly unrelated to its annotation.\nfn caller() -> . { let f = p.later(()); f(()) }\n",
        );
        assert!(stderr.contains("--> src/provider.kio:"), "{stderr}");
        assert!(
            stderr.contains("pub fn later"),
            "the written residual signature establishes this requirement: {stderr}"
        );
    }
}

#[test]
fn imported_requirement_site_survives_explicit_universal_arguments() {
    for binary in [test_binary!("kio"), test_binary!("kio-prime")] {
        let stderr = check_control(
            &binary,
            "mod main;\nimport provider as p;\n// Caller padding makes a foreign source span visibly unrelated to its annotation.\nfn caller() -> . { let f = p.poly; f[.](()) }\n",
        );
        assert!(
            stderr.contains("--> src/provider.kio:"),
            "{}: {stderr}",
            binary.display()
        );
        assert!(stderr.contains("pub fn poly"), "{stderr}");
    }
}

fn check_host_control(binary: &Path, provider: &str, source: &str, expected_exit: i32) -> String {
    let fixture = TempDir::new().unwrap();
    fs::create_dir(fixture.path().join("src")).unwrap();
    fs::write(
        fixture.path().join("probe.pkg.kio"),
        "pkg probe;\nbridge { main; provider; origin; }\n",
    )
    .unwrap();
    fs::write(
        fixture.path().join("src/origin.kio"),
        "mod origin;\npub host type W;\n",
    )
    .unwrap();
    fs::write(fixture.path().join("src/provider.kio"), provider).unwrap();
    fs::write(fixture.path().join("src/main.kio"), source).unwrap();
    let output = Command::new(binary)
        .args(["check", "--no-cache"])
        .current_dir(fixture.path())
        .output()
        .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap().replace('\\', "/");
    assert_eq!(output.status.code(), Some(expected_exit), "{stderr}");
    assert!(output.stdout.is_empty());
    stderr
}

#[test]
fn inferred_callable_keeps_the_parameter_location_in_the_declaring_file() {
    let provider = "mod provider;\npub type { Box[A]: A { pub mk; pub get; }; };\npub fn take[A](value: Box[A]) -> Box[A] { value }\n";
    for call in [
        "p.take(())",
        "identity(p.take)(())",
        "apply(p.take, .(f){ f[.](()) })",
    ] {
        let source = format!(
            "mod main;\nimport provider as p;\nfn identity[T](x: T) -> T {{ x }}\nfn apply[T][U](x: T, f: T -> U) -> U {{ f(x) }}\nfn bad() -> p.Box[.] {{ {call} }}\n"
        );
        let stderr = check_host_control(&test_binary!("kio"), provider, &source, 14);
        assert!(stderr.contains("--> src/provider.kio:3:23"), "{stderr}");
        assert!(
            stderr.contains(&format!(
                "  | {}------ expected `p.Box[.]` because of this",
                " ".repeat(22)
            )),
            "{stderr}"
        );
    }
}

#[test]
fn existential_getter_distinguishes_the_result_from_a_free_type_parameter() {
    let provider = "mod provider;\npub type { Hidden[R] <W>: R & W { pub mk; pub get; }; };\n";
    let source = "mod main;\nimport provider as p;\nfn bad[R](x: p.Hidden[R]) -> [S] . -> S { p.Hidden.get(x) }\n";
    let stderr = check_host_control(&test_binary!("kio"), provider, source, 14);
    assert!(
        stderr.contains("found `[R_n2] ([W] (R & W) -> R_n2) -> R_n2`"),
        "{stderr}"
    );
}

#[test]
fn inferred_lambda_calls_keep_type_arguments_in_the_callers_file() {
    let provider = "mod provider;\npub type Callback = . -> .;\npub type Sink = Callback -> .;\n";
    for binary in [test_binary!("kio"), test_binary!("kio-prime")] {
        let mut failures = Vec::new();
        for (param, call, alias) in [
            ("", ".(_v:p.Callback){()}(.(_x:. & .){()})", "p.Callback"),
            (
                "v:p.Sink",
                ".(x) -> p.Sink {x}(v)(.(_x:. & .){()})",
                "p.Sink",
            ),
            ("", ".[T](_z,_f:T){()}[p.Callback]((),())", "p.Callback"),
            (
                "",
                ".[T](_z,_f:. -> T){()}[p.Callback]((),.(_x:.){()})",
                "p.Callback",
            ),
            (
                "",
                ".[T](_a)(_v:T){()}[p.Callback](())(.(_x:. & .){()})",
                "p.Callback",
            ),
            (
                "",
                ".[T](_a)[A](_v:T,_b:A){()}[p.Callback](())[.](.(_x:. & .){()},())",
                "p.Callback",
            ),
            (
                "v:p.Sink",
                ".[T](_u,x:T){x}[p.Sink]((),v)(.(_x:. & .){()})",
                "p.Sink",
            ),
            (
                "v:p.Sink",
                ".[T](_u,x:T) -> T {x}[p.Sink]((),v)(.(_x:. & .){()})",
                "p.Sink",
            ),
        ] {
            let line = format!("fn bad({param}) {{ {call} }}");
            let main = format!("mod main;\nimport provider as p;\n{line}\n");
            let stderr = check_host_control(&binary, provider, &main, 14);
            let expected = format!(
                "  | {}{} expected",
                " ".repeat(line.rfind(alias).unwrap()),
                "-".repeat(alias.len())
            );
            if !stderr.contains(&expected) || stderr.contains("--> src/provider.kio:") {
                failures.push(format!("{}: {call}\n{stderr}", binary.display()));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
}

#[test]
fn prime_lambda_requirements_use_the_written_result_and_parameter_types() {
    let provider = "mod provider;\npub type Callback = . -> .;\npub type Poly = [A] A -> A;\n";
    for (line, alias) in [
        (
            "fn bad(v:p.Callback) -> . { .[T](_z,x:T) -> T {x}[p.Callback]((),v) }",
            "p.Callback",
        ),
        (
            "fn bad(v:p.Callback) -> . { .(_z,x:p.Callback) -> p.Callback {x}((),v) }",
            "p.Callback",
        ),
        (
            "fn bad(v:[*F] F[.] -> F[.]) { .(_z,_f:p.Poly){()}((),v) }",
            "p.Poly",
        ),
    ] {
        let main = format!("mod main;\nimport provider as p;\n{line}\n");
        let stderr = check_host_control(&test_binary!("kio-prime"), provider, &main, 14);
        let expected = format!(
            "  | {}{} expected",
            " ".repeat(line.rfind(alias).unwrap()),
            "-".repeat(alias.len())
        );
        assert!(
            stderr.contains(&expected) && !stderr.contains("--> src/provider.kio:"),
            "{stderr}"
        );
    }
}

#[test]
fn a_lambda_with_inferred_parameters_retains_the_later_type_argument() {
    let provider = "mod provider;\npub type Callback = . -> .;\npub host type X[A];\npub fn consume[T](_v:X[T],_f:T){()}\n";
    let line = "fn bad(v:p.X[p.Callback]) { p.consume(.[*F][A](_z,x:F[A]){x}[_][p.Callback]((),v), .(_x:. & .){()}) }";
    let main = format!("mod main;\nimport provider as p;\n{line}\n");
    let stderr = check_host_control(&test_binary!("kio"), provider, &main, 14);
    let expected = format!(
        "  | {}---------- expected",
        " ".repeat(line.rfind("p.Callback").unwrap())
    );
    assert!(
        stderr.contains(&expected) && !stderr.contains("--> src/provider.kio:"),
        "{stderr}"
    );
}

#[test]
fn checked_lambda_mismatches_point_to_the_written_callback_alias() {
    let provider = "mod provider;\npub type Callback = . -> .;\n";
    for binary in [test_binary!("kio"), test_binary!("kio-prime")] {
        for lambda in [
            ".(_x: . & .) -> . { () }",
            ".(_x: .) -> (. & .) { x }",
            ".(_x: .) -> . { x }",
        ] {
            // Keep the expected type on its own line so an offset from the
            // provider cannot accidentally identify the right source line.
            let source = format!(
                "mod main;\nimport provider as p;\nfn bad(x: . & .) ->\n    p.Callback {{\n    {lambda}\n}}\n"
            );
            let stderr = check_host_control(&binary, provider, &source, 14);
            assert!(stderr.contains("type mismatch"), "{stderr}");
            assert!(stderr.contains("p.Callback"), "{stderr}");
            assert!(!stderr.contains("--> src/provider.kio:"), "{stderr}");
        }
    }
}

#[test]
fn retained_call_requirement_in_a_polymorphic_callback() {
    for binary in [test_binary!("kio"), test_binary!("kio-prime")] {
        for (callback, body) in [("T -> .", "x"), ("(. -> T) -> .", "f(x)")] {
            let provider =
                format!("mod provider;\npub fn consume[T](_f: {callback}) -> . {{ () }}\n");
            let source = format!(
                "mod main;\nimport provider as p;\nfn bad(x: . & .) -> . {{ p.consume[.](.(f) {{ {body} }}) }}\n"
            );
            let stderr = check_host_control(&binary, &provider, &source, 14);
            assert!(stderr.contains("type mismatch"), "{stderr}");
            assert!(stderr.contains("--> src/provider.kio:2:23"), "{stderr}");
            assert!(stderr.contains("pub fn consume"), "{stderr}");
        }
    }
}

#[test]
fn host_parameter_requirements_name_the_written_signature_through_aliases() {
    let provider = "mod provider;\nimport origin as o;\npub type W = o.W;\n\npub host fn take(value: W) -> .;\n";
    for binary in [test_binary!("kio"), test_binary!("kio-prime")] {
        for (import, body) in [
            ("import provider as p;", "p.take(())"),
            ("import provider as p;", "let f = p.take; f(())"),
            ("import provider { fn take }", "let f = take; f(())"),
        ] {
            let source = format!(
                "mod main;\n{import}\n// Caller-only padding places its call beyond the short provider's declaration.\nfn caller() -> . {{ {body} }}\n"
            );
            let stderr = check_host_control(&binary, provider, &source, 14);
            assert!(stderr.contains("--> src/provider.kio:5:25"), "{stderr}");
            assert!(stderr.contains("pub host fn take(value: W)"), "{stderr}");
            assert!(!stderr.contains("--> src/origin.kio:"), "{stderr}");
            assert!(!stderr.contains("Caller-only padding"), "{stderr}");
        }
    }
}

#[test]
fn host_nullary_requirement_uses_the_provider_header_not_foreign_call_offsets() {
    let provider = "mod provider;\npub host fn tick() -> .;\n";
    for binary in [test_binary!("kio"), test_binary!("kio-prime")] {
        let source = "mod main;\nimport provider as p;\n// Caller-only padding is deliberately much longer than the entire provider file.\nfn caller() -> . { p.tick(p.tick) }\n";
        let stderr = check_host_control(&binary, provider, source, 14);
        assert!(stderr.contains("--> src/provider.kio:2:10"), "{stderr}");
        assert!(stderr.contains("pub host fn tick() -> .;"), "{stderr}");
        assert!(!stderr.contains("Caller-only padding"), "{stderr}");
        check_host_control(
            &binary,
            provider,
            &source.replace("p.tick(p.tick)", "p.tick()"),
            0,
        );
    }
}

#[test]
fn ordinary_nullary_requirement_uses_the_available_provider_header() {
    let provider = "mod provider;\npub fn tick() -> . { () }\n";
    for binary in [test_binary!("kio"), test_binary!("kio-prime")] {
        let source = "mod main;\nimport provider as p;\n// Caller-only padding is deliberately much longer than the entire provider file.\nfn caller() -> . { p.tick(p.tick) }\n";
        let stderr = check_host_control(&binary, provider, source, 14);
        assert!(stderr.contains("--> src/provider.kio:2:"), "{stderr}");
        assert!(stderr.contains("pub fn tick() -> . { () }"), "{stderr}");
        assert!(!stderr.contains("source unavailable"), "{stderr}");
        check_host_control(
            &binary,
            provider,
            &source.replace("p.tick(p.tick)", "p.tick()"),
            0,
        );
    }
}

#[test]
fn host_requirement_context_survives_generic_and_returned_function_layers() {
    let provider = concat!(
        "mod provider;\nimport origin as o;\npub type W = o.W;\n",
        "pub host fn poly[A](value: W) -> .;\n",
        "pub host fn later(value: .) -> W -> .;\n",
    );
    for binary in [test_binary!("kio"), test_binary!("kio-prime")] {
        for (body, declaration) in [
            ("let f = p.poly; f[.](())", "pub host fn poly"),
            ("let f = p.later(()); f(())", "pub host fn later"),
        ] {
            let source = format!(
                "mod main;\nimport provider as p;\n// Caller padding keeps call offsets distinct from every provider annotation.\nfn caller() -> . {{ {body} }}\n"
            );
            let stderr = check_host_control(&binary, provider, &source, 14);
            assert!(stderr.contains("--> src/provider.kio:"), "{stderr}");
            assert!(stderr.contains(declaration), "{stderr}");
        }
    }
}

#[test]
fn host_requirements_do_not_override_local_or_argument_internal_constraints() {
    let provider = concat!(
        "mod provider;\nimport origin as o;\npub type W = o.W;\n",
        "pub host fn take(value: W) -> .;\n",
        "pub host fn make(value: .) -> W;\n",
        "pub host fn pass[A](value: A) -> A;\n",
    );
    for binary in [test_binary!("kio"), test_binary!("kio-prime")] {
        for body in [
            "p.take(local(()))",
            "let f = p.pass[p.W -> .](p.take); f(())",
            "let f = wrapper(()); f(())",
        ] {
            let source = format!(
                "mod main;\nimport provider as p;\nfn local(value: . -> .) -> p.W {{ p.make(()) }}\nfn wrapper(value: .) -> p.W -> . {{ p.take }}\nfn caller() -> . {{ {body} }}\n"
            );
            let stderr = check_host_control(&binary, provider, &source, 14);
            assert!(!stderr.contains("--> src/provider.kio:"), "{stderr}");
            assert!(stderr.contains("because of this"), "{stderr}");
        }
    }
    let source = "mod main;\nimport provider as p;\nfn caller() -> . { let .(f: p.W -> .) = p.take; f(()) }\n";
    let stderr = check_host_control(&test_binary!("kio"), provider, source, 14);
    assert!(!stderr.contains("--> src/provider.kio:"), "{stderr}");
}

#[test]
fn same_module_host_requirement_retains_its_written_annotation() {
    for binary in [test_binary!("kio"), test_binary!("kio-prime")] {
        let source = "mod main;\nhost type W;\nhost fn take(value: W) -> .;\n\nfn caller() -> . { take(()) }\n";
        let stderr = check_host_control(&binary, "mod provider;\n", source, 14);
        assert!(stderr.contains("host fn take(value: W)"), "{stderr}");
        assert!(!stderr.contains("--> src/provider.kio:"), "{stderr}");
    }
}
