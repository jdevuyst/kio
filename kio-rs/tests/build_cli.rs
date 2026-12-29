//! End-to-end tests for `kio build` workspace discovery and target selection.
//!
//! These use the real `kio` and `kio-prime` binaries because the contract is
//! the CLI-to-filesystem route: package discovery, independent output roots,
//! and unsupported-target selection cannot be proved by an emitter unit test.

#![cfg(all(feature = "surface", feature = "prime", feature = "cli"))]

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use support::test_binary;

use tempfile::TempDir;

fn binaries() -> [(&'static str, PathBuf); 2] {
    [
        ("kio", test_binary!("kio")),
        ("kio-prime", test_binary!("kio-prime")),
    ]
}

#[test]
fn build_help_names_the_invoked_compiler_and_the_offline_reader() {
    let dir = TempDir::new().unwrap();
    for (name, binary) in binaries() {
        let result = run(&binary, dir.path(), &["build", "--help"]);
        assert_success(name, &result);
        let help = String::from_utf8(result.stdout).unwrap();
        assert!(help.starts_with(&format!("Usage: {name} build ")), "{help}");
        assert!(help.contains("kio manual cat specs/cli.md"), "{help}");
        assert!(!help.contains("kio-prime manual"), "{help}");
        assert!(!help.contains('\x1b'));
    }
}

#[test]
fn shared_command_examples_name_the_invoked_compiler() {
    let dir = TempDir::new().unwrap();
    for (name, binary) in binaries() {
        for (page, example) in [
            ("clean", "cache clear"),
            ("clean build", "build"),
            ("clean dep", "dep fetch"),
            ("dep", "clean dep --dry-run"),
        ] {
            let mut args: Vec<_> = page.split_whitespace().collect();
            args.push("--help");
            let result = run(&binary, dir.path(), &args);
            assert_success(name, &result);
            let help = String::from_utf8(result.stdout).unwrap();
            assert!(help.contains(&format!("`{name} {example}`")), "{help}");
            assert!(help.contains("kio manual cat specs/cli.md"), "{help}");
        }
    }
}

fn write(path: &Path, contents: &str) {
    fs::create_dir_all(path.parent().expect("fixture file has a parent"))
        .expect("create fixture directory");
    fs::write(path, contents).expect("write fixture file");
}

fn run(binary: &Path, cwd: &Path, args: &[&str]) -> Output {
    Command::new(binary)
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap_or_else(|error| panic!("run `{}`: {error}", args.join(" ")))
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success(),
        "{label} failed: status={:?}\nstdout={}\nstderr={}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

#[test]
fn build_comparison_errors_take_precedence_over_differences() {
    for (name, binary) in binaries() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        write_skip_package(&root.join("a"), "a", r#"target js { out "out/js" }"#);
        write_skip_package(
            &root.join("b"),
            "b",
            r#"target unsupported { out "out/b" }"#,
        );
        let result = run(&binary, root, &["build", "--check"]);
        assert_eq!(result.status.code(), Some(40), "{name} {result:?}");
        assert!(!root.join("a/out").exists());
        assert!(!root.join("b/out").exists());
    }
}

fn expect_differences(output: &Output, words: &[&str]) {
    let report = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.status.code(), Some(41), "{report}");
    for word in words {
        assert!(report.contains(word), "{report} should mention {word}");
    }
}

#[test]
fn build_comparison_preserves_the_selected_outputs() {
    for (name, binary) in binaries() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        write_skip_package(
            root,
            "app",
            r#"
            target js { out "generated/js" };
            target kio-prime { out "generated/prime" }
        "#,
        );
        expect_differences(
            &run(&binary, root, &["build", "--check", "js"]),
            &["missing", "generated", "js"],
        );
        assert!(!root.join("generated").exists());
        assert_success(name, &run(&binary, root, &["build"]));
        assert_success(name, &run(&binary, root, &["build", "--check"]));
        let extra = root.join("generated/js/sub/extra.txt");
        write(&extra, "user");
        assert_success(
            name,
            &run(&binary, root, &["build", "kio-prime", "--check"]),
        );
        let output = root.join("generated/js");
        let file = fs::read_dir(&output)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.is_file() && p.extension().is_some())
            .min()
            .unwrap();
        write(&file, "old");
        let compare = || {
            run(
                &binary,
                root,
                &["build", "--package", "app", "--check", "js"],
            )
        };
        expect_differences(
            &compare(),
            &[
                "changed",
                "extra",
                "extra.txt",
                file.file_name().unwrap().to_str().unwrap(),
            ],
        );
        assert_eq!(fs::read(&file).unwrap(), b"old");
        fs::remove_file(&file).unwrap();
        expect_differences(&compare(), &["missing", "extra.txt"]);
        assert!(!file.exists());
        assert_eq!(fs::read(&extra).unwrap(), b"user");
        assert_eq!(
            run(&binary, root, &["build", "--check", "absent"])
                .status
                .code(),
            Some(40)
        );
    }
}

#[cfg(unix)]
#[test]
fn compare_reports_links_without_entering_them() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let binary = test_binary!("kio");
    write_skip_package(root, "app", r#"target js { out "out/js/" }"#);
    assert_success("build", &run(&binary, root, &["build"]));
    std::os::unix::fs::symlink(root, root.join("out/js/cycle")).unwrap();
    let diff = run(&binary, root, &["build", "--check"]);
    expect_differences(&diff, &["extra", "cycle"]);
    assert_eq!(String::from_utf8(diff.stdout).unwrap().lines().count(), 1);
    assert!(root.join("out/js/cycle").is_symlink());
}

#[test]
fn doc_build_validates_each_packages_own_sources_in_a_workspace() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let binary = test_binary!("kio");
    let package = root.join("app");
    write_skip_package(&package, "app", r#"docs { md_src "docs" }"#);
    let markdown = "docs/guide.md";
    let module = "src/main.kio";
    let valid_md = "# Guide\n";
    let valid_module = "mod main;\nfn empty() -> . { () }\n";
    let bad_md = "```kio {bad_md}\n()\n```\n";
    let bad_module = "mod main;\n/// See [`bad_comment`].\nfn empty() -> . { () }\n";

    write(&root.join(markdown), valid_md);
    write(&root.join(module), valid_module);
    for (md, source, marker) in [
        (bad_md, valid_module, "bad_md"),
        (valid_md, bad_module, "bad_comment"),
    ] {
        write(&package.join(markdown), md);
        write(&package.join(module), source);
        for cwd in [package.as_path(), root] {
            let result = run(&binary, cwd, &["doc", "build"]);
            assert_eq!(result.status.code(), Some(70), "{cwd:?} {result:?}");
            assert!(
                String::from_utf8_lossy(&result.stderr).contains(marker),
                "{result:?}"
            );
            assert!(!package.join("out").exists());
        }
    }
    write(
        &package.join(module),
        "mod main;\npub fn hello() -> . { () }\n",
    );
    write(&package.join(markdown), "See [`hello`].\n");
    write(&package.join("docs/topic/sub/intro.md"), "See [`hello`].\n");
    write(&root.join(markdown), bad_md);
    write(&root.join(module), bad_module);
    assert_success("workspace", &run(&binary, root, &["doc", "build"]));
    assert!(package.join("out/docs/index.html").is_file());
}

#[test]
fn doc_build_requires_disjoint_trees_before_writing_or_comparing() {
    let binary = test_binary!("kio");
    for (md, html, markdown) in [
        (".", "out/docs", "../book"),
        (".", "../site", "book"),
        ("guide", "guide", "book"),
        ("guide/sub", "guide", "book"),
        ("guide", "site", "site/book"),
        ("guide", "site/inner", "site"),
        ("guide", "site", "other/../site"),
    ] {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("package");
        let input = root.join(md).join("intro.md");
        write(&input, "# Kept\n");
        write(
            &root.join("app.pkg.kio"),
            &format!(
                r#"pkg app; build {{ cache (); docs {{ md_src "{md}"; html_out "{html}"; md_out "{markdown}" }} }}"#
            ),
        );
        for flags in [
            &["doc", "build", "--check"][..],
            &["doc", "build", "--format=html"],
            &["doc", "build"],
        ] {
            let result = run(&binary, &root, flags);
            assert_eq!(
                result.status.code(),
                Some(40),
                "{md} {html} {markdown} {result:?}"
            );
            assert!(
                String::from_utf8_lossy(&result.stderr).contains("overlap"),
                "{result:?}"
            );
            assert_eq!(fs::read_to_string(&input).unwrap(), "# Kept\n");
            assert!(!root.join(html).join("index.html").exists());
            assert!(!root.join(markdown).join("index.md").exists());
        }
    }
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("package");
    write(
        &root.join("app.pkg.kio"),
        r#"pkg app; build { cache (); docs { md_src "."; html_out "../site"; md_out "../book" } }"#,
    );
    write(&root.join("intro.md"), "# Kept\n");
    assert_success("sibling outputs", &run(&binary, &root, &["doc", "build"]));
    assert!(tmp.path().join("site/intro.html").is_file());
    assert!(tmp.path().join("book/intro.md").is_file());
}

#[test]
fn build_protects_the_declared_markdown_tree_even_without_kio_files() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    write(
        &root.join("app.pkg.kio"),
        r#"pkg app; build { cache (); docs { md_src "guide" }; target js { out "guide/sub" } }"#,
    );
    write(
        &root.join("src/main.kio"),
        "mod main;\npub fn hello() -> . { () }\n",
    );
    let input = root.join("guide/sub/intro.md");
    write(&input, "# Kept\n");
    for flags in [&["build", "--check"][..], &["build"]] {
        let result = run(&test_binary!("kio"), root, flags);
        assert_eq!(result.status.code(), Some(40), "{result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("overlap"),
            "{result:?}"
        );
        assert_eq!(fs::read_to_string(&input).unwrap(), "# Kept\n");
    }
}

#[test]
fn declared_output_conflicts_cross_command_boundaries_without_creating_directories() {
    let binary = test_binary!("kio");
    for out in ["guide/sub", "site", "site/sub", "book", "book/inner"] {
        let temp = TempDir::new().unwrap();
        let root = temp.path();
        write(
            &root.join("app.pkg.kio"),
            &format!(
                r#"pkg app; build {{ cache (); docs {{ md_src "guide"; html_out "site"; md_out "book" }}; target js {{ out "{out}" }} }}"#
            ),
        );
        write(&root.join("guide/intro.md"), "# Original\n");
        for args in [
            &["check"][..],
            &["test"],
            &["doc", "fmt", "--check"],
            &["doc", "check"],
            &["doc", "build", "--format=html"],
            &["build", "js"],
            &["doc", "build", "--check"],
        ] {
            let result = run(&binary, root, args);
            assert!(!result.status.success(), "{out} {args:?}: {result:?}");
            assert!(
                String::from_utf8_lossy(&result.stderr).contains("overlap"),
                "{out} {args:?}: {result:?}"
            );
            assert!(
                !root.join("site").exists()
                    && !root.join("book").exists()
                    && !root.join("guide/sub").exists()
            );
        }
        assert_success(
            "format invalid layout",
            &run(&binary, root, &["fmt", "app.pkg.kio"]),
        );
    }
}

#[test]
fn declared_output_aliases_follow_the_native_filesystem_in_both_builders() {
    for command in [&["build", "js"][..], &["doc", "build", "--format=html"]] {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        fs::create_dir(root.join("Site")).unwrap();
        let same = root.join("site").exists();
        fs::remove_dir(root.join("Site")).unwrap();
        write(
            &root.join("app.pkg.kio"),
            r#"pkg app; build { cache (); docs { md_src "guide"; html_out "Site" }; target js { out "site" } }"#,
        );
        write(&root.join("guide/intro.md"), "# Hello\n");
        let binary = test_binary!("kio");
        assert_success("read-only", &run(&binary, root, &["check"]));
        assert!(!root.join("Site").exists() && !root.join("site").exists());
        let result = run(&binary, root, command);
        if same {
            assert_build_rejected("alias", &result, "overlap");
            assert!(!root.join("site").exists());
        } else {
            assert_success("distinct", &result);
        }
    }
}

