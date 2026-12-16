//! Portable expectations for one case. Measurements stay with the machine.
use serde::Deserialize;
use std::{fs, io, path::Path};

#[derive(Default, Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) struct Hints {
    pub long: bool,
    pub high_memory: bool,
}

// A missing field gives no advice. A present field must be a string,
// including when the producer would otherwise serialize it as null.
fn present<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<String>, D::Error> {
    String::deserialize(input).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default, deserialize_with = "present")]
    duration: Option<String>,
    #[serde(default, deserialize_with = "present")]
    memory: Option<String>,
    #[serde(default, deserialize_with = "present")]
    reason: Option<String>,
}

impl Hints {
    pub(super) fn read(dir: &Path) -> Result<Self, String> {
        let path = dir.join("scheduling.json");
        match path.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(format!("scheduling.json: {e}")),
            Ok(m) if !m.is_file() => return Err("scheduling.json must be a regular file".into()),
            _ => {}
        }
        let data = fs::read(path).map_err(|e| format!("scheduling.json: {e}"))?;
        Self::parse(&data).map_err(|e| format!("scheduling.json: {e}"))
    }

    fn parse(bytes: &[u8]) -> Result<Self, String> {
        // Serde structs also accept positional arrays. Require named fields here.
        if bytes.trim_ascii_start().first() != Some(&b'{') {
            return Err("expected an object with named hints".into());
        }
        let file: File = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        let hints = Self {
            long: match file.duration.as_deref() {
                None => false,
                Some("long") => true,
                Some(_) => return Err("expected duration to be 'long'".into()),
            },
            high_memory: match file.memory.as_deref() {
                None => false,
                Some("high") => true,
                Some(_) => return Err("expected memory to be 'high'".into()),
            },
        };
        if hints == Self::default() {
            return Err("remove the file when no hints apply".into());
        }
        if file.reason.is_some_and(|text| text.trim().is_empty()) {
            return Err("reason must explain the exception".into());
        }
        Ok(hints)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_accept_only_named_string_values() {
        for text in [
            r#"{"duration":{"long":null}}"#,
            r#"{"duration":"long","reason":null}"#,
            r#"{"memory":{"high":null}}"#,
        ] {
            assert!(Hints::parse(text.as_bytes()).is_err(), "{text}");
        }
    }

    #[test]
    fn duration_and_memory_are_independent() {
        for (text, long, high_memory) in [
            (r#"{"duration":"long"}"#, true, false),
            (r#"{"memory":"high"}"#, false, true),
            (
                r#"{"duration":"long","memory":"high","reason":"large nested terms"}"#,
                true,
                true,
            ),
        ] {
            assert_eq!(
                Hints::parse(text.as_bytes()).unwrap(),
                Hints { long, high_memory }
            );
        }
        for text in [
            "{}",
            "[]",
            r#"["long","high","test"]"#,
            r#"{"reason":"a former exception"}"#,
            r#"{"duration":"high"}"#,
            r#"{"memory":"long"}"#,
            r#"{"duration":"long","memory":null}"#,
            r#"{"duration":"long","memory":1024}"#,
            r#"{"memory":"high","memory":"high"}"#,
            r#"{"duration":"long","reason":" "}"#,
            r#"{"memory":"high","priority":1}"#,
        ] {
            assert!(Hints::parse(text.as_bytes()).is_err(), "{text}");
        }
    }
}
