//! End-to-end tests for the `kio check` package-check cache.
//!
//! Runs the real `kio` binary as a subprocess against temp
//! package trees and asserts the cache's skip / invalidate
//! behavior: an unchanged package skips re-typechecking on the
//! next check, source edits re-check the edited package, and
//! consumer packages skip when the dependency surface they import is
//! unchanged.
//!
//! Gated on `feature = "surface"` and `feature = "cli"` — the `kio`
//! binary (`CARGO_BIN_EXE_kio`) only exists in builds that include both.

#![cfg(all(feature = "surface", feature = "cli"))]

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use support::test_binary;

use kio_lang::cache::keys::{PackageName, PipelineTag};
use kio_lang::pass::full::FullPipeline;
use kio_lang::pipeline::Pipeline;

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A uniquely-named temp package directory, removed on drop.
struct TempPkg(PathBuf);

impl TempPkg {
    fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("kio-package-check-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp package dir");
        TempPkg(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    /// Write `content` to `rel` under the package dir, creating
    /// parent directories as needed.
    fn write(&self, rel: &str, content: &str) {
        let p = self.0.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).expect("create parent dir");
        }
        fs::write(p, content).expect("write package file");
    }
}

impl Drop for TempPkg {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Run `kio check` in `dir` with `KIO_DEBUG_PACKAGE_CHECK_CACHE=1` so the
/// cache hit / miss / first-write status lands on stderr.
/// Returns `(exit_code, combined stdout+stderr)`.
fn kio_check(dir: &Path) -> (i32, String) {
    kio_check_with_frontend_timing(dir, false)
}

fn check_with_typed_cache_trace(dir: &Path) -> (i32, String) {
    kio_check_with_extra_env(
        dir,
        false,
        &[
            ("KIO_DEBUG_TYPED_CACHE", "1"),
            ("KIO_DEBUG_WRITE_TYPED_CACHE", "1"),
        ],
    )
}

fn kio_check_with_frontend_timing(dir: &Path, frontend_timing: bool) -> (i32, String) {
    kio_check_with_extra_env(dir, frontend_timing, &[])
}

fn kio_check_with_extra_env(
    dir: &Path,
    frontend_timing: bool,
    extra_env: &[(&str, &str)],
) -> (i32, String) {
    let mut cmd = Command::new(test_binary!("kio"));
    cmd.arg("check")
        .current_dir(dir)
        .env("KIO_DEBUG_PACKAGE_CHECK_CACHE", "1");
    if frontend_timing {
        cmd.env("KIO_DEBUG_TIMING", "frontend");
    }
    for (key, value) in extra_env {
        cmd.env(key, value);
    }
    let out = cmd.output().expect("run `kio check`");
    let code = out.status.code().unwrap_or(-1);
    let mut combined = String::from_utf8_lossy(&out.stdout).into_owned();
    combined.push_str(&String::from_utf8_lossy(&out.stderr));
    (code, combined)
}

fn kio_check_no_cache_with_extra_env(dir: &Path, extra_env: &[(&str, &str)]) -> (i32, String) {
    let mut cmd = Command::new(test_binary!("kio"));
    cmd.args(["--no-cache", "check"]).current_dir(dir);
    for (key, value) in extra_env {
        cmd.env(key, value);
    }
    let out = cmd.output().expect("run `kio --no-cache check`");
    let code = out.status.code().unwrap_or(-1);
    let mut combined = String::from_utf8_lossy(&out.stdout).into_owned();
    combined.push_str(&String::from_utf8_lossy(&out.stderr));
    (code, combined)
}

fn kio_build_prime_with_extra_env(dir: &Path, extra_env: &[(&str, &str)]) -> (i32, String) {
    let mut cmd = Command::new(test_binary!("kio"));
    cmd.args(["build", "kio-prime"]).current_dir(dir);
    for (key, value) in extra_env {
        cmd.env(key, value);
    }
    let out = cmd.output().expect("run `kio build kio-prime`");
    let code = out.status.code().unwrap_or(-1);
    let mut combined = String::from_utf8_lossy(&out.stdout).into_owned();
    combined.push_str(&String::from_utf8_lossy(&out.stderr));
    (code, combined)
}

/// Run `kio test` in `dir` with `KIO_DEBUG_PACKAGE_CHECK_CACHE=1` so the
/// no-equiv fast path's package-check cache hit / miss / first-write
/// status lands on stderr alongside the `no equiv blocks found` line.
/// Returns `(exit_code, combined stdout+stderr)`.
fn kio_test(dir: &Path) -> (i32, String) {
    let out = Command::new(test_binary!("kio"))
        .arg("test")
        .current_dir(dir)
        .env("KIO_DEBUG_PACKAGE_CHECK_CACHE", "1")
        .output()
        .expect("run `kio test`");
    let code = out.status.code().unwrap_or(-1);
    let mut combined = String::from_utf8_lossy(&out.stdout).into_owned();
    combined.push_str(&String::from_utf8_lossy(&out.stderr));
    (code, combined)
}

fn package_file(name: &str, rest: &str) -> String {
    format!("pkg {name};\n\nbuild {{\n  cache \"out/.kio-cache/\";\n}}\n\n{rest}")
}

fn package_file_with_cache(name: &str, cache: &str, rest: &str) -> String {
    format!("pkg {name};\n\nbuild {{\n  cache \"{cache}\";\n}}\n\n{rest}")
}

fn package_file_with_cache_and_target(
    name: &str,
    cache: &str,
    target: &str,
    out: &str,
    rest: &str,
) -> String {
    format!(
        "pkg {name};\n\nbuild {{\n  cache \"{cache}\";\n\n  target {target} {{\n    out \"{out}\";\n  }}\n}}\n\n{rest}"
    )
}

fn package_file_no_cache(name: &str, rest: &str) -> String {
    format!("pkg {name};\n\nbuild {{\n  cache ();\n}}\n\n{rest}")
}

fn package_file_no_cache_with_prime_target(name: &str, rest: &str) -> String {
    format!(
        "pkg {name};\n\nbuild {{\n  cache ();\n\n  target kio-prime {{\n    out \"out/kio-prime/\";\n  }}\n}}\n\n{rest}"
    )
}

fn pkg_root_module() -> &'static str {
    "mod pkg;\n"
}

fn pkg_root_string_env_module() -> &'static str {
    "mod pkg;\n\n\
     host type String role(str);\n"
}

#[cfg(unix)]
#[test]
fn check_replays_and_reports_warnings_from_a_non_unicode_package_root() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let parent = tempfile::tempdir().expect("package parent");
    let pkg = TempPkg(parent.path().join(OsStr::from_bytes(b"native-\xff")));
    match fs::create_dir(pkg.path()) {
        Ok(()) => {}
        Err(error) if error.raw_os_error() == Some(libc::EILSEQ) => {
            eprintln!("filesystem rejects the non-Unicode package name: {error}");
            return;
        }
        Err(error) => panic!("cannot create the non-Unicode package directory: {error}"),
    }
    pkg.write("pkg.pkg.kio", &package_file("pkg", "bridge { pkg }\n"));
    pkg.write("src/pkg.kio", "mod pkg;\npub fn run() -> . { () }\n");

    let check = |args: &[&str], report: Option<&Path>| {
        let mut command = Command::new(test_binary!("kio"));
        command.args(args).current_dir(pkg.path());
        command.env("KIO_DEBUG_PACKAGE_CHECK_CACHE", "1");
        command.env_remove("KIO_DEBUG_CORPUS_WARNING_REPORT");
        if let Some(path) = report {
            command.env("KIO_DEBUG_CORPUS_WARNING_REPORT", path);
        }
        let output = command.output().expect("run kio check");
        (
            output.status.code().expect("process exit code"),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    };

    let strict = ["check", "--deny-warnings"];
    let (status, stderr) = check(&strict, None);
    assert_eq!(status, 0, "{stderr}");
    assert!(
        stderr.contains("package-check-cache first-write: pkg"),
        "{stderr}"
    );
    let (status, stderr) = check(&strict, None);
    assert_eq!(status, 0, "{stderr}");
    assert!(stderr.contains("package-check-cache hit: pkg"), "{stderr}");

    pkg.write(
        "src/pkg.kio",
        "mod pkg;\npub fn run() -> . { let unused = (); () }\n",
    );
    let (cold_status, cold) = check(&strict, None);
    let (warm_status, warm) = check(&strict, None);
    let (uncached_status, uncached) = check(&["--no-cache", "check", "--deny-warnings"], None);
    assert_eq!([cold_status, warm_status, uncached_status], [90; 3]);
    assert!(warm.contains("package-check-cache hit: pkg"), "{warm}");
    for output in [&cold, &warm, &uncached] {
        assert_eq!(
            output
                .lines()
                .filter(|line| line.contains("warning["))
                .count(),
            1,
            "{output}"
        );
        assert!(
            output.contains("warning[unused-binding]: unused binding `unused`"),
            "{output}"
        );
    }

    let report = parent.path().join("warnings.jsonl");
    let (status, stderr) = check(&["check"], Some(&report));
    assert_eq!(status, 90, "{stderr}");
    let record: serde_json::Value =
        serde_json::from_slice(&fs::read(report).expect("read warning report"))
            .expect("report JSON");
    let root = pkg.path().canonicalize().expect("canonical package root");
    assert_eq!(
        record["root"],
        serde_json::json!({ "Unix": root.as_os_str().as_bytes() })
    );
    assert_eq!(record["warnings"][0]["path"], "src/pkg.kio");
    assert_eq!(record["warnings"][0]["kind"], "LocalBinding");
    assert_eq!(record["operational"]["cache_write"], serde_json::json!([]));

    let (status, stderr) = check(&["check"], Some(parent.path()));
    assert_eq!(status, 1, "{stderr}");
    assert!(stderr.contains("cannot record corpus warnings"), "{stderr}");
}

fn package_check_cache_path(root: &Path, package_name: &str) -> PathBuf {
    kio_lang::cache::package_check::cache_path(
        &root.join("out").join(".kio-cache"),
        &PackageName::new(package_name),
        PipelineTag::new(FullPipeline::CACHE_TAG),
    )
}

