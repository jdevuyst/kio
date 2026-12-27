//! The real shell entry point runs with a disposable checkout and a
//! recording installer. No test needs a network connection.
use super::{Project, fs};

#[test]
fn bootstrap_checks_the_store_before_building_and_never_installs_on_a_build_error() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    p.put("ci/bootstrap.sh", include_str!("../../bootstrap.sh"));
    p.put(
        ".mise/config.toml",
        "rust = { version = \"1.2.3\", profile = \"minimal\" }\n",
    );
    // The same file is the installer and the installed Rustup executable.
    let init = r#"#!/bin/sh
set -eu
case "$1" in
  -y)
    test "$CARGO_HOME" = "$KIO_TOOLCHAINS_ROOT/cargo-manager"
    echo init >> actions
    mkdir -p "$CARGO_HOME/bin"
    cp "$0" "$CARGO_HOME/bin/rustup" ;;
  toolchain)
    test "$2" = install && test "$3" = 1.2.3
    echo install >> actions
    dir="$RUSTUP_HOME/toolchains/1.2.3-test-host/bin"
    mkdir -p "$dir"
    cp bin/rustc bin/cargo "$dir/" ;;
  *) exit 33 ;;
esac
"#;
    let digest = sha256(init);
    let mut pins = "version = \"4.5.6\"\n".to_string();
    for platform in ["macos-arm64", "macos-x64", "linux-arm64", "linux-x64"] {
        pins.push_str(&format!(
            "[platform.{platform}]\ntriple = \"test-host\"\nsha256 = \"{digest}\"\n"
        ));
    }
    p.put("tools/toolchains/rustup.toml", &pins);
    for (name, script) in [
        ("init", init),
        (
            "curl",
            "#!/bin/sh\ncase \"$*\" in *4.5.6/test-host/rustup-init*) cat bin/init ;; *) exit 7 ;; esac\n",
        ),
        ("rustc", "#!/bin/sh\necho 'rustc 1.2.3 (fixture)'\n"),
        (
            "cargo",
            r#"#!/bin/sh
set -eu
test "$*" = "build --locked --manifest-path ci/Cargo.toml --bin kio-ci --target-dir $PWD/ci/target"
test -z "${CARGO_HOME:-}"
test ! -d "$KIO_TOOLCHAINS_ROOT/setup.lock"
echo build >> actions
if test -f fail; then exit 43; fi
mkdir -p ci/target/debug
printf '%s\n' '#!/bin/sh' 'test "$*" = "toolchain setup" || exit 41' 'echo menu >> actions' > ci/target/debug/kio-ci
chmod +x ci/target/debug/kio-ci
echo 'progress from the build'
"#,
        ),
    ] {
        let path = format!("bin/{name}");
        p.put(&path, script);
        fs::set_permissions(p.0.join(path), fs::Permissions::from_mode(0o755)).unwrap();
    }
    let run = |args: &[&str], store: Option<&std::path::Path>, status| {
        let mut command = p.command("sh");
        command
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", p.0.join("bin").display()),
            )
            .env_remove("CARGO_HOME");
        if let Some(dir) = store {
            command.env("KIO_TOOLCHAINS_ROOT", dir);
        }
        let out = command.arg("ci/bootstrap.sh").args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(status), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let actions = p.0.join("actions");
    assert!(run(&["--help"], None, 0).starts_with("Usage:"));
    run(&["extra"], None, 2);
    run(&[], Some("relative".as_ref()), 2);
    run(&[], Some("C:/relative-on-Unix".as_ref()), 2);
    run(&[], Some("/".as_ref()), 2);
    assert!(!actions.exists());
    let binary = run(&[], None, 0);
    assert_eq!(binary.lines().count(), 1);
    assert_eq!(
        std::path::Path::new(binary.trim_end()),
        p.0.canonicalize().unwrap().join("ci/target/debug/kio-ci")
    );
    assert_eq!(run(&[], None, 0), binary);
    p.put("fail", "");
    assert!(run(&[], None, 43).is_empty());
    assert_eq!(
        fs::read_to_string(&actions).unwrap(),
        "init\ninstall\nbuild\nmenu\nbuild\nmenu\nbuild\n"
    );
    let other = p.0.join("other store");
    run(&[], Some(&other), 43);
    assert!(other.join("cargo-manager/bin/rustup").is_file());
    p.put("bin/init", "#!/bin/sh\ntouch untrusted\n");
    run(&[], Some(&p.0.join("untrusted store")), 2);
    p.put(
        ".toolchains/cargo-manager/bin/rustup",
        "#!/bin/sh\ntouch untrusted\n",
    );
    run(&[], None, 2);
    assert!(!p.0.join("untrusted").exists());
    assert!(!p.0.join(".toolchains/setup.lock").exists());
}

