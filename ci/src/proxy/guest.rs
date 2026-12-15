//! Send all generated Prime sources to a loader as pairs of ASCII JSON
//! strings, ordered by their slash-separated relative file names.
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    io::{self, Write},
    path::Path,
};

pub(super) const NAME: &str = "kio-encode-prime";

pub(super) fn run(args: &[OsString]) -> Result<i32, String> {
    let [dir] = args else {
        return Err("expected one directory of generated Prime sources".into());
    };
    let root = Path::new(dir);
    let data = encode(root).map_err(|e| format!("{}: {e}", root.display()))?;
    io::stdout()
        .lock()
        .write_all(data.as_bytes())
        .map_err(|e| e.to_string())?;
    Ok(0)
}

fn line(output: &mut String, s: &str) -> io::Result<()> {
    if !s.is_ascii() {
        return Err(io::Error::other("expected ASCII in the loader protocol"));
    }
    // Keep DEL escaped so every line contains only printable ASCII.
    output.push_str(&serde_json::to_string(s)?.replace('\u{7f}', "\\u007f"));
    output.push('\n');
    Ok(())
}

fn encode(root: &Path) -> io::Result<String> {
    let mut pending = vec![root.to_owned()];
    let mut sources = BTreeMap::new();
    while let Some(dir) = pending.pop() {
        for item in fs::read_dir(dir)? {
            let item = item?;
            let kind = item.file_type()?;
            let path = item.path();
            if kind.is_dir() {
                pending.push(path);
                continue;
            }
            if !item.file_name().as_encoded_bytes().ends_with(b".kio") {
                continue;
            }
            if !kind.is_file() {
                return Err(io::Error::other(format!(
                    "expected regular Prime source {}",
                    path.display()
                )));
            }
            let mut parts = Vec::new();
            for part in path.strip_prefix(root).expect("read from this tree") {
                parts.push(
                    part.to_str()
                        .ok_or_else(|| io::Error::other("expected ASCII source name"))?,
                );
            }
            sources.insert(parts.join("/"), path);
        }
    }
    if sources.is_empty() {
        return Err(io::Error::other("no Prime sources"));
    }
    let mut output = String::new();
    for (name, path) in sources {
        line(&mut output, &name)?;
        let body = fs::read_to_string(&path)?;
        line(&mut output, &body).map_err(|e| io::Error::other(format!("{name}: {e}")))?;
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorted_ascii_pairs_preserve_control_characters_and_nested_paths() {
        let root = crate::scratch::new_directory(&std::env::temp_dir(), "kio-guest-").unwrap();
        fs::create_dir(root.join("a")).unwrap();
        fs::write(root.join("ignore.json"), "ignored").unwrap();
        assert!(encode(&root).is_err());
        fs::write(root.join("a.kio"), b"line\r\n\"\\\x7f").unwrap();
        fs::write(root.join("a/nested.kio"), b"\0x").unwrap();
        fs::write(root.join("guest.pkg.kio"), "pkg guest;").unwrap();
        assert_eq!(
            encode(&root).unwrap(),
            r#""a.kio"
"line\r\n\"\\\u007f"
"a/nested.kio"
"\u0000x"
"guest.pkg.kio"
"pkg guest;"
"#
        );
        fs::write(root.join("a.kio"), "ø").unwrap();
        assert!(encode(&root).is_err());
        fs::write(root.join("a.kio"), "ok").unwrap();
        fs::write(root.join("ø.kio"), "ok").unwrap();
        assert!(encode(&root).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
