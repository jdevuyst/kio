//! Exercise the whole comparator lifecycle offline using stand-ins for Cargo
//! and the CLI. Only the initial focused test may invoke the Rust toolchain.
#![cfg(unix)]
mod support;
use std::{env, fs, os::unix::fs::PermissionsExt, path::PathBuf, process::Command};

const DEBUG: &str = "kio-rs/target/kio-corpus-tools/compilers/debug";
const KIO: &str = r#"set -eu
case "$*" in
    'debug builtin-docs') echo guide ;;
    --version) echo "kio $version" ;;
    --help) printf 'Subcommands:\nCommands\n  build  Build\n  check  Check\nOptions:\n' ;;
    'build --help'|'check --help')
        echo "$1 help 0.3.5 https://github.com/jdevuyst/kio/blob/releases/v$base/specs/cli.md" ;;
    'init greeting --no-git --no-readme --no-skill --target kio-prime')
        test ! -e src/main.kio
        echo package > greeting.pkg.kio
        mkdir -p src
        echo source > src/main.kio ;;
    '--no-cache check') test -f src/main.kio ;;
    '--no-cache build')
        mkdir -p out/kio-prime/src
        cp greeting.pkg.kio out/kio-prime
        echo emitted > out/kio-prime/src/main.kio
        touch out/kio-prime/.kio-generated ;;
    *) exit 89 ;;
esac
"#;

struct Checkout(PathBuf);