#[cfg(unix)]
fn sha256(contents: &str) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write;
    let mut hash = String::new();
    for byte in Sha256::digest(contents) {
        write!(hash, "{byte:02x}").unwrap();
    }
    hash
}

fn pin(p: &Project, contents: &str) {
    let hash = sha256(contents);
    p.put(
        "tools/toolchains/mise.sha256",
        &format!("macos-arm64 {hash}\nmacos-x64 {hash}\nlinux-arm64 {hash}\nlinux-x64 {hash}\n"),
    );
}

#[cfg(unix)]
#[test]
fn manager_bootstrap_checks_downloads_and_reuse_before_launch() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    let version = "2026.1.2";
    let store = p.0.join("fresh tools");
    let manager = store.join("bootstrap").join(version).join("mise");
    p.put("tools/toolchains/mise.version", version);
    let good = "#!/bin/sh\ncase \"$0\" in */mise) ;; *) exit 42 ;; esac\necho launch >> \"$TRACE\"\necho '2026.1.2 test'\n";
    pin(&p, good);
    p.put(
        "bin/curl",
        r#"#!/bin/sh
set -eu
echo download >> "$TRACE"
printf '%s' "$PAYLOAD"
"#,
    );
    fs::set_permissions(p.0.join("bin/curl"), fs::Permissions::from_mode(0o700)).unwrap();
    let trace = p.0.join("trace");
    let invoke = |payload: &str| {
        let mut cmd = p.command(env!("CARGO_BIN_EXE_kio-ci"));
        cmd.env("PATH", p.0.join("bin"))
            .env("KIO_TOOLCHAINS_ROOT", &store)
            .env("TRACE", &trace)
            .env("PAYLOAD", payload)
            .args(["toolchain", "bootstrap"]);
        // The CLI discovers the store using the override, without Git.
        cmd
    };
    let corrupt = "#!/bin/sh\necho unexpected >> \"$TRACE\"\n";
    let denied = invoke(corrupt).output().unwrap();
    assert_eq!(denied.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&denied.stderr).contains("checksum"),
        "{denied:?}"
    );
    assert!(!manager.exists());
    assert!(!store.join("setup.lock").exists());
    assert_eq!(fs::read_to_string(&trace).unwrap(), "download\n");

    let mut first = invoke(good);
    let mut second = invoke(good);
    use std::process::Stdio;
    let left = first
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let right = second
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    for child in [left, right] {
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(
            String::from_utf8(out.stdout).unwrap().trim_end(),
            manager.to_str().unwrap()
        );
    }
    let expected = "download\ndownload\nlaunch\nlaunch\n";
    assert_eq!(fs::read_to_string(&trace).unwrap(), expected);
    assert_eq!(fs::read_dir(manager.parent().unwrap()).unwrap().count(), 1);
    fs::write(&manager, corrupt).unwrap();
    let denied = invoke(good).output().unwrap();
    assert_eq!(denied.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&denied.stderr).contains("checksum"),
        "{denied:?}"
    );
    assert_eq!(fs::read_to_string(&trace).unwrap(), expected);
    assert!(!store.join("setup.lock").exists());

    p.put("tools/toolchains/mise.version", "../escaped");
    assert_eq!(invoke(good).output().unwrap().status.code(), Some(2));
    assert_eq!(fs::read_to_string(&trace).unwrap(), expected);
}

