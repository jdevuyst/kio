//! Selected output admission and portability warnings before parallel publication.

use super::DisplayPath;
use crate::cmd::build::BackendError;
use crate::cmd::compilation_warnings::OutputPortabilityWarning;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use unicode_normalization::UnicodeNormalization;

#[derive(Debug)]
pub(super) struct Output {
    pub root: PathBuf,
    pub target: String,
    pub package: String,
    pub configured: String,
    pub path: PathBuf,
}

impl fmt::Display for Output {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "target `{}` in `{}` (out `{}`)",
            self.target.escape_debug(),
            DisplayPath(&self.root),
            self.configured.escape_debug()
        )
    }
}

fn portable_key(path: &Path) -> PathBuf {
    let mut key = PathBuf::new();
    for component in path.components() {
        let std::path::Component::Normal(native) = component else {
            key.push(component.as_os_str());
            continue;
        };
        match native.to_str() {
            Some(s) if s.is_ascii() => key.push(s.to_ascii_lowercase()),
            Some(s) => {
                let decomposed = s.nfd().collect::<String>();
                let folded = unicase::UniCase::unicode(decomposed).to_folded_case();
                key.push(folded.nfd().collect::<String>());
            }
            None => key.push(native),
        }
    }
    key
}

#[cfg(any(unix, windows))]
type FileIdentity = file_id::FileId;
#[cfg(not(any(unix, windows)))]
type FileIdentity = PathBuf;

fn file_identity(path: &Path) -> Option<FileIdentity> {
    #[cfg(any(unix, windows))]
    {
        file_id::get_file_id(path).ok()
    }
    #[cfg(not(any(unix, windows)))]
    {
        fs::canonicalize(path).ok()
    }
}

#[derive(Debug)]
pub(in crate::cmd::build) struct OutputGuard {
    outputs: Vec<Output>,
    paths: BTreeMap<PathBuf, usize>,
    files: BTreeMap<FileIdentity, usize>,
    inputs: BTreeMap<PathBuf, PathBuf>,
    failures: BTreeMap<usize, String>,
    created: CreatedDirectories,
}

impl OutputGuard {
    pub(super) fn new(outputs: Vec<Output>) -> Result<Self, String> {
        let mut paths = BTreeMap::new();
        let mut files = BTreeMap::new();
        for (id, output) in outputs.iter().enumerate() {
            if let Some(peer) = paths.insert(output.path.clone(), id) {
                return Err(conflict(output, &outputs[peer]));
            }
            // An existing regular file cannot hold a directory claim. A
            // confirmed native alias still protects authored files and hard links.
            if output.path.is_file()
                && let Some(file) = file_identity(&output.path)
                && let Some(peer) = files.insert(file, id)
            {
                return Err(conflict(output, &outputs[peer]));
            }
        }
        for output in &outputs {
            for ancestor in output.path.ancestors().skip(1) {
                if let Some(&peer) = paths.get(ancestor) {
                    return Err(conflict(output, &outputs[peer]));
                }
            }
        }
        Ok(Self {
            outputs,
            paths,
            files,
            inputs: BTreeMap::new(),
            failures: BTreeMap::new(),
            created: CreatedDirectories::default(),
        })
    }

    pub(super) fn protect_input(&mut self, input: &Path, reported: &Path) -> Result<(), String> {
        if self.outputs.is_empty() {
            return Ok(());
        }
        if !self.files.is_empty()
            && let Some(file) = file_identity(input)
            && let Some(&id) = self.files.get(&file)
        {
            return Err(contains_input(&self.outputs[id], reported));
        }
        for ancestor in input.ancestors() {
            if let Some(&id) = self.paths.get(ancestor) {
                return Err(contains_input(&self.outputs[id], reported));
            }
            if ancestor != input {
                self.inputs
                    .entry(ancestor.to_owned())
                    .or_insert_with(|| reported.to_owned());
            }
        }
        Ok(())
    }

