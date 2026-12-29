//! Exercise the real scheduler and inspect each tool's working directory,
//! arguments and permit order without compiling a second copy of CI.
use super::Project;
use super::fs;

#[cfg(unix)]
#[test]
fn checks_survive_cargo_replacing_the_launcher() {
    use std::{env, os::unix::fs::PermissionsExt};
    let p = Project::new();
    let launcher = p.0.join("ci/kio-ci");
    fs::create_dir(p.0.join("ci")).unwrap();
    fs::copy(env!("CARGO_BIN_EXE_kio-ci"), &launcher).unwrap();
    // Cargo installs its integration-test binary at the bootstrap path.
    // Make a switch to that binary immediately observable.
    p.put(
        "bin/cargo",
        r#"#!/bin/sh
set -eu
if [ "$1" = test ]; then
    printf '%s\n' '#!/bin/sh' 'exit 73' > replacement
    chmod +x replacement
    mv replacement kio-ci
fi
"#,
    );
    fs::set_permissions(p.0.join("bin/cargo"), fs::Permissions::from_mode(0o755)).unwrap();
    let path = env::join_paths(
        std::iter::once(p.0.join("bin")).chain(env::split_paths(&env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let output = p
        .command(launcher.to_str().unwrap())
        .env("PATH", path)
        .args([
            "test",
            "run",
            "hygiene/kio-ci",
            "scheduler-self-test",
            "--jobs=1",
            "--no-history",
            "--no-live",
        ])
        .output()
        .unwrap();
    assert_eq!(
        fs::read_to_string(&launcher).unwrap(),
        "#!/bin/sh\nexit 73\n"
    );
    assert!(output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("PASS scheduler-self-test"),
        "{output:?}"
    );
    for machine in fs::read_dir(p.0.join("scratchpad/ci")).unwrap() {
        let runs = machine.unwrap().path().join("runs");
        assert_eq!(fs::read_dir(runs).unwrap().count(), 0);
    }
}

#[test]
fn scheduler_probes_the_installed_launcher_in_private_state() {
    let p = Project::new();
    let untouched = p.0.join("shared");
    fs::create_dir(&untouched).unwrap();
    let run = p
        .command(env!("CARGO_BIN_EXE_kio-ci"))
        .args([
            "test",
            "run",
            "scheduler-self-test",
            "--no-history",
            "--no-live",
        ])
        .env("KIO_CI_SCHEDULE_DIR", &untouched)
        .output()
        .unwrap();
    assert!(run.status.success(), "{run:?}");
    assert_eq!(fs::read_dir(&untouched).unwrap().count(), 0);
    assert!(
        [run.stdout.as_slice(), run.stderr.as_slice()]
            .iter()
            .any(|s| String::from_utf8_lossy(s).contains("PASS scheduler-self-test")),
        "{run:?}"
    );
}

#[test]
fn workspace_selection_can_isolate_a_failure_without_running_cargo() {
    let p = Project::new();
    let list = p.test(&["list", "hygiene"], 0);
    for name in [
        "kio-rs",
        "kio-ci",
        "kio-ci-scheduler-rs",
        "kio-test-runner-rs/common",
        "kio-test-runner-rs/python",
        "kio-repl-wasm",
        "kio-gen-rs",
        "kio-prime-check-rs",
        "verification",
    ] {
        let leaf = format!("hygiene/{name}");
        assert_eq!(list.lines().filter(|l| *l == leaf).count(), 1);
        assert_eq!(p.test(&["preview", &leaf], 0).trim(), leaf);
    }
    assert_eq!(
        p.test(&["preview", "hygiene", "hygiene/kio-gen-rs"], 0),
        list
    );
    assert!(
        !p.test(&["preview", "hygiene", "--exclude=hygiene/kio-ci"], 0)
            .lines()
            .any(|l| l == "hygiene/kio-ci")
    );
}

#[cfg(unix)]
#[test]
fn scheduler_and_runner_workspaces_preserve_all_invocations() {
    use std::{env, os::unix::fs::PermissionsExt};
    let p = Project::new();
    for path in [
        "ci/infra/kio-test-runner-rs",
        "ci/infra/kio-ci-scheduler-rs",
        "verification",
        "kio-repl-wasm",
    ] {
        fs::create_dir_all(p.0.join(path)).unwrap();
    }
    for program in ["cargo", "wasm-pack"] {
        let file = format!("bin/{program}");
        p.put(
            &file,
            r#"#!/bin/sh
set -eu
test "$KIO_CI_SCHEDULE_HELD" = work,cargo,compiler
if [ "$*" = 'test --no-default-features --features python' ]; then
    test "$(python3 --version)" = 'Python 1.0.0'
fi
printf '%s %s\n' "${0##*/}" "$*" >> calls
if [ "$1" = "$FAIL" ]; then echo 'forced failure' >&2; exit 4; fi
"#,
        );
        fs::set_permissions(p.0.join(file), fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = env::join_paths(
        std::iter::once(p.0.join("bin")).chain(env::split_paths(&env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let run = |name: &str, fail: &str| {
        let mut cmd = p.command(env!("CARGO_BIN_EXE_kio-ci"));
        for key in [
            "RUSTC_WRAPPER",
            "RUSTC_WORKSPACE_WRAPPER",
            "CARGO_BUILD_RUSTC_WRAPPER",
            "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER",
        ] {
            cmd.env_remove(key);
        }
        let out = cmd
            .env("PATH", &path)
            .env("FAIL", fail)
            .env("KIO_CI_SERIALIZE_CARGO", "1")
            .env("KIO_CI_SCHEDULE_JOBS", "1")
            .env("KIO_CI_SCHEDULE_COMPILER_JOBS", "1")
            .args(["test", "run", name, "--no-history"])
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            out.status.code(),
            Some(i32::from(!fail.is_empty())),
            "{text}"
        );
        text
    };
    let calls = |dir: &str| fs::read_to_string(p.0.join(dir).join("calls")).unwrap();
    for (leaf, dir) in [
        (
            "hygiene/kio-ci-scheduler-rs",
            "ci/infra/kio-ci-scheduler-rs",
        ),
        ("hygiene/verification", "verification"),
    ] {
        run(leaf, "");
        assert_eq!(
            calls(dir),
            "cargo fmt --check\ncargo clippy --locked --all-targets -- -D warnings\ncargo test --locked\n"
        );
    }
    let group = "hygiene/kio-test-runner-rs";
    assert_eq!(
        p.test(&["preview", group], 0),
        format!("{group}/common\n{group}/python\n")
    );
    run(&format!("{group}/common"), "");
    let runners = calls("ci/infra/kio-test-runner-rs");
    let mut expected = "cargo fmt --check\n".to_string();
    for (op, tail) in [("clippy", " --all-targets -- -D warnings"), ("test", "")] {
        for host in kio_ci::toolchain::CATALOG
            .hosts()
            .map(|h| h.name)
            .chain(["dyn-load-prime"])
        {
            if op == "test" && host == "python" {
                continue;
            }
            expected.push_str(&format!(
                "cargo {op} --no-default-features --features {host}{tail}\n"
            ));
        }
    }
    assert_eq!(runners, expected);
    super::bootstrap::proof_tools(&p);
    run(&format!("{group}/python"), "");
    expected.push_str("cargo test --no-default-features --features python\n");
    assert_eq!(calls("ci/infra/kio-test-runner-rs"), expected);
    run("hygiene/kio-repl-wasm", "");
    assert_eq!(
        calls("kio-repl-wasm"),
        "cargo fmt --check\ncargo clippy --locked --all-targets -- -D warnings\ncargo test --locked\ncargo build --locked --target wasm32-unknown-unknown\nwasm-pack test --node . --lib\n"
    );
    assert!(run("hygiene/kio-ci", "clippy").contains("forced failure"));
    assert!(!calls("ci").contains("cargo test"));
}

#[cfg(unix)]
#[test]
fn proofs_receive_both_private_frontends_from_one_build() {
    use std::{env, os::unix::fs::PermissionsExt};
    let p = Project::new();
    p.distribution();
    super::bootstrap::proof_tools(&p);
    p.put(
        "bin/cargo",
        r#"#!/bin/sh
set -eu
. ./fixture-cargo.sh
test "$1 $2" = 'build --target-dir'
dest=$3
shift 3
mkdir -p "$dest/debug"
printf '%s\n' "$dest" "$*" >> calls
printf '%s' full > "$dest/debug/kio"
printf '%s' prime > "$dest/debug/kio-prime"
"#,
    );
    p.put(
        "verification/check.sh",
        r#"#!/bin/sh
set -eu
test "$1" = --compilers
test "$KIO_LEAN" = "$KIO_TOOLCHAINS_ROOT/mise/helpers/installs/http-kio-lean/bin/lean"
test "$VERUS" = "$KIO_TOOLCHAINS_ROOT/mise/helpers/installs/http-kio-verus/bin/verus"
test "$(command -v rustup)" = "$KIO_TOOLCHAINS_ROOT/cargo-manager/bin/rustup"
test "$(cat "$2")" = full
test "$(cat "$3")" = prime
printf '%s\n' "$2" "$3" > inputs
"#,
    );
    for script in ["bin/cargo", "verification/check.sh"] {
        fs::set_permissions(p.0.join(script), fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = env::join_paths(
        std::iter::once(p.0.join("bin")).chain(env::split_paths(&env::var_os("PATH").unwrap())),
    )
    .unwrap();
    for disabled in [false, true] {
        let mut cmd = p.command(env!("CARGO_BIN_EXE_kio-ci"));
        if disabled {
            cmd.env("KIO_CI_SCHEDULE", "DISABLE");
        }
        p.put("kio-rs/calls", "");
        let out = cmd
            .env("PATH", &path)
            .env("KIO_CI_SCHEDULE_READINESS", "SKIP")
            .args(["test", "run", "verify-proofs", "--no-history"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("Building kio and kio-prime"),
            "{out:?}"
        );
        let calls = fs::read_to_string(p.0.join("kio-rs/calls")).unwrap();
        let args: Vec<_> = calls.lines().collect();
        let [dir, build_args] = args.as_slice() else {
            panic!("{calls}")
        };
        let profile = "--config profile.dev.package.kio-lang.opt-level=2 --config profile.dev.package.kio-lang.debug-assertions=true --config profile.dev.package.kio-lang.overflow-checks=true --config profile.dev.package.blake3.opt-level=2";
        assert_eq!(
            *build_args,
            format!(
                "--locked --no-default-features --features surface,cli,prime --bin kio --bin kio-prime --message-format=json-render-diagnostics {profile}"
            )
        );
        assert!(dir.ends_with("/kio-rs/target/kio-corpus-tools/compilers"));
        assert_eq!(dir.contains("scratchpad/ci"), disabled);
        assert_eq!(std::path::Path::new(dir).exists(), !disabled);
        if !disabled {
            let receipt =
                fs::read(std::path::Path::new(dir).join("debug/kio-ci-build.json")).unwrap();
            let record: serde_json::Value = serde_json::from_slice(&receipt).unwrap();
            assert_eq!(record["release"], serde_json::json!(["cli", "surface"]));
            assert_eq!(
                record["test"],
                serde_json::json!(["cli", "prime", "surface"])
            );
        }
        let inputs = fs::read_to_string(p.0.join("inputs")).unwrap();
        for file in inputs.lines() {
            assert!(
                file.contains("scratchpad/ci") && !file.contains("kio-corpus-tools"),
                "{file}"
            );
            assert!(!std::path::Path::new(file).exists());
        }
    }
}

#[cfg(unix)]
#[test]
fn coverage_report_runs_the_measured_kio_with_an_uninstrumented_companion() {
    use std::{env, os::unix::fs::PermissionsExt};
    let p = Project::new();
    p.distribution();
    super::bootstrap::proof_tools(&p);
    p.put(
        ".mise/config.optional.toml",
        "[tools]\n'cargo:cargo-llvm-cov'='1.0.0'\n",
    );
    p.put(
        ".mise/mise.optional.lock",
        "[[tools.'cargo:cargo-llvm-cov']]\nversion='1.0.0'\n",
    );
    let exe = |path: &str, text: &str| {
        p.put(path, text);
        fs::set_permissions(p.0.join(path), fs::Permissions::from_mode(0o755)).unwrap();
    };
    exe(
        ".toolchains/rustup/fixture-component",
        r#"#!/bin/sh
set -eu
root="$RUSTUP_HOME/toolchains/test"
case "$*" in
  'component add llvm-tools --toolchain 1.0.0')
    dir="$root/lib/rustlib/fixture/bin"
    mkdir -p "$dir"
    for tool in llvm-cov llvm-profdata; do
      printf '%s\n' '#!/bin/sh' 'test "$*" = --version && echo LLVM' > "$dir/$tool"
      chmod +x "$dir/$tool"
    done
    echo llvm-tools-fixture > "$root/installed" ;;
  'component list --installed --toolchain 1.0.0') cat "$root/installed" ;;
  *) exit 42 ;;
esac
"#,
    );
    exe(
        ".toolchains/rustup/toolchains/test/bin/rustc",
        r#"#!/bin/sh
case "$*" in
  '--print target-libdir') echo "$RUSTUP_HOME/toolchains/test/lib/rustlib/fixture/lib" ;;
  *) echo 'rustc 1.0.0 test' ;;
esac
"#,
    );
    exe(
        ".toolchains/mise/helpers/installs/cargo-cargo-llvm-cov/bin/cargo-llvm-cov",
        r#"#!/bin/sh
set -eu
if test "$*" = "llvm-cov --version"; then echo "cargo-llvm-cov 1.0.0"; exit 0; fi
test "$CARGO" = "$RUSTUP_HOME/toolchains/test/bin/cargo"
test -f "$CARGO_HOME/bin/cargo-llvm-cov"
case "$*" in
    'llvm-cov --release show-env --export-prefix')
        test "$CARGO_LLVM_COV_SETUP" = no
        test "$LLVM_COV" = "$RUSTUP_HOME/toolchains/test/lib/rustlib/fixture/bin/llvm-cov"
        test "$LLVM_PROFDATA" = "$RUSTUP_HOME/toolchains/test/lib/rustlib/fixture/bin/llvm-profdata"
        echo "export RUSTFLAGS='-C instrument-coverage'"
        echo "export CARGO_LLVM_COV_TARGET_DIR='$CARGO_TARGET_DIR'"
        echo "export LLVM_PROFILE_FILE='$CARGO_TARGET_DIR/kio-%m.profraw'" ;;
    'llvm-cov --release report --lcov --failure-mode=any')
        printf 'SF:lib.rs\nLF:10\nLH:5\nend_of_record\n' ;;
    *) exit 75 ;;
esac
"#,
    );
    let ci = env!("CARGO_BIN_EXE_kio-ci");
    let setup = p
        .command(ci)
        .args([
            "toolchain",
            "install",
            "rust",
            "--helpers=cargo:cargo-llvm-cov",
        ])
        .output()
        .unwrap();
    assert!(setup.status.success(), "{setup:?}");
    // Cargo dispatch prefers a user-installed plugin over the verified PATH.
    exe(
        "user-home/bin/cargo-llvm-cov",
        "#!/bin/sh\necho wrong-plugin >&2\nexit 78\n",
    );
    let root = p.0.join(".toolchains/rustup/toolchains/test");
    let installed = root.join("installed");
    assert!(
        installed.is_file(),
        "coverage setup must install llvm-tools"
    );
    let check_missing = |name: &str| {
        for args in [
            &[
                "toolchain",
                "verify",
                "rust",
                "--helpers=cargo:cargo-llvm-cov",
            ][..],
            &[
                "report",
                "run",
                "kio-gen-coverage-delta",
                "--count=0",
                "--impls=js",
            ],
        ] {
            let missing = p.command(ci).args(args).output().unwrap();
            assert!(
                !missing.status.success()
                    && String::from_utf8_lossy(&missing.stderr).contains(name),
                "{args:?}: {missing:?}"
            );
            assert!(
                !p.0.join("scratchpad/reports/kio-gen-coverage-delta")
                    .exists()
            );
        }
    };
    fs::write(&installed, "rustc-fixture\n").unwrap();
    check_missing("llvm-tools");
    assert_eq!(fs::read_to_string(&installed).unwrap(), "rustc-fixture\n");
    fs::write(&installed, "llvm-tools-fixture\n").unwrap();
    let tool = root.join("lib/rustlib/fixture/bin/llvm-profdata");
    let saved = root.join("saved");
    fs::rename(&tool, &saved).unwrap();
    check_missing("llvm-profdata");
    assert!(!tool.exists());
    fs::rename(&saved, &tool).unwrap();
    exe(
        ".toolchains/rustup/toolchains/test/bin/cargo",
        r#"#!/bin/sh
set -eu
case "$*" in
    'llvm-cov '*) exec "$CARGO_HOME/bin/cargo-llvm-cov" "$@" ;;
    'build --release --locked --bin kio')
        test "$RUSTFLAGS" = '-C instrument-coverage'
        mkdir -p "$CARGO_TARGET_DIR/release"
        cp measured "$CARGO_TARGET_DIR/release/kio" ;;
    *)
        test -z "${RUSTFLAGS-}${LLVM_PROFILE_FILE-}"
        . ./fixture-cargo.sh
        mkdir -p "$3/debug"
        cp companion "$3/debug/kio-prime"
        printf '%s\n' 'unused' > "$3/debug/kio" ;;
esac
"#,
    );
    exe(
        "kio-rs/companion",
        r#"#!/bin/sh
set -eu
if test "$1" = --version; then echo uninstrumented; exit 0; fi
test "$1 $2" = '--no-cache build'
mkdir __kio_roundtrip_target
printf '{"package":"demo","root":"%s","warnings":[],"operational":{}}\n' "$PWD" >"$KIO_DEBUG_CORPUS_WARNING_REPORT"
"#,
    );
    exe(
        "kio-rs/measured",
        r#"#!/bin/sh
set -eu
echo profile > "$LLVM_PROFILE_FILE"
case "$*" in
    --version) echo measured; exit 0 ;;
    'fmt --check workdir') exit 0 ;;
    'debug kio-prime-roundtrip-package '*) cat "$3"; exit 0 ;;
    '--no-cache build __kio_roundtrip_target __kio_roundtrip_prime '*)
        mkdir __kio_roundtrip_target __kio_roundtrip_prime
        cp demo.* __kio_roundtrip_prime/ ;;
    check|'--no-cache check') ;;
    *) echo "unexpected: $*" >&2; exit 7 ;;
