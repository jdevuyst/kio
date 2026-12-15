//! Portable evaluator campaigns store immutable inputs and per-shard
//! outcomes. Only the triage decisions can change without a new run.
use super::{Shard, read, rows};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub(super) const SOURCE: &str = "src/normalization.rs";
const KEYS: &[&str] = &[
    "schema",
    "commit",
    "cargo_mutants_version",
    "config_blob",
    "source_blob",
    "features",
    "manifest_blob",
    "manifest_json_blob",
    "count",
];
const EXTRA: &[&str] = &["shard", "command_status", "run_complete", "outcomes_blob"];
const CATEGORIES: [&str; 4] = ["caught", "missed", "timeout", "unviable"];
pub(super) type Metadata = BTreeMap<String, String>;

pub(super) fn write_header(path: &Path, fields: &Metadata) -> Result<(), String> {
    let mut text = String::new();
    for &key in KEYS.iter().chain(EXTRA) {
        if let Some(value) = fields.get(key) {
            if value.is_empty() || value.contains(['\n', '\r', '=']) {
                return Err(format!("invalid metadata field {key}"));
            }
            text.push_str(&format!("{key}={value}\n"));
        }
    }
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

pub(super) fn outcome_hash(root: &Path, dir: &Path) -> Result<String, String> {
    digest(root, &outcomes(dir)?)
}

fn metadata(path: &Path, extra: &[&str]) -> Result<Metadata, String> {
    let mut fields = Metadata::new();
    let invalid = || format!("invalid mutation metadata: {}", path.display());
    for line in read(path)?.lines() {
        let (key, value) = line.split_once('=').ok_or_else(invalid)?;
        if (!KEYS.contains(&key) && !extra.contains(&key))
            || value.is_empty()
            || value.contains('=')
            || fields.insert(key.to_owned(), value.to_owned()).is_some()
        {
            return Err(invalid());
        }
    }
    if fields.len() != KEYS.len() + extra.len() {
        return Err(invalid());
    }
    Ok(fields)
}

// Hash exactly the bytes that were checked. Using Git also respects the
// repository's object format without inferring it from a digest length.
pub(super) fn blob(root: &Path, bytes: &[u8]) -> Result<String, String> {
    let mut child = Command::new("git")
        .current_dir(root)
        .args(["hash-object", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("git hash-object: {e}"))?;
    let sent = child
        .stdin
        .take()
        .expect("piped Git input")
        .write_all(bytes);
    let result = child.wait_with_output().map_err(|e| e.to_string())?;
    sent.map_err(|e| e.to_string())?;
    if !result.status.success() {
        return Err("cannot hash mutation evidence".into());
    }
    Ok(String::from_utf8(result.stdout)
        .map_err(|e| e.to_string())?
        .trim_end()
        .to_string())
}

pub(super) struct Manifest {
    pub header: Metadata,
    pub names: Vec<String>,
}

impl Manifest {
    pub fn open(root: &Path, dir: &Path) -> Result<Self, String> {
        let header = metadata(&dir.join("metadata"), &[])?;
        let text = read(&dir.join("manifest.txt"))?;
        let json = read(&dir.join("manifest.json"))?;
        let list = rows(&text)?;
        if header["schema"] != "1"
            || header["features"] != "default"
            || header["count"] != list.len().to_string()
        {
            return Err("incorrect manifest schema, feature set or row count".into());
        }
        if list
            .iter()
            .any(|line| line.split_once(':').is_none_or(|(path, _)| path != SOURCE))
        {
            return Err(format!("expected mutations of {SOURCE} only"));
        }
        if json.is_empty()
            || blob(root, text.as_bytes())? != header["manifest_blob"]
            || blob(root, json.as_bytes())? != header["manifest_json_blob"]
        {
            return Err("manifest text or JSON changed since creation".into());
        }
        Ok(Self {
            header,
            names: list.into_iter().map(str::to_owned).collect(),
        })
    }

    pub fn selection(&self, shard: Shard) -> Result<String, String> {
        if shard.count > self.names.len() {
            return Err("shard count exceeds mutation count".into());
        }
        let mut selected = String::new();
        for name in self.names.iter().skip(shard.index).step_by(shard.count) {
            selected.push_str(name);
            selected.push('\n');
        }
        Ok(selected)
    }
}

fn outcomes(dir: &Path) -> Result<[String; 4], String> {
    let mut found: [String; 4] = Default::default();
    for (key, text) in CATEGORIES.iter().zip(&mut found) {
        *text = read(&dir.join(format!("{key}.txt")))?;
    }
    Ok(found)
}

fn digest(root: &Path, files: &[String; 4]) -> Result<String, String> {
    let mut data = String::new();
    for (key, text) in CATEGORIES.iter().zip(files) {
        data.push_str(&format!("[{key}]\n"));
        data.push_str(text);
    }
    blob(root, data.as_bytes())
}

fn triage(text: &str, mut pending: BTreeSet<&str>) -> Result<bool, String> {
    let mut open = false;
    for line in text.lines() {
        let mut fields = line.split('\t');
        let (Some(kind), Some(name), Some(reason), None) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            return Err(format!("malformed triage row: {line}"));
        };
        if !pending.remove(name) || reason.trim().is_empty() {
            return Err(format!(
                "unexpected, repeated or unexplained triage: {line}"
            ));
        }
        match kind {
            "equivalent" => (),
            "test-gap" | "unresolved" => open = true,
            _ => return Err(format!("invalid triage category: {kind}")),
        }
    }
    if let Some(name) = pending.first() {
        return Err(format!("missing triage for {name}"));
    }
    Ok(open)
}

fn check_outcomes(
    root: &Path,
    dir: &Path,
    selected: &str,
    fields: &Metadata,
) -> Result<bool, String> {
    let files = outcomes(dir)?;
    if fields["outcomes_blob"] != digest(root, &files)? {
        return Err("shard outcomes changed after the run".into());
    }
    let status = if !files[2].is_empty() {
        "3"
    } else if !files[1].is_empty() {
        "2"
    } else {
        "0"
    };
    if fields["command_status"] != status {
        return Err(format!(
            "expected command status {status} for these outcomes"
        ));
    }
    let mut missing: BTreeSet<_> = selected.lines().collect();
    let mut pending = BTreeSet::new();
    for (kind, file) in CATEGORIES.iter().zip(&files) {
        for row in file.split_terminator('\n') {
            if !missing.remove(row) {
                return Err(format!("unknown or duplicate outcome: {row}"));
            }
            if *kind != "caught" {
                pending.insert(row);
            }
        }
    }
    if let Some(name) = missing.first() {
        return Err(format!("missing outcome for {name}"));
    }
    triage(&read(&dir.join("triage.tsv"))?, pending)
}

pub(super) fn validate(root: &Path, dir: &Path, outputs: &[PathBuf]) -> Result<i32, String> {
    if outputs.is_empty() {
        return Err("missing shard outputs".into());
    }
    let manifest = Manifest::open(root, dir)?;
    let mut seen = BTreeSet::new();
    let mut open = false;
    for path in outputs {
        let result = path.join("mutants.out");
        let fields = metadata(&result.join("equiv-shard.meta"), EXTRA)?;
        for (key, value) in &manifest.header {
            if fields[key] != *value {
                return Err(format!(
                    "shard disagrees with manifest on {key}: {}",
                    path.display()
                ));
            }
        }
        if fields["run_complete"] != "1" {
            return Err(format!("incomplete shard: {}", path.display()));
        }
        let shard = Shard::parse(&fields["shard"])?;
        // A complete set has exactly one copy of every residue modulo N.
        // Checking the exact ordered rows per residue also proves the union.
        if shard.count != outputs.len() || !seen.insert(shard.index) {
            return Err(format!(
                "incomplete or repeated shard partition: {}",
                fields["shard"]
            ));
        }
        let selected = manifest.selection(shard)?;
        if read(&result.join("selection.txt"))? != selected {
            return Err(format!(
                "incorrect modulo partition for shard {}",
                fields["shard"]
            ));
        }
        open |= check_outcomes(root, &result, &selected, &fields)
            .map_err(|e| format!("{}: {e}", result.display()))?;
    }
    Ok(if open { 3 } else { 0 })
}
