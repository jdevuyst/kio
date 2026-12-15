//! Artifact addressing supplied independently of emitted backend source.
//!
//! The corpus harness supplies the Kio source package name and an optional,
//! already-selected backend namespace override. A runner derives its backend's
//! specified default namespace from the source name only when that override is
//! absent. The resulting effective namespace—not the package name—is backend
//! artifact identity. This is an independent ABI consumer: it deliberately
//! shares no compiler implementation.

const RUST_KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
    "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "Self", "static", "struct", "super", "trait", "true", "try", "type",
    "typeof", "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

const GO_KEYWORDS: &[&str] = &[
    "break",
    "case",
    "chan",
    "const",
    "continue",
    "default",
    "defer",
    "else",
    "fallthrough",
    "for",
    "func",
    "go",
    "goto",
    "if",
    "import",
    "interface",
    "map",
    "package",
    "range",
    "return",
    "select",
    "struct",
    "switch",
    "type",
    "var",
];

const JAVA_KEYWORDS: &[&str] = &[
    "_",
    "abstract",
    "assert",
    "boolean",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extends",
    "false",
    "final",
    "finally",
    "float",
    "for",
    "goto",
    "if",
    "implements",
    "import",
    "instanceof",
    "int",
    "interface",
    "long",
    "native",
    "new",
    "null",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "short",
    "static",
    "strictfp",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "true",
    "try",
    "void",
    "volatile",
    "while",
];

// Union of Python/stdlib_module_names.h in the CPython releases pinned
// by specs/backends/python.md. Refresh from those upstream inventories.
const PYTHON_STDLIB_ROOT_NAMES: &str = include_str!("python-stdlib.txt");

const PYTHON_KEYWORDS: &[&str] = &[
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue",
    "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import",
    "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while",
    "with", "yield",
];

const SWIFT_RESERVED: &[&str] = &[
    "associatedtype",
    "class",
    "deinit",
    "enum",
    "extension",
    "fileprivate",
    "func",
    "import",
    "init",
    "inout",
    "internal",
    "let",
    "open",
    "operator",
    "private",
    "protocol",
    "public",
    "rethrows",
    "static",
    "struct",
    "subscript",
    "typealias",
    "var",
    "break",
    "case",
    "continue",
    "default",
    "defer",
    "do",
    "else",
    "fallthrough",
    "for",
    "guard",
    "if",
    "in",
    "repeat",
    "return",
    "switch",
    "where",
    "while",
    "as",
    "catch",
    "false",
    "is",
    "nil",
    "super",
    "self",
    "Self",
    "throw",
    "throws",
    "true",
    "try",
    "Any",
    "Foundation",
    "Swift",
];

