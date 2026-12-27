use super::Project;
use std::{fs, process::Command};

fn checkout() -> Project {
    let p = Project::new();
    p.put("ci/Cargo.toml", "[package]\nname=\"kio-ci\"\n");
    p.put("kio-rs/Cargo.toml", "[package]\nname=\"kio-lang\"\n");
    p.put("website/package.json", "{}");
    p.put("kio-rs/dist/Cargo.toml", "[package]");
    p.put("kio-repl-wasm/Cargo.toml", "[package]");
    p.put("test-data/goldens/a/expected.exit", "0\n");
    p.put(".gitignore","/kio-rs/target/\n/ci/target/\n/website/.vitepress/dist/\n/website/node_modules/\n/test-data/goldens/**/out/\n");
    p.git(&["add", "."]);
    p
}
fn ci(p: &Project) -> Command {
    p.command(env!("CARGO_BIN_EXE_kio-ci"))
}

fn clean(p: &Project, args: &[&str], success: bool) -> String {
    let out = ci(p).arg("clean").args(args).output().unwrap();
    assert_eq!(out.status.success(), success, "{args:?} {out:?}");
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn worktree_cleanup_has_a_read_only_default_and_scoped_plan() {
    let p = checkout();
    let build = [
        "kio-rs/target/debug/deps/lib.rlib",
        "kio-rs/target/kio-corpus-tools/kio-lsp-cli/debug/kio",
        "kio-rs/target/kio-corpus-tools/kio-prime/debug/kio-prime",
        "kio-rs/target/kio-corpus-tools/compilers/debug/kio",
        "ci/target/release/build/temporary",
        "website/.vitepress/dist/index.html",
        "website/node_modules/pkg/app.js",
        "kio-repl-wasm/target/wasm32-unknown-unknown/release/build/generated",
        "kio-rs/manual/index.tsv",
        "kio-rs/manual/payload.tar.gz-concat",
    ];
    let keep = [
        "scratchpad/ci/host/log",
        "target/releases/pkg.vsix",
        "kio-rs/dist/target/release/kio",
        "kio-rs/target/personal/notes",
        "kio-rs/target/kio-corpus-tools/personal/debug/kio",
        "website/index.md",
        "kio-rs/manual/extra",
        ".toolchains/downloads/installer",
        "test-data/goldens/a/workdir/out/js/index.js",
    ];
    for path in build.into_iter().chain(keep) {
        p.put(path, "data");
    }
    let inventory = clean(&p, &[], true);
    assert!(
        inventory.contains("kio-ci clean build --dry-run") && inventory.contains("kio-ci cache"),
        "{inventory}"
    );
    for invalid in [
        &["build", "typo"][..],
        &["build", "build"],
        &["--dry-run"],
        &["cache"],
        &["build", "--dry-run", "--dry-run"],
    ] {
        clean(&p, invalid, false);
    }
    let preview = clean(&p, &["build", "--dry-run"], true);
    for name in ["kio-lsp-cli", "kio-prime", "compilers"] {
        assert!(preview.contains(name), "{preview}");
    }
    for path in build {
        assert!(p.0.join(path).is_file());
    }
    assert!(
        preview.contains("kio-rs") && preview.contains("website"),
        "{preview}"
    );
    clean(&p, &["build"], true);
    for path in build {
        assert!(!p.0.join(path).exists(), "{path}");
    }
    for path in keep {
        assert_eq!(fs::read(p.0.join(path)).unwrap(), b"data", "{path}");
    }
    clean(&p, &["build"], true);
}

#[test]
fn tracked_or_active_output_stops_cleanup_before_other_deletions() {
    let p = checkout();
    let output = "kio-rs/target/debug/deps/program";
    p.put(output, "keep");
    let reader = fs::File::open(p.0.join("ci/Cargo.toml")).unwrap();
    reader.lock_shared().unwrap();
    assert!(clean(&p, &["build"], false).contains("active"));
    drop(reader);
    let protected = "website/.vitepress/dist/checked-in.txt";
    p.put(protected, "keep");
    p.git(&["add", "--force", protected]);
    assert!(clean(&p, &["build"], false).contains("tracked"));
    for path in [output, protected] {
        assert_eq!(fs::read(p.0.join(path)).unwrap(), b"keep");
    }
}

#[cfg(unix)]
#[test]
fn a_link_in_a_cleanup_path_cannot_redirect_deletion() {
    let p = checkout();
    p.put("private/dist/data", "keep");
    p.put("ci/target/debug/deps/foo", "keep");
    std::os::unix::fs::symlink(p.0.join("private"), p.0.join("website/.vitepress")).unwrap();
    for args in [&["build"][..], &["build", "--dry-run"]] {
        assert!(clean(&p, args, false).contains("link"));
    }
    for path in ["private/dist/data", "ci/target/debug/deps/foo"] {
        assert!(p.0.join(path).is_file());
    }
}

#[test]
fn rejects_nested_checkouts_and_preserves_the_running_launcher() {
    let p = checkout();
    let exe =
        p.0.join("ci/target/debug")
            .join(format!("kio-ci{}", std::env::consts::EXE_SUFFIX));
    p.put("ci/target/debug/deps/product", "remove");
    fs::copy(env!("CARGO_BIN_EXE_kio-ci"), &exe).unwrap();
    p.put(
        "website/node_modules/local/.git/HEAD",
        "ref: refs/heads/main",
    );
    assert!(clean(&p, &["build"], false).contains("nested"));
    assert!(p.0.join("ci/target/debug/deps/product").exists());
    fs::remove_dir_all(p.0.join("website/node_modules/local")).unwrap();
    let output = p
        .command(exe.to_str().unwrap())
        .args(["clean", "build"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("Keeping the running launcher"));
    assert!(exe.is_file());
    assert!(!p.0.join("ci/target/debug/deps/product").exists());
}

#[test]
fn git_environment_cannot_redirect_cleanup_to_another_checkout() {
    let p = checkout();
    let other = checkout();
    other.put("ci/target/debug/private", "keep");
    let result = ci(&p)
        .env("GIT_WORK_TREE", &other.0)
        .env("GIT_DIR", other.0.join(".git"))
        .args(["clean", "build"])
        .output()
        .unwrap();
    assert!(!result.status.success(), "{result:?}");
    assert!(other.0.join("ci/target/debug/private").is_file());
}

#[test]
fn fixture_cleanup_discovers_an_existing_compiler_and_honors_explicit_selection() {
    let p = checkout();
    let probe = p.compiler_probe();
    let work = "test-data/goldens/a/workdir";
    p.put(&format!("{work}/a.pkg.kio"), "pkg a;");
    p.put(&format!("{work}/out/.cache/typed/cache"), "cache");
    let log = p.0.join("actions.log");
    let preview = || {
        let mut cmd = ci(&p);
        cmd.args(["clean", "cases", "--dry-run"])
            .env_remove("KIO_BIN")
            .env("CLEAN_PROBE", &log)
            .env("PROBE_CACHE", "out/.cache");
        cmd
    };
    let stale = format!("kio-rs/target/debug/kio{}", std::env::consts::EXE_SUFFIX);
    p.put(&stale, "unusable");
    for parent in [
        "kio-rs/target/release",
        "kio-rs/target/kio-corpus-tools/compilers/debug",
    ] {
        let dir = p.0.join(parent);
        fs::create_dir_all(&dir).unwrap();
        let kio = dir.join(format!("kio{}", std::env::consts::EXE_SUFFIX));
        fs::copy(&probe, &kio).unwrap();
        fs::write(&log, "").unwrap();
        let output = preview().output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            fs::read_to_string(&log).unwrap(),
            "cache clear pkg --dry-run\n"
        );
        let explicit = preview()
            .env("KIO_BIN", p.0.join("missing"))
            .output()
            .unwrap();
        assert!(!explicit.status.success());
        assert!(String::from_utf8_lossy(&explicit.stderr).contains("KIO_BIN"));
        fs::remove_file(kio).unwrap();
    }
}

#[test]
fn empty_fixture_cleanup_does_not_need_a_compiler() {
    let p = checkout();
    let work = "test-data/goldens/a/workdir";
    p.put(&format!("{work}/a.pkg.kio"), "pkg a;");
    p.put(&format!("{work}/src/out/sub.pkg.kio"), "pkg sub;");
    p.put(&format!("{work}/src/out/out/data"), "keep");
    for args in [
        ["clean", "cases"].as_slice(),
        &["cache", "clear", "cases", "--dry-run"],
    ] {
        let result = ci(&p)
            .env("KIO_BIN", p.0.join("missing"))
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        assert!(!p.0.join("kio-rs/target").exists());
        assert!(p.0.join(work).join("src/out/out/data").is_file());
    }
}

#[test]
fn case_operations_use_the_compiler_and_preflight_the_whole_selection() {
    let p = checkout();
    let probe = p.compiler_probe();
    p.put("test-data/goldens/a/expected.exit", "0\n");
    let work = "test-data/goldens/a/workdir";
    p.put(&format!("{work}/a.pkg.kio"), "pkg a;");
    p.put(&format!("{work}/out/.cache/typed/cache"), "cache");
    p.put(&format!("{work}/out/js/.kio-generated"), "owner");
    p.put(&format!("{work}/out/docs/.kio-generated"), "owner");
    p.put(&format!("{work}/out/notes.txt"), "keep");
    p.put("website/node_modules/item", "keep");
    let log = p.0.join("actions.log");
    let run = |args: &[&str], cache: &str, ok: bool| {
        fs::write(&log, "").unwrap();
        let result = ci(&p)
            .env("KIO_BIN", &probe)
            .env("CLEAN_PROBE", &log)
            .env("PROBE_CACHE", cache)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(result.status.success(), ok, "{result:?}");
        fs::read_to_string(&log).unwrap()
    };
    let preview = run(&["clean", "cases", "--dry-run"], "out/.cache", true);
    assert_eq!(
        preview,
        "cache clear pkg --dry-run\nclean build --dry-run\nclean doc --dry-run\n"
    );
    let actual = run(&["clean", "cases"], "out/.cache", true);
    assert_eq!(actual, preview.clone() + &preview.replace(" --dry-run", ""));
    let cache = run(&["cache", "clear", "cases"], "out/.cache", true);
    assert_eq!(cache, "cache clear pkg --dry-run\ncache clear pkg\n");
    for path in [
        "out",
        "out/../private",
        "../elsewhere",
        "/",
        "out/.cache/../js",
    ] {
        assert!(run(&["clean", "build", "cases"], path, false).is_empty());
        assert!(p.0.join("website/node_modules/item").exists());
    }
    for args in [
        &["clean", "cases", "cases"][..],
        &["cache", "clear", "cases", "runners"],
        &["cache", "clear", "cases", "--suite=goldens"],
    ] {
        assert!(run(args, "out/.cache", false).is_empty());
    }
    let tracked = format!("{work}/out/js/script.js");
    p.put(&tracked, "keep");
    p.git(&["add", "--force", &tracked]);
    assert!(run(&["clean", "build", "cases"], "out/.cache", false).is_empty());
    assert!(p.0.join("website/node_modules/item").exists());
}

fn tool_store() -> Project {
    let p = checkout();
    p.put(".mise/config.toml", "[tools]\nswift=\"6.4.0\"\n");
    p.put(".mise/mise.lock", "[[tools.swift]]\nversion=\"6.4.0\"\n");
    p.put("tools/toolchains/mise.version", "2026.1.1\n");
    p.put(
        "tools/toolchains/ghcup.toml",
        "[ghc.development]\nversion=\"9.10.3\"\n[cabal.development]\nversion=\"3.16.1.0\"\n",
    );
    p.put(
        ".toolchains/mise/data/installs/swift/.mise.backend.toml",
        "short=\"swift\"\nfull=\"core:swift\"\n",
    );
    p.put(
        ".toolchains/mise/data/installs/swift/6.4.0/bin/swiftc",
        "new",
    );
    p.put(
        ".toolchains/mise/data/installs/swift/6.3.3/bin/swiftc",
        "old",
    );
    p.put(
        ".toolchains/mise/helpers/installs/http-kio-verus/.mise.backend.toml",
        "short=\"http:kio-verus\"\n",
    );
    p.put(
        ".toolchains/mise/helpers/installs/http-kio-verus/0.2026.1/version.json",
        r#"{"verus":{"toolchain":"1.96.0-fake"}}"#,
    );
    p.put(
        &format!(
            ".toolchains/rustup/toolchains/1.96.0-fake/bin/rustc{}",
            std::env::consts::EXE_SUFFIX
        ),
        "rust",
    );
    p.put(".toolchains/verification/older/files", "keep");
    p.put(".toolchains/private/notes", "keep");
    p.put(
        ".mise/config.optional.toml",
        "[tools]\n\"http:kio-verus\"=\"0.2026.1\"\n",
    );
    p.put(
        ".mise/mise.optional.lock",
        "[[tools.\"http:kio-verus\"]]\nversion=\"0.2026.1\"\n",
    );
    p
}

#[test]
fn obsolete_uses_the_current_checkout_unless_sibling_pins_are_requested() {
    let p = tool_store();
    p.put(
        ".toolchains/mise/data/installs/.mise-installs.toml",
        "[swift]",
    );
    let go = |args: &[&str], ok| {
        let output = ci(&p).arg("toolchain").args(args).output().unwrap();
        assert_eq!(output.status.success(), ok, "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    p.put(
        ".toolchains/mise/data/installs/swift/notes1/info",
        "personal",
    );
    let all = go(&["list", "--installed"], true);
    assert!(!all.contains("swift@notes1"), "{all}");
    assert!(
        all.contains("swift@6.4.0")
            && all.contains("rust@1.96.0")
            && all.contains("http:kio-verus@0.2026.1"),
        "{all}"
    );
    for args in [
        &["uninstall"][..],
        &["uninstall", "--dry-run"],
        &["uninstall", "swift@6.3", "--dry-run"],
        &["uninstall", "swift", "--all"],
        &["uninstall", "swift", "swift@6.4.0"],
        &["uninstall", "swift", "absent"],
        &["uninstall", "--all", "--obsolete"],
    ] {
        go(args, false);
    }
    let old = go(&["uninstall", "--obsolete", "--dry-run"], true);
    assert!(
        old.contains("remove  swift@6.3.3")
            && old.contains("keep    swift@6.4.0")
            && old.contains("keep    rust@1.96.0"),
        "{old}"
    );
    let swift = go(&["uninstall", "swift", "--dry-run"], true);
    assert!(
        swift.contains("swift@6.3.3") && swift.contains("swift@6.4.0"),
        "{swift}"
    );
    p.git(&["add", ".mise", "tools/toolchains"]);
    p.git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "-qm",
        "pins",
    ]);
    p.git(&["worktree", "add", "--quiet", "--detach", "sibling"]);
    p.put(
        "sibling/.mise/config.floor.toml",
        "[tools]\nswift=\"6.3.3\"\n",
    );
    p.put(
        "sibling/.mise/mise.floor.lock",
        "[[tools.swift]]\nversion=\"6.3.3\"\n",
    );
    p.put("sibling/verification/verus/verus-version", "0.2025.1\n");
    p.put(
        ".toolchains/verification/older/version.json",
        r#"{"verus":{"version":"0.2025.1","toolchain":"1.95.0-fake"}}"#,
    );
    p.put(
        &format!(
            ".toolchains/rustup/toolchains/1.95.0-fake/bin/rustc{}",
            std::env::consts::EXE_SUFFIX
        ),
        "old",
    );
    let old = go(&["uninstall", "--obsolete", "--dry-run"], true);
    assert!(old.contains("remove  rust@1.95.0"), "{old}");
    assert!(
        old.contains("remove  swift@6.3.3") && old.contains("sibling"),
        "{old}"
    );
    assert!(
        old.contains("Outside managed versions") && old.contains("verification"),
        "{old}"
    );
    let keep = go(
        &[
            "uninstall",
            "--keep-worktree-pins",
            "--dry-run",
            "--obsolete",
        ],
        true,
    );
    assert!(
        !keep.contains("remove  swift@6.3.3")
            && keep.contains("keep    swift@6.3.3")
            && keep.contains("keep    rust@1.95.0"),
        "{keep}"
    );
    go(
        &["uninstall", "--keep-worktree-pins", "--all", "--dry-run"],
        false,
    );
    go(
        &["uninstall", "--keep-worktree-pins", "swift", "--dry-run"],
        false,
    );
    assert!(
        p.0.join(".toolchains/mise/data/installs/swift/6.3.3/bin/swiftc")
            .exists()
    );
    assert!(!p.0.join(".toolchains/setup.lock").exists());
}