#[cfg(unix)]
#[test]
fn terminal_output_links_protect_their_entries_and_their_referents() {
    use std::os::unix::fs::symlink;

    let binary = test_binary!("kio");
    for (build, clean, doc) in [
        (["build", "js"], ["clean", "build"], false),
        (["doc", "build"], ["clean", "doc"], true),
    ] {
        for parent in ["guide", "cache", "support", "other", "allowed"] {
            let temp = TempDir::new().unwrap();
            let root = temp.path();
            let link = root.join(parent).join("preview");
            write(&root.join("guide/intro.md"), "# Original\n");
            write(&root.join("landing/keep"), "unchanged");
            fs::create_dir(root.join("support")).unwrap();
            fs::create_dir_all(root.join(parent)).unwrap();
            symlink(parent, root.join("via")).unwrap();
            symlink("../landing", &link).unwrap();
            let (html, js) = if doc {
                ("via/preview/", "other")
            } else {
                ("other", "via/preview/")
            };
            write(
                &root.join("app.pkg.kio"),
                &format!(
                    r#"pkg app; build {{
                        cache "cache";
                        docs {{ md_src "guide"; support "support"; html_out "{html}" }};
                        target js {{ out "{js}" }}
                    }}"#
                ),
            );
            write(&root.join("src/app.kio"), "mod app; pub fn run() { () }");
            if parent == "allowed" {
                assert_success("allowed link", &run(&binary, root, &build));
                assert!(!link.is_symlink() && link.join(".kio-generated").is_file());
                assert!(root.join("via").is_symlink());
            } else {
                for args in [build, clean] {
                    assert_build_rejected(parent, &run(&binary, root, &args), "overlap");
                    assert_eq!(fs::read_link(&link).unwrap(), Path::new("../landing"));
                }
            }
            assert_eq!(
                fs::read_to_string(root.join("landing/keep")).unwrap(),
                "unchanged"
            );
            assert_eq!(fs::read_dir(root.join("landing")).unwrap().count(), 1);
            assert_eq!(
                fs::read_to_string(root.join("guide/intro.md")).unwrap(),
                "# Original\n"
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn replacing_an_output_cannot_remove_a_link_needed_to_reach_another_tree() {
    use std::os::unix::fs::symlink;

    let binary = test_binary!("kio");
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    let package = |js: &str, prime: &str| {
        write(
            &root.join("app.pkg.kio"),
            &format!(
                r#"pkg app; build {{
                    target js {{ out "{js}" }};
                    target kio-prime {{ out "{prime}" }}
                }}"#
            ),
        );
    };
    package("site", "other");
    write(&root.join("src/app.kio"), "mod app; pub fn run() { () }");
    assert_success("seed", &run(&binary, root, &["build", "js"]));
    let site = root.join("site");
    let outside = root.join("outside");
    fs::create_dir(&outside).unwrap();
    symlink("../outside", site.join("link")).unwrap();
    symlink("site/link", root.join("alias")).unwrap();
    symlink("..", site.join("back")).unwrap();
    let marker = fs::read(site.join(".kio-generated")).unwrap();
    for (js, prime) in [
        ("site", "site/link/child"),
        ("site", "alias/child"),
        ("site/back/site", "other"),
    ] {
        package(js, prime);
        for command in [&["build"][..], &["clean", "build"]] {
            assert_build_rejected(js, &run(&binary, root, command), "conflicting output");
            assert_eq!(fs::read(site.join(".kio-generated")).unwrap(), marker);
            assert!(site.join("link").is_symlink() && site.join("back").is_symlink());
            // A broken access path could split the marker from the generated files.
            assert!(!outside.join("child").exists() && !site.join("link/child").exists());
        }
    }

    package("alias/js", "alias/prime");
    assert_success("shared parent", &run(&binary, root, &["build"]));
    for path in [
        "js/.kio-generated",
        "js/app.js",
        "prime/.kio-generated",
        "prime/src/app.kio",
    ] {
        assert!(outside.join(path).is_file(), "{path}");
    }
    package("site", "site/../sibling");
    assert_success("normalized siblings", &run(&binary, root, &["build"]));
    assert!(root.join("sibling/src/app.kio").is_file());
}

#[cfg(unix)]
#[test]
fn output_preflight_protects_every_link_in_a_source_chain() {
    use std::os::unix::fs::symlink;

    let binary = test_binary!("kio");
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    write(
        &root.join("app.pkg.kio"),
        r#"pkg app; build { target js { out "site" } }"#,
    );
    write(&root.join("src/app.kio"), "mod app; pub fn run() { () }");
    assert_success("seed", &run(&binary, root, &["build", "js"]));
    let source = "mod api; pub fn keep() { () }";
    write(&root.join("data"), source);
    symlink("../data", root.join("site/link")).unwrap();
    symlink("../site/link", root.join("src/api.kio")).unwrap();
    for command in [["build", "js"], ["clean", "build"]] {
        assert_build_rejected("input", &run(&binary, root, &command), "input `");
        assert_eq!(
            fs::read_to_string(root.join("src/api.kio")).unwrap(),
            source
        );
    }
}

#[test]
fn published_kio_assets_do_not_join_the_program() {
    let binary = test_binary!("kio");
    for (output, owner) in [("site", "app"), ("../neighbor/site", "neighbor")] {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("app");
        let owner_dir = temp.path().join(owner);
        write(
            &root.join("app.pkg.kio"),
            &format!(
                r#"pkg app; build {{ docs {{ md_src "../guide"; md_out "markdown"; html_out "{output}" }} }}"#
            ),
        );
        write(
            &temp.path().join("neighbor/neighbor.pkg.kio"),
            "pkg neighbor;",
        );
        write(&temp.path().join("guide/intro.md"), "# Intro\n");
        write(
            &temp.path().join("guide/_assets/example.kio"),
            "mod example;",
        );
        write(
            &owner_dir.join("src/example.kio"),
            "mod example; pub fn keep() { () }",
        );
        assert_success("check before", &run(&binary, &owner_dir, &["check"]));
        let result = run(&binary, &root, &["doc", "build"]);
        assert_success(output, &result);
        assert_eq!(
            fs::read_to_string(root.join(output).join("_assets/example.kio")).unwrap(),
            "mod example;"
        );
        assert_success("check after", &run(&binary, &owner_dir, &["check"]));
        assert_success(
            "Markdown only",
            &run(&binary, &root, &["doc", "build", "--format=md"]),
        );
    }
}

#[test]
fn published_trees_preserve_neighboring_package_modules() {
    let binary = test_binary!("kio");
    for (folder, build, clean) in [
        ("site", ["doc", "build"], ["clean", "doc"]),
        ("lib", ["build", "js"], ["clean", "build"]),
    ] {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("app");
        let neighbor = temp.path().join("neighbor");
        write(
            &root.join("app.pkg.kio"),
            r#"pkg app; build { target js { out "../neighbor/src/lib" }; docs { md_src "guide"; html_out "../neighbor/src/site" } }"#,
        );
        write(&root.join("src/main.kio"), "mod main; pub fn run() { () }");
        write(&root.join("guide/intro.md"), "# Intro\n");
        assert_success("seed", &run(&binary, &root, &build));
        // The neighboring package appeared after this output was created.
        write(&neighbor.join("neighbor.pkg.kio"), "pkg neighbor;");
        let input = neighbor.join("src").join(folder).join("page.kio");
        let text = format!("mod {folder}/page; pub fn keep() {{ () }}");
        write(&input, &text);
        assert_success("check before", &run(&binary, &neighbor, &["check"]));
        for args in [&clean[..], &build[..]] {
            assert_build_rejected(folder, &run(&binary, &root, args), "page.kio");
            assert_eq!(fs::read_to_string(&input).unwrap(), text);
        }
        assert_success("check after", &run(&binary, &neighbor, &["check"]));
    }
}

#[cfg(unix)]
#[test]
fn cleanup_preserves_the_link_that_marks_a_nested_package() {
    let binary = test_binary!("kio");
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    write(
        &root.join("app.pkg.kio"),
        r#"pkg app; build { docs { md_src "guide"; html_out "site" } }"#,
    );
    write(&root.join("guide/intro.md"), "# Intro\n");
    assert_success("seed", &run(&binary, root, &["doc", "build"]));
    write(&root.join("site/body"), "pkg p;");
    write(&root.join("src/out/page.kio"), "mod page;");
    std::os::unix::fs::symlink("../../site/body", root.join("src/out/p.pkg.kio")).unwrap();
    assert_success("check before", &run(&binary, root, &["check"]));
    for args in [["clean", "doc"], ["doc", "build"]] {
        assert_build_rejected("nested package", &run(&binary, root, &args), "p.pkg.kio");
        assert!(root.join("site/body").is_file());
    }
    assert_success("check after", &run(&binary, root, &["check"]));
}

#[test]
fn neighbor_docs_must_survive_another_packages_output_cleanup() {
    let binary = test_binary!("kio");
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("app");
    let neighbor = temp.path().join("neighbor");
    write(
        &root.join("app.pkg.kio"),
        r#"pkg app; build { target js { out "../neighbor/site" } }"#,
    );
    write(&root.join("src/main.kio"), "mod main; pub fn keep() { () }");
    assert_success("seed", &run(&binary, &root, &["build", "js"]));
    write(
        &neighbor.join("neighbor.pkg.kio"),
        r#"pkg neighbor; build { docs { md_src "site"; html_out "rendered" } }"#,
    );
    let intro = neighbor.join("site/intro.md");
    write(&intro, "# Introduction");
    for args in [["clean", "build"], ["build", "js"]] {
        assert_build_rejected("neighboring docs", &run(&binary, &root, &args), "site");
        assert!(intro.is_file());
    }
}

#[cfg(unix)]
#[test]
fn linked_package_boundary_in_doc_support_survives_clean() {
    let binary = test_binary!("kio");
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("app");
    let examples = temp.path().join("examples");
    write(
        &root.join("app.pkg.kio"),
        r#"pkg app; build { docs { md_src "guide"; support "../examples"; html_out "site" } }"#,
    );
    write(&root.join("guide/intro.md"), "# Intro\n");
    write(&examples.join("main.kio"), "mod main;");
    assert_success("seed", &run(&binary, &root, &["doc", "build"]));
    write(&root.join("site/body"), "pkg p;");
    write(&examples.join("sub/page.kio"), "mod page;");
    std::os::unix::fs::symlink("../../app/site/body", examples.join("sub/p.pkg.kio")).unwrap();
    assert_build_rejected(
        "nested support",
        &run(&binary, &root, &["clean", "doc"]),
        "p.pkg.kio",
    );
    assert!(root.join("site/body").is_file());
}

#[cfg(unix)]
#[test]
fn doc_publication_and_cleanup_protect_a_module_read_by_check() {
    let binary = test_binary!("kio");
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    write(
        &root.join("app.pkg.kio"),
        r#"pkg app; build { docs { md_src "guide"; html_out "site" } }"#,
    );
    write(&root.join("guide/intro.md"), "# Intro\n");
    assert_success("seed", &run(&binary, root, &["doc", "build"]));
    let input = root.join("site/page.kio");
    let text = "mod page; pub fn keep() { () }";
    fs::create_dir(root.join("src")).unwrap();
    let link = root.join("src/page.kio");
    std::os::unix::fs::symlink("../site/page.kio", &link).unwrap();
    write(&input, text);
    assert_success("check before", &run(&binary, root, &["check"]));
    for args in [
        &["doc", "build"][..],
        &["clean", "doc", "--dry-run"],
        &["clean", "doc"],
    ] {
        assert_build_rejected("protect module", &run(&binary, root, args), "page.kio");
        assert_eq!(fs::read_to_string(&input).unwrap(), text);
    }
    assert_success("check after", &run(&binary, root, &["check"]));
    fs::remove_file(link).unwrap();
    fs::remove_file(input).unwrap();
    write(&root.join("site/stale.sig.kio"), "obsolete");
    assert_success("clean", &run(&binary, root, &["clean", "doc"]));
    assert!(!root.join("site").exists());
}

#[test]
fn external_documentation_output_can_contain_kio_files() {
    let binary = test_binary!("kio");
    let temp = TempDir::new().unwrap();
    let root = &temp.path().join("app");
    write(
        &root.join("app.pkg.kio"),
        r#"pkg app; build { docs { md_src "../guide"; html_out "../site" } }"#,
    );
    write(&root.join("../guide/intro.md"), "# Intro\n");
    write(&root.join("../guide/_assets/example.kio"), "mod example;");
    let build = ["doc", "build"];
    assert_success("seed", &run(&binary, root, &build));
    let asset = root.join("../site/_assets/example.kio");
    assert!(asset.exists());
    let extra = root.join("../site/stale.sig.kio");
    write(&extra, "obsolete");
    assert_success(
        "preview",
        &run(&binary, root, &["clean", "doc", "--dry-run"]),
    );
    assert!(extra.exists());
    assert_success("rebuild", &run(&binary, root, &build));
    assert!(asset.exists());
    assert!(!extra.exists());
    assert_success("clean", &run(&binary, root, &["clean", "doc"]));
    assert!(!root.join("../site").exists());
    assert!(root.join("../guide/_assets/example.kio").exists());
}

#[cfg(unix)]
#[test]
fn asset_root_must_not_be_activated_by_publication() {
    use std::os::unix::fs::symlink;
    let binary = test_binary!("kio");
    for target in ["../site", "../site/_assets"] {
        let temp = TempDir::new().unwrap();
        let root = temp.path();
        write(
            &root.join("app.pkg.kio"),
            r#"pkg app; build { docs { md_src "guide"; html_out "site" } }"#,
        );
        write(&root.join("guide/intro.md"), "# Intro\n");
        symlink(target, root.join("guide/_assets")).unwrap();
        assert_build_rejected(target, &run(&binary, root, &["doc", "build"]), "input");
        assert!(!root.join("site").exists());
    }
}

