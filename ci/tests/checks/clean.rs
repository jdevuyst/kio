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