fn identity_user_macro_module() -> &'static str {
    "mod elaborators;\n\n\
     import __intrinsics__;\n\n\
     import __comptime__;\n\n\
     pub pure fn id_impl(_ct: __Comptime__, _source: __Type__, value: __Checked_term__, _target: __Type__) -> __Checked_term__ {\n\
       value\n\
     }\n\n\
     pub macro id_user : [Source] Source -> [Target] Target { impl id_impl; };\n"
}

fn second_value_user_macro_module() -> &'static str {
    "mod elaborators;\n\n\
     import __intrinsics__;\n\n\
     import __comptime__;\n\n\
     pub pure fn second_impl(_ct: __Comptime__, _first_source: __Type__, _first: __Checked_term__, _second_source: __Type__, second: __Checked_term__, _target: __Type__) -> __Checked_term__ {\n\
       second\n\
     }\n\n\
     pub macro second_value : [First] First -> [Second] Second -> [Target] Target { impl second_impl; };\n"
}

fn natural_identity_user_macro_module() -> &'static str {
    "mod elaborators;\n\n\
     import __intrinsics__;\n\n\
     import __comptime__;\n\n\
     pub pure fn id_default_impl(_ct: __Comptime__, _source: __Type__, value: __Checked_term__, _target: .) -> __Checked_term__ {\n\
       value\n\
     }\n\n\
     pub macro id_default : [Source] Source -> [Target] Target { impl id_default_impl; };\n"
}

fn unit_identity_user_macro_module() -> &'static str {
    "mod elaborators;\n\n\
     import __intrinsics__;\n\n\
     import __comptime__;\n\n\
     pub pure fn id_impl(ct: __Comptime__, _source: __Type__, _value: __Checked_term__, _target: __Type__) -> __Checked_term__ {\n\
       __term_unit__(ct)\n\
     }\n\n\
     pub macro id_user : [Source] Source -> [Target] Target { impl id_impl; };\n"
}

fn natural_unit_user_macro_module() -> &'static str {
    "mod elaborators;\n\n\
     import __intrinsics__;\n\n\
     import __comptime__;\n\n\
     pub pure fn id_default_impl(ct: __Comptime__, _source: __Type__, value: __Checked_term__, _target: .) -> __Checked_term__ {\n\
       __term_unit__(ct)\n\
     }\n\n\
     pub macro id_default : [Source] Source -> [Target] Target { impl id_default_impl; };\n"
}

#[test]
fn cache_writes_stop_at_the_first_failing_import_level() {
    // c only needs a, so a worker can finish it before b fails.
    let pkg = TempPkg::new();
    pkg.write(
        "app.pkg.kio",
        &package_file("app", "bridge {\n  a;\n  b;\n  c;\n}\n"),
    );
    pkg.write("src/a.kio", "mod a;\npub fn keep() -> . { () }\n");
    pkg.write(
        "src/b.kio",
        "mod b;\npub fn keep() -> . { () }\npub fn bad() -> . { keep }\n",
    );
    pkg.write(
        "src/c.kio",
        "mod c;\nimport a as provider;\npub fn last() -> . { provider.keep() }\n",
    );
    let check = || check_with_typed_cache_trace(pkg.path());
    let (status, cold) = check();
    assert_eq!(status, 14, "{cold}");
    assert!(cold.contains("typed-cache: write app a "), "{cold}");
    assert!(!cold.contains("typed-cache: write app c "), "{cold}");

    let (status, warm) = check();
    assert_eq!(status, 14, "{warm}");
    assert!(warm.contains("typed-cache: hit app a "), "{warm}");
    assert!(warm.contains("typed-cache: miss app c "), "{warm}");

    pkg.write("src/b.kio", "mod b;\npub fn keep() -> . { () }\n");
    let (status, fixed) = check();
    assert_eq!(status, 0, "{fixed}");
    assert!(fixed.contains("typed-cache: write app c "), "{fixed}");
}

#[test]
fn unchanged_package_skips_on_second_check() {
    // First `kio check` writes the cache; a second check over
    // byte-identical source skips Phase 4 typechecking entirely.
    let pkg = TempPkg::new();
    pkg.write(
        "pkg.pkg.kio",
        &package_file("pkg", "bridge {\n  pkg;\n  pkg/**;\n}\n"),
    );
    pkg.write("src/pkg.kio", pkg_root_module());
    pkg.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\npub fn run() -> . { () }\n",
    );

    let (code1, log1) = kio_check(pkg.path());
    assert_eq!(code1, 0, "first check should succeed: {log1}");
    assert!(
        log1.contains("first-write"),
        "first check should write the cache: {log1}"
    );
    assert!(
        package_check_cache_path(pkg.path(), "pkg").exists(),
        "package-check cache should live under the build-block cache root"
    );
    assert!(
        !pkg.path().join("pkg.pkg.cache").exists(),
        "package-check cache must not be written next to the package source"
    );

    let (code2, log2) = kio_check(pkg.path());
    assert_eq!(code2, 0, "second check should succeed: {log2}");
    assert!(
        log2.contains("hit") && log2.contains("typecheck skipped"),
        "second check over unchanged source should skip: {log2}"
    );
}

#[test]
fn typed_modules_reuse_one_semantic_entry_across_package_names() {
    let root = TempPkg::new();
    let provider = "mod shared;\n\n\
        host type Host_value;\n\n\
        host fn host_value() -> Host_value;\n\n\
        pub type { Token: . { pub mk; pub get; }; };\n\n\
        fn secret() -> . { () }\n\n\
        pub fn run() -> Token { Token.mk(()) }\n";
    let consumer = "mod consumer;\n\n\
        import shared as s;\n\n\
        pub fn call() -> s.Token { s.run() }\n";
    root.write(
        "a/package_a.pkg.kio",
        &package_file_with_cache_and_target(
            "package_a",
            "../shared-cache/",
            "js",
            "out/a-js/",
            "bridge {\n  consumer;\n  shared;\n}\n",
        ),
    );
    root.write("a/src/shared.kio", provider);
    root.write("a/src/consumer.kio", consumer);
    root.write(
        "b/package_b.pkg.kio",
        &package_file_with_cache_and_target(
            "package_b",
            "../shared-cache/",
            "kio-prime",
            "out/b-prime/",
            "bridge {\n  unrelated;\n  shared;\n  consumer;\n}\n",
        ),
    );
    root.write("b/src/shared.kio", provider);
    root.write("b/src/consumer.kio", consumer);
    root.write(
        "b/src/unrelated.kio",
        "mod unrelated;\n\npub fn extra() -> . { () }\n",
    );

    let debug_typed_cache = [
        ("KIO_DEBUG_TYPED_CACHE", "1"),
        ("KIO_DEBUG_WRITE_TYPED_CACHE", "1"),
    ];
    let (code_a, log_a) =
        kio_check_with_extra_env(&root.path().join("a"), false, &debug_typed_cache);
    assert_eq!(code_a, 0, "first package should typecheck: {log_a}");
    assert!(
        log_a.contains("typed-cache: write package_a shared")
            && log_a.contains("typed-cache: write package_a consumer"),
        "first package should populate both shared semantic entries: {log_a}"
    );

    let (code_b, log_b) =
        kio_check_with_extra_env(&root.path().join("b"), false, &debug_typed_cache);
    assert_eq!(code_b, 0, "second package should typecheck: {log_b}");
    assert!(
        log_b.contains("typed-cache: hit package_b shared")
            && log_b.contains("typed-cache: hit package_b consumer")
            && log_b.contains("typed-cache: write package_b unrelated"),
        "the provider's nominal type and host capability plus the consumer using that exact identity should reuse entries despite different build configuration and a manifest with an added unrelated module: {log_b}"
    );

    let provider_with_addition = format!("{provider}\npub fn unrelated() -> . {{ () }}\n");
    root.write("b/src/shared.kio", &provider_with_addition);
    let (edited_code, edited_log) =
        kio_check_with_extra_env(&root.path().join("b"), false, &debug_typed_cache);
    assert_eq!(
        edited_code, 0,
        "adding an unrelated declaration must preserve the existing consumer's meaning: {edited_log}"
    );
    assert!(
        edited_log.contains("typed-cache: write package_b shared")
            && edited_log.contains("typed-cache: write package_b consumer"),
        "a changed public surface must invalidate both the provider and its consumer before accepting the open-world addition: {edited_log}"
    );

    root.write(
        "visibility/package_visibility.pkg.kio",
        &package_file_with_cache(
            "package_visibility",
            "../shared-cache/",
            "bridge {\n  shared;\n  consumer;\n}\n",
        ),
    );
    root.write("visibility/src/shared.kio", &provider_with_addition);
    root.write(
        "visibility/src/consumer.kio",
        "mod consumer;\n\n\
         import shared as s;\n\n\
         pub fn expose_secret() -> . { s.secret() }\n",
    );
    let (visibility_code, visibility_log) =
        kio_check_with_extra_env(&root.path().join("visibility"), false, &debug_typed_cache);
    assert_eq!(
        visibility_code, 14,
        "a cached provider must not make its private declarations visible: {visibility_log}"
    );
    assert!(
        visibility_log.contains("no `pub fn` named `secret`")
            && visibility_log.contains("typed-cache: hit package_visibility shared"),
        "the reused provider must retain the ordinary visibility boundary: {visibility_log}"
    );
    assert!(
        !visibility_log.contains("typed-cache: write package_visibility consumer"),
        "a consumer that violates visibility must not be published: {visibility_log}"
    );

    root.write(
        "invalid/package_invalid.pkg.kio",
        &package_file_with_cache(
            "package_invalid",
            "../shared-cache/",
            "bridge {\n  absent;\n}\n",
        ),
    );
    root.write("invalid/src/shared.kio", provider);
    root.write("invalid/src/consumer.kio", consumer);
    let (invalid_code, invalid_log) =
        kio_check_with_extra_env(&root.path().join("invalid"), false, &debug_typed_cache);
    assert_eq!(invalid_code, 20, "unexpected package error: {invalid_log}");
    assert!(
        invalid_log.contains("bridge glob `absent` matches no module"),
        "the current package manifest must still be validated: {invalid_log}"
    );
    assert!(
        !invalid_log.contains("typed-cache:"),
        "package-boundary validation must precede typed-cache lookup and writes: {invalid_log}"
    );
}

