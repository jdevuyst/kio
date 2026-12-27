//! Exercise the installed script with a real index and no remote.
#![cfg(feature = "surface")]
mod support;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use support::test_binary;

#[test]
fn an_explicit_build_checks_sibling_outputs_and_all_configured_targets() {
    let repo = Repo::new();
    let package = repo.root.join("component");
    fs::create_dir(&package).unwrap();
    let kio = |args: &[&str]| {
        let output = repo
            .command(test_binary!("kio"))
            .current_dir(&package)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?} {output:?}");
    };
    kio(&[
        "init",
        "hello",
        "--target",
        "js",
        "--target",
        "ts",
        "--git-hooks=build",
    ]);
    let manifest = package.join("hello.pkg.kio");
    let text = fs::read_to_string(&manifest)
        .unwrap()
        .replace("out/js/", "../sibling/js/");
    fs::write(&manifest, text).unwrap();
    kio(&["build"]);
    repo.git(&[
        "add",
        "component/src/main.kio",
        "component/hello.pkg.kio",
        "sibling/js",
        "component/out/ts",
    ]);
    repo.verify(true);
    repo.git(&["rm", "-r", "--cached", "sibling/js", "component/out/ts"]);
    let text = repo.verify(false);
    assert!(
        text.contains("missing") && text.contains("sibling") && text.contains("out/ts"),
        "{text}"
    );
    assert!(repo.root.join("sibling/js").is_dir());
    assert!(package.join("out/ts").is_dir());
}

#[test]
fn custom_hook_path_is_preserved_before_installing_anything() {
    let repo = Repo::new();
    repo.git(&["config", "core.hooksPath", "custom hooks"]);
    let status = repo.kio(&["setup"]);
    assert!(status.contains("core.hooksPath"), "{status}");
    let result = repo
        .command(test_binary!("kio"))
        .args(["init", "hello", "--git-hooks"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert!(!repo.root.join("src/main.kio").exists() && !repo.hook().exists());
    assert_eq!(
        repo.git(&["config", "--get", "core.hooksPath"]),
        b"custom hooks\n"
    );
}

struct Repo {
    dir: tempfile::TempDir,
    root: PathBuf,
}

impl Repo {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("host project");
        fs::create_dir(&root).unwrap();
        let repo = Self { dir, root };
        // TMPDIR can be inside a checkout. Own the hook destination before
        // running any Kio command, even in tests that start with kio init.
        repo.git(&["init", "--quiet"]);
        assert!(repo.root.join(".git").is_dir());
        repo
    }

    fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let exe = test_binary!("kio");
        let mut command = Command::new(program);
        let path = std::env::var_os("PATH").unwrap();
        let path = std::env::join_paths(
            std::iter::once(exe.parent().unwrap().to_owned()).chain(std::env::split_paths(&path)),
        )
        .unwrap();
        command
            .current_dir(&self.root)
            .env("PATH", path)
            .env("GIT_CEILING_DIRECTORIES", self.dir.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.dir.path().join("global"))
            .env("KIO_CACHE_HOME", self.dir.path().join("shared"));
        for name in [
            "GIT_DIR",
            "GIT_COMMON_DIR",
            "GIT_INDEX_FILE",
            "GIT_WORK_TREE",
            "GIT_CONFIG_COUNT",
            "GIT_TEMPLATE_DIR",
        ] {
            command.env_remove(name);
        }
        command
    }
    fn kio(&self, args: &[&str]) -> String {
        let out = self
            .command(test_binary!("kio"))
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    }
    fn git(&self, args: &[&str]) -> Vec<u8> {
        let out = self.command("git").args(args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        out.stdout
    }
    fn verify(&self, pass: bool) -> String {
        let Output {
            status,
            stdout,
            stderr,
        } = self
            .command("git")
            .args(["hook", "run", "pre-commit"])
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&stdout),
            String::from_utf8_lossy(&stderr)
        );
        assert_eq!(status.success(), pass, "{text}");
        text
    }
    fn write(&self, name: &str, data: impl AsRef<[u8]>) {
        let path = self.root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
    fn hook(&self) -> PathBuf {
        self.root.join(".git/hooks/pre-commit")
    }
}