esac
printf '{"package":"demo","root":"%s","warnings":[],"operational":{}}\n' "$PWD" >"$KIO_DEBUG_CORPUS_WARNING_REPORT"
"#,
    );
    p.put("ci/infra/kio-test-runner-rs/Cargo.toml", "");
    exe(
        "bin/cargo",
        "#!/bin/sh\nset -eu\nmkdir -p \"$3/debug\"\ntouch \"$3/debug/kio-test-runner-js\"\n",
    );
    let put = |file, data| {
        p.put(
            &format!("test-data/goldens/00_success/example/{file}"),
            data,
        )
    };
    put("workdir/demo.pkg.kio", "build {\n target js {\n }\n}\n");
    put("expected.exit", "0\n");
    put("expected.stdout", "measured\nuninstrumented\n");
    put("expected.stderr", "");
    put(
        "run.sh",
        "set -eu\n\"$KIO_BIN\" --version\nkio-prime --version\n",
    );
    let path = env::join_paths(
        std::iter::once(p.0.join("bin")).chain(env::split_paths(&env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let out = p
        .command(ci)
        .args([
            "report",
            "run",
            "kio-gen-coverage-delta",
            "--count=0",
            "--impls=js",
            "--keep-work",
        ])
        .env("PATH", path)
        .env("KIO_PRIME_BIN", "ignored")
        .env("CARGO_HOME", p.0.join("user-home"))
        .env("CARGO", "unrelated")
        .env("CARGO_LLVM_COV_SETUP", "yes")
        .env("LLVM_COV", "unrelated")
        .env("LLVM_PROFDATA", "unrelated")
        .env("KIO_CI_SCHEDULE_READINESS", "SKIP")
        .output()
        .unwrap();
    let evidence = fs::read_dir(p.0.join("scratchpad/reports/kio-gen-coverage-delta"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let logs = ["show-env.log", "baseline-goldens.log", "compiler-build.log"]
        .map(|file| fs::read_to_string(evidence.join(file)).unwrap_or_default());
    assert!(out.status.success(), "{out:?}\n{logs:?}");
    assert!(logs[1].contains("Selected 2 checks."), "{}", logs[1]);
    let summary = String::from_utf8(out.stdout).unwrap();
    assert_eq!(
        summary.matches("5 of 10 lines (50.0000%)").count(),
        2,
        "{summary}"
    );
    assert!(summary.contains("+0.0000 percentage points"), "{summary}");
}

#[cfg(unix)]
#[test]
fn compiler_checks_inventory_manual_reduced_features_and_private_binaries() {
    use std::{env, os::unix::fs::PermissionsExt};
    let p = Project::new();
    p.distribution();
    let root = &p.0;
    let baseline = inventory();
    p.baseline_index();
    p.put("baselines", &baseline);
    p.put("docs/page.md", "page");
    p.put("kio-rs/src/lib.rs", "source");
    p.put("kio-rs/.gitignore", "/manual/\n/src/ignored.rs\n");
    p.git(&["add", "--", "kio-rs", "docs"]);
    p.git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "-qm",
        "fixture",
    ]);
    for (tool, script) in [
        (
            "node",
            r#"test "$1" = src/backends/js/value_runtime.test.mjs"#,
        ),
        ("rg", r#"exit "$RG_RESULT""#),
        (
            "cargo",
            r#"
printf '%s\n' "$*" >> calls
. ./fixture-cargo.sh
if test "${REQUIRE_OFFLINE:-0}" = 1; then test "$CARGO_NET_OFFLINE" = true; fi
case "$1" in
  publish) exit 37 ;;
  build)
    test "$KIO_CI_SCHEDULE_HELD" = work,cargo,compiler
    test "$2" = --target-dir
    mkdir -p "$3/debug"
    printf '%s\n' '#!/bin/sh' 'test "$*" = "debug baselines" || exit 9' 'cat ../baselines' > "$3/debug/kio"
    cp "$3/debug/kio" "$3/debug/kio-prime"
    chmod +x "$3/debug/kio" "$3/debug/kio-prime"
    ;;
  test)
    test "$CARGO_BUILD_JOBS" = 3 || exit 18
    test -x "$KIO_DEBUG_TEST_KIO_BIN" && test -x "$KIO_DEBUG_TEST_KIO_PRIME_BIN" || exit 8
    test "$KIO_DEBUG_TEST_KIO_BIN" != "$KIO_DEBUG_TEST_KIO_PRIME_BIN"
    printf '%s' "$KIO_DEBUG_TEST_KIO_BIN" > copy
    ;;
  run)
    case "$*" in
      *--write) mkdir -p manual; touch manual/index.tsv manual/payload.tar.gz-concat ;;
      *) test "$*" = "run --example pack_manual -- --check-package $PWD/target/package/kio-lang-0.0.7.crate" ;;
    esac
    ;;
  package)
    if test "$2" = --list; then
      printf '%s\n' Cargo.toml Cargo.toml.orig .cargo_vcs_info.json src/lib.rs manual/index.tsv manual/payload.tar.gz-concat
      cat ../extras
    else
      test "$*" = "package --locked --no-verify --allow-dirty" || test "${REQUIRE_OFFLINE:-0}" = 1
    fi
    ;;
  metadata)
    test "$2" = --no-deps || test "$3" = --no-deps || test "$4" = --no-deps
    printf '{"target_directory":"%s/target","packages":[{"name":"kio-lang","version":"0.0.7"}]}' "$PWD"
    ;;
  check) test "$CARGO_ENCODED_RUSTFLAGS" = "$(printf '%s\037%s' -Cdebuginfo=0 -Dwarnings)" ;;
