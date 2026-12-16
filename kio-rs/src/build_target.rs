//! Build-target vocabulary shared by dispatch, configuration, and tooling.

use crate::config_fields::{ConfigField, FieldDefault};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildTarget {
    Js,
    Ts,
    Go,
    Python,
    Java,
    Swift,
    Haskell,
    Rust,
    KioPrime,
}

impl BuildTarget {
    pub const ALL: &'static [Self] = &[
        Self::Js,
        Self::Ts,
        Self::Go,
        Self::Python,
        Self::Java,
        Self::Swift,
        Self::Haskell,
        Self::Rust,
        Self::KioPrime,
    ];

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|target| target.id() == id)
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Js => "js",
            Self::Ts => "ts",
            Self::Go => "go",
            Self::Python => "python",
            Self::Java => "java",
            Self::Swift => "swift",
            Self::Haskell => "haskell",
            Self::Rust => "rust",
            Self::KioPrime => "kio-prime",
        }
    }

    pub fn fields(self) -> &'static [ConfigField] {
        const OUT: ConfigField = ConfigField::string("out");
        const fn baseline(choices: &'static [&'static str]) -> ConfigField {
            ConfigField::optional("baseline", FieldDefault::Word(choices[choices.len() - 1]))
                .with_named_choices(choices)
                .write_when_omitted()
        }
        const CHECKS: ConfigField = ConfigField::optional("runtime_checks", FieldDefault::Unit)
            .with_named_choices(&["host_boundary"]);
        const OUTPUT: ConfigField = ConfigField::optional("output", FieldDefault::Word("package"))
            .with_named_choices(&["package", "source"]);
        match self {
            Self::KioPrime => &[OUT],
            Self::Js => const { &[OUT, OUTPUT, CHECKS, baseline(&["latest", "es2020"])] },
            Self::Ts => const { &[OUT, OUTPUT, CHECKS, baseline(&["latest", "v5_0"])] },
            Self::Go => const { &[OUT, OUTPUT, baseline(&["latest", "v1_27"])] },
            Self::Python => const { &[OUT, OUTPUT, CHECKS, baseline(&["latest", "v3_10"])] },
            Self::Java => const { &[OUT, OUTPUT, baseline(&["latest", "v21"])] },
            Self::Swift => const { &[OUT, OUTPUT, baseline(&["latest", "v6_4"])] },
            Self::Haskell => const { &[OUT, OUTPUT, baseline(&["latest", "ghc9_10"])] },
            Self::Rust => {
                const {
                    &[
                        OUT,
                        OUTPUT,
                        baseline(&["latest", "v1_100"]),
                        ConfigField::optional("thread_safety", FieldDefault::Word("local"))
                            .with_named_choices(&["local", "send_sync"]),
                    ]
                }
            }
        }
    }

    /// Concrete baselines are ordered from oldest to newest in the field catalog.
    #[cfg(any(test, feature = "cli"))]
    pub fn latest_baseline(self) -> Option<&'static str> {
        match self.field("baseline")?.default {
            Some(FieldDefault::Word(word)) => Some(word),
            _ => unreachable!("each host baseline defaults to a concrete generation"),
        }
    }

    #[cfg(feature = "cli")]
    pub fn resolve_baseline(
        self,
        target: &crate::ast::TargetBlock,
    ) -> Result<Option<&'static str>, String> {
        match self.resolve_choice(target, "baseline")? {
            Some("latest") => Ok(self.latest_baseline()),
            other => Ok(other),
        }
    }

    #[cfg(feature = "cli")]
    pub(crate) fn resolve_choice(
        self,
        target: &crate::ast::TargetBlock,
        key: &str,
    ) -> Result<Option<&'static str>, String> {
        use crate::ast::BlockFieldValue;
        let mut entries = target.entries.iter().filter(|entry| entry.key == key);
        let value = entries.next();
        if entries.next().is_some() {
            return Err(format!("duplicate key `{key}`"));
        }
        let Some(field) = self.field(key) else {
            return if value.is_some() {
                Err(self.unknown_key_message(key))
            } else {
                Ok(None)
            };
        };
        match value.map(|entry| &entry.value) {
            None => match field.default {
                Some(FieldDefault::Word(word)) => Ok(Some(word)),
                Some(FieldDefault::Unit) => Ok(None),
                _ => unreachable!("named options declare a choice or absence"),
            },
            Some(BlockFieldValue::Unit) if field.accepts_unit() => Ok(None),
            Some(BlockFieldValue::Word(word)) => field
                .named_choices
                .iter()
                .copied()
                .find(|choice| *choice == word)
                .map(Some)
                .ok_or_else(|| {
                    format!(
                        "unknown {key} `{word}` for the `{}` backend (recognized: {})",
                        self.id(),
                        field.value_description()
                    )
                }),
            _ => unreachable!("the parser validates target option kinds"),
        }
    }

    #[cfg(feature = "cli")]
    pub fn javascript_runtime_baseline(self, baseline: &str) -> &'static str {
        match (self, baseline) {
            (Self::Js, "es2020") | (Self::Ts, "v5_0") => "es2020",
            _ => unreachable!("JS emission receives a supported JS or TypeScript baseline"),
        }
    }

    #[cfg(any(test, feature = "cli"))]
    pub fn keys(self) -> impl Iterator<Item = &'static str> {
        self.fields()
            .iter()
            .map(|field| field.name)
            .chain((!self.naming_fields().is_empty()).then_some("naming"))
    }

    #[cfg(any(test, feature = "cli"))]
    pub fn field(self, name: &str) -> Option<ConfigField> {
        self.fields()
            .iter()
            .copied()
            .find(|field| field.name == name)
    }

    pub fn naming_fields(self) -> &'static [ConfigField] {
        const ARTIFACT: ConfigField = ConfigField::optional("artifact", FieldDefault::PackageName);
        const CRATE: ConfigField = ConfigField::optional("crate", FieldDefault::PackageName);
        const DISTRIBUTION: ConfigField =
            ConfigField::optional("distribution", FieldDefault::PackageName);
        const MODULE: ConfigField = ConfigField::optional("module", FieldDefault::PackageName);
        const PACKAGE: ConfigField = ConfigField::optional("package", FieldDefault::PackageName);
        const PRODUCT: ConfigField = ConfigField::optional("product", FieldDefault::PackageName);
        match self {
            Self::Js | Self::Ts => &[PACKAGE],
            Self::Rust => &[PACKAGE, CRATE],
            Self::Go => &[MODULE, PACKAGE],
            Self::Python => &[DISTRIBUTION, PACKAGE],
            Self::Java => &[ARTIFACT, PACKAGE],
            Self::Swift => &[PRODUCT, MODULE],
            Self::Haskell => &[PACKAGE, MODULE],
            Self::KioPrime => &[],
        }
    }

    #[cfg(feature = "cli")]
    pub(crate) fn unknown_key_message(self, name: &str) -> String {
        let keys = self
            .keys()
            .map(|key| format!("`{key}`"))
            .collect::<Vec<_>>()
            .join(", ");
        let mut message = format!(
            "unknown key `{name}` for the `{}` backend (recognized: {keys})",
            self.id()
        );
        let naming_fields = self.naming_fields();
        if !naming_fields.is_empty() {
            let choices = naming_fields
                .iter()
                .map(|field| format!("`naming {{ {} \"…\" }}`", field.name))
                .collect::<Vec<_>>()
                .join(" or ");
            message.push_str(&format!(". Use {choices} to set a native name."));
        }
        message
    }

    #[cfg(feature = "cli")]
    pub(crate) fn key(self, name: &str) -> Option<&'static str> {
        self.keys().find(|key| *key == name)
    }
}