#[derive(Clone, Debug, Eq, PartialEq)]
struct ArtifactInput {
    package_name: String,
    namespace_override: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ArtifactIdentity {
    /// The exact source package name supplied by the harness.
    pub(crate) package_name: String,
    /// The backend namespace in the spelling its runner uses. For Rust this
    /// is the rustc crate identifier, after Cargo's `-` → `_` mapping.
    pub(crate) namespace: String,
}

/// Ordered artifact-address options shared by every runner CLI.
///
/// Semantic interface data deliberately has no representation here. A named
/// protocol owns that contract; these arguments identify only the artifact
/// produced by the package build.
#[derive(Default)]
pub(crate) struct ArtifactIdentityArgs {
    artifacts: Vec<ArtifactInput>,
}

impl ArtifactIdentityArgs {
    /// Consume one artifact-identity option from a runner's ordinary argv
    /// parser. Returns `Ok(false)` when `arg` belongs to that runner.
    pub(crate) fn consume<'a, I>(&mut self, arg: &str, iter: &mut I) -> Result<bool, String>
    where
        I: Iterator<Item = &'a String>,
    {
        match arg {
            "--package-name" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "--package-name requires a value".to_owned())?;
                self.record_package_name(value)?;
                Ok(true)
            }
            "--artifact-namespace" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "--artifact-namespace requires a value".to_owned())?;
                self.record_namespace_override(value)?;
                Ok(true)
            }
            _ if arg.starts_with("--package-name=") => {
                self.record_package_name(&arg["--package-name=".len()..])?;
                Ok(true)
            }
            _ if arg.starts_with("--artifact-namespace=") => {
                self.record_namespace_override(&arg["--artifact-namespace=".len()..])?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    fn record_package_name(&mut self, value: &str) -> Result<(), String> {
        if !kio_package_name(value) {
            return Err(format!(
                "invalid --package-name `{value}`: each lowercase ASCII word contains \
                 letters followed by optional digits; separate words with one `_`, \
                 with at most one leading `_` and any number of trailing underscores"
            ));
        }
        self.artifacts.push(ArtifactInput {
            package_name: value.to_owned(),
            namespace_override: None,
        });
        Ok(())
    }

    /// Record the effective namespace override for the preceding
    /// `--package-name`. The runner invocation is already backend-local: the
    /// harness selects the configured value before this CLI boundary.
    fn record_namespace_override(&mut self, value: &str) -> Result<(), String> {
        if value.is_empty() {
            return Err("--artifact-namespace requires a non-empty namespace".to_owned());
        }
        let artifact = self.artifacts.last_mut().ok_or_else(|| {
            "--artifact-namespace must follow the --package-name of the artifact it describes"
                .to_owned()
        })?;
        if artifact.namespace_override.is_some() {
            return Err(
                "--artifact-namespace specified more than once for the preceding --package-name"
                    .to_owned(),
            );
        }
        artifact.namespace_override = Some(value.to_owned());
        Ok(())
    }

    pub(crate) fn resolve(
        &self,
        backend: &str,
        expected_packages: usize,
    ) -> Result<Vec<ArtifactIdentity>, String> {
        if self.artifacts.len() != expected_packages {
            return Err(format!(
                "runner requires {expected_packages} --package-name argument{}, got {}",
                if expected_packages == 1 { "" } else { "s" },
                self.artifacts.len()
            ));
        }
        self.artifacts
            .iter()
            .map(|artifact| {
                resolve(
                    backend,
                    &artifact.package_name,
                    artifact.namespace_override.as_deref(),
                )
                .map(|namespace| ArtifactIdentity {
                    package_name: artifact.package_name.clone(),
                    namespace,
                })
            })
            .collect()
    }
}

/// Resolve one artifact's exact runner namespace without reading emitted
/// source. Keep this independent default derivation deliberately small and
/// vector-tested against the public backend contract: importing compiler code
/// here would make the runner agree with an emitter bug by construction.
fn resolve(
    backend: &str,
    package_name: &str,
    explicit_namespace: Option<&str>,
) -> Result<String, String> {
    if !kio_package_name(package_name) {
        return Err(format!(
            "invalid --package-name `{package_name}`: expected a Kio package name"
        ));
    }
    if let Some(namespace) = explicit_namespace {
        if backend == "kio-prime" {
            return Err(
                "kio-prime artifacts carry the source package name verbatim and have no separate backend namespace"
                    .to_owned(),
            );
        }
        validate_explicit_namespace(backend, namespace)?;
        return Ok(namespace.to_owned());
    }
    let namespace = match backend {
        "js" | "ts" => portable_stem(package_name.to_owned()),
        "python" => {
            if PYTHON_KEYWORDS.contains(&package_name)
                || python_static_namespace(package_name)
                || PYTHON_STDLIB_ROOT_NAMES
                    .lines()
                    .any(|name| name == package_name)
            {
                format!("{package_name}_")
            } else {
                portable_stem(package_name.to_owned())
            }
        }
        "java" if package_name == "java" => "java_".to_owned(),
        "java" => portable_stem(keyword_escape(package_name, JAVA_KEYWORDS)),
        "rust" if package_name == "std" => "std_".to_owned(),
        "rust" => keyword_escape(package_name, RUST_KEYWORDS),
        "go" => {
            if GO_KEYWORDS.contains(&package_name) || package_name == "main" {
                format!("{package_name}_")
            } else {
                package_name.to_owned()
            }
        }
        "swift" => {
            let base = source_package_type_name(package_name);
            if SWIFT_RESERVED.contains(&base.as_str()) || swift_support_brand_collision(&base) {
                let stem = base.trim_end_matches('_');
                format!("{stem}Package{}", &base[stem.len()..])
            } else {
                portable_stem(base)
            }
        }
        "haskell" => {
            let base = source_package_type_name(package_name);
            if matches!(base.as_str(), "Main" | "Prelude") {
                format!("{base}Package")
            } else {
                portable_stem(base)
            }
        }
        "kio-prime" => package_name.to_owned(),
        _ => return Err(format!("unknown runner backend `{backend}`")),
    };
    Ok(namespace)
}