#[test]
fn only_an_idle_owned_store_can_retire_a_tool() {
    let p = tool_store();
    let installer = format!("ghcup/cabal/3.0.0/cabal{}", std::env::consts::EXE_SUFFIX);
    p.put(&format!(".toolchains/{installer}"), "old");
    let old = p.0.join(".toolchains").join(&installer);
    let uninstall = || {
        let mut cmd = ci(&p);
        cmd.args(["toolchain", "uninstall", "cabal-install@3.0.0"]);
        cmd
    };
    let (read_end, write_end) = std::io::pipe().unwrap();
    drop(read_end);
    let refused = uninstall().stdout(write_end).output().unwrap();
    assert!(!refused.status.success() && old.is_file(), "{refused:?}");
    assert!(String::from_utf8_lossy(&refused.stderr).contains("Nothing removed"));
    let reader = fs::File::open(p.0.join("ci/Cargo.toml")).unwrap();
    reader.lock_shared().unwrap();
    let result = uninstall().output().unwrap();
    assert!(
        !result.status.success() && String::from_utf8_lossy(&result.stderr).contains("active"),
        "{result:?}"
    );
    drop(reader);
    p.git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "-qm",
        "checkout",
    ]);
    p.git(&["worktree", "add", "--quiet", "--detach", "other"]);
    let reader = fs::File::open(p.0.join("other/ci/Cargo.toml")).unwrap();
    reader.lock_shared().unwrap();
    let result = uninstall().output().unwrap();
    assert!(
        !result.status.success()
            && String::from_utf8_lossy(&result.stderr).contains("active")
            && old.is_file(),
        "{result:?}"
    );
    drop(reader);
    p.put(".toolchains/setup.lock/pid", "0");
    let result = uninstall().output().unwrap();
    assert!(
        !result.status.success() && String::from_utf8_lossy(&result.stderr).contains("setup lock"),
        "{result:?}"
    );
    fs::remove_dir_all(p.0.join(".toolchains/setup.lock")).unwrap();
    p.put(&format!("unowned/{installer}"), "personal");
    let result = uninstall()
        .env("KIO_TOOLCHAINS_ROOT", p.0.join("unowned"))
        .output()
        .unwrap();
    assert!(
        !result.status.success() && p.0.join("unowned").join(&installer).exists(),
        "{result:?}"
    );
    p.put(".toolchains/ghcup/cabal/3.0.0/private", "keep");
    let result = uninstall().output().unwrap();
    assert!(!result.status.success() && old.is_file(), "{result:?}");
    fs::remove_file(p.0.join(".toolchains/ghcup/cabal/3.0.0/private")).unwrap();
    // A missing manager must be detected before even the independent removal.
    let result = uninstall().arg("swift").output().unwrap();
    assert!(!result.status.success() && old.is_file(), "{result:?}");
    let rel = format!(".toolchains/{installer}");
    p.git(&["add", "-f", &rel]);
    let result = uninstall().output().unwrap();
    assert!(
        !result.status.success()
            && String::from_utf8_lossy(&result.stderr).contains("tracked")
            && old.is_file(),
        "{result:?}"
    );
    p.git(&["rm", "--cached", "--quiet", &rel]);
    let result = uninstall().output().unwrap();
    assert!(result.status.success() && !old.exists(), "{result:?}");
    assert!(p.0.join(".toolchains/private/notes").is_file());
    assert!(!p.0.join(".toolchains/setup.lock").exists());
}