#[cfg(unix)]
#[test]
fn installation_confines_pins_and_verifies_each_selected_tool() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    let store = p.0.join("team's $tools");
    let version = "2026.1.2";
    p.put("tools/toolchains/mise.version", version);
    let manager = r#"#!/bin/sh
set -eu
case "$1" in
  --version) echo "2026.1.2 test"; exit ;;
  where)
    test "$MISE_OFFLINE" = 1
    if test "$2" = node@24.0.0; then echo verify >> "$TRACE"; fi
    case "$2" in
      npm:typescript@*) echo "$MISE_DATA_DIR/installs/npm-typescript" ;;
      *) echo "$MISE_DATA_DIR/installs/$2" ;;
    esac
    exit ;;
  which)
    case "$2" in
      tsc) echo "$MISE_DATA_DIR/installs/npm-typescript/bin/tsc" ;;
      *) echo "$MISE_DATA_DIR/installs/$4/bin/$2" ;;
    esac
    exit ;;
esac
test "$*" = 'install --locked -y node@24.0.0 npm:typescript@5.0.4'
test "$MISE_ENABLE_TOOLS" = node,npm:typescript
test "$MISE_GLOBAL_CONFIG_FILE" = "$MISE_GLOBAL_CONFIG_ROOT/selected/mise.toml"
test -f "$MISE_GLOBAL_CONFIG_FILE" && test -f "$MISE_SYSTEM_CONFIG_FILE"
test -z "${MISE_NODE_VERSION+x}" || exit 50
echo install >> "$TRACE"
test ! -f "$FAIL"
"#;
    pin(&p, manager);
    let bin = store.join("bootstrap").join(version).join("mise");
    fs::create_dir_all(bin.parent().unwrap()).unwrap();
    fs::write(&bin, manager).unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
    p.put(".mise/config.toml", "[tools]\nnode = '24.0.0'\n");
    p.put(".mise/mise.lock", "[[tools.node]]\nversion = '24.0.0'\n");
    p.put(
        ".mise/config.typescript5_0.toml",
        "[tools]\n'npm:typescript' = '5.0.4'\n",
    );
    p.put(
        ".mise/mise.typescript5_0.lock",
        "[[tools.'npm:typescript']]\nversion = '5.0.4'\n",
    );
    let trace = p.0.join("trace");
    let install = |args: &[&str]| {
        p.command(env!("CARGO_BIN_EXE_kio-ci"))
            .env("MISE_NODE_VERSION", "wrong")
            .env("TRACE", &trace)
            .env("FAIL", p.0.join("fail"))
            .env("KIO_TOOLCHAINS_ROOT", &store)
            .args(["toolchain", "install"])
            .args(args)
            .output()
            .unwrap()
    };
    for args in [
        &[][..],
        &["ts", "ts"],
        &["ts", "--environment=rust1_100"],
        &["ts,ts"],
        &["ts", "--environment="],
        &[
            "ts",
            "--environment=typescript5_0",
            "--environment=development",
        ],
    ] {
        assert!(!install(args).status.success());
    }
    assert!(!store.join("config").exists());
    let args = ["ts", "--environment=typescript5_0"];
    p.put("fail", "");
    assert!(!install(&args).status.success());
    assert_eq!(fs::read_to_string(&trace).unwrap(), "install\n");
    fs::remove_file(p.0.join("fail")).unwrap();
    assert!(!install(&args).status.success());
    assert!(!store.join("setup.lock").exists());
    let tsc = store.join("mise/data/installs/npm-typescript/bin/tsc");
    let node = store.join("mise/data/installs/node@24.0.0/bin/node");
    fs::create_dir_all(node.parent().unwrap()).unwrap();
    fs::create_dir_all(tsc.parent().unwrap()).unwrap();
    fs::write(&node, "#!/bin/sh\necho v24.0.0\n").unwrap();
    fs::set_permissions(&node, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(&tsc, "#!/bin/sh\necho 'Version 5.0.4'\n").unwrap();
    fs::set_permissions(&tsc, fs::Permissions::from_mode(0o700)).unwrap();

    let output = install(&args);
    assert!(output.status.success(), "{output:?}");
    let verify = || {
        p.command(env!("CARGO_BIN_EXE_kio-ci"))
            .env("KIO_TOOLCHAINS_ROOT", &store)
            .env("TRACE", &trace)
            .args(["toolchain", "verify"])
            .args(args)
            .output()
            .unwrap()
    };
    fs::write(&node, "#!/bin/sh\necho v24.0.1\n").unwrap();
    let bad = verify();
    assert_eq!(bad.status.code(), Some(1), "{bad:?}");
    assert!(
        String::from_utf8_lossy(&bad.stderr).contains("version mismatch for node"),
        "{bad:?}"
    );
    fs::remove_file(&node).unwrap();
    std::os::unix::fs::symlink(&tsc, &node).unwrap();
    let escaped = verify();
    assert!(
        String::from_utf8_lossy(&escaped.stderr).contains("escaped"),
        "{escaped:?}"
    );
    let snapshot = fs::read_dir(store.join("config"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::write(snapshot.join("selected/mise.toml"), "wrong").unwrap();
    let bad = install(&args);
    assert!(
        String::from_utf8_lossy(&bad.stderr).contains("snapshot mismatch"),
        "{bad:?}"
    );
    assert_eq!(
        fs::read_to_string(&trace).unwrap(),
        "install\ninstall\nverify\ninstall\nverify\nverify\nverify\n"
    );
    assert!(!store.join("setup.lock").exists());
}

#[test]
fn helpers_use_the_project_store_even_in_an_activated_mise_shell() {
    exercise_helper_store(false);
}

#[test]
fn helpers_honor_an_explicit_store_override() {
    exercise_helper_store(true);
}

pub(super) fn proof_tools(p: &Project) {
    managed_tools(p, "python,rust", "--helpers=http:kio-lean,http:kio-verus");
}

/// An offline store exercises the same preflight and executable selection
/// as real checks, including the Rust compiler found by Verus via rustup.
pub(super) fn managed_tools(p: &Project, languages: &str, helpers: &str) {
    use std::os::unix::fs::PermissionsExt;
    let executable = |relative: &str, source: &str| {
        let file = format!(".toolchains/{relative}");
        p.put(&file, source);
        fs::set_permissions(p.0.join(file), fs::Permissions::from_mode(0o755)).unwrap();
    };
    let manager = r#"#!/bin/sh
set -eu
case "$1" in
  --version) echo '2026.1.2 test' ;;
  install|bootstrap) test -z "${MISE_OFFLINE-}" ;;
  where) echo "$MISE_DATA_DIR/installs/${2%@*}" | tr : - ;;
  which) echo "$MISE_DATA_DIR/installs/${4%@*}/bin/$2" | tr : - ;;
  *) exit 41 ;;
