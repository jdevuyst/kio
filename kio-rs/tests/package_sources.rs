//! Command boundaries for package discovery and explicitly selected files.
#![cfg(all(feature = "surface", feature = "cli"))]

mod support;
use std::{fs, path::Path, process::Command};
use support::test_binary;

fn run(cwd: &Path, args: &[&str], expected: i32) -> String {
    let output = Command::new(test_binary!("kio"))
        .current_dir(cwd)
        .arg("--no-cache")
        .args(args)
        .output()
        .unwrap();
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.status.code(), Some(expected), "{args:?}: {log}");
    log
}

#[test]
fn loose_modules_require_explicit_filenames() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("a.kio"), "mod a; equiv first() { (); () }").unwrap();
    for command in ["check", "test"] {
        for args in [
            vec![command],
            vec![command, "a"],
            vec![command, "a.kio", "a"],
        ] {
            let diagnostic = run(root, &args, 2);
            assert!(
                diagnostic.contains(".pkg.kio") && diagnostic.contains("file"),
                "{diagnostic}"
            );
        }
        run(root, &[command, "a.kio"], 0);
        run(root, &[command, "unknown.kio"], 2);
    }
}

#[test]
fn loose_files_read_only_the_requested_modules() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir(root.join("sub")).unwrap();
    fs::write(root.join("a.kio"), "mod a; pub fn answer() { () }").unwrap();
    fs::write(
        root.join("sub/b.kio"),
        "mod sub/b; import a {fn answer} equiv second() { answer(); () }",
    )
    .unwrap();
    fs::write(root.join("unrelated.kio"), "invalid").unwrap();
    fs::write(root.join("junk.dep.kio"), "invalid").unwrap();
    for command in ["check", "test"] {
        run(root, &[command, "a.kio"], 0);
        let log = run(root, &[command, "a.kio", "sub/b.kio"], 0);
        if command == "test" {
            assert!(
                log.contains("pass equiv ") && log.contains("second"),
                "{log}"
            );
        }
        let failure = run(root, &[command, "sub/b.kio"], 12);
        assert!(
            failure.contains("sub/b.kio") && !failure.contains("unrelated"),
            "{failure}"
        );
    }
}

#[test]
fn a_package_reads_its_sources_and_remapped_dependencies() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    for dir in [
        "src/tax",
        "site/_assets",
        "deps/orig/money",
        "deps/remapped/money",
    ] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    fs::write(root.join("shop.pkg.kio"), "pkg shop;").unwrap();
    fs::write(
        root.join("money.dep.kio"),
        r#"dep money; source { path "../money/money.pkg.kio" }"#,
    )
    .unwrap();
    fs::write(
        root.join("src/tax/rates.kio"),
        "mod tax/rates; import money/currency {fn amount} equiv rates() { amount(); () }",
    )
    .unwrap();
    fs::write(
        root.join("deps/remapped/money/currency.kio"),
        "mod money/currency; pub fn amount() { () } equiv cash() { (); () }",
    )
    .unwrap();
    for path in [
        "site/_assets/example.kio",
        "unrelated.kio",
        "deps/orig/money/currency.kio",
    ] {
        fs::write(root.join(path), "invalid").unwrap();
    }
    run(root, &["check"], 0);
    run(root, &["check", "tax/rates"], 0);
    run(root, &["check", "src/tax/rates.kio"], 0);
    let log = run(root, &["test"], 0);
    assert!(log.contains("rates") && !log.contains("cash"), "{log}");
    assert!(run(root, &["test", "--include-deps"], 0).contains("cash"));
    fs::write(root.join("src/invalid.kio"), "invalid").unwrap();
    for command in ["check", "test"] {
        assert!(run(root, &[command, "src/tax/rates.kio"], 11).contains("invalid.kio"));
    }
}

#[test]
fn remap_uses_the_saved_original_and_cleanup_lists_both_copies() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("shop");
    let provider = tmp.path().join("provider");
    fs::create_dir_all(provider.join("src")).unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(provider.join("provider.pkg.kio"), "pkg provider;").unwrap();
    let source = "mod currency;\n\npub fn amount() { () }\n";
    fs::write(provider.join("src/currency.kio"), source).unwrap();
    fs::write(root.join("shop.pkg.kio"), "pkg shop;").unwrap();
    let declaration = root.join("money.dep.kio");
    fs::write(
        &declaration,
        r#"dep money; source { path "../provider/provider.pkg.kio" }"#,
    )
    .unwrap();
    run(&root, &["dep", "fetch"], 0);
    let orig = root.join("deps/orig/money/currency.kio");
    let remapped = root.join("deps/remapped/money/currency.kio");
    assert_eq!(fs::read_to_string(&orig).unwrap(), source);
    let expected = fs::read_to_string(&remapped).unwrap();
    assert!(expected.contains("mod money/currency;"));
    fs::rename(&provider, tmp.path().join("moved")).unwrap();
    fs::remove_file(&remapped).unwrap();
    run(&root, &["dep", "remap", "--dry-run", "money"], 0);
    assert!(!remapped.exists());
    run(&root, &["dep", "remap", "money"], 0);
    assert_eq!(fs::read_to_string(&remapped).unwrap(), expected);
    assert_eq!(fs::read_to_string(&orig).unwrap(), source);
    let preview = run(&root, &["clean", "dep", "--dry-run"], 0).replace('\\', "/");
    for tree in ["deps/orig/money", "deps/remapped/money"] {
        assert!(preview.contains(tree), "{preview}");
        assert!(root.join(tree).is_dir());
    }
    run(&root, &["clean", "dep", "money"], 0);
    assert!(!orig.exists() && !remapped.exists() && declaration.exists());
    // After cleanup there are no modules to which a rule could apply.
    fs::write(&declaration, r#"dep money; source { path "../provider/provider.pkg.kio" } retype money/currency to local;"#).unwrap();
    assert!(run(&root, &["dep", "remap", "money"], 0).contains("no saved modules to remap"));
    assert!(!orig.exists() && !remapped.exists());
}

#[test]
fn automatic_outputs_cannot_own_source_or_dependency_trees() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    for field in [
        r#"target js { out "src/js" }"#,
        r#"docs { md_src "guide"; html_out "deps/site" }"#,
        r#"docs { md_src "guide"; support "deps/remapped/money/examples"; html_out "site" }"#,
        r#"cache "deps/orig/cache""#,
    ] {
        fs::write(
            root.join("shop.pkg.kio"),
            format!("pkg shop; build {{ {field} }}"),
        )
        .unwrap();
        let log = run(root, &["check"], 11);
        assert!(log.contains("src") || log.contains("deps"), "{log}");
        assert!(!root.join("src").exists() && !root.join("deps").exists());
    }
}

#[test]
fn a_site_can_ship_an_example_outside_the_source_tree() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join("guide/_assets")).unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("shop.pkg.kio"),
        r#"pkg shop; build { docs { md_src "guide"; html_out "site" } }"#,
    )
    .unwrap();
    fs::write(root.join("src/main.kio"), "mod main;").unwrap();
    fs::write(root.join("guide/start.md"), "# Start\n").unwrap();
    fs::write(root.join("guide/_assets/example.kio"), "mod example;\n").unwrap();
    run(root, &["doc", "build"], 0);
    assert_eq!(
        fs::read_to_string(root.join("site/_assets/example.kio")).unwrap(),
        "mod example;\n"
    );
    run(root, &["check"], 0);
    run(root, &["doc", "build"], 0);
    run(root, &["clean", "doc"], 0);
    assert!(root.join("guide/_assets/example.kio").exists());
    run(root, &["check"], 0);
}