#[test]
fn format_only_checks_the_index_and_keeps_both_versions() {
    let repo = Repo::new();
    let summary = repo.kio(&["init", "hello", "--git-hooks"]);
    assert!(summary.contains("docs/hosts/js.md") && summary.contains("kio setup"));
    let source = fs::read(repo.root.join("src/main.kio")).unwrap();
    let unformatted = [b"  ".as_slice(), source.as_slice()].concat();
    repo.git(&["add", "hello.pkg.kio", "src/main.kio"]);
    repo.write("src/main.kio", &unformatted);
    repo.verify(true);
    assert_eq!(
        fs::read(repo.root.join("src/main.kio")).unwrap(),
        unformatted
    );
    assert_eq!(repo.git(&["show", ":src/main.kio"]), source);
    repo.git(&["add", "src/main.kio"]);
    repo.write("src/main.kio", &source);
    assert!(repo.verify(false).contains("main.kio"));
    assert_eq!(repo.git(&["show", ":src/main.kio"]), unformatted);
    assert_eq!(fs::read(repo.root.join("src/main.kio")).unwrap(), source);
    repo.git(&["add", "src/main.kio"]);
    repo.write("src/sub dir/another.kio", b"     mod another;\n");
    repo.git(&["add", "src/sub dir"]);
    assert!(repo.verify(false).contains("another.kio"));
    repo.git(&["rm", "--cached", "src/sub dir/another.kio"]);
    repo.verify(true);
    assert!(!repo.root.join("out").exists());
}

