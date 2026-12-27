//! End-to-end tests for `kio cache` management commands.
//!
//! Runs the real `kio` binary against a temp package tree and
//! asserts that cache management:
//!
//! - Removes the contents of the `build { cache "<path>"; }`
//!   directory in the package's package file.
//! - Leaves unrelated files alone, including old runner caches.
//! - Preserves the cache root's `.gitignore`.
//! - Exits 0 with `no cache configured` when the build block declares
//!   `cache ();`.
//! - Exits with the usage code when no `<name>.pkg.kio` is found.
//! - Garbage-collects old semantic entries while preserving recent
//!   entries and host-toolchain caches.
//!
//! Gated on `feature = "surface"` — the `kio` binary
//! (`CARGO_BIN_EXE_kio`) only exists in builds that include it.

#![cfg(feature = "surface")]

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use support::test_binary;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn cache_cli(pkg: &TempPkg, args: &[&str], expected: i32) -> (String, String) {
    let result = Command::new(test_binary!("kio"))
        .arg("cache")
        .args(args)
        .env("KIO_CACHE_HOME", pkg.path().join("shared"))
        .current_dir(pkg.path())
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(expected), "{args:?}: {result:?}");
    (
        String::from_utf8(result.stdout).unwrap(),
        String::from_utf8(result.stderr).unwrap(),
    )
}

fn sample() -> (TempPkg, PathBuf) {
    let pkg = TempPkg::new();
    write_pkg(pkg.path(), "  cache \".cache/\";\n");
    let root = pkg.path().join(".cache");
    fs::create_dir_all(root.join("typed")).unwrap();
    mark(&root.join("typed"));
    fs::write(root.join("typed/recent"), [1; 1024]).unwrap();
    (pkg, root)
}

