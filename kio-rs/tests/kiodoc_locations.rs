#![cfg(all(feature = "surface", feature = "cli"))]

mod support;

use std::{fs, path::Path, process::Command};
use support::test_binary;
use tempfile::TempDir;

fn package() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for child in ["docs", "support", "src"] {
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
fn snippet_verdict_uses_the_current_scratch_layout() {
    let dir = package();
    let root = dir.path();
    for child in ["distinct", "conflicting"] {
        fs::create_dir(root.join(child)).unwrap();
    }
    // From <parent>/<scratch>/, ../one and ../../conflicting/one
    // coincide exactly when the parent is named conflicting.
    let run = |parent: &str, build: &str, attr: &str| {
        let tmp = root.join(parent);
        let source = format!("```kio{attr}\n{build}\nmod sample;\npub fn ping() {{ () }}\n```\n");
        fs::write(root.join("docs/example.md"), source).unwrap();
        let output = Command::new(test_binary!("kio"))
            .current_dir(root)
            .env("TMPDIR", &tmp)
            .env("TMP", &tmp)
            .env("TEMP", &tmp)
            .env("NO_COLOR", "1")
            .env("KIO_DEBUG_DOC_CACHE", "1")
            .args(["doc", "check", "docs/example.md"])
            .output()
            .unwrap();
        (
            output.status.code().unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    };
    let targets =
        r#"build { target js { out "../one" }; target rust { out "../../conflicting/one" } }"#;
    let docs = r#"build { docs { md_src "../one"; md_out "../../conflicting/one" } }"#;
    let reject = " {check_exit_code=11}";
    let results = [
        run("distinct", targets, ""),
        run("conflicting", targets, ""),
        run("conflicting", docs, reject),
        run("distinct", docs, reject),
    ];
    assert_eq!(
        results.each_ref().map(|r| r.0),
        [0, 70, 0, 70],
        "{results:#?}"
    );
    assert!(
        results[1].1.contains("conflicting output directories"),
        "{results:#?}"
    );
    assert!(
        results[3].1.contains("exited 0 but 11 was expected"),
        "{results:#?}"
    );

    let plain = "build { cache () }";
    assert_eq!(run("distinct", plain, "").0, 0);
    let (code, report) = run("conflicting", plain, "");
    assert_eq!(code, 0, "{report}");
    assert!(report.contains("kiodoc-cache: hit"), "{report}");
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
    let err = check(dir.path(), "src/sample.kio", &text, 70);
    assert!(
        err.contains("src/sample.kio:4:1: doc-comment snippet"),
        "{err}"
    );
    assert!(
        err.contains("src/sample.kio:5:22: error[name-resolution-error]"),
        "{err}"
    );
    assert!(err.contains("5 |   /// let _invalid = missing();"), "{err}");
    assert!(err.contains("--- assembled program ---"), "{err}");
    let repaired = text.replace("missing()", "foo()");
    assert!(check(dir.path(), "src/sample.kio", &repaired, 0).is_empty());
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

fn dependency_package() -> TempDir {
    let dir = package();
    fs::write(
        dir.path().join("money.dep.kio"),
        "dep money; source { path \"../other/other.pkg.kio\"; }\n",
    )
    .unwrap();
    for child in ["deps/remapped/money", "deps/orig/money", "support/money"] {
        fs::create_dir_all(dir.path().join(child)).unwrap();
    }
    dir
}

const USE_RATE: &str =
    "```kio\nmod script;\nimport money/api { fn rate }\npub fn run() { rate() }\n```\n";

#[test]
fn kiodoc_locates_the_remapped_provider_and_rechecks_after_dependency_removal() {
    let dir = dependency_package();
    let root = dir.path();
    let page = "docs/example.md";
    let provider = root.join("deps/remapped/money/api.kio");
    let public = "mod money/api;\npub fn rate() { () }\n";
    fs::write(root.join("deps/orig/money/api.kio"), public).unwrap();
    fs::write(root.join("support/money/api.kio"), public).unwrap();
    fs::write(&provider, "mod money/api;\nfn rate() { () }\n").unwrap();
    let err = check(root, page, USE_RATE, 70);
    assert!(
        err.contains("docs/example.md:3:1: error[import-error]"),
        "{err}"
    );
    assert!(err.contains("--> deps/remapped/money/api.kio:2:1"), "{err}");
    fs::write(&provider, public).unwrap();
    assert!(check(root, page, USE_RATE, 0).is_empty());
    fs::remove_file(root.join("money.dep.kio")).unwrap();
    fs::write(
        root.join("support/money/api.kio"),
        "mod money/api;\nfn rate() { () }\n",
    )
    .unwrap();
    let err = check(root, page, USE_RATE, 70);
    assert!(err.contains("--> support/money/api.kio:2:1"), "{err}");
}

#[test]
fn kiodoc_cannot_overwrite_a_remapped_module_with_a_local_one() {
    let dir = dependency_package();
    let root = dir.path();
    let page = "docs/example.md";
    let public = "mod money/api;\npub fn rate() { () }\n";
    fs::write(root.join("deps/remapped/money/api.kio"), public).unwrap();
    assert!(check(root, page, USE_RATE, 0).is_empty());
    fs::create_dir(root.join("src/money")).unwrap();
    fs::write(root.join("src/money/api.kio"), public).unwrap();
    let err = check(root, page, USE_RATE, 70);
    assert!(
        err.contains("src/money/api.kio") && err.contains("deps/remapped/money/api.kio"),
        "{err}"
    );
    let unrelated = "```kio\nmod script;\npub fn run() { () }\n```\n";
    assert!(check(root, page, unrelated, 0).is_empty());
}

#[test]
fn kiodoc_checks_bridge_globs_in_the_full_package_before_isolating_examples() {
    let dir = package();
    let root = dir.path();
    let manifest = root.join("sample.pkg.kio");
    let config = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, format!("{config}bridge {{ sample; other; }}\n")).unwrap();
    fs::write(root.join("src/other.kio"), "mod other;\n").unwrap();
    let source = "mod sample;\n/// ```kio {@}\n/// local()\n/// ```\nfn local() { () }\n";
    assert!(check(root, "src/sample.kio", source, 0).is_empty());
    let err = check(
        root,
        "src/sample.kio",
        &source.replace("/// local()", "/// missing()"),
        70,
    );
    assert!(
        err.contains("src/sample.kio:3:5: error[name-resolution-error]"),
        "{err}"
    );
}

#[test]
fn kiodoc_comment_examples_use_the_owner_manifest_at_any_depth() {
    let dir = dependency_package();
    let root = dir.path();
    let path = "deps/remapped/money/api.kio";
    let source = "mod money/api;\n/// ```kio {@}\n/// ()\n/// ```\npub fn rate() { () }\n";
    let manifest = root.join("sample.pkg.kio");
    let config = fs::read_to_string(&manifest).unwrap();
    fs::write(
        &manifest,
        format!("{config}bridge {{ money/api; other; }}\n"),
    )
    .unwrap();
    fs::write(root.join("src/other.kio"), "mod other;\n").unwrap();
    assert!(check(root, path, source, 0).is_empty());
    fs::rename(root.join("src/other.kio"), root.join("support/other.kio")).unwrap();
    let err = check(root, path, source, 70);
    assert!(
        err.contains("sample.pkg.kio:2:") && err.contains("other"),
        "{err}"
    );
    let negative = source.replace("{@}", "{@ check_exit_code=20}");
    let err = check(root, path, &negative, 70);
    assert!(
        err.contains("sample.pkg.kio:2:") && err.contains("other"),
        "{err}"
    );
    assert!(check(root, "docs/example.md", USE_RATE, 0).is_empty());
}

#[test]
fn malformed_module_headers_cannot_turn_examples_into_metadata() {
    let dir = package();
    for suffix in ["sig", "lock", "dep", "pkg"] {
        let text = format!("…\n```kio\nmod demo.{suffix};\nfn broken() -> ! {{ () }}\n```\n");
        let page = "docs/example.md";
        let err = check(dir.path(), page, &text, 70);
        assert!(
            err.contains("docs/example.md:3:") && err.contains("error[parse-error]"),
            "{err}"
        );
        let expected = text.replace("```kio", "```kio {check_exit_code=11}");
        assert!(check(dir.path(), page, &expected, 0).is_empty());
    }
}

#[test]
fn examples_use_module_tokens_to_determine_the_path() {
    let dir = package();
    for header in [
        "mod a / b;",
        "mod\ta/b;",
        "mod a/\nb;",
        "mod a // before; separator\n/ b;",
    ] {
        let text = format!("```kio\n{header}\nfn good() {{ () }}\n```\n");
        assert!(check(dir.path(), "docs/example.md", &text, 0).is_empty());
    }
}
