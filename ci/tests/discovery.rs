//! Probe isolated installations, including helpers that shadow each other.
//! Neither the developer's PATH nor their managed tools supply a missing role.
mod support;
use kio_ci::plan::Selection;
use kio_ci::toolchain::{CATALOG, Origin, local::Search};
use std::fs;
use std::path::{Path, PathBuf};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let path = support::directory("kio ci tools");
        Self(path.canonicalize().unwrap())
    }
    fn bin(&self, name: &str) -> PathBuf {
        let dir = self.0.join(name);
        fs::create_dir_all(&dir).unwrap();
        dir
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn program(dir: &Path, name: &str, reply: &str, status: u8) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file = dir.join(name);
        fs::write(
            &file,
            format!("#!/bin/sh\necho '{reply}' >&2\nexit {status}\n"),
        )
        .unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
    }
    #[cfg(windows)]
    fs::write(
        dir.join(format!("{name}.cmd")),
        format!("@echo off\r\necho {reply}\r\nexit /b {status}\r\n"),
    )
    .unwrap();
}

#[test]
fn terminal_summary_requires_a_compatible_host_with_its_companions() {
    let fixture = Fixture::new();
    let bin = fixture.bin("bin");
    let list = || {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_kio-ci"))
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args(["toolchain", "list", "rust,python", "--format=local-ids"])
            .env("PATH", &bin)
            .env("RUSTUP_HOME", &fixture.0)
            .env("MISE_DATA_DIR", &fixture.0)
            .env("KIO_GENERAL_MISE_DATA_DIR", &fixture.0)
            .env("KIO_TOOLCHAINS_ROOT", fixture.0.join("store"))
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    program(&bin, "rustc", "rustc 1.100.1 (test)", 0);
    let python = if cfg!(windows) { "python" } else { "python3" };
    program(&bin, "node", "v24.24.0", 0);
    program(&bin, "pyright", "pyright 1.1.411", 0);
    program(&bin, python, "Python 2.7.18", 0);
    assert_eq!(list(), "\n");
    program(&bin, "cargo", "cargo 1.100.1", 0);
    assert_eq!(list(), "rust\n");
    program(&bin, python, "Python 3.12.16", 0);
    assert_eq!(list(), "rust,python\n");
    assert!(!fixture.0.join("store").exists());
}

#[test]
fn missing_companion_cannot_be_borrowed_from_a_different_installation() {
    let f = Fixture::new();
    let a = f.bin("compiler");
    let b = f.bin("different");
    let shim = f.bin("shims");
    program(&a, "rustc", "rustc 1.100.1 (test)", 0);
    program(&b, "cargo", "cargo 1.100.1", 0);
    program(&shim, "cargo", "cargo 1.100.1", 0);
    program(&shim, "rustc", "rustc 1.100.1", 0);
    let search = Search::from_directories(vec![shim, b, a.clone()]);
    assert!(search.discover("rust").unwrap().is_empty());
    program(&a, "cargo", "cargo 1.100.1", 1);
    assert!(search.discover("rust").unwrap().is_empty());
    program(&a, "cargo", "cargo 1.100.1", 0);
    let inventory = search.discover("rust").unwrap();
    assert_eq!(inventory.len(), 1);
    let Origin::Local(env) = &inventory[0].origin else {
        panic!()
    };
    assert_eq!(env.variables["RUSTUP_TOOLCHAIN"], None);
    assert_eq!(env.variables["RUSTC"], None);
    assert_eq!(
        env.variables["RUSTUP_AUTO_INSTALL"].as_deref(),
        Some("0".as_ref())
    );
}

#[test]
fn python_clients_resolve_mypy_without_adding_it_to_ordinary_cases() {
    let fixture = Fixture::new();
    let bin = fixture.bin("python");
    let helper = fixture.bin("checker");
    program(
        &bin,
        if cfg!(windows) { "python" } else { "python3" },
        "Python 3.12.16",
        0,
    );
    program(&bin, "node", "v24.24.0", 0);
    program(&bin, "pyright", "pyright 1.1.411", 0);
    let search = Search::from_directories(vec![bin, helper.clone()]);
    let ordinary = Selection::parse(&CATALOG, &["--impls=python"]).unwrap();
    assert_eq!(ordinary.local_inventory(&search).unwrap().len(), 1);
    let clients = ordinary.for_host_clients();
    assert!(clients.local_inventory(&search).unwrap().is_empty());
    program(&helper, "mypy", "cannot launch", 1);
    assert!(clients.local_inventory(&search).unwrap().is_empty());
    program(&helper, "mypy", "mypy", 0);
    assert!(clients.local_inventory(&search).unwrap().is_empty());
    program(&helper, "mypy", "mypy 2.4.0", 0);
    let tools = clients.local_inventory(&search).unwrap();
    assert_eq!(tools.len(), 1);
    assert!(std::env::split_paths(&tools[0].environment().search).any(|dir| dir == helper));
}

#[test]
fn helper_fallback_requires_a_search_order_that_works_in_the_worker() {
    let f = Fixture::new();
    let ts = f.bin("compiler");
    let node = f.bin("working node");
    program(&ts, "tsc", "Version 5.0.4", 0);
    program(&ts, "node", "not a Node executable", 0);
    program(&node, "node", "v24.24.0", 0);
    let search = Search::from_directories(vec![ts.clone(), node.clone()]);
    let selection = Selection::parse(&CATALOG, &["--impls=js@es2020,ts@5.0.4"]).unwrap();
    let tools = selection.local_inventory(&search).unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].host, "ts");
    let Origin::Local(env) = &tools[0].origin else {
        panic!()
    };
    assert_eq!(
        std::env::split_paths(&env.search)
            .take(2)
            .collect::<Vec<_>>(),
        [node.clone(), ts]
    );
    selection.resolve(&tools).unwrap();

    // Putting Node first would now substitute a different checker.
    program(&node, "tsc", "Version 6.0.3", 0);
    let tools = selection.local_inventory(&search).unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].version, "6.0.3".parse().unwrap());
    assert!(selection.resolve(&tools).unwrap_err().contains("5.0.4"));
}

