//! The compiler can be called from an arbitrary descendant in another
//! directory. Exercise the installed executable, including paths with spaces.
use super::{Command, Room, env, fs};
use kio_ci::proxy;
use std::path::{Path, PathBuf};

const LAUNCHER: &str = env!("CARGO_BIN_EXE_kio-ci");

fn install(room: &Room, compiler: &Path, prime: bool) -> PathBuf {
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    proxy::install(
        &room.dir.join("bin"),
        Path::new(LAUNCHER),
        checkout,
        compiler,
        prime,
    )
    .unwrap()
}

fn command(room: &Room, tool: &Path) -> Command {
    let mut cmd = Command::new(tool);
    for (k, _) in env::vars_os() {
        if k.to_string_lossy().starts_with("KIO_") {
            cmd.env_remove(k);
        }
    }
    let warnings = room.dir.join("warnings");
    fs::create_dir_all(&warnings).unwrap();
    cmd.current_dir(&room.dir)
        .env("KIO_CI_SCHEDULE_DIR", room.dir.join("permits"))
        .env("KIO_CI_SCHEDULE_COMPILER_JOBS", "1")
        .env("KIO_TEST_WARNING_DIR", warnings)
        .env("KIO_TEST_WARNING_CASE", &room.dir);
    cmd
}

// The Rust test harness accepts 'test --exact proxy::test' as a filter for this
// function. It supplies a portable stand-in for a compiler returning 50.
#[test]
fn test() {
    if let Ok(status) = env::var("KIO_FIXTURE_STATUS") {
        assert_eq!(env::var("KIO_CI_SCHEDULE_HELD").unwrap(), "compiler");
        assert_eq!(env::var("KIO_DEBUG_CORPUS_WARNING_SCOPE").unwrap(), "full");
        std::process::exit(status.parse().unwrap());
    }
}

