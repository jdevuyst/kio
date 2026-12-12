//! The explain command reads the same bytes as the shipped offline manual.
#![cfg(all(feature = "surface", feature = "cli"))]

mod support;

use kio_lang::{ExitCode, codes::ProblemCode};
use std::process::{Command, Output};
use support::test_binary;

fn kio(args: &[&str]) -> Output {
    Command::new(test_binary!("kio"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn every_keyword_reads_its_bundled_article() {
    for code in ProblemCode::ALL {
        let path = code.manual_path();
        let article = kio(&["manual", "cat", &path]);
        let explanation = kio(&["explain", code.keyword()]);
        assert!(article.status.success(), "missing bundled article: {path}");
        assert!(explanation.status.success(), "{}", code.keyword());
        assert!(!article.stdout.is_empty(), "empty article: {path}");
        assert_eq!(explanation.stdout, article.stdout, "{}", code.keyword());
    }
}

#[test]
fn every_published_exit_code_has_its_own_section() {
    let codes = [
        ExitCode::Success,
        ExitCode::Internal,
        ExitCode::Usage,
        ExitCode::Compile,
        ExitCode::Parse,
        ExitCode::Import,
        ExitCode::NameRes,
        ExitCode::Type,
        ExitCode::Macro,
        ExitCode::Totality,
        ExitCode::Bridge,
        ExitCode::Dep,
        ExitCode::Build,
        ExitCode::BuildDiff,
        ExitCode::TestFailure,
        ExitCode::FmtDiff,
        ExitCode::DocError,
        ExitCode::SigIncompatible,
        ExitCode::SigStale,
        ExitCode::SigUnsealedBreak,
        ExitCode::WarningsDenied,
    ];
    let manual = kio(&["manual", "cat", "docs/codes/exit-codes.md"]);
    assert!(manual.status.success());
    let manual = String::from_utf8(manual.stdout).unwrap();
    for code in codes {
        let number = code.as_i32().to_string();
        let result = kio(&["explain", &number]);
        assert!(
            result.status.success(),
            "exit {number}: {:?}",
            result.stderr
        );
        let text = String::from_utf8(result.stdout).unwrap();
        assert!(text.starts_with(&format!("## {number}. ")), "{text}");
        assert!(
            !text[3..].contains("\n## "),
            "more than one section: {number}"
        );
        assert!(
            manual.contains(&text),
            "section differs from bundled manual: {number}"
        );
    }
}

#[test]
fn invalid_operands_are_usage_errors() {
    for args in [
        &["explain"][..],
        &["explain", "not-a-code"],
        &["explain", "bad\x1b[92m"],
        &["explain", "999"],
        &["explain", "14", "15"],
    ] {
        let result = kio(args);
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        assert!(result.stdout.is_empty());
        assert!(!result.stderr.contains(&0x1b), "{args:?}");
    }
}

#[test]
fn help_names_the_offline_exit_table_and_command_specification() {
    for flag in ["-h", "--help"] {
        let help = kio(&["explain", flag]);
        assert!(help.status.success());
        let text = String::from_utf8(help.stdout).unwrap();
        assert!(text.starts_with("Usage: kio explain <keyword|number>"));
        for (file, anchor) in [
            ("specs/exit-codes.md", ""),
            ("specs/cli.md", "#kio-explain"),
        ] {
            let link = format!(
                "kio manual cat {file} ({}/{file}{anchor})",
                kio_lang::KIO_DOCS_BASE_URL
            );
            assert!(text.contains(&link), "{text}");
            assert!(kio(&["manual", "cat", file]).status.success());
        }
    }
}

#[test]
fn misspelled_manual_commands_suggest_the_advertised_name() {
    for (typo, command) in [("manua", "manual"), ("explan", "explain")] {
        let result = kio(&[typo]);
        assert_eq!(result.status.code(), Some(2));
        let stderr = String::from_utf8(result.stderr).unwrap();
        assert!(
            stderr
                .lines()
                .any(|line| line == format!("did you mean `{command}`?")),
            "{stderr}"
        );
    }
}
