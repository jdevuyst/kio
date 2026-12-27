//! Exercise the application API through the same imports as a Rust dependent.
#![cfg(all(feature = "surface", feature = "cli", not(target_arch = "wasm32")))]

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use kio_lang::api::{Sources, compile, format, highlight, typecheck};
use support::test_binary;

#[test]
fn a_closed_source_map_reports_authored_locations_and_fixes() {
    let source = "mod api; pub fn demo() -> . { let unused = (); () }";
    let files = BTreeMap::from([("api.kio", source), ("photo.png", "not Kio source")]);
    let report = typecheck(&Sources::from_files(files).unwrap()).unwrap();
    let [warning] = report.warnings() else {
        panic!("expected one warning")
    };
    assert_eq!(warning.code(), Some("unused-binding"));
    let location = warning.location().unwrap();
    assert_eq!(location.file(), Some(Path::new("api.kio")));
    assert_eq!(&source[location.byte_range().unwrap()], "unused");
    let fix = warning
        .fixes()
        .iter()
        .find(|fix| fix.is_machine_applicable())
        .expect("expected the authored unused-binding fix");
    let [edit] = fix.edits() else {
        panic!("expected one binding edit")
    };
    assert_eq!(edit.replacement(), "_unused");

    let broken = "mod api; pub fn demo() -> . { missing }";
    let errors = typecheck(&Sources::from_files([("api.kio", broken)]).unwrap()).unwrap_err();
    let diagnostic = &errors.diagnostics()[0];
    let location = diagnostic.location().unwrap();
    assert_eq!(location.file(), Some(Path::new("api.kio")));
    assert_eq!(&broken[location.byte_range().unwrap()], "missing");
    assert!(Sources::from_files([("./api.kio", source), ("api.kio", source)]).is_err());
    assert!(Sources::from_files([("../escaped.kio", source)]).is_err());
}

#[test]
fn an_unused_private_declaration_exposes_its_removal_edit() {
    let source = "mod api; fn retired() -> . { () } pub fn demo() -> . { () }";
    let report = typecheck(&Sources::from_files([("api.kio", source)]).unwrap()).unwrap();
    let [warning] = report.warnings() else {
        panic!("expected one private declaration warning")
    };
    assert_eq!(warning.code(), Some("unused-private-declaration"));
    let fix = warning
        .fixes()
        .iter()
        .find(|fix| fix.is_machine_applicable())
        .unwrap();
    let [edit] = fix.edits() else {
        panic!("expected the declaration removal")
    };
    assert!(edit.replacement().is_empty());
    assert!(source[edit.location().byte_range().unwrap()].contains("fn retired()"));
}

#[test]
fn an_unused_declaration_reports_its_documentation_reference_in_another_file() {
    let provider = "mod api/lib; pub(api) fn hidden() { () }";
    let client = "mod api; import api/lib { fn hidden as renamed }
/// See [`renamed`].
pub fn guide() { () }";
    let sources = Sources::from_files([("api.kio", client), ("api/lib.kio", provider)]).unwrap();
    let report = typecheck(&sources).unwrap();
    let warning = report
        .warnings()
        .iter()
        .find(|diagnostic| diagnostic.code() == Some("unused-scoped-declaration"))
        .unwrap();
    let primary = warning.location().unwrap();
    assert_eq!(primary.file(), Some(Path::new("api/lib.kio")));
    let [(reference, _)] = warning.related().collect::<Vec<_>>()[..] else {
        panic!("expected the documentation link as a related location")
    };
    assert_eq!(reference.file(), Some(Path::new("api.kio")));
    assert_eq!(&client[reference.byte_range().unwrap()], "renamed");
    let import = report
        .warnings()
        .iter()
        .find(|diagnostic| diagnostic.code() == Some("unused-import"))
        .unwrap();
    let [removal] = import.fixes() else {
        panic!("expected an import removal candidate")
    };
    assert!(!removal.is_machine_applicable());
}

#[test]
fn an_unchecked_removal_in_a_documented_example_requires_review() {
    let source = "mod api; fn retired() { () }
/// ```kio {@}
/// retired()
/// ```
pub fn guide() { () }";
    let report = typecheck(&Sources::from_files([("api.kio", source)]).unwrap()).unwrap();
    let [warning] = report.warnings() else {
        panic!("expected the unused private declaration")
    };
    assert_eq!(warning.related().count(), 0);
    let [removal] = warning.fixes() else {
        panic!("expected a removal candidate")
    };
    assert!(!removal.is_machine_applicable());
}