esac
"#;
    pin(p, manager);
    p.put("tools/toolchains/mise.version", "2026.1.2");
    executable("bootstrap/2026.1.2/mise", manager);
    let rustup = r#"#!/bin/sh
set -eu
case "$1" in
  --version) echo 'rustup 1.0.0 test' ;;
  set) test "$2" = auto-self-update ;;
  which) echo "$RUSTUP_HOME/toolchains/test/bin/rustc" ;;
  component) exec "$RUSTUP_HOME/fixture-component" "$@" ;;
  *) exit 42 ;;
esac
"#;
    let mut manifest = String::from("version='1.0.0'\n");
    for platform in ["linux-x64", "linux-arm64", "macos-x64", "macos-arm64"] {
        manifest.push_str(&format!(
            "[platform.{platform}]\ntriple='test'\nsha256='{}'\n",
            sha256(rustup)
        ));
    }
    p.put("tools/toolchains/rustup.toml", &manifest);
    executable("cargo-manager/bin/rustup", rustup);
    for name in ["rustc", "rustdoc", "cargo"] {
        executable(
            &format!("rustup/toolchains/test/bin/{name}"),
            "#!/bin/sh\necho rustc 1.0.0 test\n",
        );
    }
    let mut config = String::from("[tools]\n");
    let mut lock = String::new();
    for (id, exe, output) in [
        ("node", "node", "v1.0.0"),
        ("npm:pyright", "pyright", "pyright 1.0.0"),
        ("python", "python3", "Python 1.0.0"),
        ("http:kio-firefox", "firefox", "Firefox test"),
        ("http:kio-lean", "lean", "Lean (version 1.0.0, test)"),
        ("http:kio-verus", "verus", "Version: 1.0.0"),
        ("rust", "rustc", "rustc 1.0.0 test"),
    ] {
        config.push_str(&format!("'{id}'='1.0.0'\n"));
        lock.push_str(&format!("[[tools.'{id}']]\nversion='1.0.0'\n"));
        let store = if id.starts_with("http:") {
            "helpers"
        } else {
            "data"
        };
        executable(
            &format!("mise/{store}/installs/{}/bin/{exe}", id.replace(':', "-")),
            &format!("#!/bin/sh\necho '{output}'\n"),
        );
    }
    executable(
        "mise/helpers/installs/http-kio-lean/bin/lake",
        "#!/bin/sh\nexit 0\n",
    );
    p.put(".mise/config.toml", &config);
    p.put(".mise/mise.lock", &lock);
    p.invoke("toolchain", &["install", languages, helpers], 0);
}