#[cfg(unix)]
#[test]
fn staged_fmt_only_decodes_names_of_the_selected_files() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let repo = Repo::new();
    repo.kio(&["init", "hello", "--git-hooks"]);
    repo.git(&["add", "src/main.kio"]);
    let hash = String::from_utf8(repo.git(&["rev-parse", ":src/main.kio"])).unwrap();
    let output = repo
        .command("git")
        .args(["update-index", "--add", "--cacheinfo", "100644"])
        .arg(hash.trim())
        .arg(OsStr::from_bytes(b"other-\x80.txt"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    repo.verify(true);
    repo.write("src/main.kio", b"    mod main;\n");
    repo.git(&["add", "src/main.kio"]);
    assert!(repo.verify(false).contains("main.kio"));
}

#[test]
fn preserve_custom_content_and_remove_individual_checks() {
    let repo = Repo::new();
    repo.kio(&["init", "hello", "--git-hooks=check,fmt"]);
    let hook = repo.hook();
    let initial = fs::read(&hook).unwrap();
    repo.kio(&["setup", "--git-hooks=check"]);
    repo.kio(&["setup", "--remove", "--git-hooks", "--dry-run"]);
    assert_eq!(fs::read(&hook).unwrap(), initial);
    repo.kio(&["setup", "--remove", "--git-hooks=check"]);
    assert!(repo.kio(&["setup"]).contains("Pre-commit checks  fmt"));
    repo.git(&["add", "src/main.kio"]);
    repo.verify(true);
    repo.kio(&["setup", "--remove", "--git-hooks"]);
    assert!(!hook.exists());
    repo.write(".git/hooks/pre-commit", b"#!/bin/sh\n# custom\n");
    for args in [
        vec!["setup", "--git-hooks", "--agents-md"],
        vec!["setup", "--remove", "--git-hooks"],
    ] {
        let out = repo
            .command(test_binary!("kio"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2));
        assert!(!repo.root.join("AGENTS.md").exists());
        assert_eq!(fs::read(&hook).unwrap(), b"#!/bin/sh\n# custom\n");
    }
}

#[test]
fn staged_rules_filter_only_missing_artifacts() {
    let repo = Repo::new();
    repo.kio(&["init", "hello", "--git-hooks=git-artifacts"]);
    repo.git(&["add", "src/main.kio", "hello.pkg.kio"]);
    repo.write(".git/info/exclude", b"/out/\n");
    repo.write(".gitignore", b"/out/\n");
    assert!(repo.verify(false).contains("missing"));
    assert!(!repo.root.join("out").exists());
    repo.git(&["add", ".gitignore"]);
    repo.write(".gitignore", b"");
    assert!(repo.verify(true).contains("skipped by staged"));
    repo.kio(&["setup", "--git-hooks=build"]);
    assert!(repo.verify(false).contains("missing"));
    repo.kio(&["build"]);
    repo.git(&["add", "-f", "out/js"]);
    repo.verify(true);
    repo.kio(&["setup", "--remove", "--git-hooks=build"]);
    let tracked = String::from_utf8(repo.git(&["ls-files", "out/js"])).unwrap();
    let marker = "out/js/.kio-generated";
    assert!(tracked.lines().any(|path| path == marker));
    let contents = fs::read(repo.root.join(marker)).unwrap();
    repo.write(marker, b"stale");
    repo.git(&["add", "-f", marker]);
    assert!(repo.verify(false).contains("changed"));
    repo.write(marker, &contents);
    repo.git(&["add", "-f", marker]);
    let generated = tracked.lines().find(|path| path.ends_with(".js")).unwrap();
    repo.write(generated, b"stale");
    repo.git(&["add", "-f", generated]);
    repo.kio(&["build"]);
    assert!(repo.verify(false).contains("changed"));
    repo.git(&["add", "-f", generated]);
    repo.verify(true);
    repo.write("out/js/obsolete", b"");
    repo.git(&["add", "-f", "out/js/obsolete"]);
    assert!(repo.verify(false).contains("extra"));
}

#[test]
fn git_artifacts_skips_disabled_docs_and_named_hooks_require_them() {
    let repo = Repo::new();
    repo.kio(&["init", "hello", "--git-hooks=git-artifacts"]);
    repo.write(
        "hello.pkg.kio",
        "pkg hello;\nbuild { docs { md_src \"docs\"; html_out (); md_out () } }\n",
    );
    repo.write("docs/intro.md", "# Hello\n");
    repo.git(&["add", "hello.pkg.kio", "src/main.kio", "docs"]);
    repo.verify(true);
    repo.kio(&["setup", "--git-hooks=doc-build-md"]);
    assert!(repo.verify(false).contains("md_out"));
    repo.kio(&["setup", "--remove", "--git-hooks=doc-build-md"]);
    repo.kio(&["setup", "--git-hooks=doc-build-html"]);
    assert!(repo.verify(false).contains("html_out"));
}

#[test]
fn doc_build_compares_only_selected_formats_and_honors_explicit_checks() {
    let repo = Repo::new();
    repo.kio(&["init", "hello", "--git-hooks=doc-check,doc-build-md"]);
    repo.write(
        "hello.pkg.kio",
        "pkg hello;\nbuild { docs { md_src \"docs\"; html_out \"site\"; md_out \"book\" } }\n",
    );
    repo.write("docs/guide.md", "# Hello\n");
    repo.write(".gitignore", "/site/\n/book/\n");
    repo.git(&["add", "src/main.kio", "hello.pkg.kio", "docs", ".gitignore"]);
    let msg = repo.verify(false);
    assert!(
        msg.contains("index.md") && !msg.contains("index.html"),
        "{msg}"
    );
    repo.kio(&["setup", "--git-hooks=git-artifacts"]);
    assert!(repo.verify(false).contains("index.md"));
    repo.kio(&["doc", "build", "--format=md"]);
    repo.git(&["add", "-f", "book"]);
    repo.verify(true);
    assert!(!repo.root.join("site").exists());
    repo.kio(&["setup", "--git-hooks=doc-build-html"]);
    assert!(repo.verify(false).contains("index.html"));
}

#[test]
fn check_and_test_use_the_complete_index_in_a_subdirectory() {
    let repo = Repo::new();
    let package = repo.root.join("user's project");
    fs::create_dir(&package).unwrap();
    let init = repo
        .command(test_binary!("kio"))
        .current_dir(&package)
        .args(["init", "hello", "--git-hooks=test,check"])
        .output()
        .unwrap();
    assert!(init.status.success(), "{init:?}");
    repo.git(&["add", "."]);
    repo.write("user's project/src/main.kio", "broken\n");
    repo.verify(true);
    repo.git(&["add", "."]);
    repo.write("user's project/src/main.kio", "mod main;\n");
    assert!(repo.verify(false).contains("test"));
    assert!(!package.join("out").exists());
}

#[test]
fn staged_formatting_uses_the_staged_package_membership() {
    let repo = Repo::new();
    repo.kio(&["init", "hello", "--git-hooks"]);
    repo.write("deps/orig/money/cash.kio", b"    mod cash;\n");
    repo.write("deps/remapped/money/cash.kio", b"    mod money/cash;\n");
    repo.write("site/example.kio", b"    mod example;\n");
    repo.git(&["add", "hello.pkg.kio", "deps", "site"]);
    repo.write(
        "money.dep.kio",
        b"dep money;\n\nsource {\n  path \"../other/other.pkg.kio\";\n}\n",
    );
    repo.verify(true);
    repo.git(&["add", "money.dep.kio"]);
    fs::remove_file(repo.root.join("money.dep.kio")).unwrap();
    let text = repo.verify(false).replace('\\', "/");
    assert!(text.contains("deps/remapped/money/cash.kio"), "{text}");
    assert!(
        !text.contains("deps/orig") && !text.contains("site/example.kio"),
        "{text}"
    );
}

#[test]
fn automatic_formatting_stays_in_the_hooks_package() {
    let repo = Repo::new();
    repo.kio(&["init", "hello", "--git-hooks"]);
    for child in ["site/example", "src/sub"] {
        repo.write(&format!("{child}/demo.pkg.kio"), "pkg demo;\n");
        repo.write(&format!("{child}/src/guide.kio"), "  mod guide;\n");
    }
    repo.kio(&["fmt", "--check"]);
    repo.git(&["add", "hello.pkg.kio", "src", "site"]);
    fs::remove_file(repo.root.join("src/sub/demo.pkg.kio")).unwrap();
    repo.verify(true);
    repo.git(&["add", "src/sub/demo.pkg.kio"]);
    repo.write("src/sub/demo.pkg.kio", "pkg demo;\n");
    repo.kio(&["fmt", "--check"]);
    let text = repo.verify(false);
    assert!(
        text.contains("guide.kio") && !text.contains("site"),
        "{text}"
    );
}

#[cfg(unix)]
#[test]
fn automatic_formatting_ignores_unrelated_non_utf8_names() {
    use std::os::unix::ffi::OsStrExt;
    let repo = Repo::new();
    repo.kio(&["init", "hello", "--git-hooks"]);
    repo.git(&["add", "hello.pkg.kio"]);
    let hash = String::from_utf8(repo.git(&["rev-parse", ":hello.pkg.kio"])).unwrap();
    let output = repo
        .command("git")
        .args(["update-index", "--add", "--cacheinfo", "100644"])
        .arg(hash.trim())
        .arg(std::ffi::OsStr::from_bytes(b"site/other-\x80.kio"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    repo.verify(true);
}

#[cfg(unix)]
#[test]
fn automatic_formatting_of_a_subtree_does_not_open_its_siblings() {
    let repo = Repo::new();
    repo.write("hello.pkg.kio", "pkg hello;\n");
    repo.write("src/a/file.kio", "    mod a/file;\n");
    fs::create_dir(repo.root.join("src/b")).unwrap();
    std::os::unix::fs::symlink("broken.kio", repo.root.join("src/b/broken.kio")).unwrap();
    repo.kio(&["fmt", "src/a"]);
    assert_eq!(
        fs::read_to_string(repo.root.join("src/a/file.kio")).unwrap(),
        "mod a/file;\n"
    );
}

#[test]
fn a_staged_link_cannot_hide_a_changed_module_as_a_nested_package() {
    let repo = Repo::new();
    repo.kio(&["init", "hello", "--git-hooks"]);
    repo.write("dot", ".");
    let oid = String::from_utf8(repo.git(&["hash-object", "-w", "dot"])).unwrap();
    repo.git(&["add", "hello.pkg.kio"]);
    repo.git(&[
        "update-index",
        "--add",
        "--cacheinfo",
        "120000",
        oid.trim(),
        "src/sub/fake.pkg.kio",
    ]);
    repo.git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.org",
        "commit",
        "--no-verify",
        "--no-gpg-sign",
        "-m",
        "Add directory link",
    ]);
    for dir in ["site", "deps/orig/money"] {
        let manifest = format!("{dir}/fake.pkg.kio");
        repo.git(&[
            "update-index",
            "--add",
            "--cacheinfo",
            "120000",
            oid.trim(),
            &manifest,
        ]);
        let path = format!("{dir}/example.kio");
        repo.write(&path, "  mod example;\n");
        repo.git(&["add", &path]);
        repo.verify(true);
    }
    repo.write("src/sub/file.kio", "   mod sub/file;\n");
    repo.git(&["add", "src/sub/file.kio"]);
    let text = repo.verify(false);
    assert!(
        text.contains("cannot verify staged link") && text.contains("fake.pkg.kio"),
        "{text}"
    );
}
