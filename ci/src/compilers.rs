//! Compiler build products owned by CI. Other Cargo targets are personal.
use std::path::{Path, PathBuf};

pub(crate) const TARGET: &str = "target/kio-corpus-tools/compilers";

// Cleanup also owns the two retired targets. Only TARGET can supply a new build.
pub(crate) const TEST_TARGETS: [&str; 3] = [
    TARGET,
    "target/kio-corpus-tools/kio-lsp-cli",
    "target/kio-corpus-tools/kio-prime",
];

pub(crate) fn executable(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

// Keep the compiler features in the distribution manifest. Using defaults or
// Cargo's --all-features here would also enable unrelated future features.
pub(crate) fn test_features(workspace: &Path) -> Result<String, String> {
    let file = workspace.join("dist/Cargo.toml");
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    requested(&text).map_err(|e| format!("{}: {e}", file.display()))
}

fn requested(manifest: &str) -> Result<String, String> {
    #[derive(serde::Deserialize)]
    struct Dist {
        dependencies: Dependencies,
    }
    #[derive(serde::Deserialize)]
    struct Dependencies {
        #[serde(rename = "kio-lang")]
        compiler: Dependency,
    }
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "kebab-case")]
    struct Dependency {
        path: String,
        default_features: bool,
        features: Vec<String>,
    }
    let mut dep = toml::from_str::<Dist>(manifest)
        .map_err(|e| e.to_string())?
        .dependencies
        .compiler;
    if dep.default_features
        || dep.path != ".."
        || dep.features.is_empty()
        || dep.features.iter().any(|f| {
            f.is_empty()
                || matches!(f.as_str(), "prime" | "default")
                || f.contains(',')
                || f.contains(char::is_whitespace)
        })
    {
        return Err("expected the checkout's kio-lang with explicit distribution features and no default or prime".into());
    }
    dep.features.push("prime".into());
    Ok(dep.features.join(","))
}

pub(crate) type Features = std::collections::BTreeSet<String>;

pub(crate) struct Resolution {
    pub(crate) package: String,
    pub(crate) features: Features,
}

/// Ask Cargo for the resolved node, including features activated indirectly.
pub(crate) fn resolved(metadata: &[u8]) -> Result<Resolution, String> {
    #[derive(serde::Deserialize)]
    struct Metadata {
        packages: Vec<Package>,
        resolve: Graph,
    }
    #[derive(serde::Deserialize)]
    struct Package {
        name: String,
        id: String,
    }
    #[derive(serde::Deserialize)]
    struct Graph {
        nodes: Vec<Node>,
    }
    #[derive(serde::Deserialize)]
    struct Node {
        id: String,
        features: Features,
    }

    let graph: Metadata =
        serde_json::from_slice(metadata).map_err(|e| format!("invalid Cargo metadata: {e}"))?;
    let mut found = graph.packages.iter().filter(|p| p.name == "kio-lang");
    let package = found.next().ok_or("missing kio-lang in Cargo metadata")?;
    if found.next().is_some() {
        return Err("multiple versions of kio-lang in Cargo metadata".into());
    }
    graph
        .resolve
        .nodes
        .into_iter()
        .find(|n| n.id == package.id)
        .map(|n| Resolution {
            package: n.id,
            features: n.features,
        })
        .ok_or_else(|| "missing resolved kio-lang features".into())
}

pub(crate) fn compare_features(mut release: Features, test: &Features) -> Result<(), String> {
    if release.contains("default") || !release.insert("prime".into()) {
        return Err("the distributed kio-lang must omit default and prime".into());
    }
    if &release != test {
        let missing: Vec<_> = release.difference(test).collect();
        let extra: Vec<_> = test.difference(&release).collect();
        return Err(format!(
            "CI kio-lang must use release features plus prime. Missing {missing:?}, extra {extra:?}"
        ));
    }
    Ok(())
}