esac"#,
        ),
    ] {
        let path = format!("bin/{tool}");
        p.put(&path, &format!("#!/bin/sh\nset -eu\n{script}\n"));
        fs::set_permissions(root.join(path), fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = env::join_paths(
        std::iter::once(root.join("bin")).chain(env::split_paths(&env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let run_with_memory = |rg: &str, expected: i32, memory: &str| {
        let mut cmd = p.command(env!("CARGO_BIN_EXE_kio-ci"));
        for key in [
            "RUSTC_WRAPPER",
            "RUSTC_WORKSPACE_WRAPPER",
            "CARGO_BUILD_RUSTC_WRAPPER",
            "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER",
        ] {
            cmd.env_remove(key);
        }
        let out = cmd
            .env("RG_RESULT", rg)
            .env("PATH", &path)
            .env("CARGO_ENCODED_RUSTFLAGS", "-Cdebuginfo=0")
            .env("KIO_CI_SCHEDULE_JOBS", "1")
            .env("KIO_CI_SCHEDULE_COMPILER_JOBS", "1")
            .env("CARGO_BUILD_JOBS", "3")
            .args(["test", "run", "--no-history", memory, "hygiene/kio-rs"])
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.status.code(), Some(expected), "{text}");
        text
    };
    p.put("extras", "");
    assert!(run_with_memory("1", 0, "--memory=low").contains("ordinary Cargo test profile"));
    let low = fs::read_to_string(root.join("kio-rs/calls")).unwrap();
    assert_eq!(
        low.lines()
            .filter(|line| line.starts_with("test "))
            .collect::<Vec<_>>(),
        [
            "test --all-features --config profile.test.debug-assertions=true --config profile.test.overflow-checks=true"
        ]
    );
    p.put("kio-rs/calls", "");
    let run = |rg, expected| run_with_memory(rg, expected, "--memory=normal");
    assert!(run("1", 0).contains("opt-level 2 for kio-lang"));
    let calls = fs::read_to_string(root.join("kio-rs/calls")).unwrap();
    assert_eq!(calls.lines().filter(|l| l.starts_with("build ")).count(), 1);
    assert_eq!(
        calls
            .lines()
            .filter(|line| line.starts_with("test "))
            .collect::<Vec<_>>(),
        [
            "test --all-features --config profile.test.package.kio-lang.opt-level=2 --config profile.test.debug-assertions=true --config profile.test.overflow-checks=true"
        ]
    );
    let copy = fs::read_to_string(root.join("kio-rs/copy")).unwrap();
    assert!(!std::path::Path::new(&copy).exists());
    let reduced = calls
        .lines()
        .filter(|l| l.starts_with("check "))
        .collect::<Vec<_>>();
    assert_eq!(
        reduced,
        [
            "check --no-default-features --all-targets",
            "check --no-default-features --features surface --all-targets",
            "check --no-default-features --features prime --all-targets",
            "check --no-default-features --features prime,cli --all-targets",
            "check --no-default-features --features prime,cli,parallel --all-targets",
            "check --no-default-features --features repl-core --all-targets",
        ]
    );
    // The release entry point shares the inventory guard. The fake Cargo
    // exits with a distinctive status on a simulated publication failure.
    let package = |args: &[&str], expected: i32| {
        p.put("kio-rs/calls", "");
        let mut cmd = p.command(env!("CARGO_BIN_EXE_kio-ci"));
        for key in [
            "RUSTC_WRAPPER",
            "RUSTC_WORKSPACE_WRAPPER",
            "CARGO_BUILD_RUSTC_WRAPPER",
            "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER",
        ] {
            cmd.env_remove(key);
        }
        let out = cmd
            .env("PATH", &path)
            .env_remove("CARGO_NET_OFFLINE")
            .env(
                "REQUIRE_OFFLINE",
                if args.contains(&"--offline") || args.contains(&"--frozen") {
                    "1"
                } else {
                    "0"
                },
            )
            .current_dir(root.join("kio-rs"))
            .args(["exec", "package-kio"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(expected), "{out:?}");
        fs::read_to_string(root.join("kio-rs/calls")).unwrap()
    };
    for arg in [
        "--manifest-path=elsewhere",
        "--workspace",
        "--package",
        "--exclude=other",
        "-pother",
        "-vpother",
    ] {
        assert!(package(&["package", arg], 2).is_empty());
    }
    for flag in ["--offline", "--frozen"] {
        let calls = package(&["package", flag, "--no-verify"], 0);
        assert_eq!(
            calls,
            format!(
                "run --locked --example pack_manual -- --write\npackage --list --allow-dirty --locked\npackage {flag} --no-verify --allow-dirty\n"
            )
        );
    }
    let calls = package(&["publish", "--dry-run", "--locked", "--allow-dirty"], 37);
    assert!(calls.ends_with("publish --dry-run --locked --allow-dirty\n"));
    for name in ["src/new.rs", "src/ignored.rs", "src/[l]ib.rs"] {
        p.put(&format!("kio-rs/{name}"), "untracked");
        p.put("extras", &format!("{name}\n"));
        assert_eq!(package(&["package", "--allow-dirty"], 1).lines().count(), 2);
    }
    std::os::unix::fs::symlink("lib.rs", root.join("kio-rs/src/link.rs")).unwrap();
    p.git(&["add", "kio-rs/src/link.rs"]);
    p.git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "-qm",
        "symlink",
    ]);
    p.put("extras", "src/link.rs\n");
    assert_eq!(package(&["package"], 1).lines().count(), 2);
    p.put("extras", "");
    for name in ["docs/page.md", "kio-rs/src/lib.rs"] {
        p.git(&["mv", name, "renamed"]);
        assert!(package(&["package"], 1).is_empty());
        p.git(&["mv", "renamed", name]);
    }
    p.put("kio-rs/src/lib.rs", "dirty");
    assert!(package(&["package", "--allow-dirty"], 1).is_empty());
    p.put("kio-rs/src/lib.rs", "source");
    fs::remove_file(root.join("kio-rs/src/lib.rs")).unwrap();
    assert!(package(&["publish", "--dry-run"], 1).is_empty());
    p.put("kio-rs/src/lib.rs", "source");
    assert!(run("0", 1).contains("negative feature gates"));
    assert!(run("2", 1).contains("rg tests failed"));
    p.put("kio-rs/src/ignored.rs", "ignored");
    p.put("extras", "src/ignored.rs\n");
    assert!(run("1", 1).contains("untracked package source"));
    p.put("extras", "");
    p.put("docs/page.md", "dirty");
    assert!(package(&["package"], 1).is_empty());
    assert!(run("1", 1).contains("uncommitted changes"));
    p.put("docs/page.md", "page");
    p.put("baselines", "");
    assert!(run("1", 1).contains("compiler did not report"));
}

#[cfg(unix)]
#[test]
fn compiler_consumers_share_one_snapshot_and_report_their_own_failures() {
    use std::{env, os::unix::fs::PermissionsExt};
    let p = Project::new();
    p.distribution();
    p.put(
        "kio-rs/fake",
        r#"#!/bin/sh
set -eu
case "$*" in
  "debug builtin-docs") printf 'reference\n' ;;
  "debug tokens "*) test "$(cat "$3")" != broken; cat "$3"; printf '\n' ;;
  "check other.kio") test -f other.kio && test ! -f example/part.kio ;;
  "check example/part.kio") test -f example/part.kio && test ! -f other.kio ;;
  "fmt --check example/part.kio") grep -q '^mod example/part;' example/part.kio ;;
  "fmt --check other.kio") grep -q '^mod other;' other.kio ;;
  "doc check") test -f docs.pkg.kio ;;
  "doc fmt --check") test ! -f stale ;;
  "fmt --check ./-leading space.kio"|"fmt --check ./docs/docs.pkg.kio") exit 0 ;;
  "fmt --check ./invalid.kio") exit 11 ;;
  "fmt --check ./stale.kio") exit 60 ;;
  "build rust")
    test ! -e out
    test -z "${KIO_DEBUG_TYPED_CACHE_ROOT:-}"
    mkdir -p out/rust/src
    name=$(cat fixture)
    log="$COLD_BUILDS/$name"
    echo "$name" > out/rust/src/lib.rs
    if test -f drift && test -f "$log"; then echo drift >> out/rust/src/lib.rs; fi
    echo build >> "$log" ;;
  *) echo "unexpected invocation: $*" >&2; exit 99 ;;