#[test]
fn init_places_the_entry_module_in_src_and_respects_existing_files() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("main.kio"), "unrelated").unwrap();
    run(root, &["init", "shop", "--no-readme"], 0);
    assert!(root.join("src/main.kio").is_file());
    assert_eq!(
        fs::read_to_string(root.join("main.kio")).unwrap(),
        "unrelated"
    );
    run(root, &["check"], 0);
    run(root, &["test"], 0);
    let second = tempfile::tempdir().unwrap();
    fs::create_dir(second.path().join("src")).unwrap();
    fs::write(second.path().join("src/main.kio"), "mine").unwrap();
    run(second.path(), &["init", "other", "--no-readme"], 2);
    assert!(!second.path().join("other.pkg.kio").exists());
    assert_eq!(
        fs::read_to_string(second.path().join("src/main.kio")).unwrap(),
        "mine"
    );
}

#[test]
#[cfg(all(feature = "repl", feature = "lsp"))]
fn query_and_view_reject_unrelated_files_even_if_the_package_is_broken() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir(root.join("src")).unwrap();
    fs::create_dir(root.join("site")).unwrap();
    fs::write(root.join("shop.pkg.kio"), "pkg shop;").unwrap();
    fs::write(root.join("site/example.kio"), "mod example;\n").unwrap();
    for source in ["mod main;", "bad syntax"] {
        fs::write(root.join("src/main.kio"), source).unwrap();
        for args in [
            &["view", "-P", "site/example.kio"][..],
            &["query", "hover", "site/example.kio", "1:1"],
        ] {
            let diagnostic = run(root, args, 2);
            assert!(
                diagnostic.contains("outside") && diagnostic.contains("example.kio"),
                "{diagnostic}"
            );
        }
    }
}

#[test]
#[cfg(any(unix, windows))]
fn loose_file_selection_survives_a_shared_session() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("a.kio"), "mod a; pub fn amount() { () }").unwrap();
    fs::write(
        root.join("b.kio"),
        "mod b; import a { fn amount } fn f() { amount() }",
    )
    .unwrap();
    fs::write(root.join("bad.kio"), "broken").unwrap();
    run(root, &["check", "--linger=30s", "a.kio", "b.kio"], 0);
    run(root, &["check", "--linger=30s", "b.kio"], 12);
    run(root, &["check", "--linger=30s", "a.kio", "b.kio"], 0);
}

#[test]
fn dependency_commands_need_a_package_and_check_names_even_with_no_declarations() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let file = root.join("deps/orig/money/input.kio");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "mod input;").unwrap();
    let declaration = root.join("money.dep.kio");
    fs::write(
        &declaration,
        r#"dep money; source { path "../provider/provider.pkg.kio" }"#,
    )
    .unwrap();
    let operations = [
        ["clean", "dep"],
        ["dep", "fetch"],
        ["dep", "remap"],
        ["dep", "update"],
    ];
    for args in operations {
        let diagnostic = run(root, &args, 30);
        assert!(diagnostic.contains(".pkg.kio"), "{diagnostic}");
        assert!(file.is_file());
    }
    fs::remove_file(declaration).unwrap();
    fs::write(root.join("shop.pkg.kio"), "pkg shop;").unwrap();
    for [a, b] in operations {
        run(root, &[a, b], 0);
        let log = run(root, &[a, b, "money"], 30);
        assert!(log.contains("money"), "{log}");
    }
}

