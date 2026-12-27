use super::{Project, fs};

#[test]
fn missing_mirrors_and_unregistered_packages_fail_their_own_checks() {
    let p = Project::new();
    p.put("some dir/package.json", "{}");
    p.put("test-data/emissions/rust/example/host/Cargo.toml", "");
    p.put("test-data/emissions/rust/example/host/lakefile.toml", "");
    p.put("kio-rs/Cargo.toml", "[package]\nversion = \"1.2.3\"\n");
    p.put("LICENSE-APACHE", "root");
    p.put("kio-rs/LICENSE-APACHE", "different");
    p.put("COPYING", "combined");
    p.git(&["add", "."]);
    let errors = p.test(&["run", "repo-lint/license-check"], 1);
    for file in [
        "some dir/package.json",
        "host/lakefile.toml",
        "kio-rs/LICENSE-APACHE",
        "COPYING",
        "LICENSE-MIT",
        "kio-rs/Cargo.toml",
    ] {
        assert!(errors.contains(file), "{errors}");
    }
    assert!(!errors.contains("host/Cargo.toml"), "{errors}");
    let errors = p.test(&["run", "repo-lint/version-check"], 1);
    for file in [
        "kio-rs/dist/Cargo.toml",
        "tools/tree-sitter-kio/tree-sitter.json",
        "kio-repl-wasm/Cargo.toml",
        "website/package.json",
        "ci/Cargo.lock",
        ".mise/mise.optional.lock",
    ] {
        assert!(errors.contains(file), "{errors}");
    }
}