esac
"#,
    );
    p.put("docs/guides/builtin-modules.md", "reference\n");
    p.put("docs/docs.pkg.kio", "pkg docs;");
    p.put(
        "README.md",
        "~~~kio\nmod example/part;\n~~~\n~~~kio\nmod other;\n~~~\n",
    );
    let fixtures = ["alpha", "beta", "gamma", "delta"];
    p.put(
        "test-data/meta/goldens.toml",
        &format!(
            "loader-smoke = ['alpha']\ncache-isolation = 'beta'\nrust-output = {fixtures:?}\ncompare-kio-prime = []\n"
        ),
    );
    for case in fixtures {
        let dir = format!("test-data/goldens/00_success/{case}/workdir");
        p.put(&format!("{dir}/fixture"), case);
        p.put(&format!("{dir}/out/rust/src/lib.rs"), "untouched");
    }
    p.put(
        "bin/cargo",
        r#"#!/bin/sh
set -eu
. ./fixture-cargo.sh
case "$1" in
  build)
    test "$KIO_CI_SCHEDULE_HELD" = work,cargo,compiler
    echo build >> calls
    if test -f fail-build; then echo 'could not build tools' >&2; exit 1; fi
    mkdir -p "$3/debug"
    for tool in kio kio-prime; do
        cp fake "$3/debug/$tool"
        chmod +x "$3/debug/$tool"
    done ;;
  test)
    test "$*" = 'test --test lsp_smoke'
    test -x "$KIO_DEBUG_TEST_KIO_BIN"
    printf '%s' "$KIO_DEBUG_TEST_KIO_BIN" > cli ;;
  *) exit 90 ;;