#[test]
fn remapped_aliases_keep_each_type_argument_in_its_own_slot() {
    for (rule, source, target) in [
        ("rehost", "host type Pair[A][A];", "host type Pair[A][B];"),
        (
            "retype",
            "pub type { Pair[A][A]: A { pub mk; pub get; }; };",
            "pub type { Pair[A][B]: B { pub mk; pub get; }; };",
        ),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().join("app");
        let library = tmp.path().join("library");
        fs::create_dir_all(app.join("src")).unwrap();
        fs::create_dir_all(library.join("src")).unwrap();
        fs::write(library.join("library.pkg.kio"), "pkg library;").unwrap();
        fs::write(library.join("src/api.kio"), format!("mod api; {source}")).unwrap();
        fs::write(app.join("app.pkg.kio"), "pkg app;").unwrap();
        fs::write(app.join("src/local.kio"), format!("mod local; {target}")).unwrap();
        fs::write(
            app.join("src/main.kio"),
            "mod main;
             import local as p;
             import library/api as q;
             fn convert(x: p.Pair[.][. -> .]) -> q.Pair[.][. -> .] { x }",
        )
        .unwrap();
        fs::write(
            app.join("library.dep.kio"),
            format!(r#"dep library; source {{ path "../library/library.pkg.kio" }} {rule} library/api to local;"#),
        ).unwrap();
        run(&library, &["check"], 0);
        run(&app, &["dep", "fetch"], 0);
        run(&app, &["check"], 0);
    }
}

#[test]
fn retype_requires_an_alias_to_forward_each_binder_in_order() {
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path().join("app");
    let library = tmp.path().join("library");
    fs::create_dir_all(app.join("src")).unwrap();
    fs::create_dir_all(library.join("src")).unwrap();
    fs::write(library.join("library.pkg.kio"), "pkg library;").unwrap();
    let pair = "pub type { Pair[A][B]: . { pub mk; pub get; }; };";
    fs::write(library.join("src/api.kio"), format!("mod api; {pair}")).unwrap();
    fs::write(app.join("app.pkg.kio"), "pkg app;").unwrap();
    fs::write(app.join("src/origin.kio"), format!("mod origin; {pair}")).unwrap();
    fs::write(
        app.join("library.dep.kio"),
        r#"dep library; source { path "../library/library.pkg.kio" } retype library/api to local;"#,
    )
    .unwrap();
    fs::write(
        app.join("src/relay.kio"),
        "mod relay; import origin as o; pub type Pair[X][Y] = o.Pair[X][Y];",
    )
    .unwrap();
    let provider = app.join("src/local.kio");
    let declare = |second| {
        format!("mod local; import origin as o; pub type Pair[A][{second}] = o.Pair[A][{second}];")
    };
    for invalid in [
        declare("A"),
        declare("B").replace("Pair[A][B] =", "Pair[A][*B] ="),
        declare("B").replace("[B]", ""),
        declare("B").replace("origin", "relay").replace("[B]", ""),
    ] {
        fs::write(&provider, invalid).unwrap();
        let error = run(&app, &["dep", "fetch"], 30);
        assert!(error.contains("forward each type parameter"), "{error}");
        assert!(!app.join("deps/remapped/library/api.kio").exists());
    }
    fs::write(&provider, declare("B")).unwrap();
    run(&app, &["dep", "fetch"], 0);
    run(&app, &["check"], 0);
}

#[test]
fn remap_rejects_generated_import_cycles_before_replacing_either_tree() {
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path().join("app");
    fs::create_dir_all(app.join("src")).unwrap();
    fs::write(app.join("app.pkg.kio"), "pkg app;").unwrap();
    let declaration = |name: &str, rule: &str| {
        fs::write(
            app.join(format!("{name}.dep.kio")),
            format!(r#"dep {name}; source {{ path "../{name}/{name}.pkg.kio" }} {rule}"#),
        )
        .unwrap();
    };
    for name in ["east", "west"] {
        let root = tmp.path().join(name);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join(format!("{name}.pkg.kio")), format!("pkg {name};")).unwrap();
        for module in ["api", "local"] {
            fs::write(
                root.join(format!("src/{module}.kio")),
                format!(
                    "mod {module};
                 host fn pay();
                 pub type {{ Price: .; }};
                 pub type {{ Tax: .; }};"
                ),
            )
            .unwrap();
        }
        declaration(name, "");
    }
    run(&app, &["dep", "fetch"], 0);
    let read = || {
        ["east", "west"]
            .map(|name| fs::read(app.join(format!("deps/remapped/{name}/api.kio"))).unwrap())
    };
    let before = read();
    for (east, west) in [
        (
            "retype east/api.Price to west/api.Price;",
            "retype west/api.Price to east/api.Price;",
        ),
        (
            "retype east/api.Price to west/api.Price;",
            "retype west/api.Tax to east/api.Tax;",
        ),
        (
            "rehost east/api to west/api;",
            "retype west/api.Tax to east/api.Tax;",
        ),
        (
            "rehost east/api to west/api;",
            "rehost west/api to east/api;",
        ),
    ] {
        declaration("east", east);
        declaration("west", west);
        for args in [
            &["dep", "fetch", "--dry-run"][..],
            &["dep", "fetch", "west", "east"],
            &["dep", "update", "east", "west"],
            &["dep", "remap"],
        ] {
            let log = run(&app, args, 30);
            assert!(
                log.contains("import cycle")
                    && log.contains("east/api")
                    && log.contains("west/api")
                    && log.contains(".dep.kio:"),
                "{log}"
            );
            assert_eq!(read(), before);
        }
    }
    // The two packages use each other without a cycle between modules.
    declaration("east", "retype east/api.Price to west/local.Price;");
    declaration("west", "retype west/api.Tax to east/local.Tax;");
    run(&app, &["dep", "remap", "east", "west"], 0);
    let valid = read();
    assert_ne!(valid, before);
    let all = run(&app, &["dep", "remap", "west", "east"], 0);
    assert!(!all.contains("warning["), "{all}");
    for action in ["fetch", "update", "remap"] {
        let log = run(&app, &["dep", action, "east"], 0);
        assert_eq!(
            log.matches("warning[partial-dependency-selection]").count(),
            1,
            "{log}"
        );
        assert!(
            log.contains(&format!("kio dep {action} east west")),
            "{log}"
        );
    }
    let silent = run(
        &app,
        &[
            "dep",
            "remap",
            "east",
            "--ignore-warning",
            "partial-dependency-selection",
        ],
        0,
    );
    assert!(!silent.contains("warning["), "{silent}");
    assert_eq!(read(), valid);
    run(&app, &["check"], 0);
}

#[test]
fn an_unrelated_type_cannot_change_a_retained_chain() {
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path().join("app");
    fs::create_dir_all(app.join("src")).unwrap();
    fs::write(app.join("app.pkg.kio"), "pkg app;").unwrap();
    fs::write(app.join("src/local.kio"), "mod local; pub type { X: .; }").unwrap();
    let dep = |name: &str, rule: &str| {
        fs::write(
            app.join(format!("{name}.dep.kio")),
            format!(r#"dep {name}; source {{ path "../{name}/{name}.pkg.kio" }} {rule}"#),
        )
        .unwrap();
    };
    for (name, types) in [("a", "XT"), ("b", "X"), ("c", "XYT"), ("z", "Y")] {
        let root = tmp.path().join(name);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join(format!("{name}.pkg.kio")), format!("pkg {name};")).unwrap();
        let items = types
            .chars()
            .map(|ty| format!("pub type {{ {ty}: .; }};"))
            .collect::<String>();
        fs::write(root.join("src/api.kio"), format!("mod api; {items}")).unwrap();
        dep(name, "");
    }
    run(&app, &["dep", "fetch"], 0);
    dep("b", "retype b/api.X to c/api.X;");
    run(&app, &["dep", "remap", "b"], 0);
    dep("c", "retype c/api.X to local.X; retype c/api.T to a/api.T;");
    dep("a", "retype a/api.X to b/api.X;");
    let preview = run(&app, &["dep", "remap", "a", "--dry-run"], 0);
    assert!(
        preview.contains("still defines `c/api.X`")
            && preview.contains("in `c.dep.kio`")
            && preview.contains("to `local.X`"),
        "{preview}"
    );
    run(&app, &["dep", "remap", "c"], 0);
    fs::create_dir(app.join("deps/orig/c/notes.pkg.kio")).unwrap();
    dep("z", "retype z/api.Y to c/api.Y;");
    // Stopping at c/api would introduce an import cycle with a/api.
    run(&app, &["dep", "remap", "a"], 0);
    let output = app.join("deps/remapped/a/api.kio");
    let direct = fs::read_to_string(&output).unwrap();
    assert!(direct.contains("import local as "), "{direct}");
    run(&app, &["dep", "remap", "a", "z"], 0);
    assert_eq!(fs::read_to_string(&output).unwrap(), direct);
    run(&app, &["check"], 0);
}

#[test]
fn flattening_a_retype_chain_cannot_bypass_a_private_type() {
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path().join("app");
    fs::create_dir_all(app.join("src")).unwrap();
    fs::write(app.join("app.pkg.kio"), "pkg app;").unwrap();
    fs::write(app.join("src/local.kio"), "mod local; pub type { X: .; }").unwrap();
    for (name, visibility, target) in [("a", "pub", "b/api"), ("b", "", "local")] {
        let root = tmp.path().join(name);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join(format!("{name}.pkg.kio")), format!("pkg {name};")).unwrap();
        fs::write(
            root.join("src/api.kio"),
            format!("mod api; {visibility} type {{ X: .; }}"),
        )
        .unwrap();
        fs::write(
            app.join(format!("{name}.dep.kio")),
            format!(r#"dep {name}; source {{ path "../{name}/{name}.pkg.kio" }} retype {name}/api.X to {target}.X;"#),
        ).unwrap();
    }
    for args in [&["dep", "fetch", "--dry-run"][..], &["dep", "fetch"]] {
        let log = run(&app, args, 30);
        assert!(log.contains("`b/api.X` is not importable"), "{log}");
        assert!(!app.join("deps/remapped/a/api.kio").exists());
    }
    run(&app, &["dep", "fetch", "b"], 0);
    let log = run(&app, &["dep", "fetch", "a"], 30);
    assert!(log.contains("`b/api.X` is not importable"), "{log}");
    assert!(!app.join("deps/remapped/a/api.kio").exists());
}

#[test]
fn a_module_retype_only_redirects_its_own_nominal_declarations() {
    // Exercise both orders of the two dependencies. The relay declares
    // Token and re-exports Pair from another module in the same dependency.
    for library in ["before", "second"] {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().join("app");
        fs::create_dir_all(app.join("src")).unwrap();
        fs::write(app.join("app.pkg.kio"), "pkg app;").unwrap();
        let pair = "pub type { Pair[A][B]: . { pub mk; pub get; }; };";
        let token = "pub type { Token: . { pub mk; pub get; }; };";
        let origin = tmp.path().join(library);
        let relay = tmp.path().join("relay");
        for (name, root) in [(library, &origin), ("relay", &relay)] {
            fs::create_dir_all(root.join("src")).unwrap();
            fs::write(root.join(format!("{name}.pkg.kio")), format!("pkg {name};")).unwrap();
        }
        fs::write(
            origin.join("src/api.kio"),
            format!("mod api; {pair} {token}"),
        )
        .unwrap();
        fs::write(
            relay.join("src/provider.kio"),
            format!("mod provider; {pair}"),
        )
        .unwrap();
        fs::write(
            relay.join("src/api.kio"),
            format!("mod api; import provider as p; pub type Pair[A][B] = p.Pair[A][B]; {token}"),
        )
        .unwrap();
        fs::write(
            app.join("src/local.kio"),
            format!("mod local; {token} {pair}"),
        )
        .unwrap();
        fs::write(
            app.join("src/main.kio"),
            format!(
                "mod main;
             import relay/api as r;
             import {library}/api as l;
             import local as p;
             fn keep(x: r.Pair[.][. -> .]) -> l.Pair[.][. -> .] {{ x }}
             fn forward(x: p.Token) -> l.Token {{ x }}"
            ),
        )
        .unwrap();
        fs::write(app.join(format!("{library}.dep.kio")), format!(
            r#"dep {library}; source {{ path "../{library}/{library}.pkg.kio" }} retype {library}/api to relay/api;"#
        )).unwrap();
        fs::write(
            app.join("relay.dep.kio"),
            r#"dep relay; source { path "../relay/relay.pkg.kio" } retype relay/api to local;"#,
        )
        .unwrap();
        run(&app, &["dep", "fetch"], 0);
        run(&app, &["check"], 0);
        let output = app.join("deps/remapped").join(library).join("api.kio");
        let saved = fs::read_to_string(&output).unwrap();
        // A call through relay/api.Token would also typecheck. Check that
        // the generated module actually follows that chain to local.
        assert!(saved.contains("import local as "), "{saved}");
        assert!(saved.contains("import relay/api as "), "{saved}");
        let log = run(&app, &["dep", "fetch", library], 0);
        assert!(!log.contains("warning["), "{log}");
        assert_eq!(fs::read_to_string(&output).unwrap(), saved);
        fs::rename(&origin, tmp.path().join("offline")).unwrap();
        fs::rename(&relay, tmp.path().join("other")).unwrap();
        fs::remove_file(&output).unwrap();
        run(&app, &["dep", "remap"], 0);
        assert_eq!(fs::read_to_string(&output).unwrap(), saved);
        run(&app, &["check"], 0);
    }
}

#[test]
fn a_named_command_uses_the_provider_installed_on_disk() {
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path().join("app");
    fs::create_dir_all(app.join("src")).unwrap();
    fs::write(app.join("app.pkg.kio"), "pkg app;").unwrap();
    let pair = "pub type { Pair[A][B]: . { pub mk; pub get; }; };";
    for name in ["library", "relay"] {
        let root = tmp.path().join(name);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join(format!("{name}.pkg.kio")), format!("pkg {name};")).unwrap();
        fs::write(root.join("src/api.kio"), format!("mod api; {pair}")).unwrap();
    }
    let relay = app.join("relay.dep.kio");
    let original = r#"dep relay; source { path "../relay/relay.pkg.kio" }"#;
    fs::write(&relay, original).unwrap();
    run(&app, &["dep", "fetch", "relay"], 0);
    let saved = app.join("deps/remapped/relay/api.kio");
    let retained = fs::read(&saved).unwrap();
    fs::write(&relay, format!("{original} retype relay/api to local;")).unwrap();
    fs::write(app.join("library.dep.kio"),
        r#"dep library; source { path "../library/library.pkg.kio" } retype library/api to relay/api;"#).unwrap();
    // Merely changing relay.dep.kio cannot take effect in library
    // until relay is selected. Its source need not even be accessible.
    fs::rename(tmp.path().join("relay"), tmp.path().join("offline")).unwrap();
    fs::write(
        app.join("src/main.kio"),
        "mod main; import relay/api as r; import library/api as l;
         fn convert(x: r.Pair[.][. -> .]) -> l.Pair[.][. -> .] { x }",
    )
    .unwrap();
    for action in ["fetch", "update", "remap"] {
        let log = run(&app, &["dep", action, "library"], 0);
        assert!(
            log.contains("relay/api.Pair") && log.contains("local.Pair"),
            "{log}"
        );
        assert_eq!(fs::read(&saved).unwrap(), retained);
        run(&app, &["check"], 0);
    }
    let output = app.join("deps/remapped/library/api.kio");
    let prior = fs::read(&output).unwrap();
    fs::write(app.join("src/origin.kio"), format!("mod origin; {pair}")).unwrap();
    let provider = app.join("src/local.kio");
    fs::write(
        &provider,
        "mod local; import origin as o; pub type Pair[A][A] = o.Pair[A][A];",
    )
    .unwrap();
    let error = run(&app, &["dep", "remap", "relay", "library"], 30);
    assert!(error.contains("local.Pair"), "{error}");
    assert_eq!(fs::read(&output).unwrap(), prior);
    assert_eq!(fs::read(&saved).unwrap(), retained);
    fs::write(
        &provider,
        "mod local; pub type { Pair[A][B]: A { pub mk; pub get; }; };",
    )
    .unwrap();
    let error = run(&app, &["dep", "remap", "--dry-run"], 30);
    assert!(error.contains("not structurally congruent"), "{error}");
    fs::write(&provider, format!("mod local; {pair}")).unwrap();
    run(&app, &["dep", "remap", "library", "relay"], 0);
    let direct = fs::read(&output).unwrap();
    assert_ne!(prior, direct);
    run(&app, &["check"], 0);
    let log = run(&app, &["dep", "remap", "library"], 0);
    assert!(!log.contains("warning["), "{log}");
    assert_eq!(fs::read(&output).unwrap(), direct);
    run(&app, &["check"], 0);
    fs::write(&relay, format!("{original} retype relay/api to origin;")).unwrap();
    run(&app, &["dep", "remap", "library"], 0);
    assert_eq!(fs::read(&output).unwrap(), direct);
    run(&app, &["check"], 0);
}

#[test]
fn rehost_preserves_argument_groups_and_binding_order() {
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path().join("app");
    let library = tmp.path().join("library");
    fs::create_dir_all(app.join("src")).unwrap();
    fs::create_dir_all(library.join("src")).unwrap();
    fs::write(library.join("library.pkg.kio"), "pkg library;").unwrap();
    fs::write(
        library.join("src/api.kio"),
        "mod api;
         host fn choose[T](x: T)[T](x: T) -> T;
         host fn step(x: .)(x: . -> .);
         host fn ready()();",
    )
    .unwrap();
    fs::write(app.join("app.pkg.kio"), "pkg app;").unwrap();
    fs::write(
        app.join("src/local.kio"),
        "mod local;
         pub fn choose[A](first: A)[B](second: B) -> B { second }
         pub fn step(start: .)(next: . -> .) { next(start) }
         pub fn ready()() { () }",
    )
    .unwrap();
    fs::write(
        app.join("library.dep.kio"),
        r#"dep library; source { path "../library/library.pkg.kio" } rehost library/api to local;"#,
    )
    .unwrap();
    fs::write(
        app.join("src/main.kio"),
        "mod main;
         import __intrinsics__;
         import library/api as api;
         fn done(start: .) { start }
         equiv calls() {
             api.choose[.](())[. | .](__left__[.][.](()));
             __left__[.][.](());
         }
         equiv empty_groups() { api.ready()(); api.step(())(done); (); }",
    )
    .unwrap();
    run(&library, &["check"], 0);
    run(&app, &["dep", "fetch"], 0);
    run(&app, &["check"], 0);
    let module = app.join("deps/remapped/library/api.kio");
    let first = fs::read(&module).unwrap();
    fs::rename(&library, tmp.path().join("offline")).unwrap();
    fs::remove_file(&module).unwrap();
    run(&app, &["dep", "remap"], 0);
    assert_eq!(fs::read(&module).unwrap(), first);
    let log = run(&app, &["test"], 0);
    for name in ["calls", "empty_groups"] {
        assert!(
            log.lines()
                .any(|line| line.contains("pass equiv ") && line.contains(name)),
            "{log}"
        );
    }
}

#[test]
fn changing_rehost_rules_does_not_require_another_fetch() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("shop");
    let provider = tmp.path().join("money");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(provider.join("src")).unwrap();
    fs::write(root.join("shop.pkg.kio"), "pkg shop;").unwrap();
    fs::write(root.join("src/local.kio"), "mod local;\nhost fn send();\n").unwrap();
    fs::write(
        provider.join("money.pkg.kio"),
        "pkg money;\nbridge { currency; }",
    )
    .unwrap();
    let source = "mod currency;\n\nhost fn send();\n\npub fn pay() { send() }\n";
    fs::write(provider.join("src/currency.kio"), source).unwrap();
    let decl = root.join("money.dep.kio");
    let original = r#"dep money; source { path "../money/money.pkg.kio" }"#;
    fs::write(&decl, original).unwrap();
    run(&root, &["dep", "fetch"], 0);
    let copy = root.join("deps/remapped/money/currency.kio");
    let before = fs::read_to_string(&copy).unwrap();
    fs::rename(&provider, tmp.path().join("away")).unwrap();
    fs::write(
        &decl,
        format!("{original}\nrehost money/currency to local;\n"),
    )
    .unwrap();
    let preview = run(&root, &["dep", "remap", "--dry-run"], 0);
    assert!(preview.contains("currency.kio"), "{preview}");
    assert_eq!(fs::read_to_string(&copy).unwrap(), before);
    run(&root, &["dep", "remap"], 0);
    let after = fs::read_to_string(&copy).unwrap();
    assert!(
        after.contains("import local") && !after.contains("host fn send"),
        "{after}"
    );
    run(&root, &["check"], 0);
    assert_eq!(
        fs::read_to_string(root.join("deps/orig/money/currency.kio")).unwrap(),
        source
    );
    fs::write(&decl, original).unwrap();
    run(&root, &["dep", "remap"], 0);
    assert_eq!(fs::read_to_string(copy).unwrap(), before);
}