fn seed_manifests(p: &Project) {
    // An independent release miniature. The runner must check every mirror
    // even when the file that supplies the expected version changes.
    for (directory, name) in [
        ("kio-rs", "kio-lang"),
        ("kio-rs/dist", "kio"),
        ("kio-repl-wasm", "kio-repl-wasm"),
        ("ci", "kio-ci"),
        ("verification", "kio-verification"),
        ("ci/infra/kio-gen-rs", "kio-gen"),
        ("ci/infra/kio-ci-scheduler-rs", "kio-ci-scheduler"),
        ("ci/infra/kio-prime-check-rs", "kio-prime-check"),
        ("ci/infra/kio-test-runner-rs", "kio-test-runner-rs"),
    ] {
        let metadata = format!("name = \"{name}\"\nversion = \"1.2.3\"\n");
        p.put(
            &format!("{directory}/Cargo.toml"),
            &format!("[package]\n{metadata}license = \"MIT OR Apache-2.0\"\n"),
        );
        let mut lock = format!("[[package]]\n{metadata}");
        let dependencies: &[&str] = match directory {
            "ci" => &["kio-ci-scheduler", "kio-prime-check"],
            "ci/infra/kio-test-runner-rs" => &["kio-ci-scheduler"],
            "kio-rs/dist" | "kio-repl-wasm" => &["kio-lang"],
            _ => &[],
        };
        for dep in dependencies {
            lock.push_str(&format!(
                "[[package]]\nname = \"{dep}\"\nversion = \"1.2.3\"\n"
            ));
        }
        p.put(&format!("{directory}/Cargo.lock"), &lock);
    }
    p.put("kio-rs/fuzz/Cargo.toml", "[package]\nversion = \"0.0.0\"\n");
    p.put(
        "verification/lean/lakefile.toml",
        "version = \"1.2.3\"\nlicense = \"MIT OR Apache-2.0\"\n",
    );
    let json = r#"{"name":"fixture","version":"1.2.3","license":"MIT OR Apache-2.0"}"#;
    for dir in [
        "website",
        "tools/vscode-kio",
        "tools/highlight-agreement-js",
        "tools/tree-sitter-kio",
    ] {
        p.put(&format!("{dir}/package.json"), json);
        if dir != "tools/tree-sitter-kio" {
            let lock = r#"{"name":"fixture","version":"1.2.3","packages":{"":{"name":"fixture","version":"1.2.3"}}}"#;
            p.put(&format!("{dir}/package-lock.json"), lock);
        }
    }
    p.put(
        "tools/tree-sitter-kio/tree-sitter.json",
        &format!(r#"{{"metadata":{json}}}"#),
    );
    p.put(
        "tools/textmate-kio/kio.tmLanguage.json",
        r#"{"version":"1.2.3"}"#,
    );
    p.put(
        "tools/tree-sitter-kio/src/parser.c",
        ".major_version = 1,\n.minor_version = 2,\n.patch_version = 3,\n",
    );
    p.put("README.md", "Current version: 1.2.3 (pre-1.0)\n");
    p.put(
        "kio-rs/src/lib.rs",
        "pub const KIO_DOCS_BASE_URL: &str = \"https://example.org/blob/releases/v1.2.3\";\n",
    );
    p.put(
        "dist-workspace.toml",
        "[dist]\ncargo-dist-version = \"0.32.0\"\n",
    );
    p.put(
        ".mise/config.optional.toml",
        "[tools]\n\"aqua:axodotdev/cargo-dist\" = \"0.32.0\"\n",
    );
    p.put(
        ".mise/mise.optional.lock",
        "[[tools.\"aqua:axodotdev/cargo-dist\"]]\nversion = \"0.32.0\"\n",
    );
    for license in ["LICENSE-MIT", "LICENSE-APACHE"] {
        p.put(license, license);
        p.put(&format!("kio-rs/{license}"), license);
    }
    p.git(&["add", "."]);
}

#[test]
fn release_mirrors_include_transitive_local_packages() {
    let p = Project::new();
    seed_manifests(&p);
    let paths = [
        "kio-rs/dist/Cargo.lock",
        "kio-repl-wasm/Cargo.lock",
        "ci/infra/kio-test-runner-rs/Cargo.lock",
    ];
    for file in paths {
        let original = fs::read_to_string(p.0.join(file)).unwrap();
        let (root, local) = original.rsplit_once("[[package]]").unwrap();
        p.put(
            file,
            &format!("{root}[[package]]{}", local.replace("1.2.3", "1.2.4")),
        );
    }
    let errors = p.test(&["run", "repo-lint/version-check"], 1);
    for file in paths {
        assert!(errors.contains(file), "{file} missing from {errors}");
    }
}

#[test]
fn release_mirrors_check_npm_root_even_when_the_lock_header_agrees() {
    let p = Project::new();
    seed_manifests(&p);
    let file = "website/package-lock.json";
    p.put(
        file,
        r#"{"name":"fixture","version":"1.2.3","packages":{"":{"name":"fixture","version":"1.2.4"}}}"#,
    );
    let errors = p.test(&["run", "repo-lint/version-check"], 1);
    assert!(errors.contains(file), "{errors}");
}

#[test]
fn release_mirrors_match_each_locked_npm_name_to_its_manifest() {
    let p = Project::new();
    seed_manifests(&p);
    let file = "website/package-lock.json";
    let original = fs::read_to_string(p.0.join(file)).unwrap();
    for (header, root) in [
        ("other", "fixture"),
        ("fixture", "other"),
        ("other", "other"),
    ] {
        let mut lock: serde_json::Value = serde_json::from_str(&original).unwrap();
        lock["name"] = header.into();
        lock["packages"][""]["name"] = root.into();
        p.put(file, &lock.to_string());
        let errors = p.test(&["run", "repo-lint/version-check"], 1);
        assert!(
            errors.contains(file) && errors.contains("other"),
            "{errors}"
        );
    }
}

#[test]
fn release_mirrors_reject_drift_and_fields_in_the_wrong_table() {
    const VERSIONS: &str = "repo-lint/version-check";
    const LICENSES: &str = "repo-lint/license-check";
    let p = Project::new();
    seed_manifests(&p);
    let good = p.test(&["run", VERSIONS, LICENSES], 0);
    for path in [
        "kio-repl-wasm/Cargo.toml",
        "website/package.json",
        "tools/tree-sitter-kio/src/parser.c",
    ] {
        assert!(good.contains(&format!("{path} 1.2.3")), "{good}");
    }
    for (file, from, to, check) in [
        ("website/package.json", "1.2.3", "1.2.4", VERSIONS),
        ("kio-repl-wasm/Cargo.toml", "1.2.3", "1.2.4", VERSIONS),
        ("tools/tree-sitter-kio/src/parser.c", "1,", "4,", VERSIONS),
        ("tools/tree-sitter-kio/src/parser.c", "2,", "4,", VERSIONS),
        ("tools/tree-sitter-kio/src/parser.c", "3,", "4,", VERSIONS),
        ("kio-rs/fuzz/Cargo.toml", "0.0.0", "1.2.3", VERSIONS),
        ("dist-workspace.toml", "0.32.0", "0.1.0", VERSIONS),
        (".mise/config.optional.toml", "0.32.0", "0.1.0", VERSIONS),
        (".mise/mise.optional.lock", "0.32.0", "0.1.0", VERSIONS),
        (".mise/mise.optional.lock", "version =", "other =", VERSIONS),
        (
            "tools/tree-sitter-kio/tree-sitter.json",
            "metadata",
            "alternate",
            LICENSES,
        ),
        ("website/package.json", "MIT OR Apache-2.0", "MIT", LICENSES),
        ("website/package.json", "\"name\"", "\"alias\"", VERSIONS),
        (
            "website/package-lock.json",
            "\"name\"",
            "\"alias\"",
            VERSIONS,
        ),
        (
            "kio-rs/Cargo.toml",
            "license =",
            "[dependencies]\nlicense =",
            LICENSES,
        ),
        (
            "ci/infra/kio-gen-rs/Cargo.lock",
            "[[package]]",
            "[[package]]\nname = \"unchecked\"\nversion = \"1.2.3\"\n[[package]]",
            VERSIONS,
        ),
        ("ci/Cargo.lock", "kio-ci-scheduler", "other", VERSIONS),
        ("ci/Cargo.lock", "kio-prime-check", "other", VERSIONS),
        (
            "verification/Cargo.lock",
            "kio-verification",
            "other",
            VERSIONS,
        ),
        (
            "ci/Cargo.lock",
            "name = \"kio-ci\"",
            "source = \"registry\"\nname = \"kio-ci\"",
            VERSIONS,
        ),
        (
            "tools/vscode-kio/package-lock.json",
            "1.2.3",
            "0.0.1",
            VERSIONS,
        ),
    ] {
        let original = fs::read_to_string(p.0.join(file)).unwrap();
        p.put(file, &original.replace(from, to));
        let errors = p.test(&["run", check], 1);
        assert!(errors.contains(file), "{file} missing from {errors}");
        p.put(file, &original);
    }
}