#[test]
fn toolchain_lists_allow_the_reader_to_stop_early() {
    let p = tool_store();
    for args in [&["rust"][..], &["--installed"], &["--format=ids"]] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let out = p
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .args(["toolchain", "list"])
            .args(args)
            .stdout(writer)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
    }
}

#[cfg(unix)]
#[test]
fn linked_installations_and_aliases_never_redirect_removal() {
    use std::os::unix::fs::symlink;
    let p = tool_store();
    let swift = p.0.join(".toolchains/mise/data/installs/swift");
    symlink("6.4.0", swift.join("latest")).unwrap();
    let list = ci(&p)
        .args(["toolchain", "list", "--installed"])
        .output()
        .unwrap();
    assert!(
        list.status.success() && !String::from_utf8_lossy(&list.stdout).contains("swift@latest"),
        "{list:?}"
    );
    p.put("mine/cabal/3.0.0/cabal", "personal");
    symlink(p.0.join("mine"), p.0.join(".toolchains/ghcup")).unwrap();
    let result = ci(&p)
        .args(["toolchain", "uninstall", "cabal-install"])
        .output()
        .unwrap();
    assert!(
        !result.status.success() && p.0.join("mine/cabal/3.0.0/cabal").exists(),
        "{result:?}"
    );
}