#[test]
fn previews_keep_distinct_providers_separate() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("shop");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("shop.pkg.kio"), "pkg shop;").unwrap();
    for name in ["blue", "green"] {
        let dir = tmp.path().join(name);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join(format!("{name}.pkg.kio")), format!("pkg {name};")).unwrap();
        fs::write(
            dir.join("src/value.kio"),
            format!("mod value;\npub fn {name}() {{ () }}"),
        )
        .unwrap();
        fs::write(
            root.join(format!("{name}.dep.kio")),
            format!("dep {name}; source {{ path \"../{name}/{name}.pkg.kio\" }}"),
        )
        .unwrap();
    }
    run(&root, &["dep", "fetch", "--dry-run"], 0);
    assert!(!root.join("deps").exists());
    run(&root, &["dep", "fetch"], 0);
    for name in ["blue", "green"] {
        let source = fs::read_to_string(root.join(format!("deps/orig/{name}/value.kio"))).unwrap();
        assert!(source.contains(&format!("fn {name}()")));
    }
}

#[cfg(unix)]
#[test]
fn loose_module_links_use_the_selected_filename() {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("body.txt"), "mod api;").unwrap();
    symlink("body.txt", root.join("api.kio")).unwrap();
    symlink("api.kio", root.join("api.dep.kio")).unwrap();
    for cmd in ["check", "test"] {
        run(root, &[cmd, "api.kio"], 0);
        run(root, &[cmd, "api.dep.kio"], 2);
    }
}

