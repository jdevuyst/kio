//! Diagnostic source locations and declaration ownership through the compiler CLI.

#![cfg(all(feature = "surface", feature = "prime", feature = "cli"))]

#[path = "fixtures/macro_rejection.rs"]
mod macro_rejection;
mod support;

use std::{fs, path::Path, process::Command};
use support::test_binary;

use tempfile::TempDir;

fn check_macro_diagnostic(modules: &[(&str, &str)], exit: i32) -> String {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("demo.pkg.kio"), "pkg demo;\n").unwrap();
    for (name, source) in modules {
        fs::write(root.join("src").join(format!("{name}.kio")), source).unwrap();
    }
    let output = Command::new(test_binary!("kio"))
        .args(["check", "--no-cache"])
        .current_dir(root)
        .output()
        .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap().replace('\\', "/");
    assert_eq!(output.status.code(), Some(exit), "{stderr}");
    assert!(output.stdout.is_empty());
    stderr
}

#[test]
fn macro_rejection_distinguishes_the_authors_message_from_a_type_error() {
    use macro_rejection::{APP, CALL, REPORT, TOOLS};

    let source = format!("{APP}pub fn run() -> Source {{ {CALL} }}\n");
    let stderr = check_macro_diagnostic(&[("tools", TOOLS), ("app", &source)], 15);
    let line = source.lines().count();
    let column = source
        .lines()
        .next_back()
        .unwrap()
        .find("sample()")
        .unwrap()
        + 1;
    assert!(
        stderr.contains(&format!(
            "src/app.kio:{line}:{column}: error[macro-rejected]: {REPORT}"
        )),
        "{stderr}"
    );
}

#[test]
fn macro_result_mismatch_marks_the_requirement_in_the_provider() {
    let provider = r#"mod provider;
import __comptime__;
pure fn build(ct: __Comptime__, _r: ., _first: __Checked_term__,
              second: __Checked_term__) -> __Checked_term__ {
  __intrinsic_pair__(ct, __term_unit__(ct), second)
}
pub macro produce : [R] . -> . -> (R & .) { impl build }
"#;
    let caller = "mod main; import provider { macro produce } host type Token;\n\
                  fn run() { let _value = produce[Token](())(()); () }\n";
    let stderr = check_macro_diagnostic(&[("provider", provider), ("main", caller)], 14);
    assert!(
        stderr.contains("src/main.kio:2:25: error[type-error]"),
        "{stderr}"
    );
    assert!(stderr.contains("src/provider.kio:7:21"), "{stderr}");
    assert!(
        stderr.contains("expected `Token & .` because of this"),
        "{stderr}"
    );
}

#[test]
fn renamed_macro_cannot_hide_an_impossible_result_shape() {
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
             pure fn build(_ct: __Comptime__, {fills} _source: __Type__,
                 value: __Checked_term__, _a: .) -> {result} {{ {body} }}
             pub macro produce : [Source] Source -> [A] . & A {{ {schedule} build }}"
        );
        let caller = "mod main; import provider { macro produce as renamed } host type Token;
                      fn run(x: Token) { let _value = renamed(x); () }";
        let stderr = check_macro_diagnostic(&[("provider", &provider), ("main", caller)], 15);
        assert!(
            stderr.contains(concat!(
                "error[macro-error]: Macro `provider.produce` produced `Token`. ",
                "Its declaration requires `. & A` for this call."
            )),
            "{schedule}: {stderr}"
        );
    }
}

#[test]
fn an_unavailable_package_root_reports_the_internal_error_code() {
    let fixture = TempDir::new().expect("create package root parent");
    let missing = fixture.path().join("missing");
    let failure = kio_lang::package_collection::materialize_dependencies(&missing)
        .expect_err("the package root does not exist");
    assert_eq!(failure.error.exit_code(), kio_lang::ExitCode::Internal);
    let output = kio_lang::diagnostic::render(
        "missing",
        "",
        &failure.error,
        kio_lang::diagnostic::ColorMode::Never,
    );
    assert!(
        output.contains("error[internal-error]: cannot resolve package root"),
        "{output}"
    );
}

