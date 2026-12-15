//! An evaluator campaign is tied to the clean revision that supplied its
//! candidates. Never mark an interrupted run complete, even if it wrote
//! some (or all) of the outcome files.
use super::{
    Shard,
    evidence::{self, Manifest, Metadata, SOURCE, blob},
    read, rows,
};
use crate::{
    exec::schedule_root,
    toolchain::{Environment, verified::cargo_helper},
};
use kio_ci_scheduler::Work;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

// Each report has separate output. Coordinate the edits themselves across
// broad campaigns and deterministic shards in this checkout.
pub(super) struct EditLock(fs::File);

impl Drop for EditLock {
    fn drop(&mut self) {
        // A concurrent fork can retain the open file description until exec.
        // End exclusivity here even if the last close happens later.
        if let Err(error) = self.0.unlock() {
            eprintln!("cannot release mutation lock: {error}");
        }
    }
}

pub(super) fn edit_lock(root: &Path) -> Result<EditLock, String> {
    let path = crate::scratch::report_directory(root, "mutation")?.join("in-place.lock");
    let file = fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|e| format!("opening {}: {e}", path.display()))?;
    file.try_lock()
        .map_err(|e| format!("cannot reserve this checkout for in-place mutation: {e}"))?;
    Ok(EditLock(file))
}

pub(super) struct Campaign<'a> {
    root: &'a Path,
    work: Work,
    rust: Environment,
    launcher: PathBuf,
}

fn io(e: std::io::Error) -> String {
    e.to_string()
}

fn new_output(root: &Path, path: &Path) -> Result<PathBuf, String> {
    let Some(name) = path.file_name() else {
        return Err("invalid evidence directory".into());
    };
    let absolute = env::current_dir().map_err(io)?.join(path);
    let dir = absolute
        .parent()
        .ok_or("missing parent")?
        .canonicalize()
        .map_err(io)?
        .join(name);
    if dir.starts_with(root.canonicalize().map_err(io)?) {
        return Err("keep deterministic mutation artifacts outside the worktree".into());
    }
    if dir.try_exists().map_err(io)? {
        return Err(format!("output already exists: {}", dir.display()));
    }
    Ok(dir)
}

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .map_err(io)?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    Ok(String::from_utf8(out.stdout)
        .map_err(|e| e.to_string())?
        .trim_end()
        .to_string())
}

fn clean(root: &Path) -> Result<String, String> {
    if !git(root, &["status", "--porcelain=v1", "--untracked-files=all"])?.is_empty() {
        return Err("deterministic mutation modes require a clean commit".into());
    }
    git(root, &["rev-parse", "HEAD"])
}

fn unchanged(root: &Path, head: &str) -> Result<(), String> {
    if clean(root)? != head {
        return Err("the checkout changed during mutation testing".into());
    }
    Ok(())
}

struct Inventory {
    header: Metadata,
    text: String,
    json: String,
}

impl<'a> Campaign<'a> {
    pub fn open(root: &'a Path) -> Result<Self, String> {
        Ok(Self {
            root,
            work: Work::acquire(&schedule_root(root)?)?,
            rust: cargo_helper(root, "cargo-mutants")?,
            launcher: env::current_exe().map_err(io)?,
        })
    }

    pub fn prepare(&self, command: &mut Command) -> Result<(), String> {
        self.work.children().prepare(command)
    }

    pub fn command(&self) -> Command {
        let mut cmd = Command::new(&self.launcher);
        self.rust.apply(&mut cmd);
        cmd.current_dir(self.root.join("kio-rs"))
            .args(["exec", "cargo", "mutants"]);
        cmd
    }