#[test]
fn directory_formatting_follows_membership_and_explicit_files_are_independent() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("shop");
    for dir in [
        "src/out",
        "deps/orig/money",
        "deps/remapped/money",
        "deps/remapped/stale",
        "site",
    ] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    fs::write(root.join("shop.pkg.kio"), "pkg shop;\n").unwrap();
    fs::write(
        root.join("money.dep.kio"),
        r#"dep money; source { path "../money/money.pkg.kio" }"#,
    )
    .unwrap();
    let inputs = [
        ("src/out/rates.kio", "out/rates"),
        ("deps/remapped/money/value.kio", "money/value"),
        ("deps/orig/money/value.kio", "value"),
        ("deps/remapped/stale/value.kio", "stale/value"),
        ("site/example.kio", "example"),
        ("another.kio", "another"),
    ];
    for dir in [tmp.path(), root.as_path(), &root.join("deps")] {
        for (path, name) in inputs {
            fs::write(root.join(path), format!("   mod {name};\n")).unwrap();
        }
        let changes = run(dir, &["fmt", "--check"], 60).replace('\\', "/");
        assert!(changes.contains("money/value.kio"), "{changes}");
        assert_eq!(
            changes.contains("rates.kio"),
            dir != root.join("deps"),
            "{changes}"
        );
        assert!(
            !changes.contains("orig/")
                && !changes.contains("example.kio")
                && !changes.contains("stale/"),
            "{changes}"
        );
        run(dir, &["fmt"], 0);
    }
    run(&root, &["fmt"], 0);
    run(&root, &["fmt", "--check", "."], 0);
    for (path, name) in inputs {
        let expected = if path.starts_with("src/") || path.starts_with("deps/remapped/money/") {
            ""
        } else {
            "   "
        };
        assert_eq!(
            fs::read_to_string(root.join(path)).unwrap(),
            format!("{expected}mod {name};\n"),
            "{path}"
        );
    }
    run(&root, &["fmt", "site/example.kio"], 0);
    assert_eq!(
        fs::read_to_string(root.join("site/example.kio")).unwrap(),
        "mod example;\n"
    );
}

#[test]
fn offline_remap_preserves_a_separate_package_inside_the_destination() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let output = root.join("deps/remapped/money");
    let nested = output.join("vendor");
    fs::create_dir_all(nested.join("src")).unwrap();
    fs::create_dir_all(root.join("deps/orig/money")).unwrap();
    fs::write(root.join("shop.pkg.kio"), "pkg shop;").unwrap();
    fs::write(
        root.join("money.dep.kio"),
        r#"dep money; source { path "offline/money.pkg.kio" }"#,
    )
    .unwrap();
    fs::write(
        root.join("second.dep.kio"),
        r#"dep second; source { path "deps/remapped/money/vendor/nested.pkg.kio" }"#,
    )
    .unwrap();
    fs::write(root.join("deps/orig/money/unit.kio"), "mod unit;").unwrap();
    let manifest = nested.join("nested.pkg.kio");
    let module = nested.join("src/item.kio");
    fs::write(&manifest, "pkg nested;").unwrap();
    fs::write(&module, "mod item;").unwrap();
    for args in [
        &["dep", "remap", "money"][..],
        &["dep", "remap", "--dry-run", "money"],
    ] {
        let log = run(root, args, 30);
        assert!(log.contains("nested.pkg.kio"), "{log}");
        assert_eq!(fs::read_to_string(&manifest).unwrap(), "pkg nested;");
        assert_eq!(fs::read_to_string(&module).unwrap(), "mod item;");
        assert!(!output.join("unit.kio").exists());
    }
}