#[test]
fn typed_cache_debug_root_shares_only_explicitly_enabled_package_entries() {
    let root = TempPkg::new();
    let source = "mod shared;\n\npub fn run() -> . { () }\n";
    for (dir, name, cache) in [
        ("a", "package_a", Some("out/a-cache/")),
        ("b", "package_b", Some("out/b-cache/")),
        ("disabled", "package_disabled", None),
    ] {
        let package = match cache {
            Some(cache) => package_file_with_cache(name, cache, "bridge {\n  shared;\n}\n"),
            None => package_file_no_cache(name, "bridge {\n  shared;\n}\n"),
        };
        root.write(&format!("{dir}/{name}.pkg.kio"), &package);
        root.write(&format!("{dir}/src/shared.kio"), source);
    }

    let shared_root = root.path().join("run-shared-typed-cache");
    let shared_root = shared_root.to_str().expect("temporary path is UTF-8");
    let env = [
        ("KIO_DEBUG_TYPED_CACHE", "1"),
        ("KIO_DEBUG_WRITE_TYPED_CACHE", "1"),
        ("KIO_DEBUG_TYPED_CACHE_ROOT", shared_root),
    ];
    let (code_a, log_a) = kio_check_with_extra_env(&root.path().join("a"), false, &env);
    assert_eq!(code_a, 0, "first package should typecheck: {log_a}");
    assert!(
        log_a.contains("typed-cache: write package_a shared"),
        "first package should populate the run-shared root: {log_a}"
    );

    let (no_cache_code, no_cache_log) =
        kio_check_no_cache_with_extra_env(&root.path().join("b"), &env);
    assert_eq!(
        no_cache_code, 0,
        "the globally cache-disabled package should still typecheck: {no_cache_log}"
    );
    assert!(
        !no_cache_log.contains("typed-cache:"),
        "the debug root must not override the global --no-cache policy: {no_cache_log}"
    );

    let (code_b, log_b) = kio_check_with_extra_env(&root.path().join("b"), false, &env);
    assert_eq!(code_b, 0, "second package should typecheck: {log_b}");
    assert!(
        log_b.contains("typed-cache: hit package_b shared"),
        "the debug root should override distinct enabled package roots: {log_b}"
    );

    let (disabled_code, disabled_log) =
        kio_check_with_extra_env(&root.path().join("disabled"), false, &env);
    assert_eq!(
        disabled_code, 0,
        "the cache-disabled package should still typecheck: {disabled_log}"
    );
    assert!(
        !disabled_log.contains("typed-cache:"),
        "the debug root must not enable a package whose build block disables caching: {disabled_log}"
    );
}

#[test]
fn typed_cache_debug_root_ignores_relative_paths() {
    let root = TempPkg::new();
    root.write(
        "pkg.pkg.kio",
        &package_file("pkg", "bridge {\n  shared;\n}\n"),
    );
    root.write(
        "src/shared.kio",
        "mod shared;\n\npub fn run() -> . { () }\n",
    );

    let relative_root = "relative-typed-cache-root";
    let relative_path = root.path().join(relative_root);
    let env = [
        ("KIO_DEBUG_TYPED_CACHE", "1"),
        ("KIO_DEBUG_WRITE_TYPED_CACHE", "1"),
        ("KIO_DEBUG_TYPED_CACHE_ROOT", relative_root),
    ];
    let (code, log) = kio_check_with_extra_env(root.path(), false, &env);

    assert_eq!(code, 0, "pkg should typecheck: {log}");
    assert!(
        log.contains("typed-cache: write pkg shared"),
        "ignoring the invalid override must retain the configured package cache: {log}"
    );
    assert!(
        !relative_path.exists(),
        "a relative debug root must not create a cache under the command cwd"
    );
}

#[test]
fn imported_operator_callable_edit_invalidates_an_importing_consumer() {
    let root = TempPkg::new();
    root.write(
        "pkg.pkg.kio",
        &package_file("pkg", "bridge {\n  consumer;\n  owner;\n  provider;\n}\n"),
    );
    root.write(
        "src/provider.kio",
        "mod provider;\n\npub fn step(left: ., right: .) -> . { left }\n",
    );
    root.write(
        "src/owner.kio",
        "mod owner;\n\nimport provider as provider;\n\npub op _ + _ { impl provider.step; };\n",
    );
    root.write(
        "src/consumer.kio",
        "mod consumer;\n\nimport owner { op _ + _ }\n\npub fn run() -> . { () + () }\n",
    );
    let env = [
        ("KIO_DEBUG_TYPED_CACHE", "1"),
        ("KIO_DEBUG_WRITE_TYPED_CACHE", "1"),
    ];

    let (cold_code, cold_log) = kio_check_with_extra_env(root.path(), false, &env);
    assert_eq!(cold_code, 0, "cold package should typecheck: {cold_log}");
    assert!(
        cold_log.contains("typed-cache: write pkg consumer"),
        "cold check should publish the operator consumer: {cold_log}"
    );

    root.write(
        "src/provider.kio",
        "mod provider;\n\npub fn step(left: ., right: .) -> . & . { (left, right) }\n",
    );
    let (edited_code, edited_log) = kio_check_with_extra_env(root.path(), false, &env);
    assert_eq!(
        edited_code, 14,
        "the changed callable result must make the consumer fail freshly: {edited_log}"
    );
    assert!(
        edited_log.contains("typed-cache: miss pkg owner")
            && edited_log.contains("typed-cache: miss pkg consumer")
            && !edited_log.contains("typed-cache: hit pkg owner")
            && !edited_log.contains("typed-cache: hit pkg consumer"),
        "an imported callable provider edit must move the owner and importing consumer keys: {edited_log}"
    );
}

#[test]
fn qualified_import_reuses_only_unchanged_normalized_signatures() {
    for binary in [
        test_binary!("kio"),
        #[cfg(feature = "prime")]
        test_binary!("kio-prime"),
    ] {
        for (definition, value, occupied) in [
            (
                "pub fn poly[A](_x: A) -> [A] A -> A { .[B](z: B) { z } }",
                "p.poly[.](())",
                "A_n2",
            ),
            (
                "pub fn poly[A](_x: A)[A](y: A) -> A { let _f = .[B](z: B) { z }; y }",
                "p.poly[.](())",
                "A_n2",
            ),
            (
                "pub fn poly[Comptime_bool](y: Comptime_bool) -> Comptime_bool { let _f = .[B](z: B) { z }; y }",
                "p.poly",
                "Comptime_bool_n2",
            ),
            (
                "pub fn poly[A](_x: A) -> [Comptime_str] Comptime_str -> Comptime_str { .[B](z: B) { z } }",
                "p.poly[.](())",
                "Comptime_str_n2",
            ),
        ] {
            let pkg = TempPkg::new();
            pkg.write(
                "sample.pkg.kio",
                &package_file_with_cache_and_target(
                    "sample",
                    "cache",
                    "kio-prime",
                    "out/prime",
                    "bridge { client; }",
                ),
            );
            pkg.write(
                "src/client.kio",
                &format!(
                    "mod client;\nimport provider as p;\n\
                     fn discard(_x: [A] A -> A) {{ () }}\n\
                     pub fn start() {{ .(f) {{ discard(f) }}({value}) }}\n"
                ),
            );
            let provider = |poly: &str, other: &str| {
                pkg.write(
                    "src/provider.kio",
                    &format!("mod provider;\npub fn other() {{ {other} }}\n{poly}\n"),
                );
            };
            let build = |options: &[&str]| {
                let result = Command::new(&binary)
                    .arg("build")
                    .args(options)
                    .env("KIO_DEBUG_TYPED_CACHE", "1")
                    .current_dir(pkg.path())
                    .output()
                    .expect("build polymorphic provider");
                let log = String::from_utf8_lossy(&result.stderr).into_owned();
                assert!(
                    result.status.success(),
                    "{log}{}",
                    String::from_utf8_lossy(&result.stdout)
                );
                log
            };
            let client =
                || fs::read_to_string(pkg.path().join("out/prime/src/client.kio")).unwrap();
            provider(definition, "()");
            build(&[]);
            let before = client();
            provider(definition, "let result = (); result");
            assert!(build(&[]).contains("typed-cache: hit sample client "));
            assert_eq!(before, client());

            let changed = definition.replace("[B](z: B)", &format!("[{occupied}](z: {occupied})"));
            provider(&changed, "let result = (); result");
            let log = build(&[]);
            let warm = client();
            build(&["--check"]);
            build(&["--no-cache"]);
            assert_ne!(before, client(), "the edit must change the copied binder");
            assert_eq!(warm, client(), "{log}");
        }
    }
}

