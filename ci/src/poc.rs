//! Shared library locations for the CI launcher and the case generator.
//! Read the index at run time so moving a case needs no rebuild.
use std::{fs, path::Path};

pub struct Libraries {
    pub macros: String,
    pub loader: String,
}

impl Libraries {
    pub fn read(root: &Path) -> Result<Self, String> {
        let path = root.join("test-data/meta/poc.tsv");
        fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| Self::parse(&text))
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    fn parse(text: &str) -> Result<Self, String> {
        let (mut macros, mut loader) = (None, None);
        for row in text
            .lines()
            .filter(|line| !line.starts_with('#') && !line.is_empty())
        {
            let (role, name) = row
                .split_once('\t')
                .ok_or_else(|| format!("invalid row {row:?}"))?;
            let slot = match role {
                "macro-library" => &mut macros,
                "dynamic-loader" => &mut loader,
                _ => return Err(format!("unknown POC role {role:?}")),
            };
            if name.is_empty()
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            {
                return Err(format!("invalid POC name {name:?}"));
            }
            if slot.replace(format!("test-data/poc/{name}")).is_some() {
                return Err(format!("duplicate POC role {role}"));
            }
        }
        let libraries = Self {
            macros: macros.ok_or("missing macro-library")?,
            loader: loader.ok_or("missing dynamic-loader")?,
        };
        if libraries.macros == libraries.loader {
            return Err("the macro library and dynamic loader must be distinct".into());
        }
        Ok(libraries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_directory_per_shared_library() {
        let valid = "macro-library\tlib\ndynamic-loader\tinterpreter\n";
        let pocs = Libraries::parse(valid).unwrap();
        assert_eq!(pocs.macros, "test-data/poc/lib");
        assert_eq!(pocs.loader, "test-data/poc/interpreter");
        for invalid in [
            "".into(),
            "macro-library\tlib\n".into(),
            valid.replace("dynamic-loader", "unexpected"),
            valid.replace("interpreter", "lib"),
            valid.replace("interpreter", "../elsewhere"),
            valid.replace("interpreter", "x\\y"),
            valid.replace("interpreter", ""),
            format!("{valid}macro-library\textra\n"),
        ] {
            assert!(Libraries::parse(&invalid).is_err(), "{invalid}");
        }
    }
}