#[test]
fn requires_an_actual_test_in_the_right_package_with_the_expected_outcome() {
    let room = Room::new();
    let exe = install(&room, &env::current_exe().unwrap(), false);
    for sub in ["original", "copy", "other", "wrong", "scope"] {
        fs::create_dir(room.dir.join(sub)).unwrap();
    }
    let law = room.dir.join("original/one.kio");
    fs::write(&law, "equiv sample { () == () }").unwrap();
    fs::copy(&law, room.dir.join("copy/one.kio")).unwrap();
    fs::write(room.dir.join("wrong/one.kio"), "equiv other { () == () }").unwrap();
    fs::write(room.dir.join("sources"), format!("{}\n", law.display())).unwrap();
    for dir in ["package", "stale"] {
        let root = room.dir.join(dir);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("app.pkg.kio"), "pkg app;").unwrap();
    }
    fs::copy(&law, room.dir.join("package/src/one.kio")).unwrap();
    fs::copy(&law, room.dir.join("stale/one.kio")).unwrap();
    let scope = room.dir.join("scope");
    let marker = scope.join("discharged");
    for (dir, expected, actual, mark) in [
        ("original", 0, 0, true),
        ("other", 0, 0, false),
        ("wrong", 0, 0, false),
        ("package", 0, 0, true),
        ("stale", 0, 0, false),
        ("copy", 0, 0, true),
        ("copy", 50, 0, false),
        ("original", 0, 50, false),
        ("original", 50, 50, true),
    ] {
        fs::write(
            scope.join("inputs"),
            format!(
                "{}\n{}\n{expected}\n",
                room.dir.join("original").display(),
                room.dir.join("sources").display()
            ),
        )
        .unwrap();
        let out = command(&room, &exe)
            .current_dir(room.dir.join(dir))
            .env("KIO_TEST_EQUIV_SCOPE", &scope)
            .env("KIO_FIXTURE_STATUS", actual.to_string())
            .args(["test", "--exact", "proxy::test"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(actual), "{out:?}");
        assert_eq!(marker.exists(), mark, "{dir} {actual} {out:?}");
        if mark {
            fs::remove_file(&marker).unwrap();
        }
    }
    fs::write(
        scope.join("inputs"),
        format!(
            "{}\n{}\n0\n",
            room.dir.join("original").display(),
            room.dir.join("sources").display()
        ),
    )
    .unwrap();
    let copied = |relative: &str, expected: bool| {
        let source = room.dir.join("original").join(relative);
        fs::create_dir_all(source.parent().unwrap()).unwrap();
        fs::copy(&law, &source).unwrap();
        fs::write(room.dir.join("sources"), format!("{}\n", source.display())).unwrap();
        let out = command(&room, &exe)
            .current_dir(room.dir.join("package"))
            .env("KIO_TEST_EQUIV_SCOPE", &scope)
            .env("KIO_FIXTURE_STATUS", "0")
            .args(["test", "--exact", "proxy::test"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(marker.exists(), expected, "{relative} {out:?}");
        if expected {
            fs::remove_file(&marker).unwrap();
        }
    };
    fs::write(room.dir.join("original/app.pkg.kio"), "pkg app;").unwrap();
    fs::write(room.dir.join("original/lib.dep.kio"), "dep lib;").unwrap();
    for relative in ["src/nested/one.kio", "deps/remapped/lib/out/one.kio"] {
        // package/src/one.kio has the right bytes but the wrong module path.
        copied(relative, false);
        let destination = room.dir.join("package").join(relative);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::copy(&law, destination).unwrap();
        if relative.starts_with("deps/") {
            copied(relative, false);
            fs::write(room.dir.join("package/lib.dep.kio"), "dep lib;").unwrap();
        }
        copied(relative, true);
        let manifest = room
            .dir
            .join("package")
            .join(relative)
            .parent()
            .unwrap()
            .join("nested.pkg.kio");
        fs::write(manifest, "pkg nested;").unwrap();
        copied(relative, false);
    }
    for arg in ["--help", "-h"] {
        let out = command(&room, &exe)
            .current_dir(room.dir.join("original"))
            .env("KIO_TEST_EQUIV_SCOPE", &scope)
            .args(["test", arg])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert!(!marker.exists());
    }
}

#[cfg(unix)]
fn fixture(room: &Room) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let compiler = room.dir.join("mock compiler");
    fs::write(
        &compiler,
        r#"#!/bin/sh
printf '<%s>\n' "$@" "${KIO_CI_SCHEDULE_HELD-}" "${KIO_DEBUG_CORPUS_WARNING_SCOPE-}"
if [ -n "${WRITE_REPORT-}" ]; then
  printf '%s\n' "$WRITE_REPORT" >"$KIO_DEBUG_CORPUS_WARNING_REPORT"
fi
if [ -n "${ECHO_INPUT-}" ]; then cat; fi
exit "${STATUS-0}"
"#,
    )
    .unwrap();
    fs::set_permissions(&compiler, fs::Permissions::from_mode(0o700)).unwrap();
    compiler
}

#[cfg(unix)]
#[test]
fn nested_interpreter_preserves_stdin_arguments_and_admission() {
    let room = Room::new();
    let compiler = fixture(&room);
    let exe = install(&room, &compiler, true);
    let input = room.dir.join("input");
    fs::write(&input, b"stdin\0").unwrap();
    for (name, held, scope) in [("fmt", "", ""), ("test", "compiler", "full")] {
        let out = command(&room, Path::new("sh"))
            .args([
                "-c",
                r#""$KIO_BIN" "$@""#,
                "child",
                "--no-cache",
                name,
                "",
                "a * b",
            ])
            .env("KIO_BIN", &exe)
            .env("ECHO_INPUT", "1")
            .env("STATUS", "50")
            .stdin(fs::File::open(&input).unwrap())
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(50), "{out:?}");
        assert_eq!(
            out.stdout,
            format!("<--no-cache>\n<{name}>\n<>\n<a * b>\n<{held}>\n<{scope}>\nstdin\0").as_bytes()
        );
    }
}