#[cfg(test)]
mod tests {
    use super::BuildTarget;

    #[test]
    fn catalog_preserves_existing_dispatch_ids_and_key_boundaries() {
        let expected = [
            (
                "js",
                &["out", "output", "runtime_checks", "baseline", "naming"][..],
            ),
            (
                "ts",
                &["out", "output", "runtime_checks", "baseline", "naming"][..],
            ),
            ("go", &["out", "output", "baseline", "naming"][..]),
            (
                "python",
                &["out", "output", "runtime_checks", "baseline", "naming"][..],
            ),
            ("java", &["out", "output", "baseline", "naming"][..]),
            ("swift", &["out", "output", "baseline", "naming"][..]),
            ("haskell", &["out", "output", "baseline", "naming"][..]),
            (
                "rust",
                &["out", "output", "baseline", "thread_safety", "naming"][..],
            ),
            ("kio-prime", &["out"][..]),
        ];
        assert_eq!(BuildTarget::ALL.len(), expected.len());
        for (target, (id, keys)) in BuildTarget::ALL.iter().copied().zip(expected) {
            assert_eq!(target.id(), id);
            assert_eq!(BuildTarget::from_id(id), Some(target));
            assert_eq!(target.keys().collect::<Vec<_>>(), keys);
            assert!(
                !target
                    .keys()
                    .any(|key| matches!(key, "crate_name" | "namespace"))
            );
            #[cfg(feature = "cli")]
            {
                for key in keys {
                    assert_eq!(target.key(key), Some(*key));
                }
                assert_eq!(target.key("crate_name"), None);
                assert_eq!(target.key("unknown"), None);
            }
        }
        for unknown in ["", "JS", "prime", "unknown"] {
            assert_eq!(BuildTarget::from_id(unknown), None);
        }
    }