#[cfg(unix)]
#[test]
fn asset_cycles_only_prevent_copying_assets() {
    use std::os::unix::fs::symlink;
    let binary = test_binary!("kio");
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    write(
        &root.join("app.pkg.kio"),
        r#"pkg app; build {
        docs { md_src "guide"; html_out "site"; md_out "book" };
        target js { out "generated" }
    }"#,
    );
    write(&root.join("src/app.kio"), "mod app; pub fn keep() { () }");
    write(&root.join("guide/intro.md"), "# Intro\n");
    let assets = root.join("guide/_assets");
    write(&assets.join("photos/cover.txt"), "image");
    symlink("photos", assets.join("covers")).unwrap();
    let html = ["doc", "build", "--format=html"];
    assert_success("seed", &run(&binary, root, &html));
    for folder in ["photos", "covers"] {
        assert_eq!(
            fs::read_to_string(root.join("site/_assets").join(folder).join("cover.txt")).unwrap(),
            "image"
        );
    }
    let extra = root.join("site/keep");
    write(&extra, "keep");
    symlink("..", assets.join("photos/loop")).unwrap();
    for command in [
        &["build", "js"][..],
        &["build", "js", "--check"],
        &["clean", "build"],
        &["doc", "build", "--format=md"],
    ] {
        assert_success(&format!("{command:?}"), &run(&binary, root, command));
    }
    assert_build_rejected("cycle", &run(&binary, root, &html), "cycle");
    assert!(extra.exists());
    assert_success("clean", &run(&binary, root, &["clean", "doc"]));
}

#[cfg(unix)]
#[test]
fn markdown_reference_inputs_survive_build_and_cleanup() {
    use std::os::unix::fs::symlink;
    for (name, binary) in binaries() {
        for (kind, folder, build) in [
            ("doc", "site", ["doc", "build"]),
            ("build", "generated", ["build", "js"]),
        ] {
            if name == "kio-prime" && kind == "doc" {
                continue;
            }
            for input in [
                "../guide/src/api.kio",
                "../guide/p.pkg.kio",
                "src/local.kio",
            ] {
                let temp = TempDir::new().unwrap();
                let root = temp.path().join("project");
                write(
                    &root.join("app.pkg.kio"),
                    r#"pkg app; build {
                    docs { md_src "../guide"; html_out "site" };
                    target js { out "generated" }
                }"#,
                );
                write(&root.join("src/app.kio"), "mod app; pub fn run() { () }");
                write(&root.join("src/.kio-generated"), "");
                write(&root.join("src/local.kio"), "mod local;");
                write(
                    &root.join("../guide/intro.md"),
                    "# First\n\nSee [`keep`].\n",
                );
                write(&root.join("../guide/p.pkg.kio"), "pkg p; bridge { api; }");
                write(
                    &root.join("../guide/src/api.kio"),
                    "mod api; pub fn keep() { () }",
                );
                assert_success("seed", &run(&binary, &root, &build));
                let link = root.join(input);
                let original = root.join("original");
                fs::rename(&link, &original).unwrap();
                let hop = root.join(folder).join("hop");
                symlink(&original, &hop).unwrap();
                symlink(&hop, &link).unwrap();
                for command in [&["clean", kind, "--dry-run"][..], &build, &["clean", kind]] {
                    let label = format!("{name} {command:?} {input}");
                    assert_build_rejected(&label, &run(&binary, &root, command), "input");
                    assert_eq!(fs::read(&link).unwrap(), fs::read(&original).unwrap());
                }
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn linked_documentation_inputs_survive_build_and_cleanup() {
    use std::os::unix::fs::symlink;

    let manifest = r#"pkg app; build {
        docs { md_src "guide"; support "../examples"; html_out "site" };
        target js { out "generated" }
    }"#;
    let module = "mod app; pub fn keep() { () }";
    for (name, binary) in binaries() {
        for (kind, folder, build) in [
            ("doc", "site", ["doc", "build"]),
            ("build", "generated", ["build", "js"]),
        ] {
            if name == "kio-prime" && kind == "doc" {
                continue;
            }
            for (input, text) in [
                ("guide/intro.md", "# Intro\n"),
                ("guide/_assets/pictures/icon.svg", "<svg/>"),
                ("../examples/helper.kio", "mod helper;"),
                ("app.pkg.kio", manifest),
                ("src/app.kio", module),
            ] {
                let temp = TempDir::new().unwrap();
                let root = temp.path().join("project");
                write(&root.join("app.pkg.kio"), manifest);
                write(&root.join("src/app.kio"), module);
                write(&root.join("guide/intro.md"), "# Intro\n");
                write(&root.join("../examples/helper.kio"), "mod helper;");
                write(&root.join(input), text);
                assert_success("seed", &run(&binary, &root, &build));
                let link = root.join(input);
                let original = root.join("original");
                fs::rename(&link, &original).unwrap();
                let hop = root.join(folder).join("hop");
                symlink(&original, &hop).unwrap();
                symlink(&hop, &link).unwrap();
                for command in [&["clean", kind, "--dry-run"][..], &build, &["clean", kind]] {
                    let label = format!("{name} {command:?} {input}");
                    assert_build_rejected(&label, &run(&binary, &root, command), "input");
                    assert_eq!(fs::read_to_string(&link).unwrap(), text);
                }

                // Reading through a link is safe when the output doesn't own any hop.
                fs::remove_file(&link).unwrap();
                symlink(&original, &link).unwrap();
                assert_success("independent link", &run(&binary, &root, &build));
                assert_eq!(fs::read_to_string(&link).unwrap(), text);
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn removing_a_directory_cannot_break_parent_traversal_inside_an_input_link() {
    use std::os::unix::fs::symlink;

    let binary = test_binary!("kio");
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    let source = "mod api; pub fn keep() { () }";
    fs::create_dir_all(root.join("outside/sub")).unwrap();
    write(&root.join("outside/data"), source);
    symlink("outside/sub", root.join("alias")).unwrap();
    fs::create_dir(root.join("src")).unwrap();
    symlink("../alias/../data", root.join("src/api.kio")).unwrap();
    for output in ["alias", "outside/sub"] {
        write(
            &root.join("app.pkg.kio"),
            &format!(r#"pkg app; build {{ target js {{ out "{output}" }} }}"#),
        );
        let result = run(&binary, root, &["clean", "build"]);
        assert_build_rejected(output, &result, "input `");
        assert_eq!(
            fs::read_to_string(root.join("src/api.kio")).unwrap(),
            source
        );
    }
}

#[cfg(unix)]
#[test]
fn outputs_must_preserve_directories_traversed_by_documentation_inputs() {
    let binary = test_binary!("kio");
    for (field, md, support) in [
        ("md_src", "site/tmp/../../guide", "examples"),
        ("support", "guide", "site/tmp/../../examples"),
    ] {
        let temp = TempDir::new().unwrap();
        let root = temp.path();
        let manifest = root.join("app.pkg.kio");
        write(&manifest, r#"pkg app; build { target js { out "site" } }"#);
        write(&root.join("src/app.kio"), "mod app; pub fn run() { () }");
        write(&root.join("guide/intro.md"), "# Intro\n");
        fs::create_dir(root.join("examples")).unwrap();
        assert_success("seed", &run(&binary, root, &["build", "js"]));
        fs::create_dir(root.join("site/tmp")).unwrap();
        let configure = |md: &str, support: &str| {
            write(
                &manifest,
                &format!(
                    r#"pkg app; build {{
                        docs {{ md_src "{md}"; support "{support}"; html_out "book" }};
                        target js {{ out "site" }}
                    }}"#
                ),
            );
        };
        configure(md, support);
        for command in [["build", "js"], ["clean", "build"]] {
            assert_build_rejected(field, &run(&binary, root, &command), "overlap");
            assert!(root.join(md).is_dir() && root.join(support).is_dir());
        }
        fs::create_dir_all(root.join("spare/tmp")).unwrap();
        configure("spare/tmp/../../guide", "examples");
        assert_success("independent access", &run(&binary, root, &["build", "js"]));
        assert_success("documentation", &run(&binary, root, &["doc", "build"]));
        assert!(root.join("book/intro.html").is_file());
    }
}

#[test]
fn admitting_a_missing_directory_cannot_break_the_next_documentation_build() {
    let binary = test_binary!("kio");
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    write(&root.join("guide/intro.md"), "# Intro\n");
    write(
        &root.join("app.pkg.kio"),
        r#"pkg app; build { docs { md_src "book/../guide"; html_out "book" } }"#,
    );
    for command in [["doc", "build"], ["clean", "doc"]] {
        assert_build_rejected("missing parent", &run(&binary, root, &command), "overlap");
        assert!(!root.join("book").exists());
    }
    let check = run(&binary, root, &["check"]);
    assert_eq!(check.status.code(), Some(11));
    assert!(!root.join("book").exists());
}

#[cfg(unix)]
#[test]
fn unproven_link_identity_is_reported_before_writing_or_cleaning() {
    use std::os::unix::fs::symlink;

    let binary = test_binary!("kio");
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    fs::create_dir_all(root.join("outside/sub")).unwrap();
    for name in ["one", "two"] {
        symlink("outside/sub", root.join(name)).unwrap();
    }
    write(&root.join("src/app.kio"), "mod app; pub fn run() { () }");
    let configure = |via| {
        write(
            &root.join("app.pkg.kio"),
            &format!(
                r#"pkg app; build {{
                    target js {{ out "one" }};
                    target kio-prime {{ out "{via}/../prime" }}
                }}"#
            ),
        );
    };
    configure("two");
    assert_success("distinct entries", &run(&binary, root, &["check"]));
    configure("one");
    assert_build_rejected(
        "same entry",
        &run(&binary, root, &["build", "js"]),
        "overlap",
    );

    if !root.join("ONE").is_symlink() {
        return;
    }
    configure("TWO");
    assert_success(
        "alternate sibling spelling",
        &run(&binary, root, &["check"]),
    );
    configure("ONE");
    assert_build_rejected(
        "alternate output spelling",
        &run(&binary, root, &["build", "js"]),
        "overlap",
    );

    // Two hard links to one symlink share its ID. The exact listed names
    // are distinct, but the ID cannot identify an alternate spelling.
    fs::remove_file(root.join("two")).unwrap();
    if let Err(error) = fs::hard_link(root.join("one"), root.join("two")) {
        if matches!(
            error.kind(),
            std::io::ErrorKind::Unsupported | std::io::ErrorKind::PermissionDenied
        ) {
            return;
        }
        panic!("hard-link a symlink: {error}");
    }
    if !root.join("two").is_symlink() {
        return;
    }
    configure("two");
    assert_success("hard-linked sibling", &run(&binary, root, &["check"]));
    for via in ["ONE", "TWO"] {
        configure(via);
        for args in [
            &["check"][..],
            &["build", "js", "--check"],
            &["clean", "build", "js", "--dry-run"],
            &["build", "js"],
            &["clean", "build", "js"],
        ] {
            let result = run(&binary, root, args);
            let error = String::from_utf8_lossy(&result.stderr);
            assert_eq!(
                result.status.code(),
                Some(if args == ["check"] { 11 } else { 40 }),
                "{error}"
            );
            assert!(
                error.contains("cannot determine") && error.contains(via),
                "{error}"
            );
            assert!(root.join("one").is_symlink() && root.join("two").is_symlink());
        }
    }
}

#[cfg(unix)]
#[test]
fn declared_output_alias_rechecked_before_reusing_a_successful_check() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    write(
        &root.join("app.pkg.kio"),
        r#"pkg app; build { cache "cache"; docs { md_src "guide"; html_out "view" }; target js { out "web" } }"#,
    );
    write(&root.join("guide/intro.md"), "# Original\n");
    let binary = test_binary!("kio");
    assert_success("cold", &run(&binary, root, &["check"]));
    assert_success("warm", &run(&binary, root, &["check"]));
    std::os::unix::fs::symlink("web", root.join("view")).unwrap();
    let result = run(&binary, root, &["check"]);
    assert!(
        !result.status.success() && String::from_utf8_lossy(&result.stderr).contains("overlap"),
        "{result:?}"
    );
    assert!(!root.join("web").exists());
}

#[test]
fn doc_build_checks_other_packages_before_writing() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    for (name, html) in [("alpha", "../beta/guide/book"), ("beta", "out/html")] {
        let package = root.join(name);
        write(
            &package.join(format!("{name}.pkg.kio")),
            &format!(
                r#"pkg {name}; build {{ cache (); docs {{ md_src "guide"; html_out "{html}" }} }}"#
            ),
        );
        write(&package.join("guide/intro.md"), "# Introduction\n");
    }
    let result = run(&test_binary!("kio"), root, &["doc", "build"]);
    assert_eq!(result.status.code(), Some(40), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("overlap"),
        "{result:?}"
    );
    assert!(!root.join("beta/guide/book").exists());
    assert!(!root.join("beta/out").exists());
}

#[cfg(unix)]
#[test]
fn doc_build_only_publishes_markdown_in_the_validated_tree() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    write(
        &root.join("app.pkg.kio"),
        r#"pkg app; build { cache (); docs { md_src "guide" } }"#,
    );
    write(&root.join("guide/intro.md"), "# Kept\n");
    write(&root.join("other/extra.md"), "# Outside\n");
    std::os::unix::fs::symlink("../other", root.join("guide/alias")).unwrap();
    assert_success("build", &run(&test_binary!("kio"), root, &["doc", "build"]));
    assert!(!root.join("out/docs/alias/extra.html").exists());
}

#[test]
fn doc_build_observes_module_ownership_even_without_a_bridge() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let binary = test_binary!("kio");
    write(
        &root.join("app.pkg.kio"),
        r#"pkg app; build { cache (); docs { md_src "guide" } }"#,
    );
    write(&root.join("guide/sub/intro.md"), "# Introduction\n");
    write(&root.join("other.md"), "```kio {outside}\n()\n```\n");
    let module = root.join("src/internal.kio");
    write(
        &module,
        "mod internal;\n/// Private.\nfn helper() -> . { () }\n",
    );
    let nested = root.join("examples/child");
    write(&nested.join("child.pkg.kio"), "pkg child;\n");
    let child = nested.join("example.kio");
    write(&child, "mod example;\n/// Child.\nfn child() -> . { () }\n");
    assert_success("build", &run(&binary, root, &["doc", "build"]));
    let site = root.join("out/docs");
    assert!(site.join("internal.html").is_file());
    assert!(site.join("sub/intro.html").is_file());
    assert!(!site.join("example.html").exists());
    write(
        &child,
        "mod example;\n/// See [`missing`].\nfn child() -> . { () }\n",
    );
    assert_success("check", &run(&binary, root, &["doc", "check"]));
    assert_success("compare", &run(&binary, root, &["doc", "build", "--check"]));
    let selected = run(
        &binary,
        root,
        &["doc", "check", "examples/child/example.kio"],
    );
    assert_eq!(selected.status.code(), Some(2), "{selected:?}");
    write(
        &module,
        "mod internal;\n/// See [`missing`].\nfn helper() -> . { () }\n",
    );
    let own = run(&binary, root, &["doc", "check"]);
    assert_eq!(own.status.code(), Some(70), "{own:?}");
    assert!(
        String::from_utf8_lossy(&own.stderr).contains("missing"),
        "{own:?}"
    );
}