#[test]
fn clear_matches_the_artifact_preview_and_keeps_unrelated_files() {
    let (pkg, root) = sample();
    let artifacts = root.join("artifacts");
    fs::create_dir(&artifacts).unwrap();
    let marker = artifacts.join(".kio-cache.json");
    fs::write(&marker, r#"{"format":"kio-disposable-cache-v1","layout":"target-trees-v1","description":"temporary entries"}"#).unwrap();
    let notes = artifacts.join("notes.txt");
    fs::write(&notes, "keep").unwrap();
    for with_entry in [false, true] {
        let entry = artifacts.join("js/blob");
        if with_entry {
            fs::create_dir_all(&entry).unwrap();
            fs::write(entry.join("file"), "cached").unwrap();
        }
        let (preview, _) = cache_cli(&pkg, &["clear", "pkg/artifacts", "--dry-run"], 0);
        assert!(
            preview.contains(if with_entry {
                "would remove 1 "
            } else {
                "already empty"
            }),
            "{preview}"
        );
        assert_eq!(entry.exists(), with_entry);
        let (report, _) = cache_cli(&pkg, &["clear", "pkg/artifacts"], 0);
        assert!(
            report.contains(if with_entry {
                "cleared 1 "
            } else {
                "already empty"
            }),
            "{report}"
        );
        assert!(!entry.exists());
        assert_eq!(fs::read_to_string(&notes).unwrap(), "keep");
        assert!(marker.is_file());
    }
}

#[cfg(unix)]
#[test]
fn clear_keeps_links_inside_a_marked_file_cache() {
    let (pkg, root) = sample();
    let original = pkg.path().join("original");
    fs::write(&original, "keep").unwrap();
    let link = root.join("typed/link");
    std::os::unix::fs::symlink(&original, &link).unwrap();
    cache_cli(&pkg, &["clear", "pkg/typed"], 0);
    assert!(!root.join("typed/recent").exists());
    assert_eq!(fs::read_link(&link).unwrap(), original);
    assert_eq!(fs::read_to_string(&original).unwrap(), "keep");
}

#[cfg(unix)]
#[test]
fn all_cache_commands_accept_a_configured_link_with_or_without_a_trailing_slash() {
    for location in [".cache", ".cache/", ".cache/."] {
        let (pkg, root) = sample();
        let store = pkg.path().join("store");
        fs::rename(&root, &store).unwrap();
        std::os::unix::fs::symlink(&store, &root).unwrap();
        write_pkg(pkg.path(), &format!("  cache \"{location}\";\n"));
        let (info, _) = cache_cli(&pkg, &["info", "pkg"], 0);
        assert!(info.contains("pkg/typed"), "{info}");
        let (path, _) = cache_cli(&pkg, &["path", "pkg/typed"], 0);
        assert_eq!(
            fs::canonicalize(path.trim()).unwrap(),
            fs::canonicalize(store.join("typed")).unwrap()
        );
        cache_cli(&pkg, &["gc", "pkg", "--dry-run"], 0);
        cache_cli(&pkg, &["clear", "pkg"], 0);
        assert_eq!(fs::read_link(&root).unwrap(), store);
        assert!(store.is_dir());
        assert!(!store.join("typed/recent").exists());
    }
}

#[test]
fn family_and_marker_names_follow_native_lookup() {
    let (pkg, root) = sample();
    let artifacts = root.join("ARTIFACTS");
    fs::create_dir(&artifacts).unwrap();
    let marker = artifacts.join(".kio-cache.json");
    fs::write(&marker, r#"{"format":"kio-disposable-cache-v1","layout":"target-trees-v1","description":"temporary entries"}"#).unwrap();
    let notes = artifacts.join("notes.txt");
    fs::write(&notes, "keep").unwrap();
    let alias = root.join("artifacts").exists();
    if !alias {
        fs::create_dir(root.join("artifacts")).unwrap();
        fs::copy(&marker, root.join("artifacts/.kio-cache.json")).unwrap();
    }
    let (report, _) = cache_cli(&pkg, &["info", "pkg/artifacts"], 0);
    assert!(report.contains("pkg/artifacts"), "{report}");
    cache_cli(&pkg, &["clear", "pkg/artifacts"], 0);
    assert_eq!(fs::read_to_string(&notes).unwrap(), "keep");
    if !alias {
        cache_cli(&pkg, &["clear", "pkg/ARTIFACTS"], 0);
        assert!(!artifacts.exists());
    }

    let marker = root.join("typed/.kio-cache.json");
    let other = root.join("typed/.KIO-CACHE.JSON");
    fs::rename(&marker, &other).unwrap();
    let same = marker.exists();
    if !same {
        mark(&root.join("typed"));
    }
    cache_cli(&pkg, &["gc", "pkg/typed", "--max-size=0B"], 0);
    assert!(marker.is_file());
    assert_eq!(other.exists(), same);
    assert!(!root.join("typed/recent").exists());
}

#[test]
fn cleanup_preserves_the_path_used_to_open_the_store() {
    let (pkg, root) = sample();
    write_pkg(pkg.path(), "  cache \".cache/typed/..\";\n");
    for args in [&["clear", "pkg", "--dry-run"][..], &["clear", "pkg"]] {
        let (_, error) = cache_cli(&pkg, args, 1);
        assert!(
            error.contains("typed") && error.contains("cache"),
            "{error}"
        );
        assert!(root.join("typed/recent").is_file());
    }
}

#[test]
fn gc_uses_the_directory_age_for_temporary_artifacts() {
    let (pkg, root) = sample();
    let artifacts = root.join("artifacts");
    let entry = artifacts.join("js/entry.tmp.fresh");
    fs::create_dir_all(&entry).unwrap();
    fs::write(artifacts.join(".kio-cache.json"), r#"{"format":"kio-disposable-cache-v1","layout":"target-trees-v1","description":"temporary entries"}"#).unwrap();
    fs::File::create(entry.join("manifest.txt"))
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH)
        .unwrap();
    cache_cli(&pkg, &["gc", "pkg/artifacts", "--max-age=1d"], 0);
    assert!(entry.is_dir());
}

#[test]
fn validate_every_selector_and_budget_before_mutation() {
    let (pkg, root) = sample();
    for args in [
        &["clear"][..],
        &["gc"],
        &["path"],
        &["info"],
        &["clear", "pkg", "depp"],
        &["clear", "pkg", "dep/invalid"],
        &["clear", "pkg/typed", "pkg"],
        &["gc", "pkg", "pkg"],
        &["gc", "pkg", "--max-size=1"],
        &["gc", "pkg", "--max-age=3600d", "--max-age", "1m"],
        &["gc", "pkg", "--max-size=18446744073709551615TiB"],
        &["clear", "pkg/typed", "dep/repo/../../typed"],
    ] {
        cache_cli(&pkg, args, 2);
        assert!(root.join("typed/recent").is_file());
    }
    let (paths, err) = cache_cli(&pkg, &["path", "dep", "pkg/typed"], 0);
    assert!(err.is_empty());
    let here = pkg.path().canonicalize().unwrap();
    assert_eq!(
        paths,
        format!(
            "{}\n{}\n",
            pkg.path().join("shared/git-deps").display(),
            here.join(".cache/typed").display()
        )
    );
}

#[test]
fn collection_reports_the_exact_requested_age_and_size() {
    let (pkg, root) = sample();
    let now = unix_now_secs();
    write_access_stamp(&root, "typed", "recent", now - 30 * 3600);
    for (age, expected) in [("36h", "no eligible entries"), ("90m", "would remove 1")] {
        let args = [
            "gc",
            "pkg",
            "dep",
            "--dry-run",
            "--max-age",
            age,
            "--max-size=1025B",
        ];
        let (text, _) = cache_cli(&pkg, &args, 0);
        let rule = format!("{age} since last use");
        assert_eq!(text.matches(&rule).count(), 2, "{text}");
        assert!(text.contains("1025 B") && text.contains(expected), "{text}");
    }
}

#[test]
fn size_limit_is_shared_and_a_preview_does_not_change_last_use() {
    let (pkg, root) = sample();
    fs::write(root.join("typed/old"), [1; 512]).unwrap();
    write_access_stamp(&root, "typed", "old", 1);
    let now = unix_now_secs();
    write_access_stamp(&root, "typed", "recent", now - 60);
    let id = format!("maps-{}", "a".repeat(64));
    let checkout = pkg
        .path()
        .join("shared/git-deps")
        .join(&id)
        .join("c".repeat(40));
    fs::create_dir_all(&checkout).unwrap();
    fs::write(checkout.join("file"), [1; 1024]).unwrap();
    let stamp = checkout.join(".kio-checkout-complete");
    fs::File::create(&stamp)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(now - 120))
        .unwrap();
    let before = stamp.metadata().unwrap().modified().unwrap();
    let args = ["gc", "dep", "pkg", "--max-size", "1KiB", "--dry-run"];
    let (preview, _) = cache_cli(&pkg, &args, 0);
    assert!(
        preview.contains("would remove 2") && preview.contains("30d") && preview.contains("3d"),
        "{preview}"
    );
    assert!(root.join("typed/old").is_file());
    assert_eq!(before, stamp.metadata().unwrap().modified().unwrap());
    let (out, _) = cache_cli(&pkg, &args[..5], 0);
    assert!(
        out.contains("dep/checkout/maps-aaaaaaaa/ccccccc") && out.contains("remaining 1.0 KiB"),
        "{out}"
    );
    assert!(!checkout.exists());
    assert!(!root.join("typed/old").exists());
    assert!(root.join("typed/recent").is_file());
    cache_cli(&pkg, &["gc", "pkg/typed", "--max-age=1s"], 0);
    assert!(!root.join("typed/recent").exists());
}

#[test]
fn unknown_layout_is_clearable_but_not_collectible_and_other_files_are_preserved() {
    let (pkg, root) = sample();
    fs::create_dir(root.join("index")).unwrap();
    mark(&root.join("index"));
    fs::write(root.join("index/blob"), [0; 1024]).unwrap();
    let other = root.join("personal");
    fs::File::create(&other)
        .unwrap()
        .set_len((1 << 20) - 1)
        .unwrap();
    let (report, warn) = cache_cli(&pkg, &["info", "pkg"], 0);
    assert!(report.contains("pkg/index") && report.contains("temporary entries"));
    assert!(warn.is_empty());
    fs::File::create(&other).unwrap().set_len(1 << 20).unwrap();
    let (_, warn) = cache_cli(&pkg, &[], 0);
    assert!(warn.contains("warning:") && warn.contains("1.0 MiB"));
    cache_cli(&pkg, &["gc", "pkg", "--max-size", "0B"], 1);
    assert!(root.join("index/blob").is_file());
    cache_cli(&pkg, &["clear", "pkg"], 0);
    assert!(!root.join("index").exists());
    assert!(other.is_file());
}

#[test]
fn an_old_directory_name_is_not_proof_of_ownership() {
    let (pkg, root) = sample();
    for name in ["user-macro", "doc"] {
        fs::create_dir(root.join(name)).unwrap();
        fs::write(root.join(name).join("notes"), b"unrelated").unwrap();
    }
    for operation in ["gc", "clear"] {
        cache_cli(&pkg, &[operation, "pkg"], 0);
        for name in ["user-macro", "doc"] {
            assert!(
                root.join(name).join("notes").is_file(),
                "{operation} {name}"
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn cleanup_does_not_follow_a_link_to_an_unrelated_stamp() {
    let (pkg, root) = sample();
    let private = pkg.path().join("private");
    fs::create_dir_all(&private).unwrap();
    fs::write(private.join("recent.stamp"), b"1\n").unwrap();
    fs::create_dir_all(root.join(".gc/access")).unwrap();
    std::os::unix::fs::symlink(&private, root.join(".gc/access/typed")).unwrap();
    cache_cli(&pkg, &["clear", "pkg/typed"], 0);
    assert!(private.join("recent.stamp").is_file());
}

/// A uniquely-named temp directory that drops itself.
struct TempPkg(PathBuf);

impl TempPkg {
    fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("kio-cache-clear-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp package dir");
        TempPkg(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempPkg {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Run `kio cache clear` in `dir`. Returns `(exit_code,
/// stdout, stderr)`.
fn kio_cache_clear(dir: &Path) -> (i32, String, String) {
    let out = Command::new(test_binary!("kio"))
        .arg("cache")
        .arg("clear")
        .arg("pkg")
        .current_dir(dir)
        .output()
        .expect("run `kio cache clear`");
    let code = out.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    (code, stdout, stderr)
}

fn kio_cache_gc(dir: &Path) -> (i32, String, String) {
    let out = Command::new(test_binary!("kio"))
        .arg("cache")
        .arg("gc")
        .arg("pkg")
        .current_dir(dir)
        .output()
        .expect("run `kio cache gc`");
    let code = out.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    (code, stdout, stderr)
}

/// Write a `pkg.pkg.kio` carrying a `build { ... }` block with
/// the given body (the `cache` / `target` lines).
fn write_pkg(dir: &Path, build_body: &str) {
    let src = format!("pkg pkg;\n\nbuild {{\n{build_body}}}\n");
    fs::write(dir.join("pkg.pkg.kio"), src).expect("write package file");
}

fn mark(dir: &Path) {
    fs::write(dir.join(".kio-cache.json"), r#"{"format":"kio-disposable-cache-v1","layout":"files-v1","description":"temporary entries"}"#).unwrap();
}

#[test]
fn cache_info_distinguishes_manual_collection_from_an_unrecorded_history() {
    let (pkg, root) = sample();
    let (report, _) = cache_cli(&pkg, &["info", "pkg"], 0);
    assert!(
        report.contains("Last successful collection  none recorded"),
        "{report}"
    );
    cache_cli(&pkg, &["gc", "pkg/typed"], 0);
    cache_cli(&pkg, &["gc", "pkg", "--dry-run"], 0);
    let history = root.join(".gc/state.json");
    assert!(!history.exists());
    cache_cli(&pkg, &["gc", "pkg"], 0);
    let before = fs::read(&history).unwrap();
    let (report, _) = cache_cli(&pkg, &["info", "pkg"], 0);
    assert!(
        !report.contains("none recorded")
            && report.contains("Last successful collection")
            && report.contains("Next automatic collection"),
        "{report}"
    );
    assert_eq!(fs::read(&history).unwrap(), before);
    fs::remove_file(&history).unwrap();
    let (report, _) = cache_cli(&pkg, &["info", "pkg"], 0);
    assert!(report.contains("on the next successful use"), "{report}");
    assert!(!history.exists());
}

#[test]
fn shortened_repository_ids_select_one_download_and_cannot_be_repeated() {
    let (pkg, root) = sample();
    let url = "https://example.invalid/maps.git";
    let digest = blake3::hash(url.as_bytes()).to_hex().to_string();
    let id = format!("maps-{digest}");
    let store = pkg.path().join("shared/git-deps").join(&id);
    let repo = store.join("repo.git");
    fs::create_dir_all(&repo).unwrap();
    fs::write(
        repo.join("config"),
        format!("[remote \"origin\"]\nurl = {url}\n"),
    )
    .unwrap();
    fs::write(repo.join("HEAD"), b"ref: refs/heads/main\n").unwrap();
    let usage = repo.join(".kio-last-use");
    fs::File::create(&usage)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000))
        .unwrap();
    let stamp = usage.metadata().unwrap().modified().unwrap();
    let short = format!("dep/repo/maps-{}", &digest[..8]);
    let full = format!("dep/repo/{id}");
    let (detail, _) = cache_cli(&pkg, &["info", "dep"], 0);
    assert!(detail.contains(&short), "{detail}");
    assert_eq!(
        cache_cli(&pkg, &["path", &short], 0).0.trim_end(),
        repo.to_str().unwrap()
    );
    cache_cli(&pkg, &["clear", "pkg", &short, &full], 2);
    assert!(root.join("typed/recent").is_file());
    assert_eq!(usage.metadata().unwrap().modified().unwrap(), stamp);
    let (out, _) = cache_cli(&pkg, &["gc", &short], 0);
    assert!(out.contains("30d") && out.contains(&short), "{out}");
    assert!(!repo.exists());
}

fn unix_now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn write_access_stamp(cache: &Path, family: &str, rel: &str, seconds: u64) {
    let path = cache
        .join(".gc")
        .join("access")
        .join(family)
        .join(format!("{rel}.stamp"));
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create access stamp parent");
    }
    fs::write(path, format!("{seconds}\n")).expect("write access stamp");
}

/// Populated cache: the contents are cleared, the `rlib/` subdir
/// and the cache root's `.gitignore` are preserved.
#[test]
fn clear_removes_kio_semantic_caches_and_preserves_rlib() {
    let pkg = TempPkg::new();
    write_pkg(
        pkg.path(),
        "  cache \".cache/\";\n  target js { out \"out/\"; }\n",
    );
    let cache = pkg.path().join(".cache");
    fs::create_dir_all(cache.join("enriched-ir")).unwrap();
    fs::write(cache.join("enriched-ir/entry.bin"), b"stale").unwrap();
    fs::create_dir_all(cache.join("package-check/pkg")).unwrap();
    fs::write(cache.join("package-check/pkg/full.bin"), b"stale").unwrap();
    fs::create_dir_all(cache.join("doc")).unwrap();
    fs::write(cache.join("doc/entry.bin"), b"stale").unwrap();
    fs::create_dir_all(cache.join("rlib/v1")).unwrap();
    fs::write(cache.join("rlib/v1/keep.bin"), b"keepme").unwrap();
    fs::write(cache.join(".gitignore"), "*\n!.gitignore\n").unwrap();

    for family in ["enriched-ir", "doc", "package-check"] {
        mark(&cache.join(family));
    }
    let (code, stdout, stderr) = kio_cache_clear(pkg.path());
    assert_eq!(code, 0, "stdout={stdout} stderr={stderr}");
    assert!(
        stdout.contains("cleared"),
        "expected `cleared <N> entries`: stdout={stdout}"
    );

    assert!(
        !cache.join("enriched-ir").exists(),
        "enriched-ir/ should be cleared"
    );
    assert!(
        !cache.join("package-check").exists(),
        "package-check/ should be cleared"
    );
    assert!(!cache.join("doc").exists(), "doc/ should be cleared");
    assert!(cache.join("rlib").is_dir(), "rlib/ must be preserved");
    assert!(
        cache.join("rlib/v1/keep.bin").is_file(),
        "rlib/ contents must survive"
    );
    assert!(
        cache.join(".gitignore").is_file(),
        ".gitignore must be preserved"
    );
}

/// `cache ();` — exit 0 with `no cache configured`, touches
/// nothing.
#[test]
fn disabled_cache_prints_no_cache_configured() {
    let pkg = TempPkg::new();
    write_pkg(pkg.path(), "  cache ();\n  target js { out \"out/\"; }\n");
    let (code, stdout, stderr) = kio_cache_clear(pkg.path());
    assert_eq!(code, 0, "stdout={stdout} stderr={stderr}");
    assert!(
        stdout.contains("no cache configured"),
        "expected `no cache configured`: stdout={stdout}"
    );
}

/// Cache directory doesn't yet exist (fresh checkout): exit 0 with
/// the `already empty` message.
#[test]
fn missing_cache_dir_prints_already_empty() {
    let pkg = TempPkg::new();
    write_pkg(
        pkg.path(),
        "  cache \".cache/\";\n  target js { out \"out/\"; }\n",
    );
    let (code, stdout, stderr) = kio_cache_clear(pkg.path());
    assert_eq!(code, 0, "stdout={stdout} stderr={stderr}");
    assert!(
        stdout.contains("already empty"),
        "expected `already empty`: stdout={stdout}"
    );
}

/// Empty cache directory: exit 0 with `already empty`; directory
/// stays on disk.
#[test]
fn empty_cache_dir_prints_already_empty() {
    let pkg = TempPkg::new();
    write_pkg(
        pkg.path(),
        "  cache \".cache/\";\n  target js { out \"out/\"; }\n",
    );
    let cache = pkg.path().join(".cache");
    fs::create_dir_all(&cache).unwrap();

    let (code, stdout, stderr) = kio_cache_clear(pkg.path());
    assert_eq!(code, 0, "stdout={stdout} stderr={stderr}");
    assert!(
        stdout.contains("already empty"),
        "expected `already empty`: stdout={stdout}"
    );
    assert!(cache.is_dir(), "cache dir should survive an empty clear");
}

#[test]
fn gc_prunes_old_semantic_entries_and_preserves_recent_and_rlib() {
    let pkg = TempPkg::new();
    write_pkg(
        pkg.path(),
        "  cache \".cache/\";\n  target js { out \"out/\"; }\n",
    );
    let cache = pkg.path().join(".cache");
    let doc = cache.join("doc");
    fs::create_dir_all(&doc).unwrap();
    mark(&doc);
    fs::write(doc.join("old.bin"), b"old").unwrap();
    fs::write(doc.join("recent.bin"), b"recent").unwrap();
    fs::create_dir_all(cache.join("rlib/v1")).unwrap();
    fs::write(cache.join("rlib/v1/keep.bin"), b"keepme").unwrap();
    fs::create_dir_all(cache.join("unknown")).unwrap();
    fs::write(cache.join("unknown/keep.txt"), b"keep").unwrap();

    let now = unix_now_secs();
    write_access_stamp(&cache, "doc", "old.bin", now - 4 * 24 * 60 * 60);
    write_access_stamp(&cache, "doc", "recent.bin", now);

    let (code, stdout, stderr) = kio_cache_gc(pkg.path());
    assert_eq!(code, 0, "stdout={stdout} stderr={stderr}");
    assert!(
        stdout.contains("garbage-collected"),
        "expected garbage collection summary: stdout={stdout}"
    );
    assert!(
        !doc.join("old.bin").exists(),
        "old doc entry should be pruned"
    );
    assert!(
        doc.join("recent.bin").is_file(),
        "recent doc entry should survive"
    );
    assert!(
        cache.join("rlib/v1/keep.bin").is_file(),
        "rlib/ contents must survive"
    );
    assert!(
        cache.join("unknown/keep.txt").is_file(),
        "unknown top-level cache entries must survive"
    );
}

/// No package file at the cwd: exit with the usage code (2). The
/// error message points the user at running from a package
/// directory.
#[test]
fn no_package_file_exits_usage() {
    let pkg = TempPkg::new();
    // No `*.pkg.kio` at all.
    let (code, _stdout, stderr) = kio_cache_clear(pkg.path());
    assert_eq!(code, 2, "expected usage exit code: stderr={stderr}");
    assert!(
        stderr.contains("no `<name>.pkg.kio`"),
        "expected package-file-missing message: stderr={stderr}"
    );
}

#[test]
fn cache_without_subcommand_shows_an_overview() {
    let pkg = TempPkg::new();
    let out = Command::new(test_binary!("kio"))
        .arg("cache")
        .env("KIO_CACHE_HOME", pkg.path().join("downloads"))
        .current_dir(pkg.path())
        .output()
        .expect("run `kio cache`");
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).contains("outside a package"));
}

/// `kio cache --help` and child help surfaces succeed.
#[test]
fn cache_help_succeeds() {
    let pkg = TempPkg::new();
    let out = Command::new(test_binary!("kio"))
        .arg("cache")
        .arg("--help")
        .current_dir(pkg.path())
        .output()
        .expect("run `kio cache --help`");
    assert_eq!(out.status.code(), Some(0));

    let out = Command::new(test_binary!("kio"))
        .arg("cache")
        .arg("clear")
        .arg("--help")
        .current_dir(pkg.path())
        .output()
        .expect("run `kio cache clear --help`");
    assert_eq!(out.status.code(), Some(0));

    let out = Command::new(test_binary!("kio"))
        .arg("cache")
        .arg("gc")
        .arg("--help")
        .current_dir(pkg.path())
        .output()
        .expect("run `kio cache gc --help`");
    assert_eq!(out.status.code(), Some(0));
}