#[test]
fn a_closed_project_does_not_create_its_configured_cache() {
    let scratch = tempfile::tempdir().unwrap();
    let cache = scratch.path().join("configured-cache");
    let manifest = format!(
        "pkg app; bridge {{ api }} build {{ cache {:?}; target js {{ out \"out/js\"; }} }}",
        cache.to_string_lossy(),
    );
    let input = Sources::from_files([
        ("app.pkg.kio", manifest.as_str()),
        ("src/api.kio", "mod api; pub fn run() -> . { () }"),
    ])
    .unwrap();
    typecheck(&input).unwrap();
    compile(&input, Path::new("app.pkg.kio"), "js").unwrap();
    assert!(!cache.exists());
}

#[test]
fn disk_and_memory_projects_check_unselected_outputs() {
    let api = "mod api; pub fn run() -> . { () }";
    let path = Path::new("app.pkg.kio");
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("src/api.kio"), api);
    let disk = Sources::from_dir(dir.path()).unwrap();
    for (other, conflict) in [
        (r#"target rust { out "lib" }"#, false),
        (r#"target rust { out "out-sibling" }"#, false),
        (r#"target rust { out "../out" }"#, false),
        (r#"target rust { out "out" }"#, true),
        (r#"target rust { out "out/nested" }"#, true),
        (r#"target rust { out "lib/../out" }"#, true),
        (r#"docs { md_src "guide"; html_out "site" }"#, false),
        (r#"docs { md_src "guide"; html_out "out/site" }"#, true),
        (r#"docs { md_src "."; html_out "../site" }"#, true),
    ] {
        let source = format!(
            r#"pkg app; bridge {{ api }} build {{ target js {{ out "out"; }}; {other}; }}"#
        );
        fs::write(dir.path().join(path), &source).unwrap();
        let memory =
            Sources::from_files([("app.pkg.kio", source.as_str()), ("src/api.kio", api)]).unwrap();
        for input in [&memory, &disk] {
            for result in [
                compile(input, path, "js").map(|_| ()),
                typecheck(input).map(|_| ()),
            ] {
                if conflict {
                    let error = result.unwrap_err();
                    let first = &error.diagnostics()[0];
                    assert!(first.message().contains("overlap"), "{other}: {error:?}");
                    assert_eq!(first.location().unwrap().file(), Some(path));
                } else {
                    result.unwrap();
                }
            }
        }
        assert!(!dir.path().join("out").exists());
    }
}

#[test]
fn the_directory_observes_saved_edits_and_preserves_package_boundaries() {
    let dir = tempfile::tempdir().unwrap();
    let disk = Sources::from_dir(dir.path()).unwrap();
    let src = dir.path().join("api.kio");
    write(&src, "mod api; pub fn demo() -> . { () }");
    write(&dir.path().join("nested/nested.pkg.kio"), "pkg nested;");
    write(&dir.path().join("nested/bad.kio"), "not a Kio module");
    assert!(typecheck(&disk).is_ok());
    write(&src, "mod api; pub fn demo() -> . { missing }");
    assert!(typecheck(&disk).is_err());
    fs::write(&src, [0xff]).unwrap();
    let error = typecheck(&disk).unwrap_err();
    let location = error.diagnostics()[0].location().unwrap();
    assert_eq!(location.file(), Some(Path::new("api.kio")));
    assert!(location.byte_range().is_none());
}

#[test]
fn formatting_and_highlighting_accept_a_standalone_buffer() {
    let source = "mod api;pub fn demo()->. {() }";
    let formatted = format("api.kio", source).unwrap();
    assert_ne!(formatted, source);
    assert_eq!(format("api.kio", &formatted).unwrap(), formatted);
    let tokens = highlight(source).unwrap();
    assert!(tokens.iter().any(|token| {
        token.class() == "keyword.declaration" && &source[token.byte_range()] == "fn"
    }));
}

#[test]
fn every_target_compiles_to_the_cli_package_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let kio = test_binary!("kio");
    let targets = [
        "js",
        "ts",
        "rust",
        "go",
        "python",
        "java",
        "swift",
        "haskell",
        "kio-prime",
    ];
    let declarations = targets
        .iter()
        .map(|target| format!(r#"target {target} {{ out "out/{target}"; }};"#))
        .collect::<Vec<_>>()
        .join("\n");
    let manifest =
        format!("pkg app; bridge {{ api }} build {{ cache \"out/.kio-cache/\"; {declarations} }}");
    let api = "mod api; import util/helper { fn unit }; pub fn demo() -> . { unit() }";
    let helper = "mod util/helper; pub fn unit() -> . { () }";
    write(&root.join("app.pkg.kio"), &manifest);
    write(&root.join("src/api.kio"), api);
    write(&root.join("src/util/helper.kio"), helper);
    run(&kio, root, &["sig", "stage"]);
    run(&kio, root, &["sig", "commit"]);
    let signature = fs::read_to_string(root.join("app.sig.kio")).unwrap();
    let input = Sources::from_files([
        ("packages/one/app.pkg.kio", manifest.as_str()),
        ("packages/one/app.sig.kio", signature.as_str()),
        ("packages/one/src/api.kio", api),
        ("packages/one/src/util/helper.kio", helper),
        ("packages/two/app.pkg.kio", "pkg app;"),
        ("packages/two/src/bad.kio", "not a Kio module"),
    ])
    .unwrap();
    let manifest_path = Path::new("packages/one/app.pkg.kio");
    assert!(compile(&input, manifest_path, "unknown").is_err());
    let disk = Sources::from_dir(root).unwrap();
    let mut expected = BTreeMap::new();
    for target in targets {
        let report = compile(&input, manifest_path, target).unwrap();
        let collected: BTreeMap<_, _> = report
            .files()
            .iter()
            .map(|file| (file.path().to_owned(), file.bytes().to_vec()))
            .collect();
        assert!(!collected.is_empty(), "{target}");
        assert!(
            report.warnings().is_empty(),
            "{target}: {:?}",
            report.warnings()
        );
        if target == "kio-prime" {
            assert!(collected.contains_key(Path::new("src/util/helper.kio")));
            assert!(collected.contains_key(Path::new("app.sig.kio")));
        }
        if target == "ts" {
            let files = compile(&disk, Path::new("app.pkg.kio"), target).unwrap();
            assert!(
                files
                    .files()
                    .iter()
                    .any(|file| file.path().extension().is_some_and(|ext| ext == "ts"))
            );
        }
        run(&kio, root, &["--no-cache", "build", target]);
        let output = root.join("out").join(target);
        assert_eq!(collected, emitted_files(&output), "{target}");
        expected.insert(target, collected);
    }

    // Dispatch all targets together, then force restoration of every tree.
    run(&kio, root, &["build"]);
    run(&kio, root, &["build", "--check"]);
    for (target, files) in &expected {
        let output = root.join("out").join(target);
        assert_eq!(*files, emitted_files(&output), "cold {target}");
        let file = output.join(files.first_key_value().unwrap().0);
        let stale = output.join("stale");
        fs::rename(&file, &stale).unwrap();
        let check = Command::new(&kio)
            .current_dir(root)
            .args(["build", "--check", target])
            .output()
            .unwrap();
        assert_eq!(check.status.code(), Some(41), "{target}: {check:?}");
        assert!(stale.is_file() && !file.exists(), "{target}");
    }
    let restored = Command::new(&kio)
        .current_dir(root)
        .arg("build")
        .env("KIO_DEBUG_TIMING", "build")
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&restored.stderr);
    assert!(restored.status.success(), "{log}");
    for (target, files) in expected {
        assert!(
            log.contains(&format!("backend={target} artifact_hit=1")),
            "{log}"
        );
        assert_eq!(
            files,
            emitted_files(&root.join("out").join(target)),
            "warm {target}"
        );
    }
}

fn write(file: &Path, text: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

fn run(binary: &Path, root: &Path, args: &[&str]) {
    let output = Command::new(binary)
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn emitted_files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn add(root: &Path, dir: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                add(root, &path, files);
            } else if entry.file_name() != ".kio-generated" {
                files.insert(
                    path.strip_prefix(root).unwrap().to_owned(),
                    fs::read(path).unwrap(),
                );
            }
        }
    }
    let mut files = BTreeMap::new();
    add(root, root, &mut files);
    files
}