impl Drop for Checkout {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Checkout {
    fn put(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn script(&self, name: &str, text: &str) {
        self.put(name, &format!("#!/bin/sh\n{text}"));
        fs::set_permissions(self.0.join(name), fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn command(&self, program: &str) -> Command {
        let mut cmd = Command::new(program);
        for (key, _) in env::vars_os() {
            if key.to_string_lossy().starts_with("KIO_")
                || key.to_string_lossy().starts_with("GIT_")
            {
                cmd.env_remove(key);
            }
        }
        let path = env::join_paths(
            std::iter::once(self.0.join("bin"))
                .chain(env::split_paths(&env::var_os("PATH").unwrap())),
        )
        .unwrap();
        cmd.current_dir(&self.0)
            .env("PATH", path)
            .env("GIT_CONFIG_GLOBAL", self.0.join("no-config"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("KIO_CI_SCHEDULE_READINESS", "SKIP")
            .env("NO_COLOR", "1");
        cmd
    }

    fn git(&self, args: &[&str]) {
        let out = self.command("git").args(args).output().unwrap();
        assert!(out.status.success(), "{out:?}");
    }

    fn commit(&self) {
        self.git(&[
            "add",
            "kio-rs/src",
            "kio-rs/Cargo.toml",
            "kio-rs/dist",
            "kio-rs/Cargo.lock",
            "docs",
        ]);
        self.git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "compiler inputs",
        ]);
    }

    fn mirrors(&self, base: &str) {
        let dependency = r#"[dependencies]
kio-lang = { path = "..", default-features = false, features = ["surface", "cli"] }
"#;
        for (prefix, name, deps) in [("", "kio-lang", ""), ("dist/", "kio", dependency)] {
            let package = format!("name = \"{name}\"\nversion = \"{base}\"\n");
            self.put(
                &format!("kio-rs/{prefix}Cargo.toml"),
                &format!("[package]\n{package}{deps}"),
            );
            self.put(
                &format!("kio-rs/{prefix}Cargo.lock"),
                &format!("[[package]]\n{package}"),
            );
        }
        let url = format!("https://github.com/jdevuyst/kio/blob/releases/v{base}");
        self.put(
            "kio-rs/src/lib.rs",
            &format!("pub const KIO_DOCS_BASE_URL: &str = \"{url}\";\n"),
        );
    }

    fn tested(base: &str) -> Self {
        let p = Self(support::directory("kio release"));
        p.git(&["init", "-q"]);
        p.mirrors(base);
        p.put("docs/guides/builtin-modules.md", "guide\n");
        p.put(
            "kio-rs/fixture-cargo.sh",
            include_str!("support/fixture-cargo.sh"),
        );
        for name in [
            "build.rs",
            "dist/build.rs",
            "manual_build.rs",
            "manual_pack.rs",
        ] {
            p.put(&format!("kio-rs/{name}"), "");
        }
        p.put("kio-rs/src/removed.rs", "unused");
        p.commit();
        fs::remove_file(p.0.join("kio-rs/src/removed.rs")).unwrap();
        p.script("bin/rustc", "echo x86_64-unknown-linux-gnu");
        p.script(
            "bin/cargo",
            r#"set -eu
. ./fixture-cargo.sh
test "$1 $2" = 'build --target-dir'
mkdir -p "$3/debug"
cp tested "$3/debug/kio"
cp tested "$3/debug/kio-prime"
"#,
        );
        p.script(
            "kio-rs/tested",
            &format!("base={base}\nversion='{base}-dev (1234abcd-dirty)'\n{KIO}"),
        );
        let test = p
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .args(["test", "run", "builtin-docs", "--no-history"])
            .output()
            .unwrap();
        assert!(test.status.success(), "{test:?}");
        for tool in ["cargo", "rustc"] {
            p.script(&format!("bin/{tool}"), "touch \"$FORBIDDEN\"; exit 91");
        }
        p
    }

    fn verify(&self, version: &str, expected: &str, behavior: &str, status: bool) -> String {
        self.script(
            "candidate kio",
            &format!("base='{version}'\nversion='{version}'\n{behavior}"),
        );
        let forbidden = self.0.join("unexpected build");
        let out = self
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .env("FORBIDDEN", &forbidden)
            .env("CARGO", self.0.join("bin/cargo"))
            .env("RUSTC", self.0.join("bin/rustc"))
            .env("KIO_BIN", self.0.join("unrelated"))
            .args([
                "verify-release-binary",
                "candidate kio",
                &format!("--expected-version={expected}"),
            ])
            .output()
            .unwrap();
        assert!(!forbidden.exists(), "verifier started Cargo or rustc");
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.status.success(), status, "{text}");
        for item in [
            "CI: kio ",
            &format!("Candidate: kio {version}"),
            &format!("Expected: {expected}"),
            "verify-release-binary (",
        ] {
            assert!(text.contains(item), "{text}");
        }
        text
    }
}

#[test]
fn verify_release_dirty_version_only_change_and_consolidation_reuse_the_tested_binary() {
    let p = Checkout::tested("0.3.5");
    for release in ["0.3.5", "0.3.6", "0.4.0", "1.0.0"] {
        p.mirrors(release);
        let text = p.verify(release, release, KIO, true);
        assert!(
            text.contains("0.3.5-dev (1234abcd-dirty)")
                && text.contains("Matched root help and 2 commands"),
            "{text}"
        );
    }
    p.commit();
    p.verify("1.0.0", "1.0.0", KIO, true);
    for release in ["0.3.6", "0.4.0", "1.0.0"] {
        let after = Checkout::tested(release);
        after.verify(release, release, KIO, true);
    }
}

#[test]
fn verify_release_mismatches_cannot_establish_readiness() {
    let p = Checkout::tested("0.3.5");
    for (from, to, why) in [
        ("Check", "Removed", "--help stdout"),
        ("help 0.3.5", "help 0.3.6", "build --help stdout"),
        ("v$base/", "v0.3.5/", "build --help stdout"),
        ("echo emitted", "echo changed", "emitted"),
        ("test -f src/main.kio", "exit 11", "check failed"),
        ("test -f src/main.kio", "echo changed >&2", "check stderr"),
    ] {
        let text = p.verify("0.3.6", "0.3.6", &KIO.replace(from, to), false);
        assert!(text.contains(why), "{text}");
    }
    p.verify("0.3.5", "0.3.6", KIO, false);
    p.verify("0.3.6", "0.3.7", KIO, false);
    p.verify("0.3.6-dev (1234abcd)", "0.3.6", KIO, false);
    p.verify("0.3.7", "0.3.7", KIO, false);
    for (file, change) in [
        ("docs/guides/builtin-modules.md", "other guide"),
        (
            "kio-rs/dist/Cargo.lock",
            "[[package]]\nname = \"other\"\nversion = \"0.3.5\"\n",
        ),
        ("kio-rs/dist/Cargo.toml", "other = true\n"),
    ] {
        let original = fs::read_to_string(p.0.join(file)).unwrap();
        p.put(file, &format!("{original}{change}"));
        assert!(
            p.verify("0.3.6", "0.3.6", KIO, false)
                .contains("build receipt")
        );
        p.put(file, &original);
    }
    p.put("kio-rs/src/changed.rs", "new code");
    p.verify("0.3.6", "0.3.6", KIO, false);
    fs::remove_file(p.0.join("kio-rs/src/changed.rs")).unwrap();
    let receipt = format!("{DEBUG}/kio-ci-build.json");
    let saved = fs::read_to_string(p.0.join(&receipt)).unwrap();
    p.put(&receipt, &saved.replace("prime", "other"));
    p.verify("0.3.6", "0.3.6", KIO, false);
    fs::remove_file(p.0.join(&receipt)).unwrap();
    p.verify("0.3.6", "0.3.6", KIO, false);
    p.put(&receipt, &saved);
    p.script(
        &format!("{DEBUG}/kio"),
        &format!("base=0.3.5\nversion=0.3.5\n{KIO}"),
    );
    assert!(
        p.verify("0.3.6", "0.3.6", KIO, false)
            .contains("build receipt")
    );
}