#[test]
fn dependency_storage_respects_intervening_package_boundaries() {
    for boundary in ["deps", "deps/remapped", "deps/orig"] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir_all(root.join("provider/src")).unwrap();
        fs::write(root.join("provider/money.pkg.kio"), "pkg money;").unwrap();
        fs::write(root.join("provider/src/unit.kio"), "mod unit;").unwrap();
        fs::write(root.join("shop.pkg.kio"), "pkg shop;").unwrap();
        fs::write(
            root.join("money.dep.kio"),
            r#"dep money; source { path "provider/money.pkg.kio" }"#,
        )
        .unwrap();
        run(root, &["dep", "fetch"], 0);
        let manifest = root.join(boundary).join("child.pkg.kio");
        fs::write(&manifest, "pkg child;").unwrap();
        for action in [
            ["dep", "fetch"],
            ["dep", "update"],
            ["dep", "remap"],
            ["clean", "dep"],
        ] {
            let log = run(root, &action, 30);
            assert!(log.contains("child.pkg.kio"), "{log}");
            assert!(root.join("deps/orig/money/unit.kio").is_file());
            assert!(root.join("deps/remapped/money/unit.kio").is_file());
        }
    }
}

#[cfg(unix)]
#[test]
fn offline_remap_ignores_unrelated_links_but_never_reads_linked_modules() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("shop.pkg.kio"), "pkg shop;").unwrap();
    fs::write(
        root.join("money.dep.kio"),
        r#"dep money; source { path "offline/money.pkg.kio" }"#,
    )
    .unwrap();
    let snapshot = root.join("deps/orig/money");
    fs::create_dir_all(&snapshot).unwrap();
    fs::write(snapshot.join("unit.kio"), "mod unit;").unwrap();
    std::os::unix::fs::symlink("missing", snapshot.join("notes")).unwrap();
    run(root, &["dep", "remap"], 0);
    let remapped = root.join("deps/remapped/money/unit.kio");
    let expected = fs::read(&remapped).unwrap();
    fs::write(root.join("other.kio"), "mod other;").unwrap();
    std::os::unix::fs::symlink(root.join("other.kio"), snapshot.join("other.kio")).unwrap();
    let error = run(root, &["dep", "remap"], 30);
    assert!(error.contains("other.kio"), "{error}");
    assert_eq!(fs::read(remapped).unwrap(), expected);
    assert!(!root.join("deps/remapped/money/other.kio").exists());
}

#[test]
fn dependency_cleanup_protects_documentation_inputs() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(
        root.join("shop.pkg.kio"),
        r#"pkg shop; build { docs { md_src "deps/orig/money/guide"; html_out "site" } }"#,
    )
    .unwrap();
    fs::write(
        root.join("money.dep.kio"),
        r#"dep money; source { path "provider/money.pkg.kio" }"#,
    )
    .unwrap();
    let guide = root.join("deps/orig/money/guide/index.md");
    fs::create_dir_all(guide.parent().unwrap()).unwrap();
    fs::write(&guide, "Keep this.").unwrap();
    for args in [&["clean", "dep", "--dry-run"][..], &["clean", "dep"]] {
        let log = run(root, args, 11);
        assert!(log.contains("md_src") && log.contains("deps"), "{log}");
        assert_eq!(fs::read_to_string(&guide).unwrap(), "Keep this.");
    }
}

#[test]
fn dependency_cleanup_keeps_the_shared_download_store() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("shop.pkg.kio"), "pkg shop;").unwrap();
    fs::write(
        root.join("money.dep.kio"),
        r#"dep money; source { path "provider/money.pkg.kio" }"#,
    )
    .unwrap();
    let cache = root.join("deps/remapped/money/downloads");
    let entry = cache.join("git-deps/keep");
    fs::create_dir_all(entry.parent().unwrap()).unwrap();
    fs::write(&entry, "Preserve the shared store.").unwrap();
    for args in [&["clean", "dep", "--dry-run"][..], &["clean", "dep"]] {
        let result = Command::new(test_binary!("kio"))
            .current_dir(root)
            .env("KIO_CACHE_HOME", &cache)
            .args(args)
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.code(), Some(30), "{result:?}");
        assert!(log.contains("git-deps") && log.contains("money"), "{log}");
        assert!(entry.is_file());
    }
}

#[cfg(unix)]
#[test]
fn dependency_writes_cannot_activate_a_manifest_or_replace_a_declared_access_path() {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("shop.pkg.kio"), "pkg shop;").unwrap();
    fs::write(
        root.join("money.dep.kio"),
        r#"dep money; source { path "offline/money.pkg.kio" }"#,
    )
    .unwrap();
    let orig = root.join("deps/orig/money");
    fs::create_dir_all(&orig).unwrap();
    fs::write(orig.join("unit.kio"), "mod unit;").unwrap();
    let manifest = root.join("deps/child.pkg.kio");
    symlink("remapped/money/unit.kio", &manifest).unwrap();
    let log = run(root, &["dep", "remap", "money"], 30);
    assert!(log.contains("child.pkg.kio"), "{log}");
    assert!(!manifest.exists());
    fs::remove_file(&manifest).unwrap();

    let dest = root.join("deps/remapped/money");
    fs::create_dir_all(&dest).unwrap();
    fs::create_dir(root.join("provider")).unwrap();
    fs::write(root.join("provider/second.pkg.kio"), "pkg second;").unwrap();
    let alias = dest.join("alias.kio");
    symlink("../../../provider/second.pkg.kio", &alias).unwrap();
    fs::write(
        root.join("second.dep.kio"),
        r#"dep second; source { path "deps/remapped/money/alias.kio" }"#,
    )
    .unwrap();
    let log = run(root, &["dep", "remap", "money"], 30);
    assert!(log.contains("alias.kio"), "{log}");
    assert!(alias.is_file() && alias.is_symlink());
    symlink(&dest, root.join("portal")).unwrap();
    fs::write(
        root.join("second.dep.kio"),
        r#"dep second; source { path "portal/alias.kio" }"#,
    )
    .unwrap();
    let log = run(root, &["dep", "remap", "money"], 30);
    assert!(log.contains("alias.kio"), "{log}");
    assert!(alias.is_file() && alias.is_symlink());
    assert!(!dest.join("unit.kio").exists());
}

#[test]
fn remap_points_to_the_invalid_original_module() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("shop.pkg.kio"), "pkg shop;").unwrap();
    fs::write(
        root.join("money.dep.kio"),
        r#"dep money; source { path "offline/money.pkg.kio" }"#,
    )
    .unwrap();
    let original = root.join("deps/orig/money/unit.kio");
    fs::create_dir_all(original.parent().unwrap()).unwrap();
    fs::write(original, "mod unit;\n\nfn broken(\n").unwrap();
    let log = run(root, &["dep", "remap"], 30).replace('\\', "/");
    assert!(log.contains("deps/orig/money/unit.kio:3:"), "{log}");
    assert!(
        log.contains("unterminated") && !log.contains("run `kio dep fetch"),
        "{log}"
    );
}

