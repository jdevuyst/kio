//! Portable case arguments and output assertions.
use super::{metadata, read};
use std::path::Path;

#[derive(Debug, PartialEq, Eq)]
pub enum Stderr {
    Ignore,
    Exact(Vec<u8>),
    Patterns(Vec<String>),
}

impl Stderr {
    pub fn load(dir: &Path) -> Result<Self, String> {
        let mut found = None;
        for name in [
            "expected.stderr",
            "expected.stderr.ignore",
            "expected.stderr.grep",
        ] {
            let file = dir.join(name);
            if metadata(&file)?.is_some_and(|m| m.is_file())
                && found.replace((name, file)).is_some()
            {
                return Err("multiple stderr-assertion files".into());
            }
        }
        let (name, path) = found.ok_or("missing stderr-assertion file")?;
        Ok(match name {
            "expected.stderr.ignore" => Self::Ignore,
            "expected.stderr.grep" => {
                let patterns: Vec<_> = read(&path)?
                    .lines()
                    .filter(|line| {
                        let line = line.trim_start();
                        !line.is_empty() && !line.starts_with('#')
                    })
                    .map(str::to_owned)
                    .collect();
                if patterns.is_empty() {
                    return Err("expected.stderr.grep contains no regex lines".into());
                }
                Self::Patterns(patterns)
            }
            _ => Self::Exact(std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?),
        })
    }
}

/// Package descriptors and the output path are owned by the harness.
/// Each host runner validates the selected namespace against its grammar.
pub fn arguments(input: &str, target: &str) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    let mut words = input
        .split(|c: char| c.is_ascii_whitespace() || c == '\x0b')
        .filter(|w| !w.is_empty());
    for (index, word) in words.clone().enumerate() {
        if !word
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._/@=+:-".contains(&b))
        {
            return Err(format!(
                "run.args:{}: unsupported characters in {word:?}",
                index + 1
            ));
        }
    }
    while let Some(word) = words.next() {
        let (key, inline) = word
            .split_once('=')
            .map_or((word, None), |(k, v)| (k, Some(v)));
        let value = inline.or_else(|| words.next()).unwrap_or_default();
        let value = match key {
            "--protocol" | "--profile" if value.is_empty() || value.starts_with('-') => {
                return Err(format!("run.args: {key} requires a value"));
            }
            "--protocol" | "--profile" => value,
            "--artifact-namespace" => {
                let (host, ns) = value
                    .split_once('=')
                    .filter(|(host, ns)| !host.is_empty() && !ns.is_empty() && !ns.contains('='))
                    .ok_or("run.args: --artifact-namespace requires <target-id>=<namespace>")?;
                if host != target {
                    continue;
                }
                ns
            }
            "--package-name" => return Err("run.args: --package-name is harness-owned".into()),
            _ => return Err(format!("run.args: unsupported case argument {word:?}")),
        };
        args.push(key.to_owned());
        args.push(value.to_owned());
    }
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_only_the_requested_namespace_and_keeps_values_literal() {
        let text = " --protocol=pair\t--profile debug\r\n--artifact-namespace swift=PKG \
            --artifact-namespace=go=example.com/name\x0b--artifact-namespace js=example";
        assert_eq!(
            arguments(text, "go").unwrap(),
            [
                "--protocol",
                "pair",
                "--profile",
                "debug",
                "--artifact-namespace",
                "example.com/name"
            ]
        );
        assert!(arguments(" \n\t", "js").unwrap().is_empty());
    }

    #[test]
    fn compile_only_rows_still_validate_arguments_for_other_hosts() {
        for text in [
            "'quoted'",
            "x",
            "--package-name app",
            "--package-name=app",
            "--help",
            "--protocol",
            "--profile=",
            "--profile --other",
            "--protocol=a;b",
            "--protocol=$HOME",
            "--artifact-namespace",
            "--artifact-namespace go",
            "--artifact-namespace go=",
            "--artifact-namespace =empty",
            "--artifact-namespace go=other=value",
        ] {
            assert!(arguments(text, "js").is_err(), "{text}");
        }
    }
}