    pub(in crate::cmd::build) fn admit(mut self) -> Result<Self, String> {
        if self.outputs.is_empty() {
            return Ok(self);
        }
        // Only selected destinations may receive a claim. Looking up its name
        // through a source directory is sufficient to prove containment.
        let mut watched: BTreeSet<&Path> = self.inputs.keys().map(PathBuf::as_path).collect();
        for (id, output) in self.outputs.iter().enumerate() {
            match self.created.ensure(&output.path) {
                Ok(()) => watched.extend(output.path.ancestors()),
                Err(error) => {
                    self.failures.insert(
                        id,
                        format!("cannot prepare output directory for {output}: {error}"),
                    );
                }
            }
        }
        let claim = fresh_claim(&watched)?;
        let mut claims = Claims::default();
        let checked = (|| {
            for (id, output) in self.outputs.iter().enumerate() {
                if self.failures.contains_key(&id) {
                    continue;
                }
                let destination = output.path.join(&claim.name);
                match fs::File::create_new(&destination) {
                    Ok(mut file) => {
                        claims.paths.push(destination);
                        file.write_all(&claim.tag)
                            .and_then(|()| file.write_all(&id.to_le_bytes()))
                            .map_err(|error| {
                                format!("cannot write output claim for {output}: {error}")
                            })?;
                    }
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                        let peer =
                            claim
                                .owner(&destination, self.outputs.len())?
                                .ok_or_else(|| {
                                    format!(
                                        "output claim at `{}` changed during build",
                                        DisplayPath(&destination)
                                    )
                                })?;
                        return Err(conflict(output, &self.outputs[peer]));
                    }
                    Err(error) => {
                        self.failures.insert(
                            id,
                            format!("cannot create output claim for {output}: {error}"),
                        );
                    }
                }
            }
            for (dir, input) in &self.inputs {
                if let Some(peer) = claim.owner(&dir.join(&claim.name), self.outputs.len())? {
                    return Err(contains_input(&self.outputs[peer], input));
                }
            }
            for (id, output) in self.outputs.iter().enumerate() {
                let failed = self.failures.contains_key(&id);
                let mut dirs = output.path.ancestors();
                if !failed {
                    // This target just placed its own claim at the root.
                    dirs.next();
                }
                for dir in dirs {
                    match claim.owner(&dir.join(&claim.name), self.outputs.len()) {
                        Ok(Some(peer)) if peer != id => {
                            return Err(conflict(output, &self.outputs[peer]));
                        }
                        // A failed target reports its own I/O error at dispatch.
                        // A higher, accessible ancestor can still prove an overlap.
                        Err(error) if !failed => return Err(error),
                        _ => (),
                    }
                }
            }
            Ok(())
        })();
        claims
            .clear()
            .map_err(|error| format!("cannot remove temporary output claim: {error}"))?;
        checked?;
        self.inputs.clear();
        Ok(self)
    }

    pub(in crate::cmd::build) fn dispatch(
        &self,
        root: &Path,
        target: &str,
        build: impl FnOnce() -> Result<(), BackendError>,
    ) -> Result<Vec<OutputPortabilityWarning>, BackendError> {
        let Some((id, output)) = self
            .outputs
            .iter()
            .enumerate()
            .find(|(_, o)| o.root == root && o.target == target)
        else {
            return build().map(|()| Vec::new());
        };
        if let Some(error) = self.failures.get(&id) {
            return Err(BackendError::Build(error.clone()));
        }
        build()?;
        let mut warnings = Vec::new();
        if self.outputs.len() > 1 {
            let path = portable_key(&output.path);
            for other in &self.outputs[..id] {
                let other_path = portable_key(&other.path);
                if path.starts_with(&other_path) || other_path.starts_with(&path) {
                    warnings.push(OutputPortabilityWarning {
                        target: output.target.clone(),
                        out: output.configured.clone(),
                        other_root: other.root.clone(),
                        other_package: other.package.clone(),
                        other_target: other.target.clone(),
                        other_out: other.configured.clone(),
                    });
                }
            }
        }
        Ok(warnings)
    }
}