    #[cfg(feature = "cli")]
    #[test]
    fn unknown_key_messages_show_the_targets_native_names() {
        let rust = BuildTarget::Rust.unknown_key_message("typo");
        assert!(rust.contains("unknown key `typo` for the `rust` backend"));
        assert!(rust.contains("`thread_safety`"));
        assert!(rust.contains("`naming { package \"…\" }`"));
        assert!(rust.contains("`naming { crate \"…\" }`"));

        let js = BuildTarget::Js.unknown_key_message("typo");
        assert!(js.contains("`naming { package \"…\" }`"));
        assert!(!js.contains("naming { crate"));

        let prime = BuildTarget::KioPrime.unknown_key_message("typo");
        assert!(prime.contains("recognized: `out`"));
        assert!(!prime.contains("naming"));
    }

    #[test]
    fn each_host_target_has_one_concrete_generation_baseline() {
        for target in BuildTarget::ALL
            .iter()
            .copied()
            .filter(|target| *target != BuildTarget::KioPrime)
        {
            let choices = target
                .field("baseline")
                .expect("host target has a baseline")
                .named_choices;
            assert_eq!(choices.len(), 2, "{}", target.id());
            assert_eq!(choices[0], "latest");
        }
        assert!(
            !BuildTarget::Go
                .field("baseline")
                .unwrap()
                .named_choices
                .contains(&"v1_26")
        );
        assert!(
            !BuildTarget::Swift
                .field("baseline")
                .unwrap()
                .named_choices
                .contains(&"v6_0")
        );
        assert!(
            !BuildTarget::Rust
                .field("baseline")
                .unwrap()
                .named_choices
                .contains(&"v1_85")
        );
    }

    #[cfg(all(feature = "cli", feature = "surface"))]
    #[test]
    fn baselines_resolve_from_the_fixed_backend_catalog() {
        use crate::pass::parser::parse_package_file;
        for (backend, expected) in [
            (BuildTarget::Js, "es2020"),
            (BuildTarget::Ts, "v5_0"),
            (BuildTarget::Python, "v3_10"),
            (BuildTarget::Rust, "v1_100"),
            (BuildTarget::Go, "v1_27"),
            (BuildTarget::Java, "v21"),
            (BuildTarget::Swift, "v6_4"),
            (BuildTarget::Haskell, "ghc9_10"),
        ] {
            for setting in [
                String::new(),
                "baseline ((latest))".to_owned(),
                format!("baseline ({expected})"),
            ] {
                let source = format!(
                    "pkg app; build {{ target ({}, \"chosen\") {{ out \"out\"; {setting} }} }}",
                    backend.id()
                );
                let package = parse_package_file(&source, Some("app")).unwrap();
                assert_eq!(
                    backend.resolve_baseline(&package.build.unwrap().targets[0]),
                    Ok(Some(expected))
                );
            }
            for setting in ["baseline unknown", "baseline latest; baseline latest"] {
                let source = format!(
                    "pkg app; build {{ target {} {{ out \"out\"; {setting} }} }}",
                    backend.id()
                );
                let package = parse_package_file(&source, Some("app")).unwrap();
                assert!(
                    backend
                        .resolve_baseline(&package.build.unwrap().targets[0])
                        .is_err()
                );
            }
            let source = format!(
                "pkg app; build {{ target {} {{ out \"out\"; baseline \"{expected}\" }} }}",
                backend.id()
            );
            assert!(parse_package_file(&source, Some("app")).is_err());
        }
        assert_eq!(BuildTarget::KioPrime.latest_baseline(), None);
        for value in ["latest", "()", "es2020"] {
            let source = format!(
                "pkg app; build {{ target kio-prime {{ out \"out\"; baseline {value} }} }}"
            );
            assert!(parse_package_file(&source, Some("app")).is_err());
        }
        let prime = parse_package_file(
            "pkg app; build { target kio-prime { out \"out\"; baseline \"latest\" } }",
            Some("app"),
        )
        .unwrap();
        assert!(
            BuildTarget::KioPrime
                .resolve_baseline(&prime.build.unwrap().targets[0])
                .is_err()
        );
        assert_eq!(
            BuildTarget::Js.javascript_runtime_baseline("es2020"),
            BuildTarget::Ts.javascript_runtime_baseline("v5_0")
        );
        for (backend, field, invalid, expected) in [
            ("rust", "thread_safety", "v1_100", "local | send_sync"),
            ("js", "baseline", "v5_0", "latest | es2020"),
            ("ts", "baseline", "v9_9", "latest | v5_0"),
            ("swift", "baseline", "v6_3", "latest | v6_4"),
        ] {
            let source = format!(
                "pkg app; build {{ target {backend} {{ out \"out\"; {field} ({invalid}) }} }}"
            );
            let error = parse_package_file(&source, Some("app")).unwrap_err();
            let (span, message) = error.diag();
            assert_eq!(&source[span.start as usize..span.end as usize], invalid);
            assert!(message.contains(expected), "{message}");
            assert!(error.diagnostic().fixes().is_empty());
        }
        for source in ["mod main; fn v5_0() {}", "mod main; fn value() { v5_0 }"] {
            let error = crate::pass::parser::parse(source).unwrap_err();
            assert!(error.diag().1.contains("value name `v5_0`"));
        }
    }

