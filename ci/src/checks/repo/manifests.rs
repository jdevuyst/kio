//! Package metadata is checked at its owning table. A dependency with the
//! right version or license cannot satisfy a missing package field.
use super::{Verdict, paths, report};
use serde_json::Value;
use std::{fs, path::Path};

const LICENSE: &str = "MIT OR Apache-2.0";
pub(crate) const FUZZ: &str = "kio-rs/fuzz/Cargo.toml";
const DIST: &str = "aqua:axodotdev/cargo-dist";

// Both checks use this inventory. The second column selects the table
// containing package metadata, with an empty string for the document root.
pub(crate) const MANIFESTS: &[(&str, &str)] = &[
    ("kio-rs/Cargo.toml", "package"),
    ("kio-rs/dist/Cargo.toml", "package"),
    ("kio-repl-wasm/Cargo.toml", "package"),
    ("verification/Cargo.toml", "package"),
    ("verification/lean/lakefile.toml", ""),
    ("ci/Cargo.toml", "package"),
    ("ci/infra/kio-gen-rs/Cargo.toml", "package"),
    ("ci/infra/kio-ci-scheduler-rs/Cargo.toml", "package"),
    ("ci/infra/kio-prime-check-rs/Cargo.toml", "package"),
    ("ci/infra/kio-test-runner-rs/Cargo.toml", "package"),
    ("website/package.json", ""),
    ("tools/tree-sitter-kio/package.json", ""),
    ("tools/tree-sitter-kio/tree-sitter.json", "metadata"),
    ("tools/vscode-kio/package.json", ""),
    ("tools/highlight-agreement-js/package.json", ""),
];

fn document(path: &Path) -> Result<Value, String> {
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    if path.extension().is_some_and(|e| e == "json") {
        serde_json::from_str(&text).map_err(|e| e.to_string())
    } else {
        toml::from_str(&text).map_err(|e| e.to_string())
    }
}

fn field(doc: &Value, table: &str, name: &str) -> Verdict {
    let scope = if table.is_empty() { doc } else { &doc[table] };
    scope[name]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| {
            format!(
                "missing or invalid {name} in {}",
                if table.is_empty() {
                    "document root"
                } else {
                    table
                }
            )
        })
}

fn registered(path: &Path) -> bool {
    if MANIFESTS.iter().any(|(name, _)| path == Path::new(name)) || path == Path::new(FUZZ) {
        return true;
    }
    let Ok(relative) = path.strip_prefix("test-data/emissions") else {
        return false;
    };
    let mut parts = relative.iter().skip(2);
    parts.next() == Some("host".as_ref())
        && parts
            .next()
            .is_some_and(|p| p == "Cargo.toml" || p == "package.json")
        && parts.next().is_none()
}

pub(in crate::checks) fn licenses(root: &Path) -> Verdict {
    let mut errors = vec![];
    for file in ["LICENSE-APACHE", "LICENSE-MIT"] {
        let original = fs::read(root.join(file)).map_err(|e| errors.push(format!("{file}: {e}")));
        let copy = format!("kio-rs/{file}");
        let packaged = fs::read(root.join(&copy)).map_err(|e| errors.push(format!("{copy}: {e}")));
        if let (Ok(a), Ok(b)) = (original, packaged)
            && a != b
        {
            errors.push(format!("{copy} differs from {file}"));
        }
    }
    for name in [
        "LICENSE",
        "LICENSE.md",
        "LICENSE.txt",
        "COPYING",
        "COPYRIGHT",
    ] {
        match root.join(name).try_exists() {
            Ok(true) => errors.push(format!("unexpected combined license file {name}")),
            Ok(false) => (),
            Err(e) => errors.push(format!("{name}: {e}")),
        }
    }
    for &(file, table) in MANIFESTS {
        match document(&root.join(file)).and_then(|doc| field(&doc, table, "license")) {
            Ok(actual) if actual == LICENSE => (),
            Ok(actual) => errors.push(format!("{file}: expected {LICENSE}, found {actual}")),
            Err(e) => errors.push(format!("{file}: {e}")),
        }
    }
    for path in paths(
        root,
        &[
            "--",
            ":(glob)**/Cargo.toml",
            ":(glob)**/package.json",
            ":(glob)**/lakefile.toml",
        ],
    )? {
        if !registered(&path) {
            errors.push(format!("unregistered manifest: {}", path.display()));
        }
    }
    report(
        format!(
            "{} dual-licensed manifests and both crate license texts",
            MANIFESTS.len()
        ),
        errors,
    )
}