#[test]
fn java_requires_a_complete_kit_and_sets_its_home() {
    let f = Fixture::new();
    let kit = f.bin("jdk");
    let bin = f.bin("jdk/bin");
    let maven = f.bin("maven");
    program(&bin, "javac", "javac 21.0.1", 0);
    program(&bin, "java", "java 21.0.1", 0);
    program(&bin, "jar", "jar 21.0.1", 0);
    program(&maven, "mvn", "Maven 3", 0);
    let search = Search::from_directories(vec![bin, maven]);
    assert!(search.discover("java").unwrap().is_empty());
    fs::write(kit.join("release"), "").unwrap();
    fs::write(f.bin("jdk/lib").join("modules"), "").unwrap();
    let tools = search.discover("java").unwrap();
    assert_eq!(tools.len(), 1);
    let Origin::Local(env) = &tools[0].origin else {
        panic!()
    };
    assert_eq!(env.variables["JAVA_HOME"].as_deref(), Some(kit.as_os_str()));
}

#[test]
fn all_declared_hosts_have_probes_but_embedded_execution_needs_no_node() {
    let search = Search::from_directories(vec![]);
    for host in CATALOG.hosts() {
        assert!(search.discover(host.name).unwrap().is_empty());
    }
    let plan = Selection::parse(&CATALOG, &["--impls=js"]).unwrap();
    let tools = plan.local_inventory(&search).unwrap();
    assert!(tools.is_empty());
    assert_eq!(
        plan.resolve(&tools).unwrap().hosts().collect::<Vec<_>>(),
        ["js"]
    );
}

#[test]
fn incompatible_and_prerelease_tools_are_not_candidates() {
    let f = Fixture::new();
    let old = f.bin("old");
    let preview = f.bin("preview");
    program(&old, "go", "go version go1.26.9 example", 0);
    program(&preview, "go", "go version go1.27rc2 example", 0);
    let search = Search::from_directories(vec![old, preview]);
    let plan = Selection::parse(&CATALOG, &["--impls=go"]).unwrap();
    let found = plan.local_inventory(&search).unwrap();
    assert!(found.is_empty(), "{found:?}");
    assert!(plan.resolve(&found).is_err());
}
