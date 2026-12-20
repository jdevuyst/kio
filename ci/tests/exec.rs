//! Run the actual entry point in a private schedule directory. Every
//! process gets its own environment, including the tool under test.
mod support;
use std::{env, fs, path::PathBuf, process::Command};

#[path = "exec/proxy.rs"]
mod proxy;

struct Room {
    dir: PathBuf,
    _guard: std::sync::MutexGuard<'static, ()>,
}

impl Room {
    fn new() -> Self {
        // A child forked by a concurrent test can inherit a write handle
        // to our executable. Linux then rejects the launch with ETXTBSY,
        // even after the writer closes its handle. Isolate only this suite.
        static FIXTURE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let guard = FIXTURE.lock().unwrap_or_else(|e| e.into_inner());
        let dir = support::directory("kio exec").canonicalize().unwrap();
        Self { dir, _guard: guard }
    }

    fn ci(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_kio-ci"));
        cmd.current_dir(&self.dir);
        for (key, _) in env::vars_os() {
            let name = key.to_string_lossy();
            if name.starts_with("KIO_CI_") || name.ends_with("_WRAPPER") {
                cmd.env_remove(key);
            }
        }
        cmd.env("KIO_CI_SCHEDULE_DIR", self.dir.join("shared dir"))
            .env("KIO_CI_SCHEDULE_COMPILER_JOBS", "1");
        cmd
    }

    fn tool(&self) -> Command {
        let mut cmd = self.ci();
        cmd.args([
            "exec",
            "kio",
            "--exact",
            "standalone_retains_the_caller_directory_and_takes_no_work_slot",
            "--nocapture",
        ])
        .env("KIO_BIN", env::current_exe().unwrap())
        .env("KIO_CI_TEST_REPORT_TO", self.dir.join("report"));
        cmd
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn standalone_retains_the_caller_directory_and_takes_no_work_slot() {
    if let Some(report) = env::var_os("KIO_CI_TEST_REPORT_TO") {
        let report = PathBuf::from(report);
        assert_eq!(
            env::current_dir().unwrap().canonicalize().unwrap(),
            report.parent().unwrap()
        );
        fs::write(report, env::var("KIO_CI_SCHEDULE_HELD").unwrap_or_default()).unwrap();
        return;
    }
    let room = Room::new();
    for (mode, expected) in [("", "compiler"), ("DISABLE", "")] {
        let output = room.tool().env("KIO_CI_SCHEDULE", mode).output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report = room.dir.join("report");
        assert_eq!(fs::read_to_string(&report).unwrap(), expected);
        fs::remove_file(report).unwrap();
    }
}

#[test]
fn invalid_requests_never_start_the_tool() {
    let room = Room::new();
    for args in [
        &[][..],
        &["exec"],
        &["exec", "unknown"],
        &["exec", "--"],
        &["exec", "--", ""],
        &["exec", "--environment=development", "--", "cargo"],
        &["exec", "--toolchain=rust", "cargo"],
        &["exec", "--toolchain=", "--", "cargo"],
        &["exec", "--toolchain=--core", "--", "cargo"],
        &["exec", "--helpers=tree-sitter", "--", "node"],
        &["exec", "--toolchain=js", "--helpers=", "--", "node"],
        &[
            "exec",
            "--toolchain=js",
            "--helpers=tree-sitter",
            "--helpers=tree-sitter",
            "--",
            "node",
        ],
        &["exec", "--toolchain=js", "--toolchain=ts", "--", "node"],
        &["--all-impls"],
    ] {
        let output = room.ci().args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains("kio-ci exec"));
    }
    for (key, value) in [
        ("KIO_CI_SCHEDULE_COMPILER_JOBS", "0"),
        ("KIO_CI_SCHEDULE_READINESS", "sometimes"),
        ("KIO_CI_SCHEDULE_HELD", "compiler,work"),
    ] {
        let output = room.tool().env(key, value).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(!room.dir.join("report").exists());
    }
    assert_eq!(
        room.ci()
            .args(["exec", "cargo", "--version"])
            .env("KIO_CI_SERIALIZE_CARGO", "yes")
            .output()
            .unwrap()
            .status
            .code(),
        Some(2)
    );
}

#[test]
fn failed_cache_readiness_prevents_launch() {
    let room = Room::new();
    let output = room
        .tool()
        .env("CARGO_BUILD_RUSTC_WRAPPER", room.dir.join("sccache"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("sccache"));
    assert!(!room.dir.join("report").exists());
}

#[cfg(unix)]
#[test]
fn serialized_cargo_forwards_exact_arguments_and_status_after_isolated_probe() {
    use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt};
    let room = Room::new();
    let script = |name: &str, body: &str| {
        let file = room.dir.join(name);
        fs::write(&file, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
        file
    };
    let wrapper = script(
        "sccache",
        r#"
test "$1" = --dist-status
test "$SCCACHE_IDLE_TIMEOUT" = 0
test -z "${KIO_CI_SCHEDULE_HELD-}${KIO_CI_SCHEDULE_LEASE_FDS-}${KIO_CI_SCHEDULE_COMPILER_CLASS-}"
printf ready >probe
"#,
    );
    script(
        "cargo",
        r#"
test -f probe
test "$SCCACHE_IDLE_TIMEOUT" = 0
test "$KIO_CI_SCHEDULE_HELD" = cargo,compiler
case "$KIO_CI_SCHEDULE_LEASE_FDS" in *,*) ;; *) exit 90 ;; esac
printf '%s\000' "$@"
printf diagnostic >&2
exit 23
"#,
    );
    for launch in [&["exec", "cargo"][..], &["exec", "--", "cargo"]] {
        let output = room
            .ci()
            .args(launch)
            .args(["--help", "--", "", "x y", "*"])
            .arg(std::ffi::OsStr::from_bytes(b"\xff"))
            .env("PATH", &room.dir)
            .env("RUSTC_WRAPPER", &wrapper)
            .env("KIO_CI_SERIALIZE_CARGO", "1")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(23), "{output:?}");
        assert_eq!(output.stdout, b"--help\0--\0\0x y\0*\0\xff\0");
        assert_eq!(output.stderr, b"diagnostic");
    }
}