#[test]
fn absent_download_cache_is_irrelevant_to_a_local_fetch() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join("provider/src")).unwrap();
    fs::write(root.join("provider/provider.pkg.kio"), "pkg provider;").unwrap();
    fs::write(root.join("provider/src/unit.kio"), "mod unit;").unwrap();
    fs::write(root.join("shop.pkg.kio"), "pkg shop;").unwrap();
    fs::write(
        root.join("money.dep.kio"),
        r#"dep money; source { path "provider/provider.pkg.kio" }"#,
    )
    .unwrap();
    let result = Command::new(test_binary!("kio"))
        .current_dir(root)
        .env("KIO_CACHE_HOME", root.join(".downloads"))
        .args(["dep", "fetch"])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert!(root.join("deps/remapped/money/unit.kio").is_file());
    assert!(!root.join(".downloads").exists());
}

fn checkout_in(cache: &Path) -> std::path::PathBuf {
    let checkout = cache
        .join("git-deps")
        .join(format!("maps-{}", "f".repeat(64)))
        .join("a".repeat(40));
    fs::create_dir_all(&checkout).unwrap();
    fs::write(checkout.join(".kio-checkout-complete"), "").unwrap();
    fs::write(checkout.join("file"), "content").unwrap();
    checkout
}

#[test]
fn collecting_downloads_protects_package_trees() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("shop.pkg.kio"), "pkg shop;").unwrap();
    for subdir in ["src/downloads", "deps/orig/money/downloads", ".downloads"] {
        let cache = root.join(subdir);
        for args in [
            &["cache", "clear", "dep"][..],
            &["cache", "gc", "dep", "--max-size", "0B"],
        ] {
            for cwd in [root, cache.as_path(), root.parent().unwrap()] {
                let checkout = checkout_in(&cache);
                for dry in [true, false] {
                    let result = Command::new(test_binary!("kio"))
                        .current_dir(cwd)
                        .env("KIO_CACHE_HOME", &cache)
                        .args(args)
                        .args(dry.then_some("--dry-run"))
                        .output()
                        .unwrap();
                    let allowed = subdir == ".downloads";
                    assert_eq!(result.status.success(), allowed, "{subdir}: {result:?}");
                    assert_eq!(checkout.join("file").exists(), dry || !allowed);
                }
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn collecting_downloads_preserves_access_to_the_store() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let checkout = checkout_in(root);
    let result = Command::new(test_binary!("kio"))
        .current_dir(root)
        .env("KIO_CACHE_HOME", checkout.join("../../.."))
        .args(["cache", "clear", "dep"])
        .output()
        .unwrap();
    assert!(!result.status.success(), "{result:?}");
    assert!(checkout.join("file").is_file());
}

#[test]
fn replacing_generated_output_protects_the_download_store() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("src/main.kio"), "mod main;").unwrap();
    fs::write(
        root.join("shop.pkg.kio"),
        r#"pkg shop; build { target js { out "out" } }"#,
    )
    .unwrap();
    run(root, &["build", "js"], 0);
    let cache = root.join("out/downloads");
    let checkout = checkout_in(&cache);
    for args in [&["build", "js"][..], &["clean", "build", "js"]] {
        let result = Command::new(test_binary!("kio"))
            .current_dir(root)
            .env("KIO_CACHE_HOME", &cache)
            .args(args)
            .output()
            .unwrap();
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("git-deps"),
            "{result:?}"
        );
        assert!(!result.status.success() && checkout.join("file").is_file());
    }
}

#[cfg(unix)]
#[test]
fn cleaning_dependencies_preserves_linked_documentation() {
    for file in ["guide/page.md", "guide/_assets/image", "support/main.kio"] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::write(
            root.join("shop.pkg.kio"),
            r#"pkg shop; build { docs { md_src "guide"; support "support"; html_out "site" } }"#,
        )
        .unwrap();
        fs::write(
            root.join("money.dep.kio"),
            r#"dep money; source { path "provider/provider.pkg.kio" }"#,
        )
        .unwrap();
        let target = root.join("deps/orig/money/authored");
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(&target, "preserve").unwrap();
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        let log = run(root, &["clean", "dep"], 30);
        assert!(
            log.contains("money") && log.contains(path.file_name().unwrap().to_str().unwrap()),
            "{log}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "preserve");
    }
}

#[test]
fn remap_requires_consent_for_the_entire_selection() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("shop.pkg.kio"), "pkg shop;").unwrap();
    for name in ["first", "money", "other"] {
        fs::write(
            root.join(format!("{name}.dep.kio")),
            format!(r#"dep {name}; source {{ path "../unavailable/provider.pkg.kio" }}"#),
        )
        .unwrap();
        if name != "first" {
            let dir = root.join("deps/remapped").join(name);
            fs::create_dir_all(dir.join("tax")).unwrap();
            fs::write(dir.join("tax/rates.kio"), format!("mod {name}/tax/rates;")).unwrap();
        }
        if name != "other" {
            let dir = root.join("deps/orig").join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("currency.kio"), "mod currency;").unwrap();
        }
    }
    let first = root.join("deps/remapped/first/currency.kio");
    let currency = root.join("deps/remapped/money/currency.kio");
    let missing = [
        "deps/remapped/money/tax/rates.kio",
        "deps/remapped/other/tax/rates.kio",
    ];
    for (args, status) in [
        (&["dep", "remap"][..], 30),
        (&["dep", "remap", "--dry-run"], 0),
    ] {
        let report = run(root, args, status).replace('\\', "/");
        assert!(
            report.contains("--prune") && report.contains("original"),
            "{report}"
        );
        for name in missing {
            assert!(
                report.contains(name) && root.join(name).is_file(),
                "{report}"
            );
        }
        assert!(!first.exists() && !currency.exists(), "{report}");
    }
    let preview =
        run(root, &["dep", "remap", "--dry-run", "--prune", "money"], 0).replace('\\', "/");
    assert!(
        preview.contains(&format!("remove {}", missing[0])) && !preview.contains("other"),
        "{preview}"
    );
    assert!(root.join(missing[0]).exists() && !currency.exists());
    run(root, &["dep", "remap", "money", "--prune"], 0);
    assert!(!root.join(missing[0]).exists());
    assert!(currency.exists() && root.join("deps/orig/money/currency.kio").exists());
    assert!(root.join(missing[1]).exists() && !first.exists());
    run(root, &["dep", "remap", "--prune", "other"], 0);
    assert!(!root.join(missing[1]).exists());
}

#[test]
fn remap_prune_is_specific_to_saved_originals() {
    let tmp = tempfile::tempdir().unwrap();
    for op in [["dep", "fetch"], ["dep", "update"], ["clean", "dep"]] {
        let log = run(tmp.path(), &[op[0], op[1], "--prune"], 2);
        assert!(log.contains("--prune"), "{log}");
    }
    assert!(run(tmp.path(), &["dep", "remap", "--help"], 0).contains("--prune"));
}

#[test]
fn remap_validates_roles_against_the_modules_it_keeps() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    for (file, text) in [
        ("shop.pkg.kio", "pkg shop;"),
        (
            "widget.dep.kio",
            r#"dep widget; source { path "../widget/widget.pkg.kio" } rehost widget/api to flags/api;"#,
        ),
        (
            "flags.dep.kio",
            r#"dep flags; source { path "../flags/flags.pkg.kio" }"#,
        ),
        (
            "deps/orig/widget/api.kio",
            "mod api; host type Value role(bool);",
        ),
        (
            "deps/remapped/flags/api.kio",
            "mod flags/api; pub host type Value role(bool);",
        ),
        ("deps/remapped/widget/api.kio", "invalid but replaceable"),
    ] {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let report = run(root, &["dep", "remap"], 30);
    assert!(
        report.contains("flags") && report.contains("--prune"),
        "{report}"
    );
    // An unselected provider stays in scope. The rewritten file is repairable.
    run(root, &["dep", "remap", "widget", "--dry-run"], 0);
    run(root, &["dep", "remap", "widget"], 0);
    run(root, &["check"], 0);
}