#[test]
fn recursive_client_signatures_follow_occupied_names_outside_the_group() {
    let prefix = "mod client/provider;\n\
                  host fn loop[S][R](step: S -> (S | R), state: S) -> R;\n\
                  fn identity[A](x: A) -> A { x }\n";
    let start = prefix.len();
    let state = format!("Rec_state{start}_mhagpgmhj");
    let continuation = "rec(loop) {\n\
                          pub(client) fn poly[A](x: A) -> A { identity[A](recur(cont) child(x)) };\n\
                          fn child[A](y: A) -> A { y }\n\
                        }";
    let repeated =
        format!("rec(loop) {{ pub fn poly[{state}](_x: [{state}] {state} -> {state}) {{ () }} }}");
    for (group, expected, occupied) in [
        (continuation, "[T] T -> T", format!("R{start}_i0_peb")),
        (
            repeated.as_str(),
            "[T] ([X] X -> X) -> .",
            format!("{state}_n2"),
        ),
    ] {
        let pkg = TempPkg::new();
        pkg.write(
            "sample.pkg.kio",
            &package_file_with_cache_and_target(
                "sample",
                "cache",
                "kio-prime",
                "out/prime",
                "bridge { client; client/provider; }",
            ),
        );
        pkg.write(
            "src/client.kio",
            &format!(
                "mod client;\nimport client/provider as p;\n\
                 fn discard(_x: {expected}) {{ () }}\n\
                 pub fn start() {{ .(f) {{ discard(f) }}(p.poly) }}\n"
            ),
        );
        let provider = |name: &str| {
            pkg.write(
                "src/client/provider.kio",
                &format!(
                    "{prefix}{group}\nfn other() {{ let _f = .[{name}](v: {name}) {{ v }}; () }}\n"
                ),
            );
        };
        let build = |options: &[&str]| {
            let output = Command::new(test_binary!("kio"))
                .arg("build")
                .args(options)
                .current_dir(pkg.path())
                .output()
                .expect("build recursive provider");
            assert!(output.status.success(), "{output:?}");
        };
        let client = || fs::read_to_string(pkg.path().join("out/prime/src/client.kio")).unwrap();
        provider("B");
        build(&[]);
        let before = client();
        provider(&occupied);
        build(&[]);
        let warm = client();
        build(&["--check"]);
        build(&["--no-cache"]);
        assert_eq!(warm, client());
        if group == continuation {
            assert_eq!(before, warm);
            assert!(warm.contains("f: [A] A -> A"));
        } else {
            assert_ne!(before, warm, "the edit must affect the nested binder");
        }
    }
}

#[test]
fn removing_the_last_caller_updates_warnings_in_a_cached_module() {
    let pkg = TempPkg::new();
    pkg.write(
        "demo.pkg.kio",
        &package_file("demo", "bridge { app; app/detail; }\n"),
    );
    pkg.write(
        "src/app/detail.kio",
        "mod app/detail;\npub(app) fn helper() -> . { () }\n/// See [`helper`].\npub fn guide() -> . { () }\n",
    );
    pkg.write(
        "src/app.kio",
        "mod app;\nimport app/detail as detail;\npub fn run() -> . { detail.helper() }\n",
    );
    let (status, before) = kio_check(pkg.path());
    assert_eq!(status, 0, "{before}");
    assert!(!before.contains("warning["), "{before}");

    pkg.write("src/app.kio", "mod app;\npub fn run() -> . { () }\n");
    let (status, after) =
        kio_check_with_extra_env(pkg.path(), true, &[("KIO_DEBUG_TYPED_CACHE", "1")]);
    assert_eq!(status, 0, "{after}");
    assert!(
        after.contains("typed-cache: hit demo app/detail "),
        "{after}"
    );
    assert!(after.contains("forced_modules=1 "), "{after}");
    assert!(
        after.contains("warning[unused-scoped-declaration]: scoped-public function `helper` is unused by package code"),
        "{after}"
    );
    assert!(
        after
            .replace('\\', "/")
            .contains("note: documentation links here at src/app/detail.kio:3:11"),
        "{after}"
    );
}

#[test]
fn root_cache_hit_skips_post_parse_frontend_work() {
    let pkg = TempPkg::new();
    pkg.write(
        "pkg.pkg.kio",
        &package_file("pkg", "bridge {\n  pkg;\n  pkg/**;\n}\n"),
    );
    pkg.write("src/pkg.kio", pkg_root_module());
    pkg.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\npub fn run() -> . { () }\n",
    );

    let (code1, log1) = kio_check(pkg.path());
    assert_eq!(code1, 0, "first check should succeed: {log1}");

    let (code2, log2) = kio_check_with_frontend_timing(pkg.path(), true);
    assert_eq!(code2, 0, "second check should succeed: {log2}");
    let timing = log2
        .lines()
        .find(|line| line.starts_with("frontend-timing: pkg "))
        .unwrap_or_else(|| panic!("expected frontend timing line: {log2}"));
    assert!(
        timing.contains("forced_modules=0")
            && timing.contains("lower_resolve_ms=0.000")
            && timing.contains("typecheck_ms=0.000")
            && timing.contains("pipeline_typecheck_ms=0.000")
            && timing.contains("prime_validation_ms=0.000")
            && timing.contains("package_check_skipped=1")
            && timing.contains("import_body_type_ms=0.000"),
        "root cache hit should skip post-parse frontend work: {timing}"
    );
}

#[test]
fn frontend_scheduler_reports_independent_modules_ready_together() {
    let pkg = TempPkg::new();
    pkg.write(
        "pkg.pkg.kio",
        &package_file_no_cache("pkg", "bridge {\n  pkg;\n  pkg/**;\n}\n"),
    );
    pkg.write("src/pkg.kio", pkg_root_module());
    pkg.write("src/pkg/a.kio", "mod pkg/a;\n\npub fn a() -> . { () }\n");
    pkg.write("src/pkg/b.kio", "mod pkg/b;\n\npub fn b() -> . { () }\n");

    let (code, log) = kio_check_with_frontend_timing(pkg.path(), true);
    assert_eq!(code, 0, "check should succeed: {log}");
    let timing = log
        .lines()
        .find(|line| line.starts_with("frontend-timing: pkg "))
        .unwrap_or_else(|| panic!("expected frontend timing line: {log}"));
    assert!(
        timing.contains("forced_modules=3")
            && timing.contains("summary_levels=1")
            && timing.contains("summary_max_width=3"),
        "independent modules should be ready in the same scheduler level: {timing}"
    );
}

#[test]
fn frontend_scheduler_keeps_independent_user_macro_consumers_parallel() {
    let pkg = TempPkg::new();
    pkg.write(
        "pkg.pkg.kio",
        &package_file_no_cache("pkg", "bridge {\n  pkg;\n  pkg/**;\n  elaborators;\n}\n"),
    );
    pkg.write("src/pkg.kio", pkg_root_string_env_module());
    pkg.write("src/elaborators.kio", identity_user_macro_module());
    pkg.write(
        "src/pkg/a.kio",
        "mod pkg/a;\n\n\
         import pkg { type String }\n\n\
         import elaborators { macro id_user }\n\n\
         pub fn a(s: String) -> String { id_user(s)[String] }\n",
    );
    pkg.write(
        "src/pkg/b.kio",
        "mod pkg/b;\n\n\
         import pkg { type String }\n\n\
         import elaborators { macro id_user }\n\n\
         pub fn b(s: String) -> String { id_user(s)[String] }\n",
    );

    let (code, log) = kio_check_with_frontend_timing(pkg.path(), true);
    assert_eq!(code, 0, "check should succeed: {log}");
    let timing = log
        .lines()
        .find(|line| line.starts_with("frontend-timing: pkg "))
        .unwrap_or_else(|| panic!("expected frontend timing line: {log}"));
    assert!(
        timing.contains("forced_modules=4")
            && timing.contains("summary_levels=2")
            && timing.contains("summary_max_width=2")
            && timing.contains("user_macro_template_eval_ms=")
            && timing.contains("user_macro_template_replay_ms=")
            && timing.contains("user_macro_template_batch_obligations=")
            && timing.contains("user_macro_template_batch_unique=")
            && timing.contains("user_macro_template_batch_duplicates="),
        "independent user-macro consumers should fan out after the macro module: {timing}"
    );
}

#[test]
fn user_macro_batch_timing_reports_unique_template_keys() {
    let pkg = TempPkg::new();
    pkg.write(
        "pkg.pkg.kio",
        &package_file_no_cache("pkg", "bridge {\n  pkg;\n  pkg/**;\n  elaborators;\n}\n"),
    );
    pkg.write("src/pkg.kio", pkg_root_string_env_module());
    pkg.write("src/elaborators.kio", identity_user_macro_module());
    pkg.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\n\
         import pkg { type String }\n\n\
         import elaborators { macro id_user }\n\n\
         pub fn run(s: String) -> String {\n\
           let first = id_user(s)[String];\n\
           id_user(first)[String]\n\
         }\n",
    );

    let (code, log) = kio_check_with_frontend_timing(pkg.path(), true);
    assert_eq!(code, 0, "check should succeed: {log}");
    let timing = log
        .lines()
        .find(|line| line.starts_with("frontend-timing: pkg "))
        .unwrap_or_else(|| panic!("expected frontend timing line: {log}"));
    assert!(
        timing.contains("user_macro_template_batch_obligations=2")
            && timing.contains("user_macro_template_batch_unique=1")
            && timing.contains("user_macro_template_batch_duplicates=1"),
        "duplicate deferred user-macro shapes should be collapsed before compute: {timing}"
    );
}

#[test]
fn typed_cache_misses_when_transitive_same_package_surface_moves() {
    let pkg = TempPkg::new();
    pkg.write(
        "pkg.pkg.kio",
        &package_file("pkg", "bridge {\n  pkg;\n  pkg/**;\n}\n"),
    );
    pkg.write("src/pkg.kio", pkg_root_module());
    pkg.write("src/pkg/c.kio", "mod pkg/c;\n\npub type Shared = .;\n");
    pkg.write(
        "src/pkg/b.kio",
        "mod pkg/b;\n\nimport pkg/c { type Shared }\n\npub fn id_shared(x: Shared) -> Shared { x }\n",
    );
    pkg.write(
        "src/pkg/a.kio",
        "mod pkg/a;\n\n\
         import pkg/c { type Shared }\n\n\
         import pkg/b { fn id_shared }\n\n\
         pub fn use_shared(x: Shared) -> . { id_shared(x) }\n",
    );

    let (code1, log1) = kio_check(pkg.path());
    assert_eq!(code1, 0, "first check should succeed: {log1}");
    let (code2, log2) = kio_check(pkg.path());
    assert_eq!(code2, 0, "second check should warm-hit: {log2}");
    assert!(
        log2.contains("package-check-cache hit: pkg"),
        "second check should establish the warm cache path: {log2}"
    );

    pkg.write(
        "src/pkg/c.kio",
        "mod pkg/c;\n\n\
         pub type { Box: . { pub mk; pub get; }; };\n\n\
         pub type Shared = Box;\n",
    );
    let (code3, log3) = kio_check(pkg.path());
    assert_eq!(
        code3, 14,
        "changing C.Shared must force A to re-typecheck, not accept A's stale typed cache: {log3}"
    );
}