#[test]
fn operator_links_and_builtin_links_identify_their_enabling_declarations_and_imports() {
    let fixture = TempDir::new().unwrap();
    fs::create_dir(fixture.path().join("src")).unwrap();
    let root = fixture.path();
    fs::create_dir(root.join("src/main")).unwrap();
    fs::write(
        root.join("sample.pkg.kio"),
        "pkg sample;\nbridge { main; }\n",
    )
    .unwrap();
    fs::write(
        root.join("src/main/ops.kio"),
        r#"mod main/ops;
pub fn combine(left: ., _right: .) { left }
pub(main) op _ ++ _ { impl combine }
"#,
    )
    .unwrap();
    fs::write(
        root.join("src/main.kio"),
        r#"mod main;
import __intrinsics__;
import __intrinsics__;
import __comptime__;
import main/ops {op _ ++ _ as _ %% _}
pub fn choose(left: ., _right: .) { left }
/// See [`op _ - _`].
pub(main) op _ - _ { impl choose }
pub(main) op _ + _ { impl choose }
/// Use [`+`].
/// Compare [`%%`].
/// See [`__left__`].
/// Inspect [`__term_unit__`].
pub fn run() { () }
"#,
    )
    .unwrap();
    let output = Command::new(test_binary!("kio"))
        .args(["check", "--no-cache"])
        .current_dir(root)
        .output()
        .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap().replace('\\', "/");
    assert!(output.status.success(), "{stderr}");
    fn file_line(location: &str) -> &str {
        location.rsplit_once(':').unwrap().0
    }
    let mut subject = "";
    let mut notes = Vec::new();
    for line in stderr.lines() {
        if let Some((location, _)) = line.split_once(": warning[") {
            subject = file_line(location);
        } else if line.trim_start().starts_with("note:") {
            notes.push((subject, file_line(line.split_whitespace().last().unwrap())));
        }
    }
    notes.sort_unstable();
    assert_eq!(
        notes,
        [
            ("src/main.kio:2", "src/main.kio:12"),
            ("src/main.kio:3", "src/main.kio:12"),
            ("src/main.kio:4", "src/main.kio:13"),
            ("src/main.kio:5", "src/main.kio:11"),
            ("src/main.kio:9", "src/main.kio:10"),
            ("src/main/ops.kio:3", "src/main.kio:11"),
        ],
        "{stderr}"
    );
}

#[test]
fn mismatches_distinguish_an_import_alias_from_another_types_owner() {
    let fixture = TempDir::new().unwrap();
    fs::create_dir(fixture.path().join("src")).unwrap();
    let root = fixture.path();
    fs::write(
        root.join("demo.pkg.kio"),
        "pkg demo;\nbridge { main; sample; other; third; }\n",
    )
    .unwrap();
    fs::write(
        root.join("src/sample.kio"),
        "mod sample; pub host type Text; pub host fn greet() -> Text; pub host fn pair() -> Text & Text; pub host fn triple() -> Text & Text & Text; pub fn require(x: Text) { () }\n",
    )
    .unwrap();
    fs::write(
        root.join("src/other.kio"),
        "mod other; pub host type Text; pub host type Code; pub host fn greet() -> Text; pub host fn pair() -> Text & Text;\n",
    )
    .unwrap();
    fs::write(
        root.join("src/third.kio"),
        "mod third; pub host type Text;\n",
    )
    .unwrap();
    let selected = "import sample {fn greet; fn require; fn pair}";
    for (import, declaration, expected, found) in [
        (
            selected,
            "pub fn wrong() -> sample.Text { greet() }",
            "other.Text",
            "sample.Text",
        ),
        (
            selected,
            "pub fn wrong() -> sample.Code { greet() }",
            "other.Code",
            "sample.Text",
        ),
        (
            selected,
            "pub fn wrong() { require(sample.greet()) }",
            "sample.Text",
            "other.Text",
        ),
        (
            selected,
            "pub fn wrong() -> . -> sample.Text { greet }",
            ". -> other.Text",
            ". -> sample.Text",
        ),
        (
            selected,
            "pub fn wrong() -> sample.Text & . { pair() }",
            "other.Text & .",
            "sample.Text & sample.Text",
        ),
        (
            selected,
            "pub fn wrong() -> sample.Text & . { sample.pair() }",
            "sample.Text & .",
            "sample.Text & sample.Text",
        ),
        (
            "import sample {fn triple}\nimport third {type Text as Message}",
            "host type Cash;\npub fn wrong() -> Cash & Message & sample.Text { triple() }",
            "Cash & Message & other.Text",
            "sample.Text & sample.Text & sample.Text",
        ),
        (
            "import sample as source;",
            "pub fn wrong() -> sample.Text { source.greet() }",
            "sample.Text",
            "source.Text",
        ),
    ] {
        fs::write(
            root.join("src/main.kio"),
            format!("mod main;\n{import}\nimport other as sample;\n{declaration}\n"),
        )
        .unwrap();
        for binary in [test_binary!("kio"), test_binary!("kio-prime")] {
            let output = Command::new(binary)
                .args(["check", "--no-cache"])
                .current_dir(root)
                .output()
                .unwrap();
            let stderr = String::from_utf8(output.stderr).unwrap().replace('\\', "/");
            assert_eq!(output.status.code(), Some(14), "{stderr}");
            assert!(
                stderr.contains(&format!("expected `{expected}`, found `{found}`")),
                "{stderr}"
            );
            assert!(
                stderr.contains(&format!("expected `{expected}` because of this")),
                "{stderr}"
            );
        }
    }
}