esac
"#,
    );
    fs::set_permissions(p.0.join("bin/cargo"), fs::Permissions::from_mode(0o755)).unwrap();
    for name in ["-leading space.kio", "test-data/skipped.kio"] {
        p.put(name, "");
    }
    p.git(&["add", "--", "."]);
    let path = env::join_paths(
        std::iter::once(p.0.join("bin")).chain(env::split_paths(&env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let run = |action: &str, code| {
        let mut cmd = p.command(env!("CARGO_BIN_EXE_kio-ci"));
        cmd.args([
            "test",
            action,
            "builtin-docs",
            "fmt-canonical-tree",
            "lsp-tests",
            "rust-output-determinism",
            "docs",
        ]);
        if action == "run" {
            cmd.args(["--no-history", "--no-live"]);
        }
        let out = cmd
            .env("PATH", &path)
            .env("COLD_BUILDS", &p.0)
            .env("KIO_CI_SCHEDULE_JOBS", "3")
            .env("KIO_CI_SCHEDULE_COMPILER_JOBS", "1")
            .env("KIO_CI_SCHEDULE_READINESS", "SKIP")
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.status.code(), Some(code), "{text}");
        text
    };
    let calls = p.0.join("kio-rs/calls");
    run("preview", 0);
    assert!(!calls.exists());
    let success = run("run", 0);
    assert!(success.contains("2 canonical"), "{success}");
    assert_eq!(fs::read_to_string(&calls).unwrap(), "build\n");
    let exe = fs::read_to_string(p.0.join("kio-rs/cli")).unwrap();
    assert!(!std::path::Path::new(&exe).exists());
    for name in fixtures {
        let path = p.0.join(name);
        assert_eq!(fs::read_to_string(&path).unwrap(), "build\nbuild\n");
        fs::remove_file(path).unwrap();
        let original = format!("test-data/goldens/00_success/{name}/workdir/out/rust/src/lib.rs");
        assert_eq!(fs::read_to_string(p.0.join(original)).unwrap(), "untouched");
    }
    p.put("test-data/goldens/00_success/beta/workdir/drift", "");
    p.put("README.md", "~~~kio\n// incomplete\n~~~\n");
    p.put("docs/stale", "");
    p.put("stale.kio", "");
    p.put("invalid.kio", "");
    p.git(&["add", "--", "stale.kio", "invalid.kio"]);
    p.put("docs/guides/builtin-modules.md", "wrong\n");
    let errors = run("run", 1);
    for expected in [
        "PASS lsp-tests",
        "README.md:1: Kio example needs a complete module declaration",
        "kio doc fmt --check failed",
        "beta: out/rust/src/lib.rs changed between cold builds at line 2",
        "non-canonical tracked source: stale.kio",
        "kio fmt --check invalid.kio failed",
        "builtin-modules.md is stale",
    ] {
        assert!(errors.contains(expected), "{errors}");
    }
    p.put("kio-rs/fail-build", "");
    let failure = run("run", 1);
    assert!(!failure.contains("compiler-artifact"), "{failure}");
    assert!(!failure.contains("Building kio and kio-prime"), "{failure}");
    assert_eq!(
        failure.matches("could not build tools").count(),
        6,
        "{failure}"
    );
    assert_eq!(fs::read_to_string(calls).unwrap(), "build\nbuild\nbuild\n");
    fs::remove_file(p.0.join("kio-rs/fail-build")).unwrap();
    let snapshots = |args: &[&str], code| {
        let out = p
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .env("PATH", &path)
            .env("KIO_CI_SCHEDULE_READINESS", "SKIP")
            .args(["test", "snapshots"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code), "{out:?}");
    };
    let docs = p.0.join("docs/guides/builtin-modules.md");
    snapshots(&["builtin-docs"], 1);
    assert!(
        !p.0.join("kio-rs/kio-rs").exists(),
        "Cargo wrote to a nested target"
    );
    assert_eq!(fs::read(&docs).unwrap(), b"wrong\n");
    snapshots(&["builtin-docs", "-u"], 0);
    assert_eq!(fs::read(&docs).unwrap(), b"reference\n");
    for name in ["a case", "b", "c"] {
        let relative = format!("test-data/highlight-corpus/{name}");
        p.put(&format!("{relative}/source.kio"), name);
        p.put(&format!("{relative}/expected.tokens.json"), "old");
    }
    let bytes = |name: &str| {
        fs::read(p.0.join(format!(
            "test-data/highlight-corpus/{name}/expected.tokens.json"
        )))
        .unwrap()
    };
    snapshots(&["highlight-tokens", "unmatched"], 2);
    snapshots(&["highlight-tokens", "-u", "--typo"], 2);
    snapshots(&["highlight-tokens", "a case"], 1);
    assert_eq!(bytes("a case"), b"old");
    snapshots(&["highlight-tokens", "--update-expected", "a case", "b"], 0);
    assert_eq!(bytes("a case"), b"a case\n");
    assert_eq!(bytes("b"), b"b\n");
    assert_eq!(bytes("c"), b"old");
    snapshots(&["highlight-tokens", "a case", "b"], 0);
    p.put("test-data/highlight-corpus/a case/source.kio", "change");
    p.put("test-data/highlight-corpus/c/source.kio", "broken");
    snapshots(&["highlight-tokens", "-u"], 1);
    assert_eq!(bytes("a case"), b"a case\n");
    assert_eq!(bytes("c"), b"old");
}

#[cfg(unix)]
#[test]
fn corpus_builds_just_the_required_tools_and_shares_the_compiler_pair() {
    use std::{env, os::unix::fs::PermissionsExt};
    let p = Project::new();
    p.distribution();
    let id = "goldens/00_success/library";
    let put = |file: &str, text: &str| p.put(&format!("test-data/{id}/{file}"), text);
    put("expected.exit", "0\n");
    put("expected.stdout", "");
    put("expected.stderr", "");
    put("COMPARE_KIO_PRIME", "");
    put("workdir/one.pkg.kio", "build {\n target js {\n }\n}\n");
    p.put("docs/guides/builtin-modules.md", "guide\n");
    let compiler = super::golden_compiler(
        "one",
        r#"
case "$*" in
    'debug builtin-docs') echo guide ;;
    test) echo "$0" > "$TRACE_TOOL" ;;
    'debug build-output-plan '*)
       printf '[{"package_root":"%s","target":"js","backend":"js","baseline":"es2020","output_dir":"%s/out/js/","namespace":"one"}]\n' "$PWD" "$PWD" ;;
    'build js') mkdir -p out/js; echo item > out/js/value ;;
    *) echo "unexpected command: $*" >&2; exit 8 ;;