#[test]
fn external_build_keeps_directory_and_propagates_status() {
    if let Some(expected) = env::var_os("KIO_CI_TEST_EXTERNAL") {
        assert_eq!(env::var_os("KIO_CI_SCHEDULE_HELD").unwrap(), expected);
        let cwd = env::current_dir().unwrap().canonicalize().unwrap();
        assert_eq!(cwd, PathBuf::from(env::var_os("KIO_CI_TEST_CWD").unwrap()));
        eprintln!("child error");
        std::process::exit(17);
    }
    let room = Room::new();
    let bin = room
        .dir
        .join(format!("build tool{}", env::consts::EXE_SUFFIX));
    fs::copy(env::current_exe().unwrap(), &bin).unwrap();
    for (serialize, held) in [("", "compiler"), ("1", "cargo,compiler")] {
        let output = room
            .ci()
            .args(["exec", "--"])
            .arg(&bin)
            .args([
                "--exact",
                "external_build_keeps_directory_and_propagates_status",
                "--nocapture",
            ])
            .env("KIO_CI_SERIALIZE_CARGO", serialize)
            .env("KIO_CI_TEST_EXTERNAL", held)
            .env("KIO_CI_TEST_CWD", &room.dir)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(17), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("child error"));
    }
}

#[test]
fn wasm_pack_uses_cargo_resources_and_keeps_the_callers_sdk() {
    if let Some(expected) = env::var_os("KIO_CI_TEST_WASM_HELD") {
        assert_eq!(env::var_os("KIO_CI_SCHEDULE_HELD").unwrap(), expected);
        assert_eq!(env::var_os("SDKROOT").unwrap(), "an SDK path");
        assert_eq!(env::args().next_back().unwrap(), "--nocapture");
        return;
    }
    let room = Room::new();
    let bin = room
        .dir
        .join(format!("wasm-pack{}", env::consts::EXE_SUFFIX));
    fs::copy(env::current_exe().unwrap(), &bin).unwrap();
    let path = env::join_paths(
        std::iter::once(room.dir.clone()).chain(env::split_paths(&env::var_os("PATH").unwrap())),
    )
    .unwrap();
    for (serialized, expected) in [("", "compiler"), ("1", "cargo,compiler")] {
        let result = room
            .ci()
            .args([
                "exec",
                "wasm-pack",
                "--exact",
                "wasm_pack_uses_cargo_resources_and_keeps_the_callers_sdk",
                "--nocapture",
            ])
            .env("KIO_CI_SERIALIZE_CARGO", serialized)
            .env("KIO_CI_TEST_WASM_HELD", expected)
            .env("SDKROOT", "an SDK path")
            .env("PATH", &path)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        assert!(
            String::from_utf8_lossy(&result.stdout).contains("1 passed"),
            "{result:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn managed_execution_passes_the_verified_environment_to_one_child_only() {
    use std::os::unix::fs::PermissionsExt;
    let room = Room::new();
    let repo = room.dir.as_path();
    use sha2::{Digest, Sha256};
    use std::fmt::Write;
    let put = |rel: &str, data: &str| {
        let path = repo.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    };
    put(
        ".mise/config.toml",
        "[tools]\nrust='1.100.0'\nnode='24.0.0'\n",
    );
    put(
        ".mise/mise.lock",
        "[[tools.rust]]\nversion='1.100.0'\n[[tools.node]]\nversion='24.0.0'\n",
    );
    put(
        ".mise/config.rust1_100.toml",
        "[tools]\nrust={version='1.100.0', components='clippy', targets='wasm32-unknown-unknown'}\n",
    );
    put(
        ".mise/mise.rust1_100.lock",
        "[[tools.rust]]\nversion='1.100.0'\n[tools.rust.options]\ncomponents='clippy'\ntargets='wasm32-unknown-unknown'\n",
    );
    put("tools/toolchains/mise.version", "1.2.3");
    let store = repo.join("team's $HOME = tools");
    let nested = repo.join("ci/src");
    put("ci/src/lib.rs", "");
    put("ci/Cargo.toml", "");
    let program = |rel: &str, text: &str| {
        let path = store.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        let mut hash = String::new();
        for byte in Sha256::digest(text) {
            write!(hash, "{byte:02x}").unwrap();
        }
        hash
    };
    let manager = program(
        "bootstrap/1.2.3/mise",
        r#"#!/bin/sh
case "$1" in
  --version) echo '1.2.3 mock' ;;
  install) exit 0 ;;
  where) echo "$MISE_DATA_DIR/installs/$2" ;;
  which) echo "$MISE_DATA_DIR/installs/$4/bin/$2" ;;
  *) exit 5 ;;