fn exercise_helper_store(use_override: bool) {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    let store = p.0.join("languages");
    let general = if use_override {
        p.0.join("developer helpers")
    } else {
        store.join("mise/helpers")
    };
    let manager = r#"#!/bin/sh
set -eu
case "$1" in
 --version) echo '2026.1.2 test' ;;
 install)
    test -z "${MISE_OFFLINE-}"
    case "$4" in
      node@24.0.0)
        test "$MISE_DATA_DIR" = "$KIO_TOOLCHAINS_ROOT/mise/data" ;;
      tree-sitter@0.26.0)
        test "$MISE_DATA_DIR" = "$KIO_GENERAL_MISE_DATA_DIR"
        test "$MISE_SHARED_INSTALL_DIRS" = "$KIO_TOOLCHAINS_ROOT/mise/data/installs"
        test "$MISE_GLOBAL_CONFIG_FILE" = "$MISE_GLOBAL_CONFIG_ROOT/optional/mise.toml"
        test "$(node --version)" = v24.0.0 ;;
      *) exit 42 ;;
    esac
    echo "$*" >> "$TRACE" ;;
 where) echo "$MISE_DATA_DIR/installs/$2" ;;
 which) echo "$MISE_DATA_DIR/installs/$4/bin/$2" ;;
 *) exit 43 ;;
