//! A real scheduled build and an injected smoke failure exercise the
//! website check without installing any browser in the test project.
use super::{Project, fs};
use std::{env, os::unix::fs::PermissionsExt};

#[test]
fn website_uses_one_compiler_and_releases_its_build_slot_before_browser_checks() {
    let p = Project::new();
    p.distribution();
    p.put("website/package.json", "{}");
    p.put("kio-rs/kio", "#!/bin/sh\necho retained\n");
    let tool = |name: &str, body: &str| {
        let path = format!("bin/{name}");
        p.put(&path, &format!("#!/bin/sh\nset -eu\n{body}\n"));
        fs::set_permissions(p.0.join(path), fs::Permissions::from_mode(0o755)).unwrap();
    };
    super::bootstrap::managed_tools(&p, "js", "--helpers=http:kio-firefox");
    tool(
        "wasm-pack",
        r#"test "$1" = --version
if test -f fail-wasm; then echo 'rejected wasm' >&2; exit 15; fi"#,
    );
    tool(
        "cargo",
        r#"if test "$1" = --version; then exit 0; fi
. ./fixture-cargo.sh
touch built
test "$1" = build
mkdir -p "$3/debug"
for file in kio kio-prime; do
    cp kio "$3/debug/$file"
    chmod +x "$3/debug/$file"
done"#,
    );
    tool(
        "npm",
        r#"if test "$1" = --version; then exit 0; fi
test -f package.json
test -x "$(command -v firefox)"
test "$(node --version)" = v1.0.0
echo "$KIO_CI_SCHEDULE_HELD $*" >> steps
test "$("$KIO_BIN")" = retained
echo changed > ../kio-rs/target/kio-corpus-tools/compilers/debug/kio
test "$("$KIO_BIN")" = retained
if test "$*" = 'run smoke' && test -f fail; then echo 'rejected site' >&2; exit 17; fi"#,
    );
    let path = env::join_paths(
        std::iter::once(p.0.join("bin")).chain(env::split_paths(&env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let run = |serialize: bool, code, failure: &str| {
        p.put("website/steps", "");
        let mut cmd = p.command(env!("CARGO_BIN_EXE_kio-ci"));
        if serialize {
            cmd.env("KIO_CI_SERIALIZE_CARGO", "1");
        }
        let out = cmd
            .args(["test", "run", "website-e2e", "--no-history", "--no-live"])
            .env("KIO_CI_SCHEDULE_JOBS", "1")
            .env("KIO_CI_SCHEDULE_COMPILER_JOBS", "1")
            .env("KIO_CI_SCHEDULE_READINESS", "SKIP")
            .env("PATH", &path)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code), "{out:?}");
        if code != 0 {
            assert!(
                String::from_utf8_lossy(&out.stderr).contains(failure),
                "{out:?}"
            );
        }
        fs::read_to_string(p.0.join("website/steps")).unwrap()
    };
    let calls = "work ci --no-fund --no-audit\nwork,compiler run check:examples\nwork,compiler run build\nwork run audit\nwork run smoke\n";
    let end = "work run browser:smoke\nwork run browser:history\n";
    assert_eq!(run(false, 0, ""), format!("{calls}{end}"));
    let serialized = calls.replace("work,compiler run build", "work,cargo,compiler run build");
    assert_eq!(run(true, 0, ""), format!("{serialized}{end}"));
    p.put("website/fail", "");
    assert_eq!(run(true, 1, "rejected site"), serialized);
    let firefox =
        p.0.join(".toolchains/mise/helpers/installs/http-kio-firefox/bin/firefox");
    fs::rename(&firefox, firefox.with_extension("off")).unwrap();
    fs::remove_file(p.0.join("kio-rs/built")).unwrap();
    assert_eq!(
        run(
            false,
            2,
            "kio-ci toolchain install js --helpers=http:kio-firefox"
        ),
        ""
    );
    assert!(!firefox.exists(), "a redirected test run installed Firefox");
    assert!(!p.0.join("kio-rs/built").exists());
    fs::rename(firefox.with_extension("off"), firefox).unwrap();
    p.put("fail-wasm", "");
    assert_eq!(run(false, 1, "rejected wasm"), "");
}