esac
"#,
    );
    p.put("kio-rs/fake", &format!("#!/bin/sh\nset -eu\n{compiler}"));
    p.put(
        "bin/cargo",
        r#"#!/bin/sh
set -eu
. ./fixture-cargo.sh
test "$1 $2" = 'build --target-dir'
test "$4 $5 $6 $7" = '--locked --no-default-features --features surface,cli,prime'
mkdir -p "$3/debug"
for file in kio kio-prime; do
    cp fake "$3/debug/$file"
    chmod +x "$3/debug/$file"
done
echo "$3" >> calls
"#,
    );
    fs::set_permissions(p.0.join("bin/cargo"), fs::Permissions::from_mode(0o755)).unwrap();
    let path = env::join_paths(
        std::iter::once(p.0.join("bin")).chain(env::split_paths(&env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let run = |disabled: bool| {
        let mut cmd = p.command(env!("CARGO_BIN_EXE_kio-ci"));
        if disabled {
            cmd.env("KIO_CI_SCHEDULE", "DISABLE");
        }
        let out = cmd
            .env("TRACE_TOOL", p.0.join("tool"))
            .env("PATH", &path)
            .env("KIO_CI_SCHEDULE_READINESS", "SKIP")
            .args([
                "test",
                "run",
                "builtin-docs",
                id,
                "--impls=js",
                "--no-history",
                "--no-live",
            ])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        let tool = fs::read_to_string(p.0.join("tool")).unwrap();
        assert!(!std::path::Path::new(tool.trim_end()).exists());
    };
    run(false);
    run(true);
    let log = fs::read_to_string(p.0.join("kio-rs/calls")).unwrap();
    let dirs = log.lines().collect::<Vec<_>>();
    assert_eq!(dirs.len(), 2, "{log}");
    assert!(dirs[0].ends_with("kio-rs/target/kio-corpus-tools/compilers"));
    assert!(!dirs[0].contains("scratchpad/ci"));
    assert!(dirs[1].contains("scratchpad/ci"));
    assert!(!std::path::Path::new(dirs[1]).exists());
}

#[cfg(unix)]
fn inventory() -> String {
    kio_ci::toolchain::CATALOG
        .hosts()
        .flat_map(|host| {
            host.baselines.iter().map(move |b| {
                format!(
                    "{}\t{}\t{}\n",
                    host.name,
                    b.name,
                    b.execution.javascript().map_or("-", |js| js.edition)
                )
            })
        })
        .collect::<String>()
}

#[cfg(unix)]
#[test]
fn portability_keeps_cargo_scope_and_checks_each_output_even_on_success() {
    use std::{env, os::unix::fs::PermissionsExt};
    let p = Project::new();
    p.baseline_index();
    p.put("baselines", &inventory());
    p.put(
        "bin/cargo",
        r#"#!/bin/sh
set -eu
printf '%s\n' "$*" >> "$CONTROL/calls"
case "$1" in
    test) exit 0 ;;
    build)
        test "$2" = --target-dir
        test "$4 $5" = "--bin kio"
        test "$#" -eq 5
        mkdir -p "$3/debug"
        cp fake "$3/debug/kio"
        chmod +x "$3/debug/kio"
        ;;
    *) exit 19 ;;
esac
"#,
    );
    fs::set_permissions(p.0.join("bin/cargo"), fs::Permissions::from_mode(0o755)).unwrap();
    p.put(
        "kio-rs/fake",
        r#"#!/bin/sh
set -eu
test "$KIO_CI_SCHEDULE_HELD" = work,compiler
echo "$*" >> "$CONTROL/calls"
case "$*" in
    "debug baselines") cat "$CONTROL/baselines" ;;
    "init smoke") mkdir src && touch src/main.kio ;;
    check) test -f src/main.kio ;;
    test) if test -f "$CONTROL/fail"; then echo "law failed" >&2; exit 50; fi ;;
    build)
        sed -n 's/.*target \([a-z]*\) {.*/\1/p' smoke.pkg.kio > targets
        while read -r name; do
            mkdir -p "out/$name"
            if test "$name" != "$SKIP"; then touch "out/$name/.kio-generated"; fi
        done < targets ;;
    *) exit 29 ;;