#[test]
fn doc_build_only_writes_enabled_formats_and_preflights_explicit_requests() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let binary = test_binary!("kio");
    let app = root.join("app");
    let book = root.join("book");
    let invoke = |args: &[&str]| {
        let mut command = vec!["doc", "build"];
        command.extend_from_slice(args);
        run(&binary, root, &command)
    };
    write_skip_package(&app, "app", r#"docs { md_src "docs" }"#);
    write(&app.join("docs/intro.md"), "# Hello\n");
    for args in [
        &["--format=md"][..],
        &["--format=html", "--format=md"],
        &["--check", "--format=md"],
    ] {
        let result = invoke(args);
        assert_eq!(result.status.code(), Some(40), "{result:?}");
        assert!(String::from_utf8_lossy(&result.stderr).contains("md_out"));
        assert!(!app.join("out").exists());
    }
    for args in [
        &["md"][..],
        &["--format"],
        &["--format=pdf"],
        &["--md"],
        &["--html"],
    ] {
        assert_eq!(invoke(args).status.code(), Some(2), "{args:?}");
    }
    let written = invoke(&[]);
    assert_success("default", &written);
    assert!(String::from_utf8_lossy(&written.stdout).contains("HTML"));
    assert!(app.join("out/docs/index.html").is_file());
    assert!(!app.join("out/docs-md").exists());

    write_skip_package(
        &book,
        "book",
        r#"docs { md_src "docs"; html_out (); md_out "manual" }"#,
    );
    write(&book.join("docs/intro.md"), "# Intro\n");
    write(&app.join("out/docs/index.html"), "untouched");
    let result = invoke(&["--format=md"]);
    assert_success("only markdown", &result);
    assert!(String::from_utf8_lossy(&result.stdout).contains("Markdown"));
    assert_eq!(
        fs::read(app.join("out/docs/index.html")).unwrap(),
        b"untouched"
    );
    assert!(book.join("manual/index.md").is_file());
    assert!(!book.join("out").exists());
    assert_success("both", &invoke(&["--format=html", "--format=md"]));
    assert_success("up to date", &invoke(&["--check"]));

    write_skip_package(
        &book,
        "book",
        r#"docs { md_src "docs"; html_out (); md_out () }"#,
    );
    write(&book.join("docs/intro.md"), "```kio {broken}\n()\n```\n");
    assert_eq!(invoke(&[]).status.code(), Some(70));
    assert_success("only enabled HTML", &invoke(&["--format=html"]));
    assert_eq!(invoke(&["--format=md"]).status.code(), Some(40));
    assert!(!book.join("out").exists());

    // Only the selected packages need a documentation source tree.
    fs::rename(book.join("docs"), book.join("offline")).unwrap();
    assert_success(
        "HTML without Markdown inputs",
        &invoke(&["--format", "html"]),
    );
    assert_eq!(invoke(&[]).status.code(), Some(40));
}

#[test]
fn doc_build_comparison_includes_assets_and_only_selected_formats() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let binary = test_binary!("kio");
    write_skip_package(
        root,
        "app",
        r#"docs { md_src "docs"; html_out "site"; md_out "book" }"#,
    );
    write(&root.join("docs/guide.md"), "# Hello\n");
    write(&root.join("docs/_assets/style.css"), "custom");
    let html = || run(&binary, root, &["doc", "build", "--format=html", "--check"]);
    let both = || {
        run(
            &binary,
            root,
            &["doc", "build", "--format", "md", "--check", "--format=html"],
        )
    };
    expect_differences(&both(), &["missing", "index.md", "index.html", "style.css"]);
    assert!(!root.join("site").exists() && !root.join("book").exists());
    assert_success("doc build", &run(&binary, root, &["doc", "build"]));
    assert_success("matching", &both());
    write(&root.join("book/index.md"), "outdated");
    assert_success("only HTML", &html());
    write(&root.join("site/old.html"), "unrelated");
    fs::remove_file(root.join("site/_assets/style.css")).unwrap();
    expect_differences(
        &both(),
        &[
            "missing",
            "style.css",
            "extra",
            "old.html",
            "changed",
            "index.md",
        ],
    );
    assert_eq!(fs::read(root.join("site/old.html")).unwrap(), b"unrelated");
    assert_eq!(fs::read(root.join("book/index.md")).unwrap(), b"outdated");
    assert!(!root.join("site/_assets/style.css").exists());
}

fn public_files(dir: &Path) -> Vec<String> {
    let mut files = fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
        .filter_map(|entry| {
            let entry = entry.expect("read output entry");
            let name = entry.file_name().to_string_lossy().into_owned();
            (!name.starts_with('.') && entry.path().is_file()).then_some(name)
        })
        .collect::<Vec<_>>();
    files.sort();
    files
}

fn write_prime_package(root: &Path, package: &str, main: &str) {
    write(
        &root.join(format!("{package}.pkg.kio")),
        &format!(
            "pkg {package};\n\n\
             build {{\n\
             \x20 cache ();\n\n\
             \x20 target kio-prime {{\n\
             \x20   out \"out/kio-prime/\";\n\
             \x20 }}\n\
             }}\n\n\
             bridge {{\n\
             \x20 main;\n\
             }}\n"
        ),
    );
    write(&root.join("src/main.kio"), main);
}

fn write_skip_package(root: &Path, package: &str, targets: &str) {
    write(
        &root.join(format!("{package}.pkg.kio")),
        &format!(
            "pkg {package};\n\n\
             build {{\n\
             \x20 cache ();\n\n\
             {targets}\
             }}\n\n\
             bridge {{\n\
             \x20 main;\n\
             }}\n"
        ),
    );
    write(
        &root.join("src/main.kio"),
        "mod main;\n\nfn empty() -> . { () }\n",
    );
}

fn warning_count(stderr: &str) -> usize {
    stderr
        .matches("warning[skipped-unsupported-target]: skipping target 'wasm': no backend in this kio build")
        .count()
}

#[test]
fn named_targets_select_independently_and_roundtrip_through_prime() {
    for (label, binary) in binaries() {
        let package = TempDir::new().unwrap();
        write_skip_package(
            package.path(),
            "app",
            r#"
            target (kio-prime, "archive") { out "out/archive" };
            target (kio-prime, "backup") { out "out/backup" }
        "#,
        );
        assert_success(label, &run(&binary, package.path(), &["build", "archive"]));
        assert!(package.path().join("out/archive/src/main.kio").is_file());
        assert!(!package.path().join("out/backup").exists());
        assert_build_rejected(
            label,
            &run(&binary, package.path(), &["build", "kio-prime"]),
            "unknown target name `kio-prime`",
        );
        assert_success(
            label,
            &run(
                &binary,
                package.path(),
                &["build", "backup", "archive", "archive"],
            ),
        );
        assert!(package.path().join("out/backup/src/main.kio").is_file());
        let emitted = package.path().join("out/archive");
        assert_success(label, &run(&binary, &emitted, &["build", "backup"]));
        assert!(emitted.join("out/backup/src/main.kio").is_file());
    }
}

#[test]
fn named_targets_allow_the_same_backend_and_namespace_with_disjoint_outputs() {
    for (label, binary) in binaries() {
        let package = TempDir::new().unwrap();
        write_skip_package(
            package.path(),
            "app",
            r#"
            target js { out "out/default" };
            target (js, "web") { out "out/web" };
            target (js, "worker") { out "out/worker" }
        "#,
        );
        assert_success(
            label,
            &run(&binary, package.path(), &["build", "web", "worker"]),
        );
        assert!(!package.path().join("out/default").exists());
        assert!(package.path().join("out/web/app.js").is_file());
        assert!(package.path().join("out/worker/app.js").is_file());
        assert_success(label, &run(&binary, package.path(), &["build"]));
        assert!(package.path().join("out/default/app.js").is_file());
    }
}