#[test]
fn remap_checks_retained_retype_visibility_before_replacing_modules() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    for (file, text) in [
        ("shop.pkg.kio", "pkg shop;"),
        (
            "widget.dep.kio",
            r#"dep widget; source { path "../widget/widget.pkg.kio" } retype widget/store to base/store;"#,
        ),
        (
            "base.dep.kio",
            r#"dep base; source { path "../base/base.pkg.kio" }"#,
        ),
        (
            "deps/orig/widget/store.kio",
            "mod store; pub type { Tag: . { pub mk; pub get; }; };",
        ),
        (
            "deps/remapped/base/store.kio",
            "mod base/store; type { Tag: . { pub mk; pub get; }; };",
        ),
        ("deps/remapped/widget/store.kio", "mod widget/store;"),
    ] {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let copy = root.join("deps/remapped/widget/store.kio");
    let error = run(root, &["dep", "remap"], 30);
    assert!(error.contains("--prune"), "{error}");
    for args in [
        &["dep", "remap", "--dry-run", "widget"][..],
        &["dep", "remap", "widget"],
    ] {
        let error = run(root, args, 30);
        assert_eq!(
            fs::read_to_string(&copy).unwrap(),
            "mod widget/store;",
            "{error}"
        );
        assert!(error.contains("Tag"), "{error}");
    }
}

#[cfg(unix)]
#[test]
fn collecting_downloads_does_not_list_unrelated_ancestors() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let shared = tmp.path().join("shared");
    let cache = shared.join("team/cache");
    let checkout = checkout_in(&cache);
    fs::set_permissions(&shared, fs::Permissions::from_mode(0o111)).unwrap();
    let result = Command::new(test_binary!("kio"))
        .current_dir(tmp.path())
        .env("KIO_CACHE_HOME", &cache)
        .args(["cache", "clear", "dep"])
        .output();
    fs::set_permissions(&shared, fs::Permissions::from_mode(0o700)).unwrap();
    let output = result.unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(!checkout.exists());
}

#[cfg(unix)]
#[test]
fn remap_protects_a_git_pin_link_even_before_its_target_exists() {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("shop.pkg.kio"), "pkg shop;").unwrap();
    fs::write(
        root.join("money.dep.kio"),
        r#"dep money; source { path "../unavailable/provider.pkg.kio" }"#,
    )
    .unwrap();
    fs::write(
        root.join("remote.dep.kio"),
        r#"dep remote; source { git "unused"; ref "main"; }"#,
    )
    .unwrap();
    fs::create_dir_all(root.join("deps/orig/money")).unwrap();
    fs::write(root.join("deps/orig/money/unit.kio"), "mod unit;").unwrap();
    let pin = root.join("remote.lock.kio");
    let target = "deps/remapped/money/unit.kio";
    symlink(target, &pin).unwrap();
    for args in [
        &["dep", "remap", "money", "--dry-run"][..],
        &["dep", "remap", "--prune", "money"],
    ] {
        let error = run(root, args, 30);
        assert!(error.contains("remote.lock.kio"), "{error}");
        assert!(pin.is_symlink() && !root.join(target).exists());
    }
}

#[cfg(unix)]
#[test]
fn remap_lists_dangling_module_links_but_skips_sockets() {
    use std::os::unix::{fs::symlink, net::UnixListener};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("shop.pkg.kio"), "pkg shop;").unwrap();
    fs::write(
        root.join("money.dep.kio"),
        r#"dep money; source { path "../missing/pkg.pkg.kio" }"#,
    )
    .unwrap();
    let dir = root.join("deps/remapped/money");
    fs::create_dir_all(&dir).unwrap();
    let link = dir.join("link.kio");
    symlink("unit.kio", &link).unwrap();
    let orig = root.join("deps/orig/money");
    fs::create_dir_all(&orig).unwrap();
    fs::write(orig.join("unit.kio"), "mod unit;").unwrap();
    let socket = dir.join("s.kio");
    let _listener = UnixListener::bind(&socket).unwrap();
    symlink(&socket, dir.join("alias.kio")).unwrap();
    let report = run(root, &["dep", "remap"], 30);
    assert!(
        report.contains("link.kio") && !report.contains("/s.kio") && !report.contains("/alias.kio"),
        "{report}"
    );
    assert!(link.is_symlink() && !dir.join("unit.kio").exists());
    run(root, &["dep", "remap", "--prune"], 0);
    assert!(!link.is_symlink() && socket.exists() && dir.join("alias.kio").is_symlink());
    let _other = UnixListener::bind(orig.join("s.kio")).unwrap();
    run(root, &["dep", "remap"], 0);
    run(root, &["check"], 0);
}

#[cfg(unix)]
#[test]
fn remap_displays_distinct_paths_for_a_newline_and_a_backslash() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("shop.pkg.kio"), "pkg shop;").unwrap();
    fs::write(
        root.join("money.dep.kio"),
        r#"dep money; source { path "../missing/pkg.pkg.kio" }"#,
    )
    .unwrap();
    let dir = root.join("deps/remapped/money");
    fs::create_dir_all(&dir).unwrap();
    for file in ["a\nb.kio", r"a\nb.kio"] {
        fs::write(dir.join(file), "mod money/b;").unwrap();
    }
    let report = run(root, &["dep", "remap"], 30);
    assert!(
        report.contains(r"a\nb.kio") && report.contains(r"a\\nb.kio"),
        "{report}"
    );
}

#[test]
fn nested_source_package_can_build_alongside_its_parent() {
    let tmp = tempfile::tempdir().unwrap();
    let outer = tmp.path();
    let child = outer.join("src/lib");
    fs::create_dir_all(child.join("src")).unwrap();
    for (root, name) in [(outer, "outer"), (child.as_path(), "lib")] {
        fs::write(
            root.join(format!("{name}.pkg.kio")),
            format!("pkg {name}; build {{ target js {{ out \"out\" }} }}"),
        )
        .unwrap();
        fs::write(root.join("src/api.kio"), "mod api;").unwrap();
    }
    run(&child, &["build", "js"], 0);
    run(outer, &["build", "js"], 0);
    for root in [outer, child.as_path()] {
        assert!(root.join("out/.kio-generated").is_file());
    }

    // The parent cannot borrow a nested package to build under its own src/.
    let manifest = outer.join("outer.pkg.kio");
    let original = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, original.replace("\"out\"", "\"src/lib/extra\"")).unwrap();
    let error = run(outer, &["check"], 11);
    assert!(error.contains("package sources"), "{error}");
    assert!(!child.join("extra").exists());
    fs::write(manifest, original).unwrap();

    // The child may not move its output back into the parent's sources.
    fs::write(
        child.join("lib.pkg.kio"),
        r#"pkg lib; build { target js { out "../other" } }"#,
    )
    .unwrap();
    run(outer, &["build", "js"], 40);
    assert!(!outer.join("src/other").exists());
}