esac
"#,
    );
    let path = env::join_paths(
        std::iter::once(p.0.join("bin")).chain(env::split_paths(&env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let run = |ids: &[&str], skip: &str, code| {
        p.put("calls", "");
        let out = p
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .args(["test", "run", "--no-history", "--no-live"])
            .args(ids)
            .env("KIO_CI_SCHEDULE_COMPILER_JOBS", "1")
            .env("KIO_CI_SCHEDULE_JOBS", "1")
            .env("KIO_CI_SCHEDULE_READINESS", "SKIP")
            .env("PATH", &path)
            .env("CONTROL", &p.0)
            .env("SKIP", skip)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code), "{out:?}");
        (
            fs::read_to_string(p.0.join("calls")).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        )
    };
    assert_eq!(run(&["compiler-library"], "", 0).0, "test --lib\n");
    assert_eq!(run(&["compiler-tests"], "", 0).0, "test\n");
    let (calls, _) = run(&["compiler-smoke"], "", 0);
    assert!(
        calls.ends_with("--bin kio\ndebug baselines\ninit smoke\ncheck\ntest\nbuild\n"),
        "{calls}"
    );
    assert!(
        run(&["compiler-smoke"], "swift", 1)
            .1
            .contains("no marked output for swift")
    );
    let case = "test-data/goldens/00_success/direct";
    for file in [
        "run.check-only",
        "expected.stdout",
        "expected.stderr",
        "workdir/demo.pkg.kio",
        "workdir/src/main.kio",
    ] {
        p.put(&format!("{case}/{file}"), "");
    }
    p.put(&format!("{case}/expected.exit"), "0");
    let (calls, _) = run(&["compiler-smoke", "golden-compile/direct"], "", 0);
    assert_eq!(
        calls
            .lines()
            .filter(|line| line.starts_with("build --target-dir"))
            .count(),
        1,
        "{calls}"
    );
    assert_eq!(
        calls.lines().filter(|line| *line == "check").count(),
        2,
        "{calls}"
    );
    p.put("fail", "");
    let (calls, err) = run(&["compiler-smoke"], "", 1);
    assert!(err.contains("law failed"), "{err}");
    assert!(calls.ends_with("check\ntest\n"));
}