    fn capture(&self, args: &[&str]) -> Result<String, String> {
        let mut command = self.command();
        command.args(args);
        let output = self.work.output(command)?;
        if !output.status.success() {
            return Err(format!(
                "cargo mutants {args:?} exited with {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        String::from_utf8(output.stdout).map_err(|e| e.to_string())
    }

    fn inventory(&self) -> Result<Inventory, String> {
        let root = self.root;
        let head = clean(root)?;
        let version = self.capture(&["--version"])?;
        let text = self.capture(&["--list", "--no-shuffle", "--file", SOURCE])?;
        let json = self.capture(&["--list", "--json", "--no-shuffle", "--file", SOURCE])?;
        let entries = rows(&text)?;
        let prefix = format!("{SOURCE}:");
        if json.trim().is_empty() || entries.iter().any(|row| !row.starts_with(&prefix)) {
            return Err("invalid cargo-mutants evaluator inventory".into());
        }
        let tracked = |name: &str| git(root, &["rev-parse", &format!("{head}:kio-rs/{name}")]);
        let header = Metadata::from([
            ("schema".into(), "1".into()),
            ("commit".into(), head.clone()),
            (
                "cargo_mutants_version".into(),
                version.trim_end().to_owned(),
            ),
            ("config_blob".into(), tracked(".cargo/mutants.toml")?),
            ("source_blob".into(), tracked(SOURCE)?),
            ("features".into(), "default".into()),
            ("manifest_blob".into(), blob(root, text.as_bytes())?),
            ("manifest_json_blob".into(), blob(root, json.as_bytes())?),
            ("count".into(), entries.len().to_string()),
        ]);
        unchanged(root, &head)?;
        Ok(Inventory { header, text, json })
    }

    pub fn create_manifest(&self, destination: &Path) -> Result<i32, String> {
        let path = new_output(self.root, destination)?;
        let inventory = self.inventory()?;
        fs::create_dir(&path).map_err(io)?;
        fs::write(path.join("manifest.txt"), inventory.text).map_err(io)?;
        fs::write(path.join("manifest.json"), inventory.json).map_err(io)?;
        unchanged(self.root, &inventory.header["commit"])?;
        evidence::write_header(&path.join("metadata"), &inventory.header)?;
        let manifest = Manifest::open(self.root, &path)?;
        println!(
            "mutation: wrote {} evaluator mutants to {}",
            manifest.names.len(),
            path.display()
        );
        Ok(0)
    }

    pub fn run_shard(&self, dir: &Path, shard: Shard, output: &Path) -> Result<i32, String> {
        let _edits = edit_lock(self.root)?;
        let path = new_output(self.root, output)?;
        let manifest = Manifest::open(self.root, dir)?;
        let selected = manifest.selection(shard)?;
        let spec = format!("{}/{}", shard.index, shard.count);
        let current = self.inventory()?;
        if current.header != manifest.header
            || read(&dir.join("manifest.txt"))? != current.text
            || read(&dir.join("manifest.json"))? != current.json
        {
            return Err(
                "evaluator candidate inventory or checkout differs from the manifest".into(),
            );
        }
        if self.capture(&["--list", "--no-shuffle", "--file", SOURCE, "--shard", &spec])?
            != selected
        {
            return Err(format!("cargo-mutants selection differs from shard {spec}"));
        }
        let head = &manifest.header["commit"];
        unchanged(self.root, head)?;
        fs::create_dir(&path).map_err(io)?;
        let mut command = self.command();
        // The tests use sibling fixtures outside the Rust package. The
        // clean-commit checks surround the tool's own edit and restoration.
        command
            .args([
                "--in-place",
                "--no-shuffle",
                "--no-times",
                "--file",
                SOURCE,
                "--shard",
                &spec,
                "--output",
            ])
            .arg(&path);
        self.prepare(&mut command)?;
        let status = command.status().map_err(io)?;
        let result = path.join("mutants.out");
        fs::create_dir_all(&result).map_err(io)?;
        fs::write(result.join("selection.txt"), selected).map_err(io)?;
        fs::write(result.join("triage.tsv"), "").map_err(io)?;
        let code = status.code().unwrap_or(1);
        let receipt = result.join("equiv-shard.meta");
        let mut fields = manifest.header.clone();
        fields.insert("shard".into(), spec.clone());
        fields.insert("command_status".into(), code.to_string());
        fields.insert("run_complete".into(), "0".into());
        fields.insert("outcomes_blob".into(), "unavailable".into());
        evidence::write_header(&receipt, &fields)?;
        unchanged(self.root, head)?;
        if !matches!(code, 0 | 2 | 3) {
            eprintln!(
                "mutation: shard {spec} stopped with {status}. Evidence in {}",
                path.display()
            );
            return Ok(code);
        }
        fields.insert(
            "outcomes_blob".into(),
            evidence::outcome_hash(self.root, &result)?,
        );
        fields.insert("run_complete".into(), "1".into());
        evidence::write_header(&receipt, &fields)?;
        println!("mutation: shard {spec} completed in {}", path.display());
        Ok(0)
    }
}

#[test]
fn separate_report_runs_cannot_edit_one_checkout_concurrently() {
    let root = crate::scratch::new_directory(&std::env::temp_dir(), "mutation-exclusive-").unwrap();
    let first = edit_lock(&root).unwrap();
    assert!(edit_lock(&root).is_err());
    // Model a forked process before it closes inherited file descriptors.
    #[cfg(unix)]
    let _inherited = first.0.try_clone().unwrap();
    drop(first);
    drop(edit_lock(&root).unwrap());
    fs::remove_dir_all(root).unwrap();
}