#[test]
fn tabbed_type_mismatch_excerpts_align_without_changing_source_columns() {
    for binary in [test_binary!("kio"), test_binary!("kio-prime")] {
        for (annotation, body, expected_column) in [("W", "\t()", 2), ("\tW", " \t\t()", 4)] {
            let fixture = TempDir::new().expect("create diagnostic fixture");
            fs::create_dir(fixture.path().join("src")).unwrap();
            fs::write(
                fixture.path().join("probe.pkg.kio"),
                "pkg probe;\nbridge { main; }\n",
            )
            .unwrap();
            fs::write(
                fixture.path().join("src/main.kio"),
                format!(
                    "mod main;\ntype {{ W: . {{ mk; get; }} }};\nfn caller() -> {annotation} {{\n{body}\n}}\n"
                ),
            ).unwrap();
            let output = Command::new(&binary)
                .args(["check", "--no-cache"])
                .current_dir(fixture.path())
                .output()
                .expect("run compiler");
            let stderr = String::from_utf8(output.stderr)
                .expect("UTF-8 diagnostic")
                .replace('\\', "/");
            assert_eq!(output.status.code(), Some(14), "{stderr}");
            assert!(output.stdout.is_empty(), "diagnostics belong on stderr");
            assert!(!stderr.contains('\x1b'), "captured output must be plain");
            assert!(
                !stderr.contains('\t'),
                "tabs must not depend on the terminal: {stderr}"
            );
            assert!(
                stderr.contains(&format!(
                    "src/main.kio:4:{expected_column}: error[type-error]:"
                )),
                "{stderr}"
            );
            let lines = stderr.lines().collect::<Vec<_>>();
            let primary = lines
                .iter()
                .position(|line| line.starts_with("4 | "))
                .unwrap();
            assert_eq!(
                lines[primary].find("()"),
                lines[primary + 1].find("^^"),
                "{stderr}"
            );
            let secondary = lines
                .iter()
                .position(|line| line.starts_with("3 | "))
                .unwrap();
            assert_eq!(
                lines[secondary].find('W'),
                lines[secondary + 1].find('-'),
                "{stderr}"
            );
        }
    }
}

#[test]
fn scoped_nominal_payload_uses_belong_to_the_nested_declarations() {
    let fixture = TempDir::new().unwrap();
    fs::create_dir(fixture.path().join("src")).unwrap();
    let root = fixture.path();
    fs::create_dir(root.join("src/app")).unwrap();
    fs::write(
        root.join("probe.pkg.kio"),
        "pkg probe;\nbuild { target kio-prime { out \"out/prime/\"; } }\nbridge { app; }\n",
    )
    .unwrap();
    fs::write(
        root.join("src/app.kio"),
        "mod app;\nimport app/detail as detail;\npub fn run() -> . { let _ = detail.Live.mk(()); () }\n",
    )
    .unwrap();
    fs::write(
        root.join("src/app/detail.kio"),
        concat!(
            "mod app/detail;\n",
            "pub(app) type Live_payload = .;\n",
            "pub(app) type Dead_payload = .;\n",
            "pub(app) type Choice = { Live: Live_payload } | { Dead: Dead_payload };\n",
        ),
    )
    .unwrap();

    let check = |binary: &Path, dir: &Path| {
        let output = Command::new(binary)
            .args(["--no-cache", "check", "--deny-warnings"])
            .current_dir(dir)
            .output()
            .expect("check scoped nominal declarations");
        let stderr = String::from_utf8(output.stderr).unwrap().replace('\\', "/");
        assert_eq!(output.status.code(), Some(90), "{stderr}");
        assert!(output.stdout.is_empty());
        stderr
    };
    let full = test_binary!("kio");
    let stderr = check(&full, root);
    assert_eq!(
        stderr
            .lines()
            .filter(|line| line.contains(": warning["))
            .collect::<Vec<_>>(),
        [
            "src/app/detail.kio:3:15: warning[unused-scoped-declaration]: scoped-public type `Dead_payload` is unused by package code",
            "src/app/detail.kio:4:15: warning[unused-scoped-declaration]: scoped-public type `Choice` is unused by package code",
            "src/app/detail.kio:4:26: warning[unused-scoped-declaration]: scoped-public projector `Live.get` is unused by package code",
            "src/app/detail.kio:4:51: warning[unused-scoped-declaration]: scoped-public type `Dead` is unused by package code",
            "src/app/detail.kio:4:51: warning[unused-scoped-declaration]: scoped-public constructor `Dead.mk` is unused by package code",
            "src/app/detail.kio:4:51: warning[unused-scoped-declaration]: scoped-public projector `Dead.get` is unused by package code",
        ]
    );

    let emitted = Command::new(full)
        .args(["--no-cache", "build", "kio-prime"])
        .current_dir(root)
        .output()
        .expect("emit the scoped nominal workspace");
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let prime = check(&test_binary!("kio-prime"), &root.join("out/prime"));
    let subjects = |diagnostics: &str| {
        let mut subjects: Vec<_> = diagnostics
            .lines()
            .filter_map(|line| line.split_once(": warning[unused-scoped-declaration]: "))
            .map(|(_, subject)| subject.to_owned())
            .collect();
        subjects.sort();
        subjects
    };
    assert_eq!(subjects(&prime), subjects(&stderr));
}