esac
"#,
    );
    let rustup = program(
        "cargo-manager/bin/rustup",
        r#"#!/bin/sh
case "$1" in
  --version) echo "rustup 1.2.3 mock" ;;
  set) exit 0 ;;
  which) echo "$RUSTUP_HOME/toolchains/$3/bin/rustc" ;;
  target) echo wasm32-unknown-unknown ;;
  component) test ! -f "$RUSTUP_HOME/incomplete" && echo clippy-mock || echo rustfmt-mock ;;
  *) exit 5 ;;
esac
"#,
    );
    let mut manager_checksums = String::new();
    let mut rustup_pins = String::from("version='1.2.3'\n");
    for platform in ["macos-arm64", "macos-x64", "linux-arm64", "linux-x64"] {
        writeln!(manager_checksums, "{platform} {manager}").unwrap();
        writeln!(
            rustup_pins,
            "[platform.{platform}]\ntriple='mock'\nsha256='{rustup}'"
        )
        .unwrap();
    }
    put("tools/toolchains/mise.sha256", &manager_checksums);
    put("tools/toolchains/rustup.toml", &rustup_pins);
    for name in ["rustdoc", "cargo"] {
        program(
            &format!("rustup/toolchains/1.100.0/bin/{name}"),
            "#!/bin/sh\nexit 0\n",
        );
    }
    let compiler = store.join("rustup/toolchains/1.100.0/bin/rustc");
    fs::write(
        &compiler,
        r#"#!/bin/sh
set -eu
test "$RUSTC" = "$0"
if [ "$1" = --version ]; then
  printf 'rustc 1.100.0 (test)\n'
  exit 0
fi
test "$KIO_CI_SCHEDULE_HELD" = compiler
test "$PWD" = "$EXPECTED_DIR"
printf '%s\000' "$@"
exit 17
"#,
    )
    .unwrap();
    fs::set_permissions(&compiler, fs::Permissions::from_mode(0o700)).unwrap();
    // Cached managers must pass the checkout's checksum before execution.
    let rustup_path = store.join("cargo-manager/bin/rustup");
    let original = fs::read(&rustup_path).unwrap();
    program(
        "cargo-manager/bin/rustup",
        "#!/bin/sh\necho launched > \"$TRACE\"\nexit 17\n",
    );
    let trace = room.dir.join("tampered-manager");
    let denied = room
        .ci()
        .current_dir(&nested)
        .env("KIO_TOOLCHAINS_ROOT", &store)
        .env("TRACE", &trace)
        .args(["toolchain", "install", "rust", "--environment=rust1_100"])
        .output()
        .unwrap();
    assert_eq!(denied.status.code(), Some(2), "{denied:?}");
    assert!(
        String::from_utf8_lossy(&denied.stderr).contains("checksum"),
        "{denied:?}"
    );
    assert!(!trace.exists());
    fs::write(&rustup_path, original).unwrap();
    for id in ["rust1_100", "development"] {
        let result = room
            .ci()
            .current_dir(&nested)
            .env("KIO_TOOLCHAINS_ROOT", &store)
            .args([
                "toolchain",
                "install",
                "rust",
                &format!("--environment={id}"),
            ])
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
    }
    let mut cmd = room.ci();
    cmd.current_dir(&nested)
        .env("KIO_TOOLCHAINS_ROOT", &store)
        .env("EXPECTED_DIR", &nested)
        .env("RUSTC", "unused")
        .args([
            "exec",
            "--toolchain=rust",
            "--environment=rust1_100",
            "--",
            "rustc",
            "--help",
            "a b",
            "--",
            "",
        ]);
    let output = cmd.output().unwrap();
    assert_eq!(output.status.code(), Some(17), "{output:?}");
    assert_eq!(output.stdout, b"--help\0a b\0--\0\0");
    // A release tool can request a cross-compilation target by invoking rustup.
    // Keep that request in the same installation even without the proof tools.
    program("ambient/rustup", "#!/bin/sh\nexit 93\n");
    let ambient = store.join("ambient");
    let inherited = env::var_os("PATH").unwrap();
    let search =
        env::join_paths(std::iter::once(ambient).chain(env::split_paths(&inherited))).unwrap();
    let export = |kind: &str| {
        let output = room
            .ci()
            .current_dir(&nested)
            .env("KIO_TOOLCHAINS_ROOT", &store)
            .env("PATH", &search)
            .env("KIO_CI_PRIVATE_EXAMPLE", "never-copy-this")
            .args(["toolchain", "env", "rust", "--environment=rust1_100", kind])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let reply = String::from_utf8(output.stdout).unwrap();
        assert!(!reply.contains("never-copy-this"));
        reply
    };
    for flags in [
        &["rust"][..],
        &["--format=sh"],
        &["rust", "--format=unknown"],
        &["rust", "--portability-set", "--format=github"],
        &["--supported-set", "--for-tests", "--format=github"],
        &["rust", "--format=sh", "--format=github"],
    ] {
        let output = room
            .ci()
            .current_dir(&nested)
            .env("KIO_TOOLCHAINS_ROOT", &store)
            .args(["toolchain", "env"])
            .args(flags)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
    }
    let github = export("--format=github");
    assert!(
        github
            .lines()
            .any(|l| l == format!("RUSTC={}", compiler.display()))
    );
    assert!(github.lines().any(
        |l| l.starts_with("PATH=") && l.contains(compiler.parent().unwrap().to_str().unwrap())
    ));
    let selected = github
        .lines()
        .find_map(|l| l.strip_prefix("PATH="))
        .unwrap();
    let manager = env::split_paths(selected)
        .map(|dir| dir.join("rustup"))
        .find(|path| path.is_file());
    assert_eq!(manager.as_deref(), Some(rustup_path.as_path()));
    let shell = export("--format=sh");
    let out = Command::new("sh")
        .current_dir(&nested)
        .env("RUSTC", "unused")
        .args([
            "-ec",
            &format!("{shell}\ntest \"$KIO_TOOLCHAIN_ENVIRONMENT\" = rust1_100\ntest \"$(rustup --version)\" = 'rustup 1.2.3 mock'\nrustc --version"),
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"rustc 1.100.0 (test)\n");
    // A verifier that accidentally omitted the second compiler must
    // not let the caller's PATH supply a substitute.
    let multi = room
        .ci()
        .current_dir(&nested)
        .env("KIO_TOOLCHAINS_ROOT", &store)
        .args(["exec", "--toolchain=rust,js", "--", "rustc", "--version"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&multi.stderr).contains("node@24.0.0"),
        "{multi:?}"
    );
    let incomplete = store.join("rustup/incomplete");
    fs::write(&incomplete, "").unwrap();
    let missing = cmd.output().unwrap();
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("missing component clippy"),
        "{missing:?}"
    );
    fs::remove_file(incomplete).unwrap();
    let shadow = store.join("bootstrap/1.2.3/rustc");
    program("bootstrap/1.2.3/rustc", "#!/bin/sh\nexit 99\n");
    let blocked = cmd.output().unwrap();
    assert!(
        String::from_utf8_lossy(&blocked.stderr).contains("worker PATH"),
        "{blocked:?}"
    );
    fs::remove_file(shadow).unwrap();
    fs::remove_file(&compiler).unwrap();
    let output = cmd.output().unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("rustc"));
}

#[test]
fn cargo_coordinates_with_the_retained_build_on_small_machines() {
    if let Some(expected) = env::var_os("KIO_CI_TEST_CARGO_HELD") {
        assert_eq!(env::var_os("KIO_CI_SCHEDULE_HELD").unwrap(), expected);
        return;
    }
    let room = Room::new();
    let bin = room.dir.join(format!("cargo{}", env::consts::EXE_SUFFIX));
    fs::copy(env::current_exe().unwrap(), &bin).unwrap();
    let path = env::join_paths(
        std::iter::once(room.dir.clone()).chain(env::split_paths(&env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let small = kio_ci_scheduler::Memory::read().is_some_and(|m| m.total <= 8 << 30);
    let expected = if small { "cargo,compiler" } else { "compiler" };
    for launch in [&["exec", "cargo"][..], &["exec", "--", "cargo"]] {
        let output = room
            .ci()
            .args(launch)
            .args([
                "--exact",
                "cargo_coordinates_with_the_retained_build_on_small_machines",
                "--nocapture",
            ])
            .env("KIO_CI_TEST_CARGO_HELD", expected)
            .env("PATH", &path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
    }
}