esac
"#;
    pin(&p, manager);
    p.put("tools/toolchains/mise.version", "2026.1.2");
    p.put(
        ".mise/config.toml",
        "[tools]\nnode='24.0.0'\ntree-sitter='0.26.0'\n",
    );
    p.put(
        ".mise/mise.lock",
        "[[tools.node]]\nversion='24.0.0'\n[[tools.tree-sitter]]\nversion='0.26.0'\n",
    );
    p.put(".mise/config.optional.toml", "[tools]\n");
    p.put(".mise/mise.optional.lock", "");
    let node = store.join("mise/data/installs/node@24.0.0/bin/node");
    let tool = general.join("installs/tree-sitter@0.26.0/bin/tree-sitter");
    for (path, source) in [
        (store.join("bootstrap/2026.1.2/mise"), manager),
        (node.clone(), "#!/bin/sh\necho v24.0.0\n"),
        (
            tool.clone(),
            "#!/bin/sh\nprintf '%s from helper\\n' \"$(node --version)\"\n",
        ),
    ] {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, source).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let trace = p.0.join("trace");
    let run = |action: &str| {
        let mut cmd = p.command(env!("CARGO_BIN_EXE_kio-ci"));
        cmd.env("KIO_TOOLCHAINS_ROOT", &store)
            .env("MISE_DATA_DIR", p.0.join("unrelated account tools"))
            .env_remove("KIO_GENERAL_MISE_DATA_DIR")
            .env("TRACE", &trace);
        if use_override {
            cmd.env("KIO_GENERAL_MISE_DATA_DIR", &general);
        }
        if action == "exec" {
            return cmd
                .args([
                    "exec",
                    "--toolchain=js",
                    "--helpers=tree-sitter",
                    "--",
                    "tree-sitter",
                ])
                .output()
                .unwrap();
        }
        cmd.args(["toolchain", action, "js", "--helpers=tree-sitter"]);
        if action == "env" {
            cmd.arg("--format=github");
        }
        cmd.output().unwrap()
    };
    let result = run("install");
    assert!(result.status.success(), "{result:?}");
    let result = run("env");
    assert!(result.status.success(), "{result:?}");
    let output = String::from_utf8(result.stdout).unwrap();
    assert!(
        output
            .lines()
            .any(|line| line == format!("KIO_GENERAL_MISE_DATA_DIR={}", general.display())),
        "{output}"
    );
    let path = output
        .lines()
        .find_map(|l| l.strip_prefix("PATH="))
        .unwrap();
    for program in [&node, &tool] {
        assert!(std::env::split_paths(path).any(|p| p == program.parent().unwrap()));
    }
    let child = run("exec");
    assert!(child.status.success(), "{child:?}");
    assert_eq!(child.stdout, b"v24.0.0 from helper\n");
    fs::remove_file(&tool).unwrap();
    std::os::unix::fs::symlink(node, tool).unwrap();
    let blocked = run("exec");
    assert_eq!(blocked.status.code(), Some(2), "{blocked:?}");
    assert!(blocked.stdout.is_empty());
    let bad = run("env");
    assert_eq!(bad.status.code(), Some(2));
    assert!(bad.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&bad.stderr).contains("escaped"),
        "{bad:?}"
    );
    assert_eq!(
        fs::read_to_string(trace).unwrap(),
        "install --locked -y node@24.0.0\ninstall --locked -y tree-sitter@0.26.0\n"
    );
    assert!(!store.join("setup.lock").exists());
}

#[test]
fn shared_store_keeps_independent_selections_during_another_install() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Stdio;

    let first = Project::new();
    let second = Project::new();
    let store = first.0.join("shared tools");
    let manager = r#"#!/bin/sh
set -eu
case "$1" in
  --version) echo "2026.1.2 test" ;;
  install)
    version=$(sed -n "s/^node = '\(.*\)'/\1/p" "$MISE_SYSTEM_CONFIG_FILE")
    test "$4" = "node@$version"
    dir="$MISE_DATA_DIR/installs/$4/bin"
    if test ! -f "$dir/node"; then
      mkdir -p "$dir"
      printf '#!/bin/sh\necho v%s\n' "$version" > "$dir/node"
      chmod +x "$dir/node"
    fi ;;
  where) echo "$MISE_DATA_DIR/installs/$2" ;;
  which) echo "$MISE_DATA_DIR/installs/$4/bin/$2" ;;
  *) exit 43 ;;