fn locked_version(doc: &Value, name: &str) -> Verdict {
    let entries = doc["package"].as_array().ok_or("missing package list")?;
    let mut matches = entries
        .iter()
        .filter(|entry| entry["name"] == name && entry.get("source").is_none());
    let entry = matches
        .next()
        .ok_or_else(|| format!("missing local package {name}"))?;
    if matches.next().is_some() {
        return Err(format!("ambiguous local package {name}"));
    }
    field(entry, "", "version")
}

fn parser_version(text: &str) -> Verdict {
    let mut lines = text
        .lines()
        .map(str::trim)
        .skip_while(|s| !s.starts_with(".major_version"));
    let mut values = vec![];
    for key in ["major", "minor", "patch"] {
        let value = lines
            .next()
            .and_then(|line| line.strip_prefix(&format!(".{key}_version = ")))
            .and_then(|line| line.strip_suffix(','))
            .filter(|s| !s.is_empty() && s.bytes().all(|n| n.is_ascii_digit()))
            .ok_or_else(|| format!("missing generated {key} version"))?;
        values.push(value);
    }
    Ok(values.join("."))
}

fn readme_version(text: &str) -> Verdict {
    text.lines()
        .find_map(|line| line.split_once("Current version:"))
        .and_then(|(_, tail)| tail.split_whitespace().next())
        .map(|version| version.trim_matches('*').to_owned())
        .ok_or("missing current version".into())
}

fn docs_version(text: &str) -> Verdict {
    text.lines()
        .find(|line| line.starts_with("pub const KIO_DOCS_BASE_URL:"))
        .and_then(|line| line.split_once("/blob/releases/v"))
        .and_then(|(_, tail)| tail.split_once('"'))
        .map(|(version, _)| version.to_owned())
        .ok_or("missing version in KIO_DOCS_BASE_URL".into())
}

#[derive(Default)]
struct Inventory {
    checked: Vec<String>,
    errors: Vec<String>,
}

impl Inventory {
    fn check(&mut self, file: &str, actual: Verdict, expected: &str, source: &str) {
        match actual {
            Ok(version) if version == expected => self.checked.push(format!("{file} {version}")),
            Ok(version) => self.errors.push(format!(
                "{file}: expected {expected} from {source}, found {version}"
            )),
            Err(error) => self.errors.push(format!("{file}: {error}")),
        }
    }
}