#[test]
fn timed_checks_preserve_diagnostics_and_measure_nested_calls_at_source_columns() {
    let pkg = TempPkg::new();
    pkg.write(
        "pkg.pkg.kio",
        &package_file("pkg", "bridge { pkg; pkg/**; elaborators; }\n"),
    );
    pkg.write("src/pkg.kio", pkg_root_string_env_module());
    pkg.write("src/elaborators.kio", identity_user_macro_module());
    let run = |flags: &[&str]| {
        Command::new(test_binary!("kio"))
            .current_dir(pkg.path())
            .env_remove("KIO_DEBUG_CORPUS_WARNING_REPORT")
            .args(["check", "--no-cache", "--deny-warnings"])
            .args(flags)
            .output()
            .unwrap()
    };
    for (expr, status) in [
        (
            "let z = \"café\"[String]; id_user(id_user(z)[String])[String]",
            90,
        ),
        ("id_user(s)[.]", 14),
    ] {
        let line = format!("pub fn run(s: String) -> String {{ {expr} }}");
        pkg.write("src/pkg/main.kio",&format!(
            "mod pkg/main;\nimport pkg {{ type String }}\nimport elaborators {{ macro id_user }}\n{line}\n"));
        let reference = run(&[]);
        assert_eq!(reference.status.code(), Some(status), "{reference:?}");
        for view in ["--timings", "--timings=modules", "--timings=macros"] {
            let timed = run(&[view]);
            assert_eq!(timed.status, reference.status);
            assert_eq!(timed.stdout, reference.stdout);
            let log = String::from_utf8(timed.stderr).unwrap();
            let (diagnostics, details) = log.split_once("\nCheck timings").unwrap();
            assert_eq!(diagnostics.as_bytes(), reference.stderr);
            if status == 90 && view == "--timings=macros" {
                assert!(
                    details.contains("id_user  (2 calls, 1 evaluation)"),
                    "{details}"
                );
                for (i, _) in line.match_indices("id_user") {
                    let column = line[..i].chars().count() + 1;
                    assert!(
                        details.contains(&format!("pkg/main.kio:4:{column} ")),
                        "{details}"
                    );
                }
            }
        }
    }
    for flags in [
        &["--timings=invalid"][..],
        &["--timings", "--timings=modules"],
    ] {
        let bad = run(flags);
        assert_eq!(bad.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&bad.stderr).contains("--timings"));
    }
}

#[test]
fn timings_track_reused_imports_and_failed_phases() {
    let pkg = TempPkg::new();
    pkg.write("pkg.pkg.kio", &package_file("pkg", "bridge { a; b; }\n"));
    pkg.write("src/a.kio", "mod a;\npub fn identity(x: .) -> . { x }\n");
    let run = |body: &str, success| {
        pkg.write("src/b.kio", body);
        let out = Command::new(test_binary!("kio"))
            .current_dir(pkg.path())
            .env_remove("KIO_DEBUG_TYPED_CACHE_ROOT")
            .env_remove("KIO_DEBUG_WRITE_TYPED_CACHE")
            .env_remove("KIO_DEBUG_CORPUS_WARNING_REPORT")
            .args(["check", "--timings=modules"])
            .output()
            .unwrap();
        let text = String::from_utf8(out.stderr).unwrap();
        assert_eq!(out.status.success(), success, "{text}");
        text
    };
    let body = "mod b;\nimport a { fn identity; }\npub fn call() { identity(()) }\n";
    let cold = run(body, true);
    assert!(cold.contains("until a finished"), "{cold}");
    let edited = run(&format!("{body}pub fn more() {{ () }}\n"), true);
    assert!(
        edited.replace('\\', "/").contains("typed cache  src/a.kio")
            && edited.contains("until a finished"),
        "{edited}"
    );
    let missing = run("mod b;\nimport missing { fn identity; }\n", false);
    assert!(
        missing.contains("error[import-error]")
            && missing.contains("Lowering, resolution and cache lookup"),
        "{missing}"
    );
    let invalid = run("mod b;\nfn bad() { ((), ()) }\n", false);
    assert!(
        invalid.contains("error[type-error]") && invalid.contains("Module checks and cache writes"),
        "{invalid}"
    );
}

#[test]
fn timings_count_calls_before_batch_reuse_and_never_replay_them_on_a_hit() {
    let pkg = TempPkg::new();
    pkg.write(
        "pkg.pkg.kio",
        &package_file("pkg", "bridge {\n  pkg;\n  pkg/**;\n  elaborators;\n}\n"),
    );
    pkg.write("src/pkg.kio", pkg_root_string_env_module());
    pkg.write("src/elaborators.kio", identity_user_macro_module());
    pkg.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\
         import pkg { type String }\n\
         import elaborators { macro id_user }\n\
         pub fn run(s: String) -> String {\n\
           let first = id_user(s)[String];\n\
           id_user(first)[String]\n\
         }\n",
    );
    let run = |flag| {
        let output = Command::new(test_binary!("kio"))
            .current_dir(pkg.path())
            .env_remove("KIO_DEBUG_TYPED_CACHE_ROOT")
            .env_remove("KIO_DEBUG_WRITE_TYPED_CACHE")
            .env_remove("KIO_DEBUG_CORPUS_WARNING_REPORT")
            .args(["check", flag])
            .output()
            .unwrap();
        let log = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{log}");
        assert!(!log.contains('\x1b') && !log.contains('\r'));
        log
    };
    let cold = run("--timings=macros");
    assert!(cold.contains("id_user  (2 calls, 1 evaluation)"), "{cold}");
    assert!(
        cold.contains("pkg/main.kio:5:") && cold.contains("pkg/main.kio:6:"),
        "{cold}"
    );
    assert!(cold.contains("Slowest evaluation"), "{cold}");
    let warm = run("--timings");
    assert!(warm.contains("0 checked, 3 reused"), "{warm}");
    assert!(warm.contains("--no-cache"), "{warm}");
    assert!(!cold.contains("--no-cache"), "{cold}");
    assert!(!warm.contains("id_user"), "{warm}");
    assert!(
        warm.contains("--timings=macros") && warm.contains("--timings=modules"),
        "{warm}"
    );
    let inventory = run("--timings=modules");
    for module in ["src/pkg.kio", "src/pkg/main.kio", "src/elaborators.kio"] {
        assert!(
            inventory.contains(&format!("package cache  {module}")),
            "{inventory}"
        );
    }
}

#[test]
fn user_macro_template_batch_dedupes_repeated_shape_before_memo_lookup() {
    let pkg = TempPkg::new();
    pkg.write(
        "pkg.pkg.kio",
        &package_file_no_cache("pkg", "bridge {\n  pkg;\n  pkg/**;\n  elaborators;\n}\n"),
    );
    pkg.write("src/pkg.kio", pkg_root_string_env_module());
    pkg.write("src/elaborators.kio", identity_user_macro_module());
    pkg.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\n\
         import pkg { type String }\n\n\
         import elaborators { macro id_user }\n\n\
         pub fn run(s: String) -> String {\n\
           let first = id_user(s)[String];\n\
           id_user(first)[String]\n\
         }\n",
    );

    let (code, log) = kio_check_with_extra_env(pkg.path(), false, &[("KIO_DEBUG_MEMO", "1")]);
    assert_eq!(code, 0, "check should succeed: {log}");
    let user_macro_line = log
        .lines()
        .find(|line| {
            line.starts_with("memo user-macro: ")
                && line.contains("hits=0")
                && line.contains("misses=1")
                && line.contains("first-writes=1")
        })
        .unwrap_or_else(|| panic!("expected user-macro memo stats: {log}"));
    assert!(
        user_macro_line.contains("hits=0")
            && user_macro_line.contains("misses=1")
            && user_macro_line.contains("first-writes=1"),
        "duplicate user-macro shapes in one deferred batch should not enter memo lookup twice: {user_macro_line}"
    );
}

#[test]
fn user_macro_template_memo_replays_across_forced_modules() {
    let pkg = TempPkg::new();
    pkg.write(
        "pkg.pkg.kio",
        &package_file_no_cache_with_prime_target(
            "pkg",
            "bridge {\n  pkg;\n  pkg/**;\n  elaborators;\n}\n",
        ),
    );
    pkg.write("src/pkg.kio", pkg_root_string_env_module());
    pkg.write("src/elaborators.kio", second_value_user_macro_module());
    pkg.write(
        "src/pkg/a.kio",
        "mod pkg/a;\n\n\
         import pkg { type String }\n\n\
         import elaborators { macro second_value }\n\n\
         pub fn a(left: String, from_a: String) -> String { second_value(left)(from_a)[String] }\n",
    );
    pkg.write(
        "src/pkg/b.kio",
        "mod pkg/b;\n\n\
         import pkg { type String }\n\n\
         import elaborators { macro second_value }\n\n\
         import pkg/a { fn a }\n\n\
         pub fn b(left: String, from_b: String) -> String { second_value(a(left, left))(from_b)[String] }\n",
    );

    let (code, log) = kio_build_prime_with_extra_env(
        pkg.path(),
        &[("KIO_DEBUG_MEMO", "1"), ("KIO_DEBUG_MEMO_VERIFY", "1")],
    );
    assert_eq!(code, 0, "Kio' build should succeed: {log}");
    let user_macro_line = log
        .lines()
        .find(|line| {
            line.starts_with("memo user-macro: ")
                && line.contains("hits=1")
                && line.contains("misses=1")
                && line.contains("first-writes=1")
        })
        .unwrap_or_else(|| panic!("expected cross-module user-macro memo stats: {log}"));
    assert!(
        user_macro_line.contains("hits=1")
            && user_macro_line.contains("misses=1")
            && user_macro_line.contains("first-writes=1"),
        "same macro shape should replay from the in-process package memo in a dependent forced module: {user_macro_line}"
    );
    let emitted_b = fs::read_to_string(pkg.path().join("out/kio-prime/src/pkg/b.kio"))
        .expect("read emitted pkg/b Kio'");
    assert!(
        emitted_b.contains("pub fn b(left: String, from_b: String) -> String { from_b }"),
        "memo replay should substitute the second value from the current module: {emitted_b}"
    );
}