/// Artifact identities here are ASCII identifiers without extensions.
pub(crate) fn windows_device_stem(name: &str) -> bool {
    let lowercase = name.to_ascii_lowercase();
    matches!(lowercase.as_str(), "con" | "prn" | "aux" | "nul")
        || (lowercase.starts_with("com") || lowercase.starts_with("lpt"))
            && lowercase.len() == 4
            && matches!(lowercase.as_bytes()[3], b'1'..=b'9')
}

fn portable_stem(mut name: String) -> String {
    if windows_device_stem(&name) {
        name.push('_');
    }
    name
}

fn ascii_ident(value: &str) -> bool {
    let mut chars = value.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Validate the source-language package-name contract independently of the
/// compiler parser. Package names use Kio value-name spelling: lowercase
/// words of lowercase ASCII letters followed by optional digits, separated by
/// one underscore, with at most one leading and any trailing underscores.
fn kio_package_name(value: &str) -> bool {
    if value.starts_with("__") {
        return false;
    }
    value.trim_matches('_').split('_').all(|word| {
        let letters = word.bytes().take_while(u8::is_ascii_lowercase).count();
        letters > 0 && word[letters..].bytes().all(|byte| byte.is_ascii_digit())
    })
}

/// Validate an explicit namespace against the backend's published grammar.
///
/// Besides keeping the runner independent of compiler implementation, this is
/// a security boundary: namespace strings become artifact paths, import names,
/// and native compiler arguments. They must never be accepted as arbitrary
/// path fragments merely because the corpus harness supplied them.
fn validate_explicit_namespace(backend: &str, value: &str) -> Result<(), String> {
    let valid = match backend {
        "js" | "ts" => ascii_ident(value),
        "python" => {
            ascii_ident(value)
                && !PYTHON_KEYWORDS.contains(&value)
                && !python_static_namespace(value)
        }
        "java" => value
            .split('.')
            .all(|segment| java_ident(segment) && !JAVA_KEYWORDS.contains(&segment)),
        "rust" => {
            ascii_ident(value)
                && !RUST_KEYWORDS.contains(&value)
                && !value.trim_matches('_').is_empty()
        }
        "go" => {
            let mut chars = value.chars();
            let grammar_ok = chars
                .next()
                .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
                && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
            grammar_ok && !GO_KEYWORDS.contains(&value) && value != "main" && value != "_"
        }
        "swift" => {
            let mut chars = value.chars();
            chars.next().is_some_and(|c| c.is_ascii_uppercase())
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !SWIFT_RESERVED.contains(&value)
                && !swift_support_brand_collision(value)
        }
        "haskell" => {
            !matches!(value, "Main" | "Prelude")
                && value.split('.').all(|segment| {
                    let mut chars = segment.chars();
                    chars.next().is_some_and(|c| c.is_ascii_uppercase())
                        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '\''))
                })
        }
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err(format!(
            "invalid --artifact-namespace `{value}` for backend `{backend}`"
        ))
    }
}

fn java_ident(value: &str) -> bool {
    let mut chars = value.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, '_' | '$'))
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '$'))
}

fn keyword_escape(name: &str, keywords: &[&str]) -> String {
    if keywords.contains(&name) {
        format!("{name}_")
    } else {
        name.to_owned()
    }
}

#[allow(dead_code)] // Only runners with source-named package types need this spelling.
pub(crate) fn source_package_type_name(name: &str) -> String {
    let trailing = name.len() - name.trim_end_matches('_').len();
    format!("{}{}", title_words(name), "_".repeat(trailing))
}

fn title_words(name: &str) -> String {
    name.trim_matches('_')
        .split('_')
        .map(|word| {
            let mut chars = word.chars();
            chars
                .next()
                .map(|first| first.to_ascii_uppercase().to_string() + chars.as_str())
                .unwrap_or_default()
        })
        .collect::<String>()
}

fn python_static_namespace(name: &str) -> bool {
    name == "kio_static"
}

