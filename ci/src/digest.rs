//! Framed content keys for CI artifacts.
use sha2::{Digest, Sha256};
use std::{
    fmt::Write,
    fs,
    io::{self, Read},
    path::Path,
};

pub(crate) fn checksum(path: &Path) -> io::Result<[u8; 32]> {
    let mut input = fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 32 * 1024];
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            return Ok(hash.finalize().into());
        }
        hash.update(&buffer[..n]);
    }
}

pub(crate) fn hex(bytes: [u8; 32]) -> String {
    let mut id = String::with_capacity(64);
    for byte in bytes {
        write!(id, "{byte:02x}").expect("writing to a string");
    }
    id
}

#[derive(Default)]
pub(crate) struct Key(Sha256);

impl Key {
    pub fn finish(self) -> String {
        hex(self.0.finalize().into())
    }

    // Frame both fields so arbitrary file contents and paths cannot
    // change the boundary between adjacent inputs.
    pub fn add(&mut self, name: &str, bytes: &[u8]) {
        for part in [name.as_bytes(), bytes] {
            self.0.update((part.len() as u64).to_le_bytes());
            self.0.update(part);
        }
    }

    pub fn file(&mut self, repo: &Path, name: &str) -> Result<(), String> {
        let bytes = fs::read(repo.join(name)).map_err(|e| format!("{name}: {e}"))?;
        self.add(name, &bytes);
        Ok(())
    }

    pub fn directory(
        &mut self,
        repo: &Path,
        dir: &str,
        recursive: bool,
        include: fn(&str) -> bool,
    ) -> Result<(), String> {
        let mut names = fs::read_dir(repo.join(dir))
            .map_err(|e| format!("{dir}: {e}"))?
            .map(|entry| {
                let entry = entry.map_err(|e| e.to_string())?;
                let name = entry
                    .file_name()
                    .into_string()
                    .map_err(|_| format!("non-UTF-8 entry in {dir}"))?;
                let kind = entry.file_type().map_err(|e| e.to_string())?;
                Ok((name, kind))
            })
            .collect::<Result<Vec<_>, String>>()?;
        names.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        for (name, kind) in names {
            let path = format!("{dir}/{name}");
            if recursive && kind.is_dir() {
                self.directory(repo, &path, true, include)?;
            } else if include(&name) {
                if !kind.is_file() {
                    return Err(format!("expected a regular cache input: {path}"));
                }
                self.file(repo, &path)?;
            }
        }
        Ok(())
    }
}