#[cfg(feature = "prime")]
#[test]
fn user_macro_template_memo_preserves_free_binders_in_both_forced_orders() {
    for (first, second, binders, target) in [
        ("a", "b", "[A][B]", "B"),
        ("b", "a", "[B][A]", "B"),
        ("a", "b", "[A][B]", "A"),
    ] {
        let pkg = TempPkg::new();
        pkg.write(
            "pkg.pkg.kio",
            &package_file_no_cache_with_prime_target(
                "pkg",
                "bridge {\n  pkg;\n  pkg/**;\n  elaborators;\n}\n",
            ),
        );
        pkg.write("src/pkg.kio", pkg_root_module());
        pkg.write("src/elaborators.kio", second_value_user_macro_module());
        pkg.write(
            &format!("src/pkg/{first}.kio"),
            &format!(
                "mod pkg/{first};\n\
                 import elaborators {{ macro second_value }}\n\
                 pub fn {first}{binders}(left: A, from_{first}: B) -> B {{
                     second_value(left)(from_{first})[B]
                 }}\n"
            ),
        );
        pkg.write(
            &format!("src/pkg/{second}.kio"),
            &format!(
                "mod pkg/{second};\n\
                 import elaborators {{ macro second_value }}\n\
                 import pkg/{first} {{ fn {first} }}\n\
                 pub fn {second}{binders}(left: A, from_{second}: B) -> {target} {{
                     second_value({first}[A][A](left, left))(from_{second})[{target}]
                 }}\n"
            ),
        );

        let (code, log) = kio_build_prime_with_extra_env(
            pkg.path(),
            &[("KIO_DEBUG_MEMO", "1"), ("KIO_DEBUG_MEMO_VERIFY", "1")],
        );
        if target == "A" {
            assert_eq!(code, 15, "returning B must not satisfy target A: {log}");
            assert!(
                log.contains(
                    "user macro returned a checked term of type `B` but the declared result type was `A`"
                ),
                "the negative control must reach checked-result validation: {log}"
            );
            continue;
        }

        assert_eq!(code, 0, "{first} before {second}: {log}");
        let stats = log
            .lines()
            .filter_map(|line| line.strip_prefix("memo user-macro: "))
            .filter(|counts| *counts != "hits=0 misses=0 first-writes=0")
            .collect::<Vec<_>>();
        assert_eq!(
            stats,
            ["hits=0 misses=2 first-writes=1"],
            "distinct caller binders must be evaluated separately within one semantic key: {log}"
        );
        for owner in [first, second] {
            let emitted = fs::read_to_string(
                pkg.path()
                    .join(format!("out/kio-prime/src/pkg/{owner}.kio")),
            )
            .expect("read emitted polymorphic caller");
            assert!(
                emitted.contains(&format!(
                    "pub fn {owner}{binders}(left: A, from_{owner}: B) -> B {{ from_{owner} }}"
                )),
                "each caller must retain its own B value: {emitted}"
            );
        }
        let checked = Command::new(test_binary!("kio-prime"))
            .args(["check", "--no-cache"])
            .current_dir(pkg.path().join("out/kio-prime"))
            .output()
            .expect("fresh-check emitted free-binder callers");
        assert!(
            checked.status.success(),
            "fresh Prime checking must reconstruct both caller scopes: {}",
            String::from_utf8_lossy(&checked.stderr)
        );
        assert!(checked.stdout.is_empty());
    }
}

#[test]
fn user_macro_template_batch_reuses_the_same_caller_binders() {
    let pkg = TempPkg::new();
    pkg.write(
        "pkg.pkg.kio",
        &package_file_no_cache_with_prime_target(
            "pkg",
            "bridge {\n  pkg;\n  pkg/**;\n  elaborators;\n}\n",
        ),
    );
    pkg.write("src/pkg.kio", pkg_root_module());
    pkg.write("src/elaborators.kio", second_value_user_macro_module());
    pkg.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\
         import elaborators { macro second_value }\n\
         pub fn run[A][B](left: A, first: B, second: B) -> B {\n\
           let selected = second_value(left)(first)[B];\n\
           second_value(left)(second)[B]\n\
         }\n",
    );

    let (code, log) = kio_build_prime_with_extra_env(
        pkg.path(),
        &[
            ("KIO_DEBUG_MEMO", "1"),
            ("KIO_DEBUG_MEMO_VERIFY", "1"),
            ("KIO_DEBUG_TIMING", "frontend"),
        ],
    );
    assert_eq!(code, 0, "same-caller Kio' build should succeed: {log}");
    let timing = log
        .lines()
        .find(|line| line.starts_with("frontend-timing: pkg "))
        .unwrap_or_else(|| panic!("expected frontend timing line: {log}"));
    assert!(
        timing.contains("user_macro_template_batch_obligations=2")
            && timing.contains("user_macro_template_batch_unique=1")
            && timing.contains("user_macro_template_batch_duplicates=1"),
        "same caller references must still dedupe before template evaluation: {timing}"
    );
    let stats = log
        .lines()
        .filter_map(|line| line.strip_prefix("memo user-macro: "))
        .filter(|counts| *counts != "hits=0 misses=0 first-writes=0")
        .collect::<Vec<_>>();
    assert_eq!(stats, ["hits=0 misses=1 first-writes=1"], "{log}");
    let emitted = fs::read_to_string(pkg.path().join("out/kio-prime/src/pkg/main.kio"))
        .expect("read emitted same-caller required-target calls");
    assert!(
        emitted.contains(
            "pub fn run[A][B](left: A, first: B, second: B) -> B { let selected = first; second }"
        ),
        "deduplication must substitute each current value under the same A/B scope: {emitted}"
    );
}

#[test]
fn user_macro_natural_result_memo_reuses_the_same_caller_binder() {
    let pkg = TempPkg::new();
    pkg.write(
        "pkg.pkg.kio",
        &package_file_no_cache_with_prime_target(
            "pkg",
            "bridge {\n  pkg;\n  pkg/**;\n  elaborators;\n}\n",
        ),
    );
    pkg.write("src/pkg.kio", pkg_root_module());
    pkg.write("src/elaborators.kio", natural_identity_user_macro_module());
    pkg.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\
         import elaborators { macro id_default }\n\
         pub fn run[A](first: A, second: A) -> A {\n\
           let first_result = id_default(first)[_];\n\
           let second_result = id_default(second)[_];\n\
           second_result\n\
         }\n",
    );

    let (code, log) = kio_build_prime_with_extra_env(
        pkg.path(),
        &[("KIO_DEBUG_MEMO", "1"), ("KIO_DEBUG_MEMO_VERIFY", "1")],
    );
    assert_eq!(code, 0, "same-caller natural result should succeed: {log}");
    let stats = log
        .lines()
        .filter_map(|line| line.strip_prefix("memo user-macro: "))
        .filter(|counts| *counts != "hits=0 misses=0 first-writes=0")
        .collect::<Vec<_>>();
    assert_eq!(stats, ["hits=1 misses=1 first-writes=1"], "{log}");
    let emitted = fs::read_to_string(pkg.path().join("out/kio-prime/src/pkg/main.kio"))
        .expect("read emitted same-caller natural-result calls");
    assert!(
        emitted.contains(
            "pub fn run[A](first: A, second: A) -> A {\n  let first_result = first;\n  let second_result = second;\n  second_result;\n}"
        ),
        "memo replay must substitute the second call's value under the same A scope: {emitted}"
    );
}

#[test]
fn user_macro_natural_result_memo_hits_repeated_shape() {
    let pkg = TempPkg::new();
    pkg.write(
        "pkg.pkg.kio",
        &package_file_no_cache("pkg", "bridge {\n  pkg;\n  pkg/**;\n  elaborators;\n}\n"),
    );
    pkg.write("src/pkg.kio", pkg_root_string_env_module());
    pkg.write("src/elaborators.kio", natural_identity_user_macro_module());
    pkg.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\n\
         import pkg { type String }\n\n\
         import elaborators { macro id_default }\n\n\
         pub fn run(s: String) -> String {\n\
           let first = id_default(s)[_];\n\
           let second = id_default(first)[_];\n\
           second\n\
         }\n",
    );

    let (code, log) = kio_check_with_extra_env(pkg.path(), false, &[("KIO_DEBUG_MEMO", "1")]);
    assert_eq!(code, 0, "check should succeed: {log}");
    let memo_line = log
        .lines()
        .find(|line| {
            line.starts_with("memo user-macro: ")
                && line.contains("hits=1")
                && line.contains("misses=1")
                && line.contains("first-writes=1")
        })
        .unwrap_or_else(|| panic!("expected user-macro memo stats: {log}"));
    assert!(
        memo_line.contains("hits=1")
            && memo_line.contains("misses=1")
            && memo_line.contains("first-writes=1"),
        "repeated natural-result user-macro shape should reuse one result: {memo_line}"
    );
}

#[test]
fn user_macro_rechecks_do_not_write_persistent_template_cache() {
    let pkg = TempPkg::new();
    pkg.write(
        "pkg.pkg.kio",
        &package_file("pkg", "bridge {\n  pkg;\n  pkg/**;\n  elaborators;\n}\n"),
    );
    pkg.write("src/pkg.kio", pkg_root_string_env_module());
    pkg.write("src/elaborators.kio", natural_identity_user_macro_module());
    pkg.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\n\
         import pkg { type String }\n\n\
         import elaborators { macro id_default }\n\n\
         pub fn run(s: String) -> String { id_default(s)[_] }\n",
    );

    let (code1, log1) = kio_check(pkg.path());
    assert_eq!(code1, 0, "first check should succeed: {log1}");
    pkg.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\n\
         import pkg { type String }\n\n\
         import elaborators { macro id_default }\n\n\
         pub fn run(s: String) -> String { id_default(s)[_] }\n\n\
         pub fn force_recheck() -> . { () }\n",
    );
    let (code2, log2) = kio_check(pkg.path());
    assert_eq!(code2, 0, "forced recheck should succeed: {log2}");

    let cache_dir = pkg.path().join("out/.kio-cache/user-macro");
    let template = cache_dir.join("template.bin");
    assert!(
        !cache_dir.exists() && !template.exists(),
        "user-macro templates must remain in-process only; found {} or {}",
        cache_dir.display(),
        template.display(),
    );
}