esac
"#;
    let bin = store.join("bootstrap/2026.1.2/mise");
    fs::create_dir_all(bin.parent().unwrap()).unwrap();
    fs::write(&bin, manager).unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
    let configure = |project: &Project, version: &str| {
        pin(project, manager);
        project.put("tools/toolchains/mise.version", "2026.1.2");
        project.put(
            ".mise/config.toml",
            &format!("[tools]\nnode = '{version}'\n"),
        );
        project.put(
            ".mise/mise.lock",
            &format!("[[tools.node]]\nversion = '{version}'\n"),
        );
    };
    let start = |project: &Project, args: &[&str]| {
        project
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .env("KIO_TOOLCHAINS_ROOT", &store)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let finish = |job: std::process::Child| {
        let output = job.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let install = ["toolchain", "install", "js"];
    let execute = ["exec", "--toolchain=js", "--", "node", "--version"];
    configure(&first, "24.0.0");
    configure(&second, "24.0.0");
    finish(start(&first, &install));
    assert_eq!(finish(start(&second, &execute)), "v24.0.0\n");

    configure(&second, "24.0.1");
    let writer = start(&second, &install);
    let reader = start(&first, &execute);
    finish(writer);
    assert_eq!(finish(reader), "v24.0.0\n");
    assert_eq!(finish(start(&second, &execute)), "v24.0.1\n");
    assert_eq!(finish(start(&first, &execute)), "v24.0.0\n");
}

#[test]
fn host_checks_offer_missing_tools_before_building_anything() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    let command = |name: &str, body: &str| {
        let file = format!("bin/{name}");
        p.put(&file, &format!("#!/bin/sh\n{body}\n"));
        fs::set_permissions(p.0.join(file), fs::Permissions::from_mode(0o755)).unwrap();
    };
    command("git", r#"PATH="$TEST_GIT_PATH" exec git "$@""#);
    command("hostname", "echo local");
    command("cargo", "echo started > built; exit 33");
    command("node", "echo v24.0.0");
    command("tsc", "echo 'Version 5.9.0'");
    p.put(".mise/config.toml", "[tools]\n'pipx:mypy'='1.0.0'\n");
    p.put(
        ".mise/mise.lock",
        "[[tools.'pipx:mypy']]\nversion='1.0.0'\n",
    );
    p.distribution();
    let run = |check: &str| {
        let empty = p.0.join("empty");
        p.command(env!("CARGO_BIN_EXE_kio-ci"))
            .args(["test", "run", check, "--no-history", "--no-live"])
            .env("KIO_CI_SCHEDULE_DIR", p.0.join("schedule"))
            .env("TEST_GIT_PATH", std::env::var_os("PATH").unwrap())
            .env("PATH", p.0.join("bin"))
            .env("KIO_TOOLCHAINS_ROOT", p.0.join(".toolchains"))
            .env("MISE_DATA_DIR", &empty)
            .env("KIO_GENERAL_MISE_DATA_DIR", &empty)
            .env("GHCUP_INSTALL_BASE_PREFIX", &empty)
            .output()
            .unwrap()
    };
    for (check, command) in [
        ("host-docs-snippets/python", "python"),
        ("host-docs-selftest", "python"),
        ("python-stub-selftest", "python --helpers=pipx:mypy"),
    ] {
        assert_eq!(p.test(&["preview", check], 0).trim(), check);
        let output = run(check);
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            error.contains(&format!("kio-ci toolchain install {command}")),
            "{check} {output:?}"
        );
        assert_eq!(output.status.code(), Some(2));
        assert!(error.contains("no checks started"), "{output:?}");
        assert!(!p.0.join("kio-rs/built").exists());
        assert!(!p.0.join("schedule").exists());
        assert!(!p.0.join(".toolchains").exists());
    }
    command("python3", "echo 'Python 3.12.1'");
    command("pyright", "echo 'pyright 1.1.0'");
    command("mypy", "echo 'mypy 0.9.0'");
    let wrong = run("python-stub-selftest");
    assert!(
        String::from_utf8_lossy(&wrong.stderr)
            .contains("kio-ci toolchain install python --helpers=pipx:mypy"),
        "{wrong:?}"
    );
}