#[test]
fn download_cleanup_leaves_installations_and_offline_metadata_alone() {
    let p = tool_store();
    let removed = [
        ".toolchains/mise/cache/downloads-cas/a/archive",
        ".toolchains/ghcup/.ghcup/cache/ghc-9.10.3-aarch64-apple-darwin.tar.xz",
        ".toolchains/npm/cache/_cacache/a",
        ".toolchains/cargo-manager/registry/cache/host/a.crate",
        "cache/kio/devcontainer/vscode-server-linux-arm64.tar.gz",
    ]
    .map(|s| {
        if cfg!(windows) {
            s.replace("/.ghcup/", "/ghcup/")
        } else {
            s.to_owned()
        }
    });
    let kept = [
        ".toolchains/mise/data/installs/swift/6.4.0/bin/swiftc",
        ".toolchains/downloads/ghcup-metadata.yaml",
        ".toolchains/mise/cache/lockfiles/setup",
        ".toolchains/cargo-manager/bin/rustup",
        "cache/kio/devcontainer/notes",
        "cache/kio/devcontainer/.download-x64-staging/server.tar.gz",
    ];
    for path in removed.iter().map(String::as_str).chain(kept) {
        p.put(path, "data");
    }
    let call = |args: &[&str], ok| {
        let out = ci(&p)
            .env("XDG_CACHE_HOME", p.0.join("cache"))
            .arg("cache")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.success(), ok, "{args:?} {out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let info = call(&["info", "downloads"], true);
    assert!(
        info.contains("20 B") && info.contains("downloads-cas") && info.contains("vscode-server"),
        "{info}"
    );
    for args in [
        &["clear", "downloads", "--dry-run"][..],
        &["info", "downloads", "--dry-run"],
        &["clear", "downloads", "cases"],
        &["gc", "downloads"],
    ] {
        call(args, args[0] == "clear" && args[2] == "--dry-run");
    }
    let reader = fs::File::open(p.0.join("ci/Cargo.toml")).unwrap();
    reader.lock_shared().unwrap();
    call(&["clear", "downloads"], false);
    drop(reader);
    assert!(removed.iter().all(|path| p.0.join(path).is_file()));
    call(&["clear", "downloads"], true);
    assert!(removed.iter().all(|path| !p.0.join(path).exists()));
    assert!(kept.iter().all(|path| p.0.join(path).is_file()));
    assert!(call(&["clear", "downloads"], true).contains("0 B"));
}

#[cfg(unix)]
#[test]
fn download_cleanup_checks_the_whole_selection_before_removing_anything() {
    let p = tool_store();
    p.put(".toolchains/mise/cache/downloads-cas/entry", "archive");
    p.put("mine/_cacache/file", "keep");
    fs::create_dir_all(p.0.join(".toolchains/npm")).unwrap();
    std::os::unix::fs::symlink(p.0.join("mine"), p.0.join(".toolchains/npm/cache")).unwrap();
    let out = ci(&p)
        .env("XDG_CACHE_HOME", p.0.join("cache"))
        .args(["cache", "clear", "downloads"])
        .output()
        .unwrap();
    assert!(
        !out.status.success()
            && String::from_utf8_lossy(&out.stderr).contains("refusing a linked cleanup path"),
        "{out:?}"
    );
    assert!(
        p.0.join("mine/_cacache/file").is_file()
            && p.0
                .join(".toolchains/mise/cache/downloads-cas/entry")
                .is_file()
    );
}

#[test]
fn build_cleanup_includes_the_published_driver_and_default_proof_cache() {
    let p = checkout();
    let base = ".kio-cache/goldens/dyn-load-prime-driver/artifacts";
    let driver = format!("{base}/{}/dyn_load_prime_driver.js", "a".repeat(64));
    let notes = format!("{base}/{}/notes", "a".repeat(64));
    let lean = "target/verification/lean-cache/blob";
    for path in [driver.as_str(), notes.as_str(), lean, "my-cache/other"] {
        p.put(path, "data");
    }
    clean(&p, &["build"], true);
    assert!(!p.0.join(driver).exists() && !p.0.join(lean).exists());
    assert!(p.0.join(notes).is_file() && p.0.join("my-cache/other").is_file());
}

#[test]
fn checkout_downloads_respect_private_and_tracked_files() {
    let p = tool_store();
    let file = ".toolchains/npm/cache/_cacache/blob";
    p.put(file, "keep");
    for base in ["scratchpad/ci", "cache"] {
        let archive = format!("{base}/kio/devcontainer/vscode-server-linux-x64.tar.gz");
        p.put(&archive, "keep");
        if base == "cache" {
            p.git(&["add", "-f", &archive]);
        }
        let out = ci(&p)
            .env("XDG_CACHE_HOME", p.0.join(base))
            .args(["cache", "clear", "downloads"])
            .output()
            .unwrap();
        assert!(
            !out.status.success() && p.0.join(file).is_file() && p.0.join(&archive).is_file(),
            "{out:?}"
        );
    }
}