#[cfg(unix)]
#[test]
fn editor_refresh_uses_the_active_launcher_or_bootstraps_once() {
    use std::{os::unix::fs::PermissionsExt, path::Path};
    let p = Project::new();
    let hook = ".devcontainer/refresh-kio.sh";
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join(hook);
    p.put(hook, &fs::read_to_string(&path).unwrap());
    p.put("kio-rs/Cargo.toml", "");
    for script in ["on-create.sh", "update-content.sh", "post-attach.sh"] {
        let file = format!(".devcontainer/{script}");
        p.put(
            &file,
            &fs::read_to_string(path.parent().unwrap().join(script)).unwrap(),
        );
    }
    p.put(
        "ci/bootstrap.sh",
        r#"test -z "$KIO_DEVCONTAINER_CI" || exit 19
echo ready >> bootstraps
printf '%s\n' "$PWD/test launcher"
"#,
    );
    p.put(
        "test launcher",
        r#"#!/bin/sh
case "$*" in
  'toolchain install --minimal') echo install >> setup; exit "${INSTALL_EXIT:-0}" ;;
  'toolchain env --minimal --format=sh')
    echo env >> setup
    if test "${ENV_EXIT:-0}" != 0; then echo 'missing toolchain snapshot' >&2; fi
    echo 'export CHECKED_RUST=1'
    exit "${ENV_EXIT:-0}" ;;
esac
test "$CHECKED_RUST" = 1 && test -f Cargo.toml || exit 20
printf '%s\n' "$@" >> ../invocations
exit "$RESULT"
"#,
    );
    let launcher = p.0.join("test launcher");
    fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755)).unwrap();
    for code in [0, 27] {
        let mut cmd = p.command("sh");
        cmd.arg(hook).env("RESULT", code.to_string());
        if code != 0 {
            cmd.env("KIO_DEVCONTAINER_CI", &launcher);
        }
        let output = cmd.output().unwrap();
        assert_eq!(output.status.code(), Some(code), "{output:?}");
    }
    assert_eq!(
        fs::read_to_string(p.0.join("bootstraps")).unwrap(),
        "ready\n"
    );
    assert_eq!(
        fs::read_to_string(p.0.join("invocations")).unwrap(),
        "exec\ncargo\nbuild\n--bin\nkio\n".repeat(2)
    );
    p.put("invocations", "");
    p.put("setup", "");
    let invoke = |script: &str, install: &str, export: &str, expected| {
        let out = p
            .command("sh")
            .arg(format!(".devcontainer/{script}.sh"))
            .env("KIO_DEVCONTAINER_VSIX", p.0.join("absent.vsix"))
            .env("INSTALL_EXIT", install)
            .env("ENV_EXIT", export)
            .env("RESULT", "0")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(expected), "{out:?}");
        String::from_utf8(out.stderr).unwrap()
    };
    invoke("on-create", "21", "0", 21);
    let refresh = invoke("update-content", "0", "22", 22);
    assert!(!refresh.contains("sh .devcontainer/update-content.sh"));
    assert!(fs::read(p.0.join("invocations")).unwrap().is_empty());
    invoke("on-create", "0", "0", 0);
    let log = |name: &str| fs::read_to_string(p.0.join(name)).unwrap();
    assert_eq!(log("setup"), "install\ninstall\nenv\ninstall\nenv\n");
    assert_eq!(log("invocations"), "exec\ncargo\nfetch\n");

    p.put("setup", "");
    p.put("invocations", "");
    let error = invoke("post-attach", "0", "23", 23);
    assert!(error.contains("missing toolchain snapshot"), "{error}");
    assert!(
        error.contains("sh .devcontainer/update-content.sh"),
        "{error}"
    );
    assert_eq!(log("setup"), "env\n");
    assert!(log("invocations").is_empty());
    invoke("update-content", "0", "0", 0);
    invoke("post-attach", "0", "0", 0);
    assert_eq!(log("bootstraps"), "ready\n".repeat(7));
    assert_eq!(log("setup"), "env\ninstall\nenv\nenv\n");
    assert_eq!(
        log("invocations"),
        "exec\ncargo\nbuild\n--bin\nkio\n".repeat(2)
    );
}
