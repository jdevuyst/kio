#![cfg(all(feature = "surface", feature = "cli"))]

mod support;

use std::{fs, path::Path, process::Command};
use support::test_binary;
use tempfile::TempDir;

fn package() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for child in ["docs", "support"] {
        fs::create_dir(dir.path().join(child)).unwrap();
    }
    fs::write(
        dir.path().join("sample.pkg.kio"),
        "pkg sample; build { cache \"cache/\"; docs { md_src \"docs\"; support \"support\"; }; }\n",
    )
    .unwrap();
    dir
}

fn check(root: &Path, file: &str, source: &str, status: i32) -> String {
    fs::write(root.join(file), source).unwrap();
    let output = Command::new(test_binary!("kio"))
        .current_dir(root)
        .env("NO_COLOR", "1")
        .args(["doc", "check", file])
        .output()
        .unwrap();
    let err = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(status), "{err}");
    assert!(output.stdout.is_empty());
    assert!(
        !err.contains("kiodoc-example-l") && !err.contains("kiodoc-sample-l"),
        "{err}"
    );
    err
}

#[test]
fn kiodoc_uses_current_markdown_on_replayed_rejections() {
    let dir = package();
    let page = "docs/example.md";
    let text = "# Étude\n\n```kio\nmod sample;\npub fn broken() -> ! { () }\n```\n";
    let err = check(dir.path(), page, text, 70);
    assert!(
        err.contains("docs/example.md:5:24: error[type-error]"),
        "{err}"
    );
    assert!(err.contains("expected `!` because of this"), "{err}");
    assert!(err.contains("--- assembled file (sample.kio) ---"), "{err}");
    let moved = check(dir.path(), page, &format!("\n{text}"), 70);
    assert!(
        moved.contains("docs/example.md:6:24: error[type-error]"),
        "{moved}"
    );
    let expected = text.replace("```kio", "```kio {check_exit_code=14}");
    assert!(check(dir.path(), page, &expected, 0).is_empty());
    assert!(check(dir.path(), page, &text.replace('!', "."), 0).is_empty());
}

#[test]
fn kiodoc_retains_comment_fence_and_restores_the_line_prefix() {
    let dir = package();
    let source = "mod sample;\n\n/// Example\n/// ```kio {@}\n  /// let _invalid = missing();\n/// ()\n/// ```\npub fn foo() { () }\n";
    let text = source.replace('\n', "  \r\n");
    let err = check(dir.path(), "sample.kio", &text, 70);
    assert!(err.contains("sample.kio:4:1: doc-comment snippet"), "{err}");
    assert!(
        err.contains("sample.kio:5:22: error[name-resolution-error]"),
        "{err}"
    );
    assert!(err.contains("5 |   /// let _invalid = missing();"), "{err}");
    assert!(err.contains("--- assembled program ---"), "{err}");
    let repaired = text.replace("missing()", "foo()");
    assert!(check(dir.path(), "sample.kio", &repaired, 0).is_empty());
}

#[test]
fn kiodoc_maps_duplicate_members_by_occurrence_and_keeps_related_sites() {
    let dir = package();
    let harness =
        "<!--kio {harness=demo accumulate placeholder=\"TOKEN\"}\nmod sample;\nTOKEN\n-->\n";
    let member = "```kio {@demo}\nfn one() { () }\n```\n";
    let page = format!("{harness}{member}# Étude\n\n{member}");
    let err = check(dir.path(), "docs/example.md", &page, 70);
    assert!(
        err.contains("docs/example.md:11:1: error[name-resolution-error]"),
        "{err}"
    );
    assert!(
        err.contains("6 | fn one()") && err.contains("first declared here"),
        "{err}"
    );
    assert!(err.contains("help:"), "{err}");
}

#[test]
fn kiodoc_maps_template_placeholder_and_package_locations() {
    let dir = package();
    let harness = "<!--kio {harness=demo placeholder=\"TOKEN\"}\nmod sample;\nfn broken() -> ! { TOKEN }\n-->\n";
    let page = "docs/example.md";
    let text = format!("{harness}```kio {{@demo}}\n()\n```\n");
    let err = check(dir.path(), page, &text, 70);
    assert!(
        err.contains("docs/example.md:6:1: error[type-error]"),
        "{err}"
    );
    assert!(err.contains("3 | fn broken() -> ! { TOKEN }"), "{err}");
    let text = format!(
        "{harness}```kio {{@demo placeholder={{\"…\":\"();\\n()\"}}}}\n…; missing()\n```\n"
    );
    let err = check(dir.path(), page, &text, 70);
    assert!(
        err.contains("docs/example.md:6:4: error[name-resolution-error]"),
        "{err}"
    );
    let text = "```kio\nbridge { a; }\nbuild { broken; }\nmod a;\n```\n";
    let err = check(dir.path(), page, text, 70);
    assert!(
        err.contains("docs/example.md:3:9: error[parse-error]"),
        "{err}"
    );
}

#[test]
fn kiodoc_resolves_each_support_file_to_its_own_source() {
    let dir = package();
    let page = "docs/example.md";
    let text = "<!--kio {file}\nmod utils;\npub fn broken() -> ! { () }\n-->\n<!--kio {harness=main file placeholder=\"TOKEN\"}\nmod sample;\nTOKEN\n-->\n```kio {@main}\npub fn one() { () }\n```\n";
    let err = check(dir.path(), page, text, 70);
    assert!(
        err.contains("docs/example.md:3:24: error[type-error]"),
        "{err}"
    );
    let provider = dir.path().join("support/lib.kio");
    fs::write(&provider, "mod lib;\nfn hidden() { () }\n").unwrap();
    let text = "```kio\nmod script;\nimport lib { fn hidden }\npub fn run() { hidden() }\n```\n";
    let err = check(dir.path(), page, text, 70);
    assert!(
        err.contains("docs/example.md:3:1: error[import-error]"),
        "{err}"
    );
    assert!(err.contains("--> support/lib.kio:2:1"), "{err}");
    assert!(
        err.contains("2 | fn hidden()") && err.contains("is declared here"),
        "{err}"
    );
    fs::write(&provider, "mod lib;\npub fn hidden() { () }\n").unwrap();
    assert!(check(dir.path(), page, text, 0).is_empty());
}
