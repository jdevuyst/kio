//! One request at a time keeps both sides of the Git pipe bounded.
//! Cache just the field, since many revisions share the same page.
use super::{Field, field};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{ChildStdin, ChildStdout, Command, Stdio},
};

pub(super) struct Pages {
    requests: ChildStdin,
    replies: BufReader<ChildStdout>,
    cache: BTreeMap<String, Field>,
}

impl Pages {
    pub(super) fn read(&mut self, oid: &str) -> Result<Field, String> {
        if let Some(value) = self.cache.get(oid) {
            return Ok(*value);
        }
        let value = self
            .fetch(oid)
            .map_err(|e| format!("cannot read backend page {oid}: {e}"))?;
        self.cache.insert(oid.to_owned(), value);
        Ok(value)
    }

    fn fetch(&mut self, oid: &str) -> std::io::Result<Field> {
        writeln!(self.requests, "{oid}")?;
        let mut header = String::new();
        self.replies.read_line(&mut header)?;
        let size = header
            .trim_end()
            .strip_prefix(&format!("{oid} blob "))
            .and_then(|len| len.parse::<usize>().ok())
            .ok_or_else(|| std::io::Error::other(format!("bad cat-file header {header:?}")))?;
        let mut data = vec![0; size];
        self.replies.read_exact(&mut data)?;
        let mut end = [0];
        self.replies.read_exact(&mut end)?;
        if end != *b"\n" {
            return Err(std::io::Error::other("invalid cat-file record"));
        }
        Ok(field(&String::from_utf8_lossy(&data)))
    }
}

pub(super) fn inspect(
    root: &Path,
    run: impl FnOnce(&mut Pages) -> Result<(), String>,
) -> Result<(), String> {
    let mut child = Command::new("git")
        .args(["cat-file", "--batch"])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start git cat-file: {e}"))?;
    let result = run(&mut Pages {
        requests: child.stdin.take().unwrap(),
        replies: BufReader::new(child.stdout.take().unwrap()),
        cache: BTreeMap::new(),
    });
    let status = child.wait().map_err(|e| format!("git cat-file: {e}"))?;
    result?;
    if !status.success() {
        return Err(format!("git cat-file: {status}"));
    }
    Ok(())
}