fn conflict(left: &Output, right: &Output) -> String {
    format!(
        "conflicting output directories: {left} and {right}. Choose separate output directories."
    )
}

fn contains_input(output: &Output, input: &Path) -> String {
    format!(
        "output directory for {output} contains input `{}`",
        DisplayPath(input)
    )
}

fn missing(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    )
}

/// Skip existing names before creating the first marker. Permission failures
/// are diagnosed when placing a target claim or checking a protected input.
fn fresh_claim(watched: &BTreeSet<&Path>) -> Result<Claim, String> {
    static SEQUENCE: AtomicU32 = AtomicU32::new(0);
    loop {
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let n = pid.wrapping_add(sequence) & 0x0fff_ffff;
        let name = format!("k{n:07x}.tmp");
        let mut occupied = false;
        for dir in watched {
            let path = dir.join(&name);
            match fs::symlink_metadata(&path) {
                Ok(_) => {
                    occupied = true;
                    break;
                }
                Err(error) => {
                    if !missing(&error) && error.kind() != io::ErrorKind::PermissionDenied {
                        return Err(format!(
                            "cannot inspect output claim path `{}`: {error}",
                            DisplayPath(&path)
                        ));
                    }
                }
            }
        }
        if !occupied {
            let tag = RandomState::new().hash_one((pid, sequence)).to_le_bytes();
            return Ok(Claim { name, tag });
        }
    }
}

struct Claim {
    name: String,
    tag: [u8; 8],
}

impl Claim {
    fn owner(&self, path: &Path, count: usize) -> Result<Option<usize>, String> {
        match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_file() => (),
            Ok(_) => {
                return Err(format!(
                    "unexpected output claim at `{}`",
                    DisplayPath(path)
                ));
            }
            Err(error) if missing(&error) => return Ok(None),
            Err(error) => {
                return Err(format!(
                    "cannot inspect output claim `{}`: {error}",
                    DisplayPath(path)
                ));
            }
        };
        let mut file = fs::File::open(path).map_err(|error| {
            format!("cannot open output claim `{}`: {error}", DisplayPath(path))
        })?;
        let mut tag = [0; 8];
        let mut bytes = 0usize.to_le_bytes();
        file.read_exact(&mut tag)
            .and_then(|()| file.read_exact(&mut bytes))
            .map_err(|error| {
                format!("cannot read output claim `{}`: {error}", DisplayPath(path))
            })?;
        let id = usize::from_le_bytes(bytes);
        if tag != self.tag || id >= count {
            return Err(format!(
                "unexpected output claim at `{}`",
                DisplayPath(path)
            ));
        }
        Ok(Some(id))
    }
}

#[derive(Default)]
struct Claims {
    paths: Vec<PathBuf>,
}

impl Claims {
    fn clear(&mut self) -> io::Result<()> {
        while let Some(path) = self.paths.last() {
            fs::remove_file(path)?;
            self.paths.pop();
        }
        Ok(())
    }
}

impl Drop for Claims {
    fn drop(&mut self) {
        for path in &self.paths {
            let _ = fs::remove_file(path);
        }
    }
}

/// Keep freshly materialized entries in place through publication. Unbuilt
/// empty destinations are removed in child-first order when the build ends.
#[derive(Debug, Default)]
struct CreatedDirectories(Vec<PathBuf>);