pub(in crate::checks) fn versions(root: &Path) -> Verdict {
    let mut inventory = Inventory::default();
    let version = |file: &str, table| {
        document(&root.join(file)).and_then(|doc| field(&doc, table, "version"))
    };
    let (&(source, table), others) = MANIFESTS
        .split_first()
        .expect("the compiler defines the release version");
    let expected = version(source, table).map_err(|e| format!("{source}: {e}"))?;
    inventory.checked.push(format!("{source} {expected}"));
    for &(file, table) in others {
        inventory.check(file, version(file, table), &expected, source);
    }
    for (file, names) in [
        ("kio-rs/Cargo.lock", &["kio-lang"][..]),
        ("verification/Cargo.lock", &["kio-verification"]),
        ("kio-rs/dist/Cargo.lock", &["kio", "kio-lang"]),
        ("kio-repl-wasm/Cargo.lock", &["kio-repl-wasm", "kio-lang"]),
        (
            "ci/Cargo.lock",
            &["kio-ci", "kio-ci-scheduler", "kio-prime-check"],
        ),
        ("ci/infra/kio-gen-rs/Cargo.lock", &["kio-gen"]),
        (
            "ci/infra/kio-ci-scheduler-rs/Cargo.lock",
            &["kio-ci-scheduler"],
        ),
        (
            "ci/infra/kio-prime-check-rs/Cargo.lock",
            &["kio-prime-check"],
        ),
        (
            "ci/infra/kio-test-runner-rs/Cargo.lock",
            &["kio-test-runner-rs", "kio-ci-scheduler"],
        ),
    ] {
        match document(&root.join(file)) {
            Ok(doc) => {
                for entry in doc["package"].as_array().into_iter().flatten() {
                    if entry.get("source").is_none()
                        && !entry["name"]
                            .as_str()
                            .is_some_and(|name| names.contains(&name))
                    {
                        inventory.errors.push(format!(
                            "{file}: unregistered local package {}",
                            entry["name"]
                        ));
                    }
                }
                for name in names {
                    inventory.check(
                        &format!("{file} ({name})"),
                        locked_version(&doc, name),
                        &expected,
                        source,
                    );
                }
            }
            Err(e) => inventory.errors.push(format!("{file}: {e}")),
        }
    }
    for directory in [
        "website",
        "tools/vscode-kio",
        "tools/highlight-agreement-js",
    ] {
        let manifest = format!("{directory}/package.json");
        let file = format!("{directory}/package-lock.json");
        let name = document(&root.join(&manifest)).and_then(|doc| field(&doc, "", "name"));
        if let Err(error) = &name {
            inventory.errors.push(format!("{manifest}: {error}"));
        }
        match document(&root.join(&file)) {
            Ok(doc) => {
                for (suffix, entry) in [("", &doc), (" (root package)", &doc["packages"][""])] {
                    let label = format!("{file}{suffix}");
                    if let Ok(name) = &name {
                        inventory.check(
                            &format!("{label} name"),
                            field(entry, "", "name"),
                            name,
                            &manifest,
                        );
                    }
                    inventory.check(&label, field(entry, "", "version"), &expected, source);
                }
            }
            Err(e) => inventory.errors.push(format!("{file}: {e}")),
        }
    }
    let grammar = "tools/textmate-kio/kio.tmLanguage.json";
    inventory.check(grammar, version(grammar, ""), &expected, source);
    for (file, extract) in [
        ("README.md", readme_version as fn(&str) -> Verdict),
        ("kio-rs/src/lib.rs", docs_version),
        ("tools/tree-sitter-kio/src/parser.c", parser_version),
    ] {
        inventory.check(
            file,
            fs::read_to_string(root.join(file))
                .map_err(|e| e.to_string())
                .and_then(|s| extract(&s)),
            &expected,
            source,
        );
    }
    inventory.check(FUZZ, version(FUZZ, "package"), "0.0.0", "cargo-fuzz policy");

    let workspace = "dist-workspace.toml";
    let config = ".mise/config.optional.toml";
    let lock = ".mise/mise.optional.lock";
    let dist =
        document(&root.join(workspace)).and_then(|d| field(&d, "dist", "cargo-dist-version"));
    let requested = document(&root.join(config)).and_then(|d| field(&d, "tools", DIST));
    let locked = document(&root.join(lock)).and_then(|d| {
        let Some([tool]) = d["tools"][DIST].as_array().map(Vec::as_slice) else {
            return Err(format!("expected one locked {DIST}"));
        };
        field(tool, "", "version")
    });
    match dist {
        Ok(value) => {
            inventory.checked.push(format!("{workspace} {value}"));
            inventory.check(config, requested, &value, workspace);
            inventory.check(lock, locked, &value, workspace);
        }
        Err(e) => {
            inventory.errors.push(format!("{workspace}: {e}"));
            for (file, result) in [(config, requested), (lock, locked)] {
                if let Err(e) = result {
                    inventory.errors.push(format!("{file}: {e}"));
                }
            }
        }
    }
    report(inventory.checked.join("\n"), inventory.errors)
}