fn swift_support_brand_collision(name: &str) -> bool {
    matches!(
        name,
        "KioUnit" | "KioNative" | "KioNativeConstructor" | "Product" | "Sum"
    ) || [
        "KioFacade_",
        "KioHostTypeMk_",
        "KioHostTypeIdentity_",
        "KioNewtype_",
        "KioNewtypeMk_",
        "KioForall_",
    ]
    .iter()
    .any(|prefix| name.starts_with(prefix))
        || name.strip_prefix("KioApply").is_some_and(|arity| {
            !arity.is_empty() && arity.bytes().all(|byte| byte.is_ascii_digit())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_inventory_is_sorted_unique_and_contains_only_identifiers() {
        let mut previous = "";
        for name in PYTHON_STDLIB_ROOT_NAMES.lines() {
            assert!(
                ascii_ident(name) && previous < name,
                "{name:?} after {previous:?}"
            );
            previous = name;
        }
        assert!(!previous.is_empty());
    }

    #[test]
    fn fixed_default_vectors_match_the_public_backend_contract() {
        let vectors = [
            ("js", "greeter", "greeter"),
            ("js", "con", "con_"),
            ("ts", "con", "con_"),
            ("python", "con", "con_"),
            ("java", "con", "con_"),
            ("go", "con", "con"),
            ("rust", "con", "con"),
            ("swift", "_con", "Con_"),
            ("haskell", "_con", "Con_"),
            ("ts", "greeter", "greeter"),
            ("python", "match", "match"),
            ("python", "class", "class_"),
            ("python", "class_", "class_"),
            ("python", "sys", "sys_"),
            ("python", "builtins", "builtins_"),
            ("python", "_io", "_io_"),
            ("python", "time", "time_"),
            ("python", "marshal", "marshal_"),
            ("python", "errno", "errno_"),
            ("python", "calendar", "calendar_"),
            ("python", "json", "json_"),
            ("python", "typing", "typing_"),
            ("python", "winreg", "winreg_"),
            ("python", "tomllib", "tomllib_"),
            ("python", "profiling", "profiling_"),
            ("python", "acme_calendar", "acme_calendar"),
            ("python", "kio_static", "kio_static_"),
            ("python", "kio_static_v1", "kio_static_v1"),
            ("python", "kio_static_tools", "kio_static_tools"),
            ("java", "package", "package_"),
            ("java", "shapes", "shapes"),
            ("rust", "two_part", "two_part"),
            ("rust", "match", "match_"),
            ("rust", "std", "std_"),
            ("rust", "core", "core"),
            ("go", "select", "select_"),
            ("go", "main", "main_"),
            ("go", "internal", "internal"),
            ("go", "unit", "unit"),
            ("go", "product", "product"),
            ("go", "sum", "sum"),
            ("go", "kio_sum", "kio_sum"),
            ("swift", "csv_reconcile", "CsvReconcile"),
            ("swift", "foundation", "FoundationPackage"),
            ("swift", "_my_app_", "MyApp_"),
            ("swift", "_kio_forall_", "KioForallPackage_"),
            ("swift", "kio_native", "KioNativePackage"),
            (
                "swift",
                "kio_native_constructor",
                "KioNativeConstructorPackage",
            ),
            ("swift", "kio_native_extra", "KioNativeExtra"),
            ("haskell", "csv_reconcile", "CsvReconcile"),
            ("haskell", "main", "MainPackage"),
            ("haskell", "prelude", "PreludePackage"),
            ("haskell", "_my_app_", "MyApp_"),
        ];
        for (backend, package, expected) in vectors {
            assert_eq!(resolve(backend, package, None).as_deref(), Ok(expected));
        }
    }

    #[test]
    fn explicit_overrides_preserve_haskell_and_rust_names() {
        assert_eq!(
            resolve("haskell", "ignored", Some("Com.Acme.Pkg")).as_deref(),
            Ok("Com.Acme.Pkg")
        );
        assert_eq!(
            resolve("rust", "ignored", Some("acme_pkg")).as_deref(),
            Ok("acme_pkg")
        );
    }

    #[test]
    fn kio_prime_has_no_separate_namespace_override() {
        let mut args = ArtifactIdentityArgs::default();
        args.record_package_name("guest").unwrap();
        args.record_namespace_override("other").unwrap();
        assert!(
            args.resolve("kio-prime", 1)
                .unwrap_err()
                .contains("no separate backend namespace")
        );
    }

    #[test]
    fn ordered_descriptors_allow_duplicate_package_names_with_distinct_namespaces() {
        let mut args = ArtifactIdentityArgs::default();
        args.record_package_name("same").unwrap();
        args.record_namespace_override("PkgA").unwrap();
        args.record_package_name("same").unwrap();
        args.record_namespace_override("PkgB").unwrap();

        assert_eq!(
            args.resolve("haskell", 2).unwrap(),
            [
                ArtifactIdentity {
                    package_name: "same".to_owned(),
                    namespace: "PkgA".to_owned(),
                },
                ArtifactIdentity {
                    package_name: "same".to_owned(),
                    namespace: "PkgB".to_owned(),
                },
            ]
        );
    }

    #[test]
    fn namespace_override_must_follow_its_package_descriptor() {
        let mut args = ArtifactIdentityArgs::default();
        assert!(
            args.record_namespace_override("PkgB")
                .unwrap_err()
                .contains("must follow the --package-name")
        );
    }

    #[test]
    fn one_artifact_cannot_repeat_its_namespace_override() {
        let mut args = ArtifactIdentityArgs::default();
        args.record_package_name("alpha").unwrap();
        args.record_namespace_override("PkgA").unwrap();
        assert!(
            args.record_namespace_override("PkgB")
                .unwrap_err()
                .contains("specified more than once")
        );
    }

    #[test]
    fn package_and_namespace_identity_cannot_escape_artifact_paths() {
        let mut args = ArtifactIdentityArgs::default();
        assert!(args.record_package_name("../guest").is_err());
        args.record_package_name("guest").unwrap();
        args.record_namespace_override("../../payload").unwrap();
        assert!(args.resolve("js", 1).is_err());

        let mut args = ArtifactIdentityArgs::default();
        args.record_package_name("guest").unwrap();
        args.record_namespace_override("class").unwrap();
        assert!(args.resolve("python", 1).is_err());
    }

    #[test]
    fn package_names_follow_the_kio_value_name_contract() {
        for accepted in ["a", "alpha", "a1", "_a", "a1_b2", "two_part", "foo__"] {
            assert!(kio_package_name(accepted), "rejected `{accepted}`");
        }
        for rejected in [
            "",
            "_",
            "_1",
            "_1a",
            "a1b",
            "foo_123",
            "foo__bar",
            "__internal",
            "Upper",
            "two-part",
            "with/slash",
            "é",
        ] {
            assert!(!kio_package_name(rejected), "accepted `{rejected}`");
        }
    }

    #[test]
    fn explicit_namespace_grammar_is_backend_specific() {
        for (backend, accepted) in [
            ("js", "pkg_name"),
            ("python", "pkg_name"),
            ("python", "sys"),
            ("python", "builtins"),
            ("python", "_io"),
            ("python", "__main__"),
            ("python", "kio_static_v1"),
            ("python", "kio_static_tools"),
            ("java", "com.acme.pkg"),
            ("rust", "acme_pkg"),
            ("rust", "std"),
            ("go", "acme_pkg"),
            ("go", "internal"),
            ("go", "unit"),
            ("go", "product"),
            ("go", "sum"),
            ("go", "kio_sum"),
            ("go", "____"),
            ("swift", "AcmePkg"),
            ("swift", "KioNativeExtra"),
            ("swift", "KioNativeConstructorExtra"),
            ("swift", "KioHostTypeIdentity"),
            ("swift", "KioHostType_Example"),
            ("haskell", "Com.Acme.Pkg"),
        ] {
            validate_explicit_namespace(backend, accepted)
                .unwrap_or_else(|e| panic!("{backend} rejected {accepted}: {e}"));
        }
        for (backend, rejected) in [
            ("js", "pkg/name"),
            ("python", "class"),
            ("python", "kio_static"),
            ("java", "com.class.pkg"),
            ("rust", "acme-pkg"),
            ("rust", "match"),
            ("go", "main"),
            ("go", "_"),
            ("swift", "Foundation"),
            ("swift", "KioNative"),
            ("swift", "KioNativeConstructor"),
            ("swift", "KioHostTypeIdentity_api__Box"),
            ("haskell", "Main"),
        ] {
            assert!(
                validate_explicit_namespace(backend, rejected).is_err(),
                "{backend} accepted {rejected}"
            );
        }
    }
}