#[test]
fn typed_cache_rechecks_inferred_types_when_an_import_alias_moves() {
    let pkg = TempPkg::new();
    pkg.write(
        "pkg.pkg.kio",
        &package_file("pkg", "bridge { alpha; beta; relay; client; }\n"),
    );
    for name in ["alpha", "beta"] {
        pkg.write(
            &format!("src/{name}.kio"),
            &format!("mod {name}; host type Token; host fn supply() -> Token;\n"),
        );
    }
    pkg.write(
        "src/client.kio",
        "mod client;\n\
         import relay as r;\n\
         fn drop[A](_x: A) { () }\n\
         pub fn run() { drop(r.give()) }\n",
    );
    let relay = |x: &str, y: &str| {
        format!(
            "mod relay;\n\
             import {x} as x;\n\
             import {y} as y;\n\
             pub fn give() -> x.Token {{ x.supply() }}\n\
             pub fn another(t: y.Token) -> y.Token {{ t }}\n"
        )
    };
    let check = || check_with_typed_cache_trace(pkg.path());
    pkg.write("src/relay.kio", &relay("alpha", "beta"));
    let (code, log) = check();
    assert_eq!(code, 0, "{log}");
    assert!(log.contains("typed-cache: write pkg client "), "{log}");

    // The reachable paths and both signature spellings stay the same.
    // The implicit type argument of drop must change with the alias.
    pkg.write("src/relay.kio", &relay("beta", "alpha"));
    let (code, log) = check();
    let (fresh_code, fresh) = kio_check_no_cache_with_extra_env(pkg.path(), &[]);
    assert_eq!(fresh_code, 0, "{fresh}");
    assert_eq!(code, fresh_code, "{log}");
    assert!(log.contains("typed-cache: miss pkg client "), "{log}");
    let (code, log) = check();
    assert_eq!(code, 0, "{log}");
    assert!(log.contains("package-check-cache hit: pkg"), "{log}");
}

#[test]
fn typed_cache_follows_qualified_helpers_through_macro_implementations() {
    let pkg = TempPkg::new();
    pkg.write(
        "pkg.pkg.kio",
        &package_file("pkg", "bridge { pkg; pkg/**; elaborators; proxy; leaf; }\n"),
    );
    pkg.write("src/pkg.kio", pkg_root_string_env_module());
    let call = "mod pkg/main;\n\
                import pkg { type String }\n\
                import elaborators { macro id_user }\n\
                pub fn run(s: String) -> String { id_user(s)[String] }\n";
    pkg.write("src/pkg/main.kio", call);
    pkg.write(
        "src/elaborators.kio",
        "mod elaborators;\n\
         import proxy as p;\n\
         pub macro id_user : [Source] Source -> [Target] Target { impl p.id_impl; };\n",
    );
    pkg.write(
        "src/proxy.kio",
        "mod proxy;\n\
         import __comptime__;\n\
         import leaf as l;\n\
         pub pure fn id_impl(ct: __Comptime__, _source: __Type__, value: __Checked_term__, \
                             _target: __Type__) -> __Checked_term__ { l.forward(ct, value) }\n",
    );
    let leaf = |body: &str| {
        format!(
            "mod leaf;\n\
             import __comptime__;\n\
             pub pure fn forward(_ct: __Comptime__, _value: __Checked_term__) \
                                 -> __Checked_term__ {{ {body} }}\n"
        )
    };
    pkg.write("src/leaf.kio", &leaf("_value"));
    let check = || check_with_typed_cache_trace(pkg.path());
    let (status, log) = check();
    assert_eq!(status, 0, "{log}");
    let (status, log) = check();
    assert_eq!(status, 0, "{log}");
    assert!(log.contains("package-check-cache hit: pkg"), "{log}");

    // Changing only the caller forces it to run the real bodies of
    // three cache hits. Neither helper is imported by the caller.
    pkg.write("src/pkg/main.kio", &format!("{call}\n"));
    let (status, log) = check();
    assert_eq!(status, 0, "{log}");
    assert!(log.contains("typed-cache: miss pkg pkg/main "), "{log}");
    for name in ["elaborators", "proxy", "leaf"] {
        assert!(
            log.contains(&format!("typed-cache: hit pkg {name} ")),
            "{log}"
        );
    }

    // The deepest body changes but all three signatures remain identical.
    pkg.write("src/leaf.kio", &leaf("__term_unit__(_ct)"));
    let (status, log) = check();
    let (fresh_status, fresh) = kio_check_no_cache_with_extra_env(pkg.path(), &[]);
    assert_eq!(fresh_status, 15, "{fresh}");
    assert_eq!(status, fresh_status, "{log}");
    assert!(log.contains("typed-cache: miss pkg pkg/main "), "{log}");
    assert!(log.contains("typed-cache: hit pkg proxy "), "{log}");
    assert!(fresh.contains("checked term of type `.`"), "{fresh}");
    assert!(
        log.ends_with(&fresh),
        "{log}\nexpected diagnostic:\n{fresh}"
    );
}

#[test]
fn typed_cache_misses_when_imported_user_macro_impl_changes() {
    let pkg = TempPkg::new();
    pkg.write(
        "pkg.pkg.kio",
        &package_file("pkg", "bridge {\n  pkg;\n  pkg/**;\n  elaborators;\n}\n"),
    );
    pkg.write("src/pkg.kio", pkg_root_string_env_module());
    pkg.write("src/elaborators.kio", identity_user_macro_module());
    pkg.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\n\
         import pkg { type String }\n\n\
         import elaborators { macro id_user }\n\n\
         pub fn run(s: String) -> String { id_user(s)[String] }\n",
    );

    let (code1, log1) = kio_check(pkg.path());
    assert_eq!(code1, 0, "first check should succeed: {log1}");
    let (code2, log2) = kio_check(pkg.path());
    assert_eq!(code2, 0, "second check should warm-hit: {log2}");
    assert!(
        log2.contains("package-check-cache hit: pkg"),
        "second check should establish the warm cache path: {log2}"
    );

    pkg.write("src/elaborators.kio", unit_identity_user_macro_module());
    let (code3, log3) = kio_check(pkg.path());
    assert_ne!(
        code3, 0,
        "changing only the private macro helper must force pkg/main to re-typecheck: {log3}"
    );
    assert!(
        log3.contains("checked term of type `.`")
            && log3.contains("declared result type was `String`"),
        "the fresh user-macro error should be visible, not hidden by typed cache: {log3}"
    );
}

#[test]
fn typed_cache_misses_when_imported_user_macro_natural_result_changes() {
    let pkg = TempPkg::new();
    pkg.write(
        "pkg.pkg.kio",
        &package_file("pkg", "bridge {\n  pkg;\n  pkg/**;\n  elaborators;\n}\n"),
    );
    pkg.write("src/pkg.kio", pkg_root_string_env_module());
    pkg.write("src/elaborators.kio", natural_identity_user_macro_module());
    pkg.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\n\
         import pkg { type String }\n\n\
         import elaborators { macro id_default }\n\n\
         pub fn run(s: String) -> String {\n\
           let selected = id_default(s)[_];\n\
           selected\n\
         }\n",
    );

    let (code1, log1) = kio_check(pkg.path());
    assert_eq!(code1, 0, "first check should succeed: {log1}");
    let (code2, log2) = kio_check(pkg.path());
    assert_eq!(code2, 0, "second check should warm-hit: {log2}");
    assert!(
        log2.contains("package-check-cache hit: pkg"),
        "second check should establish the warm cache path: {log2}"
    );

    pkg.write("src/elaborators.kio", natural_unit_user_macro_module());
    let (code3, log3) = kio_check(pkg.path());
    assert_ne!(
        code3, 0,
        "changing the natural-result implementation must force pkg/main to re-typecheck: {log3}"
    );
    assert!(
        log3.contains("expected `String`") || log3.contains("found `()`"),
        "the fresh user-macro natural-result error should be visible, not hidden by typed cache: {log3}"
    );
}

#[test]
fn disabled_cache_rechecks_without_writing() {
    let pkg = TempPkg::new();
    pkg.write(
        "pkg.pkg.kio",
        &package_file_no_cache("pkg", "bridge {\n  pkg;\n  pkg/**;\n}\n"),
    );
    pkg.write("src/pkg.kio", pkg_root_module());
    pkg.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\npub fn run() -> . { () }\n",
    );

    let (code1, log1) = kio_check(pkg.path());
    assert_eq!(code1, 0, "first check should succeed: {log1}");
    assert!(
        !log1.contains("first-write") && !log1.contains("hit"),
        "disabled cache should not read or write: {log1}"
    );

    let (code2, log2) = kio_check(pkg.path());
    assert_eq!(code2, 0, "second check should succeed: {log2}");
    assert!(
        !log2.contains("first-write") && !log2.contains("hit"),
        "disabled cache should recheck silently: {log2}"
    );
    assert!(
        !pkg.path().join("out").join(".kio-cache").exists(),
        "disabled cache should not create the cache root"
    );
}

#[test]
fn source_edit_re_typechecks_the_package() {
    // Any source edit moves the package's content hash, so the
    // next check re-typechecks it rather than trusting the cache.
    let pkg = TempPkg::new();
    pkg.write(
        "pkg.pkg.kio",
        &package_file("pkg", "bridge {\n  pkg;\n  pkg/**;\n}\n"),
    );
    pkg.write("src/pkg.kio", pkg_root_module());
    pkg.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\npub fn run() -> . { () }\n",
    );
    assert_eq!(kio_check(pkg.path()).0, 0);

    pkg.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\npub fn run() -> . { let x = (); x }\n",
    );
    let (code, log) = kio_check(pkg.path());
    assert_eq!(code, 0, "edited package should still typecheck: {log}");
    assert!(
        !log.contains("hit"),
        "edited package must not be skipped: {log}"
    );
    assert!(
        log.contains("re-checked"),
        "edited package should re-check: {log}"
    );

    // A third check over the (now-stable) edited source skips
    // again — the cache was refreshed by the re-check.
    let (code3, log3) = kio_check(pkg.path());
    assert_eq!(code3, 0);
    assert!(
        log3.contains("hit"),
        "third check over stable source should skip again: {log3}"
    );
}

