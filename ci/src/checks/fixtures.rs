//! Specific inputs for checks that reuse ordinary success cases. The
//! inventory of all cases still comes from walking the suite directory.
use serde::Deserialize;
use std::{collections::BTreeSet, fs, path::Path};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub(super) struct Goldens {
    pub loader_smoke: Vec<String>,
    pub cache_isolation: String,
    pub rust_output: Vec<String>,
    pub compare_kio_prime: Vec<String>,
}

impl Goldens {
    const INDEX: &str = "test-data/meta/goldens.toml";

    pub fn read(root: &Path) -> Result<Self, String> {
        let path = root.join(Self::INDEX);
        fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|s| Self::parse(&s))
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    fn parse(s: &str) -> Result<Self, String> {
        let table: Self = toml::from_str(s).map_err(|e| e.to_string())?;
        for (role, cases) in [
            ("loader-smoke", table.loader_smoke.as_slice()),
            (
                "cache-isolation",
                std::slice::from_ref(&table.cache_isolation),
            ),
            ("rust-output", table.rust_output.as_slice()),
            ("compare-kio-prime", table.compare_kio_prime.as_slice()),
        ] {
            if cases.is_empty() && role != "compare-kio-prime" {
                return Err(format!("{role} needs at least one success case"));
            }
            let mut seen = BTreeSet::new();
            for name in cases {
                if name.is_empty()
                    || !name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                {
                    return Err(format!("invalid {role} case {name:?}"));
                }
                if !seen.insert(name) {
                    return Err(format!("duplicate {role} case {name:?}"));
                }
            }
        }
        Ok(table)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_are_required_unambiguous_and_restricted_to_success_case_names() {
        let valid = r#"
loader-smoke = ["a"]
cache-isolation = "b"
rust-output = ["c", "d"]
compare-kio-prime = ["e"]
"#;
        assert_eq!(Goldens::parse(valid).unwrap().rust_output, ["c", "d"]);
        for bad in [
            valid.replace("cache-isolation", "cache"),
            valid.replace("\"b\"", "\"..\""),
            valid.replace("\"c\"", "\"x/y\""),
            valid.replace("\"a\"", "\"\""),
            valid.replace("\"a\"", "\"a\", \"a\""),
            valid.replace("\"c\", \"d\"", ""),
            valid.replace("compare-kio-prime = [\"e\"]", ""),
            format!("{valid}\nextra = []"),
        ] {
            assert!(Goldens::parse(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn each_selected_golden_exists_and_still_qualifies() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let table = Goldens::read(root).unwrap();
        let success = root.join("test-data/goldens/00_success");
        for name in table
            .loader_smoke
            .iter()
            .chain([&table.cache_isolation])
            .chain(&table.rust_output)
            .chain(&table.compare_kio_prime)
        {
            let case = success.join(name);
            assert_eq!(
                fs::read_to_string(case.join("expected.exit"))
                    .unwrap()
                    .trim(),
                "0",
                "{name}"
            );
            assert!(case.join("workdir").is_dir(), "{name}");
        }
        assert!(!table.compare_kio_prime.is_empty());
        for name in table.compare_kio_prime {
            assert!(
                success.join(&name).join("run.test-only").is_file(),
                "{name}"
            );
        }
        for name in table.loader_smoke {
            assert!(
                super::super::repo::dynamic::marker(&success.join(&name)).unwrap(),
                "{name}"
            );
        }
        assert!(
            success
                .join(table.cache_isolation)
                .join("run.args")
                .is_file()
        );
        // Dropping a row from this set removes a whole cold-build comparison.
        assert_eq!(table.rust_output.len(), 4);
    }
}