#[cfg(unix)]
#[test]
fn denied_suppressed_and_missing_reports_are_distinct() {
    let room = Room::new();
    let exe = install(&room, &fixture(&room), false);
    let good = r#"{"root":".","package":"p","warnings":[],"operational":{}}"#;
    let bad = r#"{"root":".","package":"p","warnings":[],"operational":{"unexpected":true}}"#;
    for (args, status, report, emitted, expected) in [
        ("check", 90, good, false, 0),
        ("check --deny-warnings", 90, good, false, 90),
        ("check", 90, "", false, 1),
        ("test", 11, "", false, 11),
        ("build --ignore-warning unused-binding", 0, bad, false, 1),
        ("build --ignore-warning unused-binding", 0, good, true, 0),
        ("build", 0, "", true, 1),
        ("build -- --help", 90, good, false, 0),
        ("build --pkg --help", 90, good, false, 0),
    ] {
        let out = command(&room, &exe)
            .args(args.split_whitespace())
            .env("STATUS", status.to_string())
            .env("WRITE_REPORT", report)
            .env(
                "KIO_TEST_WARNING_INPUT",
                if emitted { "emitted-prime" } else { "" },
            )
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(expected), "{args} {out:?}");
    }
    let failures = fs::read_dir(room.dir.join("warnings"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("failed.")
        })
        .map(|p| fs::read_to_string(p).unwrap())
        .collect::<Vec<_>>();
    assert!(
        failures.iter().any(|s| s.contains("warning set differs")),
        "{failures:?}"
    );
    let markers = fs::read_dir(room.dir.join("warnings"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect::<Vec<_>>();
    for (kind, count) in [
        ("failed.", 3),
        ("invalid.", 1),
        ("report.", 7),
        ("emitted.", 2),
    ] {
        assert_eq!(
            markers.iter().filter(|n| n.starts_with(kind)).count(),
            count,
            "{kind} {markers:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn interpreter_hosting_a_compiler_keeps_arguments_and_exit_status() {
    let room = Room::new();
    let compiler = fixture(&room);
    let tool = room.dir.join("kio-case-tool");
    fs::copy(LAUNCHER, &tool).unwrap();
    let out = command(&room, &tool)
        .env("KIO_CI_SCHEDULE_READINESS", "SKIP")
        .env("KIO_TEST_ROOT", &room.dir)
        .env("STATUS", "23")
        .arg("compiler")
        .arg(&compiler)
        .args(["--flag", "file with spaces"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(23), "{out:?}");
    assert_eq!(
        out.stdout,
        b"<--flag>\n<file with spaces>\n<compiler>\n<>\n"
    );
}

#[cfg(windows)]
#[test]
fn selected_typescript_batch_file_keeps_its_path_argument_and_compiler_permit() {
    let room = Room::new();
    let real = room.dir.join("real tools");
    let bin = room.dir.join("bin");
    fs::create_dir(&real).unwrap();
    let compiler = real.join("tsc.cmd");
    fs::write(
        &compiler,
        "@echo off\r\necho %KIO_CI_SCHEDULE_HELD%/%~1\r\nexit /b 23\r\n",
    )
    .unwrap();
    let tools = kio_ci::toolchain::Environment {
        program: compiler,
        search: real.as_os_str().to_owned(),
        variables: Default::default(),
    };
    proxy::install_hosts(&bin, Path::new(LAUNCHER), &room.dir, &tools).unwrap();
    let out = command(&room, &bin.join("tsc.exe"))
        .env("KIO_CI_SCHEDULE_READINESS", "SKIP")
        .arg("source file.ts")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(23), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stdout).unwrap().trim_end(),
        "compiler/source file.ts"
    );
}

#[cfg(unix)]
#[test]
fn script_uses_the_selected_tools_and_inherits_a_single_compiler_permit() {
    use kio_ci::toolchain::Environment;
    use std::os::unix::fs::PermissionsExt;
    let room = Room::new();
    let real = room.dir.join("real tools");
    let bin = room.dir.join("bin");
    fs::create_dir(&real).unwrap();
    let outer = real.join("cargo");
    fs::write(
        &outer,
        r#"#!/bin/sh
set -eu
test "$KIO_CI_SCHEDULE_HELD" = compiler
exec rustc "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&outer, fs::Permissions::from_mode(0o700)).unwrap();
    let swift = real.join("swift");
    fs::write(
        &swift,
        r#"#!/bin/sh
set -eu
if [ "$1" = --version ]; then
  test -z "${KIO_CI_SCHEDULE_HELD-}"
else
  test "$KIO_CI_SCHEDULE_HELD" = compiler
fi
exec swiftc "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&swift, fs::Permissions::from_mode(0o700)).unwrap();
    let tool = fixture(&room);
    for name in [
        "go", "rustc", "swiftc", "ghc", "javac", "javadoc", "haddock", "mvn", "tsc", "pyright",
        "mypy", "cabal",
    ] {
        fs::hard_link(&tool, real.join(name)).unwrap();
    }
    let tools = Environment {
        program: outer,
        search: real.as_os_str().to_owned(),
        variables: Default::default(),
    };
    proxy::install_hosts(&bin, Path::new(LAUNCHER), &room.dir, &tools).unwrap();
    let path = env::join_paths([bin.as_path(), Path::new("/bin")]).unwrap();
    for (name, args, held) in [
        ("cargo", "check", "compiler"),
        ("rustc", "--version --verbose", ""),
        ("swiftc", "--version", ""),
        ("ghc", "--info", ""),
        ("go", "list -export .", "compiler"),
        ("go", "env", ""),
        ("mvn", "-q clean package", "compiler"),
        ("swift", "run Host", "compiler"),
        ("tsc", "--strict --noEmit lib.d.ts", "compiler"),
        ("pyright", "client.py", "compiler"),
        ("mypy", "--strict client.py", "compiler"),
        ("cabal", "v2-build --offline", "compiler"),
        ("cabal", "list-bin --offline exe:demo", ""),
        ("swift", "--version", ""),
        ("tsc", "--version", ""),
        ("javac", "Main.java", "compiler"),
        ("javadoc", "Main.java", "compiler"),
        ("haddock", "Main.hs", "compiler"),
    ] {
        let out = command(&room, &bin.join(name))
            .args(args.split_whitespace())
            .env("KIO_CI_SERIALIZE_CARGO", "1")
            .env("PATH", &path)
            .env("STATUS", "23")
            .env_remove("RUSTC_WRAPPER")
            .env_remove("RUSTC_WORKSPACE_WRAPPER")
            .env_remove("CARGO_BUILD_RUSTC_WRAPPER")
            .env_remove("CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER")
            .output()
            .unwrap_or_else(|e| panic!("launching {name}: {e}"));
        assert_eq!(out.status.code(), Some(23), "{name} {out:?}");
        assert!(
            out.stdout.ends_with(format!("<{held}>\n<>\n").as_bytes()),
            "{name} {out:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn runner_injects_the_exact_package_only_when_unspecified() {
    let room = Room::new();
    let bin = room.dir.join("bin");
    let runner =
        proxy::install_runner(&bin, Path::new(LAUNCHER), &room.dir, &fixture(&room)).unwrap();
    for (package, args, want) in [
        ("", "out/js", "<out/js>"),
        ("app", "out/js", "<--package-name>\n<app>\n<out/js>"),
        (
            "app",
            "--package-name=other out/js",
            "<--package-name=other>\n<out/js>",
        ),
        (
            "app",
            "--package-name first --package-name second",
            "<--package-name>\n<first>\n<--package-name>\n<second>",
        ),
    ] {
        let out = command(&room, &runner)
            .args(args.split_whitespace())
            .env("KIO_CI_CASE_PACKAGE", package)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, format!("{want}\n<>\n<>\n").as_bytes());
    }
}