#[test]
fn cache_hit_never_masks_a_fresh_error() {
    // A package validated and cached, then edited to introduce
    // an error, must surface that error — the edit moves the
    // content hash, so the cache is not consulted as a pass.
    let pkg = TempPkg::new();
    pkg.write(
        "pkg.pkg.kio",
        &package_file("pkg", "bridge {\n  pkg;\n  pkg/**;\n}\n"),
    );
    pkg.write("src/pkg.kio", pkg_root_module());
    pkg.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\npub fn run() -> . { () }\n",
    );
    assert_eq!(kio_check(pkg.path()).0, 0);

    pkg.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\npub fn run() -> . { undefined_name }\n",
    );
    let (code, log) = kio_check(pkg.path());
    assert_eq!(
        code, 13,
        "the name-resolution error must surface, not be masked by the cache: {log}"
    );
}

#[test]
fn no_equiv_test_reuses_package_check_cache_when_warm() {
    // A no-equiv `kio test` reduces to the `kio check` pipeline plus the
    // step-5 "no equiv blocks found" line, so it warms the same
    // package-check cache and a warm second run skips typechecking —
    // this is what keeps a warm no-equiv `kio test` about as cheap as
    // `kio check` instead of re-typechecking every time.
    let pkg = TempPkg::new();
    pkg.write(
        "pkg.pkg.kio",
        &package_file("pkg", "bridge {\n  pkg;\n  pkg/**;\n}\n"),
    );
    pkg.write("src/pkg.kio", pkg_root_module());
    pkg.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\npub fn run() -> . { () }\n",
    );

    let (code1, log1) = kio_test(pkg.path());
    assert_eq!(code1, 0, "first test should succeed: {log1}");
    assert!(
        log1.contains("no equiv blocks found"),
        "no-equiv package reports the step-5 line: {log1}"
    );

    let (code2, log2) = kio_test(pkg.path());
    assert_eq!(code2, 0, "second test should succeed: {log2}");
    assert!(
        log2.contains("no equiv blocks found"),
        "no-equiv package still reports the step-5 line: {log2}"
    );
    assert!(
        log2.contains("hit") && log2.contains("typecheck skipped"),
        "a warm no-equiv `kio test` must skip typechecking via the package-check cache: {log2}"
    );
}

#[test]
fn no_equiv_test_reuses_cache_warmed_by_check() {
    // Cross-command reuse: `kio check` warms the package-check cache, then
    // `kio test` over the same unchanged, equiv-free package skips
    // typechecking — `kio test` is fast after `kio check`.
    let pkg = TempPkg::new();
    pkg.write(
        "pkg.pkg.kio",
        &package_file("pkg", "bridge {\n  pkg;\n  pkg/**;\n}\n"),
    );
    pkg.write("src/pkg.kio", pkg_root_module());
    pkg.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\npub fn run() -> . { () }\n",
    );

    let (code_check, log_check) = kio_check(pkg.path());
    assert_eq!(code_check, 0, "check should warm the cache: {log_check}");

    let (code_test, log_test) = kio_test(pkg.path());
    assert_eq!(code_test, 0, "test after check should succeed: {log_test}");
    assert!(
        log_test.contains("hit") && log_test.contains("typecheck skipped"),
        "`kio test` should reuse the cache `kio check` warmed: {log_test}"
    );
    assert!(
        log_test.contains("no equiv blocks found"),
        "no-equiv package reports the step-5 line: {log_test}"
    );
}

#[test]
fn no_equiv_test_surfaces_fresh_error_not_no_equiv_line() {
    // The no-equiv fast path runs the check pipeline, so a compile error
    // in an equiv-free package surfaces with its category code — it is
    // never masked as "no equiv blocks found" (spec cli.md § `kio test`
    // step 1 runs before step 5).
    let pkg = TempPkg::new();
    pkg.write(
        "pkg.pkg.kio",
        &package_file("pkg", "bridge {\n  pkg;\n  pkg/**;\n}\n"),
    );
    pkg.write("src/pkg.kio", pkg_root_module());
    pkg.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\npub fn run() -> . { () }\n",
    );
    assert_eq!(kio_test(pkg.path()).0, 0);

    pkg.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\npub fn run() -> . { undefined_name }\n",
    );
    let (code, log) = kio_test(pkg.path());
    assert_eq!(
        code, 13,
        "the name-resolution error must surface from `kio test`: {log}"
    );
    assert!(
        !log.contains("no equiv blocks found"),
        "a compile error must not be masked by the no-equiv report: {log}"
    );
}

#[test]
fn no_equiv_test_fast_path_still_reports_skipped_dependency_equivs() {
    // The consumer declares no equiv of its own — so the no-equiv fast
    // path handles it — but a materialized dependency module carries one.
    // The default run holds the dependency block back, and the fast path
    // must still emit the one-line skip note (the census counts the
    // dependency block as skipped, not as in scope).
    let pkg = TempPkg::new();
    pkg.write(
        "app.pkg.kio",
        &package_file("app", "bridge {\n  main;\n}\n"),
    );
    pkg.write(
        "libdep.dep.kio",
        "dep libdep;\n\nsource {\n  path \"../libdep/libdep.pkg.kio\";\n}\n",
    );
    pkg.write(
        "deps/remapped/libdep/lib.kio",
        "mod libdep/lib;\n\n\
         pub fn unit() -> . { () }\n\n\
         equiv lib_unit_law() {\n  unit();\n  ()\n}\n",
    );
    pkg.write(
        "src/main.kio",
        "mod main;\n\nimport libdep/lib as lib;\n\npub fn run() -> . { lib.unit() }\n",
    );

    let (code, log) = kio_test(pkg.path());
    assert_eq!(
        code, 0,
        "an equiv-free consumer with an equiv-bearing dependency should pass: {log}"
    );
    assert!(
        log.contains("no equiv blocks found"),
        "the consumer's own report is the step-5 line: {log}"
    );
    assert!(
        log.contains(
            "note: 1 equiv block in dependency modules skipped; pass --include-deps to include"
        ),
        "the fast path must still report the held-back dependency equiv block: {log}"
    );
}

#[test]
fn many_equiv_groups_report_the_same_partition_cold_and_warm() {
    let dir = TempPkg::new();
    dir.write("demo.pkg.kio", &package_file("demo", ""));
    let mut source = String::from("mod main;\n");
    for i in 0..193 {
        source.push_str(&format!("host fn a{i}();\n"));
    }
    source.push_str("equiv many {\n");
    for i in 0..193 {
        source.push_str(&format!("  a{i}();\n"));
    }
    source.push_str("  a0();\n}\n");
    dir.write("src/main.kio", &source);
    let run = || {
        let (code, output) = kio_test(dir.path());
        assert_eq!(code, 50, "{output}");
        let rows: Vec<_> = output
            .lines()
            .filter_map(|line| line.strip_prefix("    group "))
            .collect();
        assert_eq!(rows.len(), 193);
        assert!(rows[0].starts_with("A (arms 1, 194): "));
        assert!(rows[25].starts_with("Z (arms 26): "));
        assert!(rows[26].starts_with("AA (arms 27): "));
        assert!(rows[192].starts_with("GK (arms 193): "));
        let mut labels = std::collections::HashSet::new();
        for (index, row) in rows.iter().enumerate() {
            let (label, detail) = row.split_once(' ').unwrap();
            assert!(labels.insert(label) && !label.is_empty());
            if index > 0 {
                assert!(detail.starts_with(&format!("(arms {}): ", index + 1)));
            }
        }
        rows.join("\n")
    };
    let cold = run();
    assert_eq!(run(), cold);
}

#[test]
fn equiv_hosts_use_declaration_identity_through_aliases_and_wrappers() {
    let pkg = TempPkg::new();
    pkg.write("demo.pkg.kio", &package_file("demo", ""));
    for owner in ["left", "right"] {
        pkg.write(
            &format!("src/{owner}.kio"),
            &format!(
                "mod {owner};\npub host fn report();\npub host fn hold[A](a: A) -> A;\n\
                 pub fn run() {{ report() }}\npub fn keep() {{ hold[.](()) }}\n"
            ),
        );
    }
    pkg.write("src/shadow.kio", "mod shadow; pub fn report() { () }");
    pkg.write(
        "src/relay.kio",
        r#"mod relay;
import left as shared;
pub fn direct() { shared.report() }
pub fn via() -> . -> . { shared.report }
"#,
    );
    let client = r#"mod client;
import left as first;
import right as second;
import relay as relay;
import left { fn report as direct; fn hold as keep }
fn invoke(f: . -> .) { f(()) }
equiv through_alias { first.report(); direct(); first.run(); invoke(direct); invoke(first.report) }
equiv cross_module { first.run(); second.run() }
equiv generic_alias { first.hold[.](()); keep[.](()); first.keep() }
equiv generic_cross { first.keep(); second.keep() }
equiv shadow { .(direct: . -> .) { direct(()) }(second.report); second.report() }
equiv qualified { first.report(); relay.direct(); relay.via()() }
"#;
    let expanded = client.replace(
        "fn invoke",
        r#"import shadow as shared;
fn report() { () }
fn hold[A](a:A) -> A { a }
fn invoke"#,
    );
    for source in [client, &expanded] {
        pkg.write("src/client.kio", source);
        for _ in 0..2 {
            let (status, output) = kio_test(pkg.path());
            assert_eq!(status, 50, "{output}");
            for name in ["cross_module", "generic_cross"] {
                assert!(output.contains(&format!("fail equiv `{name}`")), "{output}");
            }
            for name in ["through_alias", "generic_alias", "shadow", "qualified"] {
                assert!(output.contains(&format!("pass equiv `{name}`")), "{output}");
            }
            assert!(output.contains("direct(())"), "{output}");
            assert!(output.contains("right.report(())"), "{output}");
        }
    }
}