impl CreatedDirectories {
    fn ensure(&mut self, path: &Path) -> io::Result<()> {
        match fs::metadata(path) {
            Ok(metadata) if metadata.is_dir() => return Ok(()),
            Ok(_) => {
                return Err(io::Error::other(
                    "the destination exists and is not a directory",
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(error) => return Err(error),
        }
        if let Some(parent) = path.parent() {
            self.ensure(parent)?;
        }
        match fs::create_dir(path) {
            Ok(()) => {
                self.0.push(path.to_owned());
                Ok(())
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && path.is_dir() => Ok(()),
            Err(error) => Err(error),
        }
    }
}

impl Drop for CreatedDirectories {
    fn drop(&mut self) {
        for path in self.0.iter().rev() {
            let _ = fs::remove_dir(path);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn portable_components_use_canonical_caseless_matching() {
        let cases = [
            ("Straße", "STRASSE"),
            ("\u{A7CE}", "\u{A7CF}"),
            ("Étage", "E\u{301}tage"),
            ("Ὀδυσσεύς", "ὀΔΥΣΣΕΎΣ"),
        ];
        for (a, b) in cases {
            assert_eq!(portable_key(Path::new(a)), portable_key(Path::new(b)));
        }
        assert_ne!(portable_key(Path::new("①")), portable_key(Path::new("1")));
        assert!(!portable_key(Path::new("OUTER")).starts_with(portable_key(Path::new("out"))));
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let name = std::ffi::OsStr::from_bytes(b"R\xff");
            assert_eq!(portable_key(Path::new(name)), Path::new(name));
            assert_ne!(portable_key(Path::new(name)), portable_key(Path::new("R�")));
        }
    }

    // Exercise native admission with paths that the earlier spelling pass left distinct.
    fn output(root: &Path, target: &str, path: &str) -> Output {
        Output {
            root: root.into(),
            package: "app".into(),
            target: target.into(),
            configured: path.into(),
            path: root.join(path),
        }
    }

    #[cfg(unix)]
    #[test]
    fn native_lookup_proves_an_input_ancestor_is_the_selected_directory() {
        use std::os::unix::fs::symlink;
        let work = tempfile::tempdir().unwrap();
        let dir = work.path().join("source");
        fs::create_dir(&dir).unwrap();
        let input = dir.join("main.kio");
        fs::write(&input, "mod main;").unwrap();
        let alias = work.path().join("alias");
        symlink(&dir, &alias).unwrap();

        let mut guard = OutputGuard::new(vec![output(work.path(), "web", "alias")]).unwrap();
        guard.protect_input(&input, &input).unwrap();
        assert!(guard.admit().unwrap_err().contains("contains input"));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn an_unusable_target_still_observes_a_claim_in_its_ancestor() {
        use std::os::unix::fs::symlink;
        let work = tempfile::tempdir().unwrap();
        let root = work.path();
        fs::create_dir(root.join("parent")).unwrap();
        fs::write(root.join("parent/item"), b"keep").unwrap();
        symlink("parent", root.join("alias")).unwrap();
        let outputs = |first| {
            vec![
                output(root, "first", first),
                output(root, "other", "alias/item"),
            ]
        };

        let error = OutputGuard::new(outputs("parent"))
            .unwrap()
            .admit()
            .unwrap_err();
        assert!(error.contains("conflicting output directories"), "{error}");
        assert_eq!(fs::read(root.join("parent/item")).unwrap(), b"keep");
        assert_eq!(fs::read_dir(root.join("parent")).unwrap().count(), 1);

        let guard = OutputGuard::new(outputs("elsewhere"))
            .unwrap()
            .admit()
            .unwrap();
        assert!(guard.dispatch(root, "first", || Ok(())).is_ok());
        let Err(BackendError::Build(error)) = guard.dispatch(root, "other", || Ok(())) else {
            panic!("the file target must report its ordinary directory preparation error");
        };
        assert!(error.contains("not a directory"), "{error}");
    }

    #[test]
    fn disjoint_admission_leaves_no_files_and_releases_unused_directories() {
        let work = tempfile::tempdir().unwrap();
        let roots = ["out/js", "out/rust"].map(|p| output(work.path(), p, p));
        let guard = OutputGuard::new(roots.into()).unwrap().admit().unwrap();
        assert_eq!(fs::read_dir(work.path().join("out/js")).unwrap().count(), 0);
        drop(guard);
        assert!(!work.path().join("out").exists());
    }
}