#[test]
fn named_target_diagnostics_escape_control_characters() {
    for (label, binary) in binaries() {
        let package = TempDir::new().unwrap();
        write_skip_package(
            package.path(),
            "app",
            r#"target (unknown_backend, "line\nnext") { out "out" }"#,
        );
        let output = run(&binary, package.path(), &["build"]);
        assert_build_rejected(label, &output, r#"target `line\nnext`: unknown backend"#);
        assert!(!String::from_utf8_lossy(&output.stderr).contains("line\nnext"));
    }
}

#[test]
fn named_package_options_and_targets_are_interspersed_but_invocation_wide() {
    for (label, binary) in binaries() {
        let workspace = TempDir::new().unwrap();
        let a = workspace.path().join("first_directory");
        let c = workspace.path().join("nested/second_directory");
        write_skip_package(
            &a,
            "a",
            r#"
            target (kio-prime, "b") { out "out/b" };
            target (kio-prime, "d") { out "out/d" };
            target (kio-prime, "unused") { out "out/unused" }
        "#,
        );
        write_skip_package(
            &c,
            "c",
            r#"
            target (kio-prime, "d") { out "out/d" };
            target (kio-prime, "e") { out "out/e" }
        "#,
        );
        let unrelated = workspace.path().join("unrelated");
        write_skip_package(&unrelated, "unrelated", "target kio-prime { out \"out\" }");
        write(&unrelated.join("src/main.kio"), "not a valid module");

        assert_success(
            label,
            &run(
                &binary,
                workspace.path(),
                &["build", "--pkg", "a", "b", "--package", "c", "d", "e"],
            ),
        );
        for output in [
            a.join("out/b"),
            a.join("out/d"),
            c.join("out/d"),
            c.join("out/e"),
        ] {
            assert!(
                output.join("src/main.kio").is_file(),
                "{label}: {}",
                output.display()
            );
        }
        assert!(!a.join("out/unused").exists());
        assert!(!unrelated.join("out").exists());
    }
}

#[test]
fn named_target_selection_skips_nonmatching_modules_and_requires_each_name_somewhere() {
    for (label, binary) in binaries() {
        let workspace = TempDir::new().unwrap();
        let a = workspace.path().join("a");
        let b = workspace.path().join("b");
        let c = workspace.path().join("c");
        write_skip_package(&a, "a", "target (kio-prime, \"web\") { out \"out\" }");
        write_skip_package(&b, "b", "target (kio-prime, \"worker\") { out \"out\" }");
        write(&b.join("src/main.kio"), "not a valid module");
        write(&c.join("c.pkg.kio"), "pkg c; bridge { main; }");
        write(&c.join("src/main.kio"), "not a valid module");

        assert_build_rejected(
            label,
            &run(&binary, workspace.path(), &["build", "web", "missing"]),
            "unknown target name `missing`",
        );
        assert!(
            !a.join("out").exists(),
            "missing-global-match must fail before writes"
        );
        assert_success(label, &run(&binary, workspace.path(), &["build", "web"]));
        assert!(a.join("out/src/main.kio").is_file());
        assert!(!b.join("out").exists());
        assert!(!c.join("out").exists());
    }
}

#[test]
fn named_package_selection_uses_manifest_names_and_reports_ambiguity() {
    for (label, binary) in binaries() {
        let workspace = TempDir::new().unwrap();
        let first = workspace.path().join("first");
        let second = workspace.path().join("second");
        write_prime_package(&first, "app", "mod main; fn empty() -> . { () }");
        write_prime_package(&second, "app", "mod main; fn empty() -> . { () }");
        let ambiguous = run(&binary, workspace.path(), &["build", "--pkg", "app"]);
        assert_build_rejected(label, &ambiguous, "ambiguous package name `app`");
        let stderr = String::from_utf8_lossy(&ambiguous.stderr);
        assert!(
            stderr.contains("first") && stderr.contains("second"),
            "{label}: {stderr}"
        );
        assert!(!first.join("out").exists());
        assert!(!second.join("out").exists());
        for name in ["first", "./first", "first/app.pkg.kio"] {
            assert_build_rejected(
                label,
                &run(&binary, workspace.path(), &["build", "--package", name]),
                "unknown package name",
            );
        }
        assert_success(
            label,
            &run(&binary, &first, &["build", "--package=app", "--pkg", "app"]),
        );
        assert!(first.join("out/kio-prime/src/main.kio").is_file());
        assert!(!second.join("out").exists());
        assert_success(label, &run(&binary, workspace.path(), &["build"]));
        assert!(second.join("out/kio-prime/src/main.kio").is_file());
    }
}

#[test]
fn named_targets_preserve_flag_and_path_shaped_names_without_path_inference() {
    for (label, binary) in binaries() {
        let package = TempDir::new().unwrap();
        let names = [
            "",
            "./app",
            "app.pkg.kio",
            "--help",
            "--no-cache",
            "--target",
        ];
        let mut targets = String::new();
        for (index, name) in names.iter().enumerate() {
            targets.push_str(&format!(
                "target (kio-prime, {name:?}) {{ out \"out/t{index}\" }};\n"
            ));
        }
        write_skip_package(package.path(), "app", &targets);
        fs::create_dir(package.path().join("app")).unwrap();
        assert_success(
            label,
            &run(&binary, package.path(), &["build", "./app", "app.pkg.kio"]),
        );
        assert!(package.path().join("out/t1/src/main.kio").is_file());
        assert!(package.path().join("out/t2/src/main.kio").is_file());
        assert!(!package.path().join("out/t0").exists());
        let rejected = run(&binary, package.path(), &["build", "--target", "./app"]);
        assert_eq!(rejected.status.code(), Some(2), "{label}: {rejected:?}");
        assert_success(
            label,
            &run(
                &binary,
                package.path(),
                &["build", "--", "", "--help", "--no-cache", "--target"],
            ),
        );
        for index in 0..names.len() {
            assert!(
                package
                    .path()
                    .join(format!("out/t{index}/src/main.kio"))
                    .is_file()
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn named_build_bash_completion_respects_package_value_slots() {
    let binary = test_binary!("kio");
    let directory = TempDir::new().unwrap();
    write(&directory.path().join("path_not_package"), "not a package");
    let rendered = run(&binary, directory.path(), &["completions", "bash"]);
    assert_success("render completion", &rendered);
    let script = format!(
        "{}\n{}",
        String::from_utf8(rendered.stdout).unwrap(),
        r#"
set -eu
for option in --pkg --package; do
  COMP_WORDS=(kio build web "$option" "")
  COMP_CWORD=4
  _kio
  test -z "${COMPREPLY[*]-}"
done
COMP_WORDS=(kio doc build --format m)
COMP_CWORD=4
_kio
test "${COMPREPLY[*]}" = "md "
COMP_WORDS=(kio doc build --format = h)
COMP_CWORD=5
_kio
test "${COMPREPLY[*]}" = "html "
COMP_WORDS=(kio doc build --for)
COMP_CWORD=3
_kio
test "${COMPREPLY[*]}" = "--format=html --format=md"
COMP_WORDS=(kio clean doc --format m)
COMP_CWORD=4
_kio
test "${COMPREPLY[*]}" = "md "
COMP_WORDS=(kio clean build --pkg "")
COMP_CWORD=4
_kio
test -z "${COMPREPLY[*]-}"
COMP_WORDS=(kio clean build --ch)
COMP_CWORD=3
_kio
test -z "${COMPREPLY[*]-}"
COMP_WORDS=(kio doc fmt --for)
COMP_CWORD=3
_kio
test -z "${COMPREPLY[*]-}"
COMP_WORDS=(kio build path)
COMP_CWORD=2
_kio
test -z "${COMPREPLY[*]-}"
COMP_WORDS=(kio build -- path)
COMP_CWORD=3
_kio
test -z "${COMPREPLY[*]-}"
COMP_WORDS=(kio build --ignore-warning unused-import)
COMP_CWORD=3
_kio
test "${COMPREPLY[*]}" = "unused-import "
COMP_WORDS=(kio build -- --ignore-warning unused-import)
COMP_CWORD=4
_kio
test -z "${COMPREPLY[*]-}"
COMP_WORDS=(kio build --pkg --ignore-warning unused-import)
COMP_CWORD=4
_kio
test -z "${COMPREPLY[*]-}"
COMP_WORDS=(kio dep update --ignore-warning breaking-dep)
COMP_CWORD=4
_kio
test "${COMPREPLY[*]}" = "breaking-dependency-update "
COMP_WORDS=(kio build --pkg app web --p)
COMP_CWORD=5
_kio
printf '%s\n' "${COMPREPLY[@]}"
"#
    );
    let output = Command::new("bash")
        .args(["-c", &script])
        .current_dir(directory.path())
        .output()
        .unwrap();
    assert_success("bash completion", &output);
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "--package\n--pkg\n"
    );
}

#[test]
fn build_without_selectors_recursively_builds_every_discovered_package() {
    for (label, binary) in binaries() {
        let workspace = TempDir::new().expect("create workspace");
        let pkg_a = workspace.path().join("apps/pkg_a");
        let pkg_b = workspace.path().join("libs/nested/pkg_b");

        write_prime_package(
            &pkg_a,
            "pkg_a",
            "mod main;\n\nhost type Int role(i32);\nhost fn show(p0: Int) -> .;\n",
        );
        write_prime_package(
            &pkg_b,
            "pkg_b",
            "mod main;\n\nhost type Str role(str);\nhost fn emit(p0: Str) -> .;\n",
        );
        write(
            &workspace.path().join("distractor/README.txt"),
            "this directory is not a package\n",
        );

        assert!(!pkg_a.join("out").exists());
        assert!(!pkg_b.join("out").exists());

        let output = run(&binary, workspace.path(), &["build", "--no-cache"]);
        assert_success(label, &output);

        for (root, package, sentinel) in [
            (&pkg_a, "pkg_a", "host type Int role(i32);"),
            (&pkg_b, "pkg_b", "host type Str role(str);"),
        ] {
            let emitted = root.join("out/kio-prime");
            assert_eq!(
                public_files(&emitted),
                vec![format!("{package}.pkg.kio")],
                "{label} emitted an unexpected public file set for {package}",
            );
            assert_eq!(public_files(&emitted.join("src")), ["main.kio"]);
            let main =
                fs::read_to_string(emitted.join("src/main.kio")).expect("read emitted main module");
            assert!(main.contains(sentinel), "{label} lost {package}'s sentinel");
            let manifest = fs::read_to_string(emitted.join(format!("{package}.pkg.kio")))
                .expect("read emitted package file");
            assert!(
                manifest.starts_with(&format!("pkg {package};")),
                "{label} emitted the wrong package manifest for {package}"
            );
        }

        assert!(!workspace.path().join("out").exists());
        assert!(!workspace.path().join("distractor/out").exists());
    }
}

#[test]
fn skip_unsupported_with_supported_target_builds_only_supported_output() {
    for (label, binary) in binaries() {
        let package = TempDir::new().expect("create package");
        write_skip_package(
            package.path(),
            "skip_mixed",
            "  target js {\n    out \"out/js/\";\n  };\n\n  target wasm {\n    out \"out/wasm/\";\n  }\n",
        );

        let output = run(
            &binary,
            package.path(),
            &["build", "--skip-unsupported-targets", "--no-cache"],
        );
        assert_success(label, &output);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(warning_count(&stderr), 1, "{label}: stderr={stderr}");
        assert_eq!(
            public_files(&package.path().join("out/js")),
            ["package.json", "skip_mixed.js"],
        );
        assert!(!package.path().join("out/wasm").exists());
    }
}

#[test]
fn skip_unsupported_allows_zero_built_targets() {
    for (label, binary) in binaries() {
        let package = TempDir::new().expect("create package");
        write_skip_package(
            package.path(),
            "skip_all",
            "  target wasm {\n    out \"out/wasm/\";\n  }\n",
        );

        let output = run(
            &binary,
            package.path(),
            &["build", "--skip-unsupported-targets", "--no-cache"],
        );
        assert_success(label, &output);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(warning_count(&stderr), 1, "{label}: stderr={stderr}");
        let hidden = run(
            &binary,
            package.path(),
            &[
                "build",
                "--skip-unsupported-targets",
                "--ignore-warning",
                "skipped-unsupported-target",
                "--no-cache",
            ],
        );
        assert_success(label, &hidden);
        assert_eq!(warning_count(&String::from_utf8_lossy(&hidden.stderr)), 0);
        assert!(!package.path().join("out").exists());
    }
}

#[test]
fn skip_unsupported_does_not_apply_to_explicit_target() {
    for (label, binary) in binaries() {
        let package = TempDir::new().expect("create package");
        write_skip_package(
            package.path(),
            "skip_explicit",
            "  target wasm {\n    out \"out/wasm/\";\n  }\n",
        );

        let output = run(
            &binary,
            package.path(),
            &[
                "build",
                "wasm",
                "--skip-unsupported-targets",
                "--ignore-warning",
                "skipped-unsupported-target",
                "--no-cache",
            ],
        );
        assert_eq!(
            output.status.code(),
            Some(40),
            "{label}: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!stderr.contains("warning[skipped-unsupported-target]: skipping target"));
        assert!(!package.path().join("out").exists());
    }
}

#[test]
fn build_filters_native_naming_warnings_independently() {
    for (label, binary) in binaries() {
        let work = TempDir::new().unwrap();
        write_skip_package(
            work.path(),
            "app",
            r#"
          target java { out "out/java"; baseline v21; naming { package "java.acme" } };
          target js { out "out/js"; naming { package "con" } }
        "#,
        );
        let build = |args: &[&str]| {
            let output = run(&binary, work.path(), args);
            assert_success(label, &output);
            String::from_utf8(output.stderr).unwrap()
        };
        let shown = build(&["build"]);
        assert!(
            shown.contains("warning[unimportable-target-name]:"),
            "{shown}"
        );
        assert!(
            shown.contains("warning[nonportable-target-name]:"),
            "{shown}"
        );
        let hidden = build(&["build", "--ignore-warning", "nonportable-target-name"]);
        assert!(
            hidden.contains("warning[unimportable-target-name]:"),
            "{hidden}"
        );
        assert!(!hidden.contains("nonportable-target-name"), "{hidden}");
    }
}

fn assert_build_rejected(label: &str, output: &Output, cause: &str) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(40), "{label}: {stderr}");
    assert!(stderr.contains(cause), "{label}: {stderr}");
}

#[test]
fn every_backend_rejects_output_containing_source_before_writes() {
    for (label, binary) in binaries() {
        for target in [
            "js",
            "ts",
            "go",
            "python",
            "java",
            "swift",
            "haskell",
            "rust",
            "kio-prime",
        ] {
            let package = TempDir::new().unwrap();
            write_skip_package(
                package.path(),
                "app",
                &format!("target {target} {{ out \"src\"; }}"),
            );
            let source = "mod extra;\n";
            write(&package.path().join("src/extra.kio"), source);
            write(&package.path().join("src/sentinel.txt"), "keep me");
            let output = run(&binary, package.path(), &["build"]);
            assert_build_rejected(label, &output, "package sources");
            assert_eq!(
                fs::read_to_string(package.path().join("src/extra.kio")).unwrap(),
                source
            );
            assert_eq!(
                fs::read_to_string(package.path().join("src/sentinel.txt")).unwrap(),
                "keep me"
            );
        }
    }
}

#[test]
fn declared_output_overlap_fails_even_when_only_one_target_is_requested() {
    for (label, binary) in binaries() {
        for second in ["out", "out/nested", "out/unused/../nested/.."] {
            let package = TempDir::new().unwrap();
            write_skip_package(
                package.path(),
                "app",
                &format!("target js {{ out \"out\"; }}; target rust {{ out \"{second}\"; }}"),
            );
            write(&package.path().join("out/sentinel.txt"), "keep me");
            assert_build_rejected(
                label,
                &run(&binary, package.path(), &["build"]),
                "conflicting output directories",
            );
            assert_eq!(
                fs::read_to_string(package.path().join("out/sentinel.txt")).unwrap(),
                "keep me"
            );
            for args in [&["build", "js", "js"][..], &["build", "--check", "rust"]] {
                assert_build_rejected(
                    label,
                    &run(&binary, package.path(), args),
                    "conflicting output directories",
                );
            }
            let commands: &[&str] = if label == "kio" {
                &["check", "test"]
            } else {
                &["check"]
            };
            for &command in commands {
                let result = run(&binary, package.path(), &[command]);
                assert!(!result.status.success(), "{label}: {result:?}");
                assert!(
                    String::from_utf8_lossy(&result.stderr)
                        .contains("conflicting output directories"),
                    "{label}: {result:?}"
                );
            }
            assert_eq!(
                fs::read(package.path().join("out/sentinel.txt")).unwrap(),
                b"keep me"
            );
        }
    }
}

#[test]
fn selected_outputs_follow_the_destination_filesystem_even_on_cache_hits() {
    for (label, binary) in binaries() {
        let work = TempDir::new().unwrap();
        let root = work.path();
        write_skip_package(
            root,
            "app",
            r#"
            target (kio-prime, "upper") { out "out/Render" };
            target (js, "lower") { out "out/render" }
        "#,
        );
        write(
            &root.join("src/main.kio"),
            "mod main;\n\npub fn empty() -> . { () }\n",
        );
        let manifest = root.join("app.pkg.kio");
        write(
            &manifest,
            &fs::read_to_string(&manifest)
                .unwrap()
                .replace("cache ();", "cache \"cache\";"),
        );
        let upper = root.join("out/Render");
        let lower = root.join("out/render");
        fs::create_dir_all(&upper).unwrap();
        let same = lower.is_dir();
        fs::remove_dir(&upper).unwrap();
        for (name, dir) in [("upper", &upper), ("lower", &lower)] {
            let only = run(&binary, root, &["build", name]);
            if same {
                assert_build_rejected(label, &only, "conflicting output directories");
                assert!(!dir.exists());
            } else {
                assert_success(label, &only);
                assert!(!String::from_utf8_lossy(&only.stderr).contains("nonportable-output-path"));
                fs::remove_dir_all(dir).unwrap();
            }
        }
        let together = Command::new(&binary)
            .current_dir(root)
            .args(["build", "upper", "lower"])
            .env("KIO_DEBUG_TIMING", "build")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&together.stderr);
        if same {
            assert_build_rejected(label, &together, "conflicting output directories");
            assert!(!upper.exists(), "{label}: {stderr}");
            fs::create_dir(&upper).unwrap();
            assert!(!lower.join("app.js").is_file());
            write(&upper.join("keep"), "first");
            assert_build_rejected(
                label,
                &run(
                    &binary,
                    root,
                    &[
                        "build",
                        "upper",
                        "lower",
                        "--ignore-warning",
                        "nonportable-output-path",
                    ],
                ),
                "conflicting output directories",
            );
            assert_eq!(fs::read(upper.join("keep")).unwrap(), b"first");
        } else {
            assert_success(label, &together);
            assert!(upper.join("app.pkg.kio").is_file(), "{label}: {stderr}");
            assert!(stderr.contains("artifact_hit=1"), "{label}: {stderr}");
            assert!(lower.join("app.js").is_file());
            assert_eq!(
                stderr.matches("warning[nonportable-output-path]:").count(),
                1,
                "{label}: {stderr}"
            );
            let hidden = run(
                &binary,
                root,
                &[
                    "build",
                    "upper",
                    "lower",
                    "--ignore-warning",
                    "nonportable-output-path",
                ],
            );
            assert_success(label, &hidden);
            assert!(
                !String::from_utf8_lossy(&hidden.stderr)
                    .contains("warning[nonportable-output-path]:")
            );
            let report = root.join("warnings.jsonl");
            let strict = Command::new(&binary)
                .current_dir(root)
                .args(["build", "upper", "lower"])
                .env("KIO_DEBUG_CORPUS_WARNING_REPORT", &report)
                .output()
                .unwrap();
            assert_eq!(strict.status.code(), Some(90), "{label}");
            let record: serde_json::Value =
                serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
            assert_eq!(record["warnings"], serde_json::json!([]));
            assert_eq!(
                record["operational"]["output_portability"],
                serde_json::json!([{"target":"lower","out":"out/render","other_package":"app","other_target":"upper","other_out":"out/Render"}])
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn an_inaccessible_selected_output_preserves_independent_builds() {
    use std::os::unix::fs::PermissionsExt;
    for (label, binary) in binaries() {
        let work = TempDir::new().unwrap();
        let package = work.path().join("app");
        write_skip_package(
            &package,
            "app",
            r#"target (kio-prime, "valid") { out "good" }; target (kio-prime, "denied") { out "../denied" }"#,
        );
        let denied = work.path().join("denied");
        fs::create_dir(&denied).unwrap();
        fs::set_permissions(&denied, fs::Permissions::from_mode(0o000)).unwrap();
        let denied_lookup = fs::symlink_metadata(denied.join("unused"))
            .is_err_and(|error| error.kind() == std::io::ErrorKind::PermissionDenied);
        let result = run(&binary, &package, &["build"]);
        fs::set_permissions(&denied, fs::Permissions::from_mode(0o755)).unwrap();
        // Privileged users can create files even in a mode-000 directory.
        if denied_lookup {
            assert_build_rejected(label, &result, "denied");
            assert_eq!(fs::read_dir(&denied).unwrap().count(), 0);
        } else {
            assert_success(label, &result);
        }
        assert!(package.join("good/src/main.kio").is_file(), "{label}");
    }
}

#[cfg(unix)]
#[test]
fn replacing_a_terminal_output_link_preserves_its_referent_with_a_trailing_separator() {
    use std::os::unix::fs::symlink;
    for (label, binary) in binaries() {
        let work = TempDir::new().unwrap();
        let package = work.path().join("app");
        write_skip_package(&package, "app", r#"target js { out "out-link/" }"#);
        let referent = work.path().join("neighbor");
        write(&referent.join("note"), "original data");
        let link = package.join("out-link");
        symlink(&referent, &link).unwrap();

        assert_success(label, &run(&binary, &package, &["build"]));
        assert!(fs::symlink_metadata(&link).unwrap().is_dir());
        assert!(link.join("app.js").is_file(), "{label}");
        assert_eq!(fs::read(referent.join("note")).unwrap(), b"original data");
    }
}

#[cfg(unix)]
#[test]
fn existing_dangling_output_link_cannot_be_activated_by_an_earlier_build() {
    use std::os::unix::fs::symlink;
    for (label, binary) in binaries() {
        let work = TempDir::new().unwrap();
        let package = work.path().join("app");
        write_skip_package(
            &package,
            "app",
            r#"
            target (kio-prime, "first") { out "../shared" };
            target (js, "second") { out "alias/sub" }
        "#,
        );
        symlink("alias_target", package.join("alias")).unwrap();
        symlink("../shared", package.join("alias_target")).unwrap();
        let together = run(&binary, &package, &["build"]);
        assert_build_rejected(label, &together, "conflicting output directories");
        assert!(
            !work.path().join("shared").exists(),
            "a selected target wrote before preflight"
        );
        assert_build_rejected(
            label,
            &run(&binary, &package, &["build", "first"]),
            "conflicting output directories",
        );
        assert!(!work.path().join("shared").exists());
        fs::remove_file(package.join("alias_target")).unwrap();
        symlink("../separate", package.join("alias_target")).unwrap();
        assert_success(label, &run(&binary, &package, &["build", "first"]));
        assert!(work.path().join("shared/src/main.kio").is_file());
        assert!(!work.path().join("separate").exists());
    }
}

#[test]
fn cross_package_portable_ancestors_are_checked_before_publication() {
    for (label, binary) in binaries() {
        for (first, second) in [("Render/child", "render"), ("Render", "render/child")] {
            let work = TempDir::new().unwrap();
            let root = work.path();
            write_skip_package(
                &root.join("a"),
                "a",
                &format!("target kio-prime {{ out \"../out/{first}\" }}"),
            );
            write_skip_package(
                &root.join("b"),
                "b",
                &format!("target kio-prime {{ out \"../out/{second}\" }}"),
            );
            fs::create_dir_all(root.join("out/VolumeProbe")).unwrap();
            let same = root.join("out/volumeprobe").is_dir();
            let together = run(&binary, root, &["build", "--pkg", "a", "--pkg", "b"]);
            let stderr = String::from_utf8_lossy(&together.stderr);
            if same {
                assert_build_rejected(label, &together, "conflicting output directories");
                assert!(!root.join("out").join(first).exists(), "{label}: {stderr}");
                assert!(!root.join("out").join(second).exists(), "{label}: {stderr}");
            } else {
                assert_success(label, &together);
                assert!(
                    root.join("out").join(first).join("a.pkg.kio").is_file(),
                    "{label}: {stderr}"
                );
                assert!(root.join("out").join(second).join("b.pkg.kio").is_file());
                assert_eq!(
                    stderr.matches("warning[nonportable-output-path]:").count(),
                    1,
                    "{label}: {stderr}"
                );
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn target_selection_failure_preserves_the_siblings_documentation_inputs() {
    use std::os::unix::fs::symlink;
    for (name, binary) in binaries() {
        let temp = TempDir::new().unwrap();
        let root = temp.path();
        write_skip_package(&root.join("a"), "a", r#"target js { out "site" }"#);
        let selected = ["build", "--package", "a"];
        assert_success("seed", &run(&binary, root, &selected));
        write_skip_package(
            &root.join("b"),
            "b",
            r#"docs { md_src "guide"; html_out "book" };
        target js { out "one" }; target (rust,"js") { out "two" }"#,
        );
        let original = root.join("original");
        write(&original, "# Kept\n");
        let hop = root.join("a/site/hop");
        symlink(&original, &hop).unwrap();
        fs::create_dir(root.join("b/guide")).unwrap();
        let page = root.join("b/guide/intro.md");
        symlink(&hop, &page).unwrap();
        for command in [
            &selected[..],
            &["clean", "build", "--package", "a", "--dry-run"],
            &["clean", "build", "--package", "a"],
            &["build"],
        ] {
            assert_build_rejected(
                &format!("{command:?}"),
                &run(&binary, root, command),
                "input",
            );
            assert_eq!(fs::read_to_string(&page).unwrap(), "# Kept\n");
        }
        fs::remove_file(&page).unwrap();
        symlink(&original, &page).unwrap();
        assert_build_rejected(
            name,
            &run(&binary, root, &["build"]),
            "duplicate target name",
        );
        assert!(
            !hop.is_symlink(),
            "{name} should still publish the independent package"
        );
        assert_eq!(fs::read_to_string(&page).unwrap(), "# Kept\n");
        assert_success("disjoint sibling", &run(&binary, root, &selected));
    }
}

#[test]
fn cross_package_preflight_protects_outputs_and_other_package_inputs() {
    for (label, binary) in binaries() {
        let workspace = TempDir::new().unwrap();
        let a = workspace.path().join("a");
        let b = workspace.path().join("b");
        let safe = workspace.path().join("safe");
        write_skip_package(&a, "a", "target js { out \"../shared\"; }");
        write_skip_package(&b, "b", "target js { out \"../shared/child\"; }");
        write_skip_package(&safe, "safe", "target js { out \"out\"; }");
        write(&safe.join("out/sentinel.txt"), "keep safe output");
        write(&workspace.path().join("shared/sentinel.txt"), "keep me");
        assert_build_rejected(
            label,
            &run(&binary, workspace.path(), &["build"]),
            "conflicting output directories",
        );
        assert_eq!(
            fs::read_to_string(workspace.path().join("shared/sentinel.txt")).unwrap(),
            "keep me"
        );
        assert_eq!(
            fs::read_to_string(safe.join("out/sentinel.txt")).unwrap(),
            "keep safe output"
        );
        for cmd in [
            &["build", "--package", "a"][..],
            &["clean", "build", "--package", "a"],
        ] {
            assert_build_rejected(
                label,
                &run(&binary, workspace.path(), cmd),
                "unselected package",
            );
            assert_eq!(
                fs::read_to_string(workspace.path().join("shared/sentinel.txt")).unwrap(),
                "keep me"
            );
        }
        write_skip_package(&a, "a", r#"target js { out "../separate"; }"#);
        assert_success(
            label,
            &run(&binary, workspace.path(), &["build", "--package", "a"]),
        );
        assert!(workspace.path().join("separate/a.js").is_file());
        assert_eq!(
            fs::read_to_string(safe.join("out/sentinel.txt")).unwrap(),
            "keep safe output"
        );
        write_skip_package(&a, "a", "target js { out \"../b\"; }");
        let manifest = fs::read(b.join("b.pkg.kio")).unwrap();
        assert_build_rejected(
            label,
            &run(&binary, workspace.path(), &["build"]),
            "package sources",
        );
        assert_eq!(fs::read(b.join("b.pkg.kio")).unwrap(), manifest);
        assert!(!b.join("out").exists());
    }
}

#[test]
fn independent_package_error_keeps_safe_sibling_builds_and_external_output() {
    for (label, binary) in binaries() {
        let workspace = TempDir::new().unwrap();
        let a = workspace.path().join("a");
        let b = workspace.path().join("b");
        write_skip_package(&a, "a", "target js { out \"../external\"; }");
        write(&b.join("b.pkg.kio"), "pkg b; build { invalid }");
        let output = run(&binary, workspace.path(), &["build"]);
        assert_eq!(
            output.status.code(),
            Some(11),
            "{label}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(workspace.path().join("external/a.js").is_file());
    }
}

#[test]
fn warm_artifact_restore_cannot_erase_newly_collected_input() {
    for (label, binary) in binaries() {
        let package = TempDir::new().unwrap();
        write_skip_package(package.path(), "app", "target js { out \"out/src/js\"; }");
        let manifest = package.path().join("app.pkg.kio");
        write(
            &manifest,
            &fs::read_to_string(&manifest)
                .unwrap()
                .replace("cache ();", "cache \"cache\";"),
        );
        let timed_build = || {
            Command::new(&binary)
                .arg("build")
                .env("KIO_DEBUG_TIMING", "build")
                .current_dir(package.path())
                .output()
                .unwrap()
        };
        assert_success(label, &timed_build());
        let warm = timed_build();
        assert_success(label, &warm);
        let stderr = String::from_utf8_lossy(&warm.stderr);
        assert!(
            stderr.contains("artifact_hit=1"),
            "{label}: expected a real artifact hit: {stderr}"
        );
        write(&package.path().join("out/new.pkg.kio"), "pkg new;");
        let source = "mod js/preserved;\n";
        write(&package.path().join("out/src/js/preserved.kio"), source);
        let output = timed_build();
        assert_build_rejected(label, &output, "contains input");
        assert_eq!(
            fs::read_to_string(package.path().join("out/src/js/preserved.kio")).unwrap(),
            source
        );
        assert!(package.path().join("out/src/js/app.js").is_file());
    }
}

#[test]
fn haskell_multifile_artifacts_replace_stale_output_on_build_and_restore() {
    for (label, binary) in binaries() {
        let package = TempDir::new().unwrap();
        write_skip_package(
            package.path(),
            "app",
            "target haskell { out \"out/haskell\"; }",
        );
        let manifest = package.path().join("app.pkg.kio");
        write(
            &manifest,
            &fs::read_to_string(&manifest)
                .unwrap()
                .replace("cache ();", "cache \"cache\";"),
        );
        let build = || {
            Command::new(&binary)
                .arg("build")
                .env("KIO_DEBUG_TIMING", "build")
                .current_dir(package.path())
                .output()
                .unwrap()
        };
        let out = package.path().join("out/haskell");
        assert_success(label, &build());
        assert!(out.join("app.cabal").is_file());
        assert!(out.join("App/Interface.hs").is_file());
        write(&out.join("old/Old.hs"), "obsolete");
        let warm = build();
        assert_success(label, &warm);
        assert!(String::from_utf8_lossy(&warm.stderr).contains("artifact_hit=1"));
        assert!(!out.join("old/Old.hs").exists());
        assert!(out.join("app.cabal").is_file());
        write(&out.join("old/Old.hs"), "obsolete again");
        write(
            &package.path().join("src/main.kio"),
            "mod main; fn fresh() -> . { () }\n",
        );
        let changed = build();
        assert_success(label, &changed);
        assert!(String::from_utf8_lossy(&changed.stderr).contains("artifact_hit=0"));
        assert!(!out.join("old/Old.hs").exists());
        assert!(out.join("App/Interface.hs").is_file());
    }
}

fn output_tree(dir: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    let mut files = std::collections::BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if path.is_dir() {
            for (child, bytes) in output_tree(&path) {
                files.insert(PathBuf::from(entry.file_name()).join(child), bytes);
            }
        } else {
            files.insert(PathBuf::from(entry.file_name()), fs::read(path).unwrap());
        }
    }
    files
}

#[test]
fn source_output_preserves_all_non_packaging_files_and_switches_in_place() {
    let manifests = [
        "js/package.json",
        "ts/package.json",
        "go/go.mod",
        "rust/Cargo.toml",
        "python/pyproject.toml",
        "python/setup.py",
        "python/MANIFEST.in",
        "python/kio-support.pth",
        "java/pom.xml",
        "swift/Package.swift",
        "haskell/app.cabal",
    ];
    for (label, binary) in binaries() {
        for cache in ["()", "\"cache\""] {
            let work = TempDir::new().unwrap();
            let root = work.path();
            write(&root.join("host.txt"), "host");
            let configure = |mode: &str| {
                let targets = [
                    "js", "ts", "go", "rust", "python", "java", "swift", "haskell",
                ]
                .map(|id| format!("target {id} {{ out \"generated/{id}\"; {mode} }}"))
                .join(";\n");
                write_skip_package(root, "app", &targets);
                let manifest = root.join("app.pkg.kio");
                write(
                    &manifest,
                    &fs::read_to_string(&manifest)
                        .unwrap()
                        .replace("cache ();", &format!("cache {cache};")),
                );
            };
            let build = || {
                assert_success(label, &run(&binary, root, &["build"]));
                assert_success(label, &run(&binary, root, &["build", "--check"]));
                output_tree(&root.join("generated"))
            };
            configure("");
            let package = build();
            for id in [
                "js", "ts", "go", "rust", "java", "swift", "python", "haskell",
            ] {
                assert!(package.contains_key(&Path::new(id).join(".kio-generated")));
            }
            for file in [
                "ts/app.d.ts",
                "python/src/app/py.typed",
                "python/src/kio_static/py.typed",
            ] {
                assert!(package.contains_key(Path::new(file)), "{file}");
            }
            let pyproject =
                std::str::from_utf8(&package[Path::new("python/pyproject.toml")]).unwrap();
            assert!(
                pyproject
                    .lines()
                    .any(|line| line == r#"requires = ["setuptools>=84.1.0"]"#)
            );
            let mut expected = package.clone();
            let cabal = String::from_utf8(package[Path::new("haskell/app.cabal")].clone()).unwrap();
            for file in manifests {
                assert!(expected.remove(Path::new(file)).is_some(), "{label} {file}");
            }
            for (packaged, loose, files) in [
                (
                    "swift/Sources/App",
                    "swift",
                    &[
                        "API.swift",
                        "HostRequirements.swift",
                        "Values.swift",
                        "Implementation.swift",
                        "KioRuntime.swift",
                    ][..],
                ),
                (
                    "java/src/main/java/app",
                    "java/app",
                    &["App.java", "AppHost.java", "Shapes.java", "KioRuntime.java"][..],
                ),
            ] {
                for file in files {
                    let path = Path::new(packaged).join(file);
                    let bytes = expected
                        .remove(&path)
                        .unwrap_or_else(|| panic!("{label} missing {path:?}"));
                    assert!(
                        expected
                            .insert(Path::new(loose).join(file), bytes)
                            .is_none()
                    );
                }
            }
            for (field, visibility) in [
                ("exposed-modules: ", "public"),
                ("other-modules: ", "private"),
            ] {
                let list = cabal
                    .lines()
                    .find_map(|s| s.trim().strip_prefix(field))
                    .unwrap();
                for name in list.split(", ") {
                    let path = PathBuf::from(name.replace('.', "/")).with_extension("hs");
                    let contents = expected.remove(&Path::new("haskell").join(&path)).unwrap();
                    expected.insert(Path::new("haskell").join(visibility).join(path), contents);
                }
            }
            for mode in [
                "output source",
                "output package",
                "output source",
                "output ((package))",
                "output ((source))",
                "",
            ] {
                configure(mode);
                let source = mode.contains("source");
                let changed = run(&binary, root, &["build", "--check"]);
                expect_differences(&changed, &["go.mod"]);
                assert_eq!(root.join("generated/go/go.mod").exists(), source);
                let actual = build();
                let wanted = if source { &expected } else { &package };
                assert_eq!(
                    actual.keys().collect::<Vec<_>>(),
                    wanted.keys().collect::<Vec<_>>(),
                    "{label} {mode} {cache}"
                );
                for (path, bytes) in wanted {
                    assert!(
                        actual[path] == *bytes,
                        "{label} {mode} {cache} {}",
                        path.display()
                    );
                }
                assert_eq!(fs::read_to_string(root.join("host.txt")).unwrap(), "host");
            }
        }
    }
}

#[test]
fn rust_thread_safety_rejects_unknown_and_duplicate_modes_before_emission() {
    for (label, binary) in binaries() {
        let work = TempDir::new().unwrap();
        let root = work.path();
        for (setting, cause) in [
            ("send", "unknown thread_safety"),
            ("sync", "unknown thread_safety"),
            ("other", "unknown thread_safety"),
            ("local; thread_safety send_sync", "duplicate"),
        ] {
            write_skip_package(
                root,
                "app",
                &format!(r#"target rust {{ out "out"; thread_safety {setting} }}"#),
            );
            assert_build_rejected(label, &run(&binary, root, &["build"]), cause);
            assert!(!root.join("out").exists());
        }
    }
}

#[test]
fn source_output_validates_names_and_reports_only_relevant_warnings() {
    for (label, binary) in binaries() {
        let work = TempDir::new().unwrap();
        let root = work.path();
        for (settings, cause) in [
            ("output invalid", "invalid"),
            ("output source; output package", "duplicate"),
            ("output source; naming { package \"@bad\" }", "npm"),
        ] {
            write_skip_package(
                root,
                "app",
                &format!("target js {{ out \"out\"; {settings} }}"),
            );
            assert_build_rejected(label, &run(&binary, root, &["build"]), cause);
            assert!(!root.join("out").exists());
        }
        for value in ["source", "package", "()"] {
            write_skip_package(
                root,
                "app",
                &format!("target kio-prime {{ out \"out\"; output {value} }}"),
            );
            assert!(!run(&binary, root, &["build"]).status.success());
            assert!(!root.join("out").exists());
        }
        write_skip_package(
            root,
            "app",
            &format!(
                r#"
            target java {{ out "out/java"; output source; naming {{ package "java.acme"; artifact "{}" }} }};
            target js {{ out "out/js"; output source; naming {{ package "con" }} }};
            target haskell {{ out "out/hs"; output source; naming {{ package "base" }} }}
        "#,
                "a".repeat(254)
            ),
        );
        let report = run(&binary, root, &["build"]);
        assert_success(label, &report);
        let stderr = String::from_utf8(report.stderr).unwrap();
        assert!(
            stderr.contains("unimportable-target-name") && stderr.contains("java.acme"),
            "{stderr}"
        );
        assert!(
            !stderr.contains("nonportable-target-name") && !stderr.contains("dependency cycle"),
            "{stderr}"
        );
    }
}

#[test]
fn runtime_checks_select_only_dynamic_runtimes_and_survive_artifact_reuse() {
    for (label, binary) in binaries() {
        let work = TempDir::new().unwrap();
        let root = work.path();
        let build = |setting: &str| {
            let targets = ["js", "ts", "python"]
                .map(|id| format!("target {id} {{ out \"generated/{id}\"; {setting} }}"))
                .join(";\n");
            write_skip_package(root, "app", &targets);
            let file = root.join("app.pkg.kio");
            write(
                &file,
                &fs::read_to_string(&file)
                    .unwrap()
                    .replace("cache ();", "cache \"cache\";"),
            );
            assert_success(label, &run(&binary, root, &["build"]));
            assert_success(label, &run(&binary, root, &["build", "--check"]));
            let tree = output_tree(&root.join("generated"));
            assert!(tree[Path::new("js/app.js")] == tree[Path::new("ts/app.js")]);
            tree
        };
        let plain = build("");
        let checked = build("runtime_checks host_boundary");
        for (path, bytes) in &plain {
            let runtime = path.extension().is_some_and(|ext| ext == "js")
                || path.ends_with("src/app/__init__.py");
            assert_eq!(bytes != &checked[path], runtime, "{}", path.display());
        }
        for setting in ["runtime_checks ((()))", ""] {
            assert!(plain == build(setting));
        }
        assert!(checked == build("runtime_checks host_boundary"));
        for backend in ["rust", "go", "java", "swift", "haskell", "kio-prime"] {
            write_skip_package(
                root,
                "app",
                &format!("target {backend} {{ out \"other\"; runtime_checks host_boundary }}"),
            );
            let result = run(&binary, root, &["build"]);
            let message = String::from_utf8_lossy(&result.stderr);
            assert_eq!(result.status.code(), Some(11), "{label} {backend}");
            assert!(
                message.contains("runtime_checks")
                    && message.contains(backend)
                    && !message.contains("expected String"),
                "{message}"
            );
        }
        for key in [
            "runtime_checks invalid",
            "runtime_checks (); runtime_checks host_boundary",
        ] {
            write_skip_package(
                root,
                "app",
                &format!("target js {{ out \"other\"; {key} }}"),
            );
            assert_build_rejected(label, &run(&binary, root, &["build"]), "runtime_checks");
        }
    }
}

#[test]
fn target_defaults_do_not_admit_unit_as_an_alias() {
    for (label, binary) in binaries() {
        let work = TempDir::new().unwrap();
        let root = work.path();
        for backend in [
            "js", "ts", "python", "rust", "java", "swift", "go", "haskell",
        ] {
            for key in ["baseline", "output"] {
                write_skip_package(
                    root,
                    "app",
                    &format!("target {backend} {{ out \"out\"; {key} ((())) }}"),
                );
                let result = run(&binary, root, &["build"]);
                let message = String::from_utf8_lossy(&result.stderr);
                assert_eq!(
                    result.status.code(),
                    Some(11),
                    "{label} {backend}: {message}"
                );
                assert!(
                    message.contains(key) && !message.contains("expected ()"),
                    "{message}"
                );
                assert!(!root.join("out").exists());
            }
        }
    }
}

#[test]
fn clean_dep_previews_and_checks_the_complete_selection_before_removing() {
    for (name, binary) in binaries() {
        let temp = TempDir::new().unwrap();
        let root = temp.path();
        write(&root.join("app.pkg.kio"), "pkg app;\n");
        for dep in ["alpha", "beta"] {
            write(
                &root.join(format!("{dep}.dep.kio")),
                &format!("dep {dep};\nsource {{ path \"vendor/{dep}/{dep}.pkg.kio\" }}\n"),
            );
            write(
                &root.join(format!("vendor/{dep}/{dep}.pkg.kio")),
                &format!("pkg {dep};\n"),
            );
            write(
                &root.join(format!("deps/orig/{dep}/hello.kio")),
                "mod hello;\n",
            );
            write(
                &root.join(format!("deps/remapped/{dep}/hello.kio")),
                &format!("mod {dep}/hello;\n"),
            );
        }
        let help = run(&binary, root, &["clean"]);
        assert_success(name, &help);
        assert!(String::from_utf8_lossy(&help.stdout).contains(&format!("{name} clean")));
        let unrecognized = run(&binary, root, &["dep", "clean", "alpha"]);
        assert_eq!(unrecognized.status.code(), Some(2));
        let invalid = run(&binary, root, &["clean", "dep", "alpha", "misspelled"]);
        assert_eq!(invalid.status.code(), Some(30));
        let before = output_tree(root);
        let preview = run(&binary, root, &["clean", "dep", "--dry-run", "alpha"]);
        assert_success(name, &preview);
        let text = String::from_utf8(preview.stdout)
            .unwrap()
            .replace('\\', "/");
        assert!(text.contains("alpha") && !text.contains("beta"), "{text}");
        assert_eq!(output_tree(root), before);
        for tree in ["orig", "remapped"] {
            assert!(root.join(format!("deps/{tree}/alpha/hello.kio")).is_file());
            assert!(text.contains(&format!("deps/{tree}/alpha")), "{text}");
        }
        for _ in 0..2 {
            assert_success(name, &run(&binary, root, &["clean", "dep", "alpha"]));
            for tree in ["orig", "remapped"] {
                assert!(!root.join(format!("deps/{tree}/alpha")).exists());
                assert!(root.join(format!("deps/{tree}/beta/hello.kio")).is_file());
            }
            assert!(root.join("alpha.dep.kio").is_file());
            assert!(root.join("vendor/alpha/alpha.pkg.kio").is_file());
        }
        assert_success(name, &run(&binary, root, &["clean", "dep"]));
        for tree in ["orig", "remapped"] {
            assert!(!root.join(format!("deps/{tree}/beta")).exists());
        }
    }
}

#[test]
fn output_ownership_is_checked_for_all_targets_before_replacement() {
    for (name, binary) in binaries() {
        let temp = TempDir::new().unwrap();
        let root = temp.path();
        write_skip_package(
            root,
            "app",
            r#"target js { out "gen/js" }; target python { out "gen/py" }"#,
        );
        write(&root.join("gen/py/notes.txt"), "keep me");
        let refused = run(&binary, root, &["build"]);
        assert_eq!(refused.status.code(), Some(40), "{name} {refused:?}");
        assert!(String::from_utf8_lossy(&refused.stderr).contains(".kio-generated"));
        assert_eq!(
            fs::read_to_string(root.join("gen/py/notes.txt")).unwrap(),
            "keep me"
        );
        assert!(!root.join("gen/js").exists());
    }
}

#[test]
fn rebuild_and_clean_require_the_same_package_and_target_even_on_cache_hits() {
    for (label, binary) in binaries() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        write_skip_package(
            root,
            "app",
            r#"target (js, "web") { out "web" }; target (js, "other") { out "second" }"#,
        );
        let manifest = root.join("app.pkg.kio");
        write(
            &manifest,
            &fs::read_to_string(&manifest)
                .unwrap()
                .replace("cache ();", r#"cache "cache";"#),
        );
        assert_success(label, &run(&binary, root, &["build"]));
        let web = root.join("web");
        let marker = web.join(".kio-generated");
        let saved = fs::read_to_string(&marker).unwrap();
        assert!(saved.contains("JavaScript output of the app package"));
        assert!(saved.contains("https://jdevuyst.github.io/kio/"));
        assert!(!saved.contains(&root.to_string_lossy().to_string()));
        write(&web.join("notes.bak"), "mine");
        let other = root.join("second/.kio-generated");
        for invalid in [
            String::new(),
            fs::read_to_string(other).unwrap(),
            saved.replace("app", "another"),
        ] {
            write(&marker, &invalid);
            let before = output_tree(root);
            for args in [
                &["clean", "build", "--dry-run"][..],
                &["clean", "build"],
                &["build"],
            ] {
                assert_build_rejected(label, &run(&binary, root, args), ".kio-generated");
                assert_eq!(before, output_tree(root), "{label} {args:?}");
            }
        }
        write(&marker, &saved);
        let before = output_tree(root);
        let preview = run(
            &binary,
            root,
            &["clean", "build", "--dry-run", "--pkg=app", "web"],
        );
        assert_success(label, &preview);
        assert!(String::from_utf8_lossy(&preview.stdout).contains("web"));
        assert_eq!(before, output_tree(root));
        assert_build_rejected(
            label,
            &run(&binary, root, &["clean", "build", "web", "typo"]),
            "unknown target",
        );
        assert_eq!(before, output_tree(root));
        assert_success(label, &run(&binary, root, &["build", "web"]));
        assert!(!web.join("notes.bak").exists());
        assert_eq!(fs::read_to_string(&marker).unwrap(), saved);
        assert_success(label, &run(&binary, root, &["build", "--check"]));
        write(&root.join("src/main.kio"), "(((");
        for _ in 0..2 {
            assert_success(label, &run(&binary, root, &["clean", "build", "web"]));
            assert!(!web.exists());
            assert!(root.join("second/.kio-generated").is_file());
        }
        assert_success(label, &run(&binary, root, &["clean", "build"]));
        assert!(!root.join("second").exists());
        assert!(root.join("cache").exists());
    }
}

#[test]
fn documentation_cleanup_and_rebuilding_share_ownership_and_format_selection() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let binary = test_binary!("kio");
    write_skip_package(
        root,
        "app",
        r#"docs { md_src "docs"; html_out "site"; md_out "book" }"#,
    );
    write(&root.join("docs/guide.md"), "# Hello\n");
    let call = |args: &[&str]| run(&binary, root, args);
    assert_success("build", &call(&["doc", "build"]));
    let html = root.join("site/.kio-generated");
    let md = root.join("book/.kio-generated");
    write(&root.join("site/old.html"), "discard");
    write(&root.join("book/backup.bak"), "discard");
    let saved = fs::read_to_string(&md).unwrap();
    assert!(saved.contains("Markdown documentation of the app package"));
    assert!(saved.contains("https://jdevuyst.github.io/kio/"));
    write(&md, &fs::read_to_string(&html).unwrap());
    let before = output_tree(root);
    for cmd in [
        &["clean", "doc"][..],
        &["doc", "build"],
        &["clean", "doc", "--dry-run"],
    ] {
        assert_build_rejected("docs", &call(cmd), ".kio-generated");
        assert_eq!(before, output_tree(root));
    }
    expect_differences(
        &call(&["doc", "build", "--check"]),
        &["changed", ".kio-generated"],
    );
    assert_eq!(before, output_tree(root));
    write(&md, &saved);
    let before = output_tree(root);
    let preview = call(&["clean", "doc", "--format", "html", "--dry-run"]);
    assert_success("preview", &preview);
    let text = String::from_utf8_lossy(&preview.stdout);
    assert!(text.contains("site") && !text.contains("book"), "{text}");
    assert_eq!(before, output_tree(root));
    assert_success("rebuild", &call(&["doc", "build", "--format=md"]));
    assert!(!root.join("book/backup.bak").exists());
    assert!(root.join("site/old.html").exists());
    assert_success("clean html", &call(&["clean", "doc", "--format=html"]));
    assert!(md.is_file() && !root.join("site").exists());
    fs::remove_file(root.join("docs/guide.md")).unwrap();
    fs::remove_dir(root.join("docs")).unwrap();
    for _ in 0..2 {
        assert_success("clean all", &call(&["clean", "doc"]));
    }
    assert!(!root.join("book").exists());
}

#[test]
fn cleanup_does_not_remove_cache_or_follow_a_forged_marker() {
    for (label, binary) in binaries() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        write_skip_package(root, "app", r#"target js { out "web" }"#);
        let call = |args: &[&str]| run(&binary, root, args);
        assert_success(label, &call(&["build"]));
        let manifest = root.join("app.pkg.kio");
        let package = fs::read_to_string(&manifest).unwrap();
        write(
            &manifest,
            &package.replace("cache ();", r#"cache "web/cache";"#),
        );
        write(&root.join("web/cache/keep"), "mine");
        let before = output_tree(root);
        for args in [
            &["clean", "build"][..],
            &["build"],
            &["clean", "build", "--dry-run"],
        ] {
            assert_build_rejected(label, &call(args), "package cache");
            assert_eq!(before, output_tree(root));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            write(&manifest, &package);
            let marker = root.join("web/.kio-generated");
            let other = root.join("copied");
            fs::rename(&marker, &other).unwrap();
            symlink(&other, &marker).unwrap();
            for args in [&["clean", "build"][..], &["build"]] {
                assert_build_rejected(label, &call(args), ".kio-generated");
                assert!(other.is_file() && marker.is_symlink());
            }
        }
    }
}

#[test]
fn a_missing_intermediate_directory_cannot_hide_an_existing_destination() {
    for (label, binary) in binaries() {
        let work = TempDir::new().unwrap();
        let root = work.path();
        write_skip_package(root, "app", r#"target js { out "absent/../web"; }"#);
        write(&root.join("web/keep.txt"), "mine");
        let before = output_tree(root);
        for cmd in [
            &["clean", "build", "--dry-run"][..],
            &["clean", "build"],
            &["build"],
        ] {
            assert_build_rejected(label, &run(&binary, root, cmd), ".kio-generated");
            assert_eq!(before, output_tree(root));
        }
        fs::remove_file(root.join("web/keep.txt")).unwrap();
        for command in [&["build"][..], &["build", "--check"], &["clean", "build"]] {
            assert_success(label, &run(&binary, root, command));
            assert!(!root.join("absent").exists());
        }
        assert!(!root.join("web").exists());
    }
}

#[test]
fn package_path_inventory_is_read_only_and_includes_nested_packages() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    fs::create_dir(root.join("first")).unwrap();
    fs::write(
        root.join("first/one.pkg.kio"),
        r#"pkg one;
build {
  cache "out/.cache/";
  target js { out "out/js/"; baseline es2020; };
  docs { md_src "docs"; md_out "out/pages/"; html_out (); };
};"#,
    )
    .unwrap();
    fs::create_dir(root.join("second")).unwrap();
    fs::write(root.join("second/two.pkg.kio"), "pkg two;").unwrap();
    let inspect = || {
        Command::new(test_binary!("kio"))
            .current_dir(root)
            .args(["debug", "package-paths", "first", "second"])
            .output()
            .unwrap()
    };
    let result = inspect();
    assert!(result.status.success(), "{result:?}");
    let data: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(data[0][0]["build"], serde_json::json!(["out/js/"]));
    assert_eq!(data[0][0]["doc"], serde_json::json!(["out/pages/"]));
    assert_eq!(data[0][0]["cache"], "out/.cache/");
    assert_eq!(
        data[1][0],
        serde_json::json!({"dir":"","build":[],"doc":[],"cache":null})
    );
    assert!(!root.join("first/out").exists());
    fs::create_dir(root.join("second/nested")).unwrap();
    fs::write(root.join("second/nested/more.pkg.kio"), "pkg more;").unwrap();
    let result = inspect();
    assert!(result.status.success(), "{result:?}");
    let data: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(data[1][1]["dir"], "nested");
    fs::write(root.join("second/nested/extra.pkg.kio"), "pkg extra;").unwrap();
    let result = inspect();
    assert!(
        !result.status.success() && result.stdout.is_empty(),
        "{result:?}"
    );
}