    #[cfg(feature = "cli")]
    #[test]
    fn native_naming_fields_are_backend_specific_and_independently_optional() {
        use crate::pass::parser::parse_package_file;

        for (backend, expected) in [
            (BuildTarget::Js, &["package"][..]),
            (BuildTarget::Ts, &["package"][..]),
            (BuildTarget::Rust, &["package", "crate"][..]),
            (BuildTarget::Go, &["module", "package"][..]),
            (BuildTarget::Python, &["distribution", "package"][..]),
            (BuildTarget::Java, &["artifact", "package"][..]),
            (BuildTarget::Swift, &["product", "module"][..]),
            (BuildTarget::Haskell, &["package", "module"][..]),
            (BuildTarget::KioPrime, &[][..]),
        ] {
            let fields: Vec<_> = backend
                .naming_fields()
                .iter()
                .map(|field| field.name)
                .collect();
            assert_eq!(fields, expected, "{}", backend.id());

            let parse = |settings: &str| {
                parse_package_file(
                    &format!(
                        "pkg app; build {{ target {} {{ out \"out\"; {settings} }} }}",
                        backend.id()
                    ),
                    Some("app"),
                )
            };
            let omitted = parse("").unwrap().build.unwrap().targets.remove(0);
            omitted.validate_naming().unwrap();
            let empty = parse("naming {}").unwrap().build.unwrap().targets.remove(0);
            if fields.is_empty() {
                assert!(empty.validate_naming().is_err());
                continue;
            }
            empty.validate_naming().unwrap();
            for key in expected {
                let setting = format!("naming {{ {key} ((\"pinned\")) }}");
                let target = parse(&setting).unwrap().build.unwrap().targets.remove(0);
                assert_eq!(omitted.naming_override(key).unwrap(), None);
                assert_eq!(empty.naming_override(key).unwrap(), None);
                assert_eq!(target.naming_override(key).unwrap(), Some("pinned"));
                for other in expected.iter().filter(|other| other != &key) {
                    assert_eq!(target.naming_override(other).unwrap(), None);
                }
            }
        }
    }

    #[cfg(feature = "cli")]
    #[test]
    fn native_naming_validation_rejects_repeated_and_unknown_fields() {
        use crate::pass::parser::parse_package_file;

        let parse = |settings: &str| {
            parse_package_file(
                &format!("pkg app; build {{ target rust {{ out \"out\"; {settings} }} }}"),
                Some("app"),
            )
        };
        let repeated = parse("naming { crate \"native\"; crate \"other\" }")
            .unwrap()
            .build
            .unwrap()
            .targets
            .remove(0);
        assert!(
            repeated
                .naming_override("package")
                .unwrap_err()
                .contains("duplicate")
        );
        let unknown = parse("naming { module \"native\" }")
            .unwrap()
            .build
            .unwrap()
            .targets
            .remove(0);
        assert!(
            unknown
                .naming_override("package")
                .unwrap_err()
                .contains("unknown")
        );
        assert!(parse("naming {}; naming {}").is_err());
        assert!(parse("naming { crate (()) }").is_err());
        assert!(parse("naming { crate rust }").is_err());
        assert!(parse("naming { crate 12 }").is_err());
    }
}