impl Resolution {
    // Confirm the selected Cargo artifacts before copying or recording them.
    // A target triple in local Cargo configuration can redirect the build,
    // leaving older executables at the expected paths.
    pub(crate) fn check_artifacts(&self, messages: &[u8], debug: &Path) -> Result<(), String> {
        #[derive(serde::Deserialize)]
        #[serde(tag = "reason")]
        enum Message {
            #[serde(rename = "compiler-artifact")]
            Artifact {
                package_id: String,
                target: Target,
                features: Features,
                executable: Option<PathBuf>,
            },
            #[serde(other)]
            Other,
        }
        #[derive(serde::Deserialize)]
        struct Target {
            name: String,
            kind: Vec<String>,
        }
        let mut needed = std::collections::BTreeSet::from(["kio_lang", "kio", "kio-prime"]);
        for line in messages.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
            let Message::Artifact {
                package_id,
                target,
                features,
                executable: path,
            } = serde_json::from_slice(line).map_err(|e| format!("invalid Cargo output: {e}"))?
            else {
                continue;
            };
            if package_id != self.package {
                continue;
            }
            let name = target.name.as_str();
            match name {
                "kio_lang" if target.kind == ["lib"] => (),
                "kio" | "kio-prime" if target.kind == ["bin"] => {
                    let expected = executable(debug, name);
                    let path = path.ok_or_else(|| format!("missing executable for {name}"))?;
                    let canon = |p: &Path| {
                        p.canonicalize()
                            .map_err(|e| format!("{}: {e}", p.display()))
                    };
                    if canon(&path)? != canon(&expected)? {
                        return Err(format!(
                            "Cargo built {} instead of {}",
                            path.display(),
                            expected.display()
                        ));
                    }
                }
                _ => continue,
            }
            if !needed.remove(name) {
                return Err(format!("duplicate Cargo artifact for {name}"));
            }
            if features != self.features {
                return Err(format!(
                    "Cargo built {name} with {features:?}, expected {:?}",
                    self.features
                ));
            }
        }
        if !needed.is_empty() {
            return Err(format!("missing kio-lang artifacts {needed:?}"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_prime_is_added_to_the_distribution() {
        let manifest = r#"[dependencies]
kio-lang = { path = "..", default-features = false, features = ["surface", "cli", "lsp"] }"#;
        assert_eq!(requested(manifest).unwrap(), "surface,cli,lsp,prime");
        for wrong in [
            manifest.replace("false", "true"),
            manifest.replace("cli", "prime"),
            manifest.replace("cli", "default"),
            manifest.replace("..", "other"),
        ] {
            assert!(requested(&wrong).is_err());
        }
    }
    #[test]
    fn compare_resolved_features_including_transitive_activations() {
        let graph = br#"{
            "packages":[{"name":"kio-lang","id":"lib"},{"name":"kio","id":"bin"}],
            "resolve":{"nodes":[
                {"id":"bin","features":[]},
                {"id":"lib","features":["cli","repl","repl-core"]}
            ]}
        }"#;
        let release = resolved(graph).unwrap().features;
        let mut test = release.clone();
        assert!(compare_features(release.clone(), &test).is_err());
        test.insert("prime".into());
        compare_features(release.clone(), &test).unwrap();
        assert!(compare_features(test.clone(), &test).is_err());
        let mut defaults = release.clone();
        defaults.insert("default".into());
        test.insert("default".into());
        assert!(compare_features(defaults, &test).is_err());
        test.remove("repl-core");
        let diagnostic = compare_features(release, &test).unwrap_err();
        assert!(diagnostic.contains("repl-core") && diagnostic.contains("default"));
    }

    #[test]
    fn both_binaries_and_the_library_must_match_the_resolved_test_build() {
        use serde_json::json;
        use std::fs;

        let debug = crate::scratch::new_directory(&std::env::temp_dir(), "kio-artifacts-").unwrap();
        let resolution = Resolution {
            package: "compiler".into(),
            features: Features::from(["prime".into()]),
        };
        let kio = executable(&debug, "kio");
        let prime = executable(&debug, "kio-prime");
        fs::write(&kio, "full").unwrap();
        fs::write(&prime, "prime").unwrap();
        let artifact = |name: &str, kind: &str, path: Option<&Path>| {
            json!({
                "reason": "compiler-artifact", "package_id": "compiler",
                "target": {"name":name, "kind":[kind]}, "features":["prime"], "executable": path
            })
        };
        let expected = [
            artifact("kio_lang", "lib", None),
            artifact("kio", "bin", Some(&kio)),
            artifact("kio-prime", "bin", Some(&prime)),
        ];
        let check = |items: &[serde_json::Value]| {
            let lines = items
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n");
            resolution.check_artifacts(lines.as_bytes(), &debug)
        };
        check(&expected).unwrap();
        assert!(check(&expected[..2]).unwrap_err().contains("kio-prime"));
        for i in 0..3 {
            let mut wrong = expected.clone();
            wrong[i]["features"] = json!(["prime", "default"]);
            assert!(check(&wrong).unwrap_err().contains("default"));
        }
        let mut wrong = expected.clone();
        wrong[1]["executable"] = json!(prime);
        assert!(check(&wrong).unwrap_err().contains("instead of"));
        let mut wrong = expected;
        wrong[0]["package_id"] = json!("unrelated");
        assert!(check(&wrong).unwrap_err().contains("kio_lang"));
        fs::remove_dir_all(debug).unwrap();
    }
}
