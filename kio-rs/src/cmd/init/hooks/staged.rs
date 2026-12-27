//! Read raw index blobs into a private tree. In particular, do not run
//! checkout filters or substitute working-tree bytes for unstaged edits.
use super::super::files::Stage;
use super::{Checks, Error, Kind::*, Result, row};
use crate::cmd::{self, output_check::Index};
use crate::exit_code::ExitCode;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::{fs, io};

fn git() -> Command {
    // Git can pass an alternate index for a partial commit. Inherit it.
    let mut command = Command::new("git");
    command
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1");
    command
}

fn read_git(args: &[&str]) -> Result<Vec<u8>> {
    let output = git().args(args).output()?;
    if !output.status.success() {
        return Err(Error::io(format!(
            "cannot read staged files: {}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(output.stdout)
}

fn relative(bytes: &[u8]) -> Result<PathBuf> {
    let text =
        std::str::from_utf8(bytes).map_err(|_| Error::usage("a staged path is not UTF-8"))?;
    let path = Path::new(text);
    if !text.is_empty()
        && (path.is_absolute()
            || !path
                .components()
                .all(|c| matches!(c,Component::Normal(s) if !s.eq_ignore_ascii_case(".git"))))
    {
        return Err(Error::usage("unsafe path in the Git index"));
    }
    Ok(path.to_owned())
}

// Retain Git's exact bytes as the lookup key. An unrelated index entry
// does not need to be representable as a Kio input path for a fmt hook.
type Changed = BTreeMap<Vec<u8>, PathBuf>;

fn changed_kio(prefix: &Path) -> Result<Changed> {
    let scope = prefix.to_str().expect("validated project path");
    let changes = read_git(&[
        "--literal-pathspecs",
        "diff",
        "--cached",
        "--no-ext-diff",
        "--no-renames",
        "--diff-filter=ACMT",
        "--name-only",
        "-z",
        "--",
        if scope.is_empty() { "." } else { scope },
    ])?;
    let mut paths = Changed::new();
    for name in changes.split(|b| *b == 0).filter(|n| n.ends_with(b".kio")) {
        // Select by directory before validating the exact bytes. An
        // unrelated file outside this package need not have a UTF-8 name.
        let path = PathBuf::from(String::from_utf8_lossy(name).as_ref());
        if path.starts_with(prefix) {
            paths.insert(name.to_vec(), path);
        }
    }
    Ok(paths)
}

// Membership comes from staged names, including unchanged declarations.
// A partial commit can add or remove a dependency independently of the
// working tree. No provider contents are needed to select the files.
fn select_members(prefix: &Path, changed: &mut Changed, records: &[u8]) -> Result<()> {
    use crate::file_kind::{self, ModuleLayout, PackageSources};
    let mut metadata: BTreeMap<&Path, Vec<&str>> = BTreeMap::new();
    let mut linked_metadata = Vec::new();
    for record in records.split(|b| *b == 0) {
        let Some(tab) = record.iter().position(|b| *b == b'\t') else {
            continue;
        };
        // A gitlink named like a manifest is a directory on disk.
        if record.starts_with(b"160000 ") {
            continue;
        }
        let Ok(raw) = std::str::from_utf8(&record[tab + 1..]) else {
            continue;
        };
        let path = Path::new(raw);
        if let (Some(parent), Some(name)) =
            (path.parent(), path.file_name().and_then(|s| s.to_str()))
            && (file_kind::is_package_file(name) || file_kind::is_dep_file(name))
        {
            // A linked manifest must not establish a boundary. A linked
            // declaration may select remapped modules. Defer rejecting
            // either link until we know it matters to a selected file.
            if record.starts_with(b"120000 ") {
                linked_metadata.push((path, parent, file_kind::dep_stem(name)));
                if file_kind::is_package_file(name) {
                    continue;
                }
            }
            metadata.entry(parent).or_default().push(name);
        }
    }
    let packages: BTreeMap<_, _> = metadata
        .into_iter()
        .filter_map(|(root, names)| {
            let sources = PackageSources::from_root_files(names);
            (sources.layout == ModuleLayout::Package).then_some((root, sources))
        })
        .collect();
    changed.retain(|_, path| {
        let mut owner = None;
        for dir in path
            .ancestors()
            .skip(1)
            .take_while(|p| p.starts_with(prefix))
        {
            if let Some(sources) = packages.get(dir) {
                if owner.is_some() {
                    // The outer package's walk stops at the inner manifest.
                    return false;
                }
                owner = Some((dir, sources));
            }
        }
        let loose = match owner {
            Some((root, sources)) => {
                if !sources.includes(path.strip_prefix(root).expect("ancestor")) {
                    return false;
                }
                root
            }
            None => path.parent().expect("staged file"),
        };
        !loose
            .strip_prefix(prefix)
            .expect("hook scope")
            .iter()
            .any(crate::cmd::fmt::skip_loose_directory)
    });
    for (link, parent, dependency) in linked_metadata {
        if !parent.starts_with(prefix) {
            continue;
        }
        let scope = dependency.map(|dep| parent.join(file_kind::REMAPPED).join(dep));
        if changed
            .values()
            .any(|file| file == link || file.starts_with(scope.as_deref().unwrap_or(parent)))
        {
            return Err(unsupported(link));
        }
    }
    for (raw, path) in changed {
        *path = relative(raw)?;
    }
    Ok(())
}

fn unsupported(path: &Path) -> Error {
    Error::usage(format!(
        "cannot verify staged link or submodule {}",
        crate::path_display::report_path(path)
    ))
}

fn copy_blobs(index: &Index, prefix: &Path, changed: &mut Changed, fmt_only: bool) -> Result<()> {
    let records = read_git(&["ls-files", "--stage", "--full-name", "-z"])?;
    if !changed.is_empty() {
        select_members(prefix, changed, &records)?;
    }
    let only = fmt_only.then_some(&*changed);
    let mut process = git()
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut send = process.stdin.take().expect("batch input");
    let mut read = BufReader::new(process.stdout.take().expect("batch output"));
    let copy = (|| -> Result<()> {
        for record in records.split(|b| *b == 0).filter(|r| !r.is_empty()) {
            let invalid = || Error::io("invalid Git index or blob response");
            let tab = record
                .iter()
                .position(|b| *b == b'\t')
                .ok_or_else(invalid)?;
            let raw = &record[tab + 1..];
            if only.is_some_and(|paths| !paths.contains_key(raw)) {
                continue;
            }
            let name = relative(raw)?;
            let header = std::str::from_utf8(&record[..tab]).map_err(|_| invalid())?;
            let fields = header.split_whitespace().collect::<Vec<_>>();
            let [mode, oid, "0"] = fields.as_slice() else {
                return Err(Error::usage(
                    "resolve index conflicts before running Kio hooks",
                ));
            };
            if !matches!(*mode, "100644" | "100755") {
                return Err(unsupported(&name));
            }
            if !oid.bytes().all(|c| c.is_ascii_hexdigit()) {
                return Err(invalid());
            }
            writeln!(send, "{oid}")?;
            let mut metadata = String::new();
            read.read_line(&mut metadata)?;
            let length = metadata
                .trim_end()
                .strip_prefix(&format!("{oid} blob "))
                .and_then(|n| n.parse::<u64>().ok())
                .ok_or_else(invalid)?;
            let file = index.root.join(name);
            fs::create_dir_all(file.parent().unwrap())?;
            let mut dest = fs::File::create_new(file)?;
            if io::copy(&mut read.by_ref().take(length), &mut dest)? != length {
                return Err(invalid());
            }
            let mut end = [0u8; 1];
            read.read_exact(&mut end)?;
            if end != *b"\n" {
                return Err(invalid());
            }
        }
        Ok(())
    })();
    drop(send);
    drop(read);
    let status = process.wait()?;
    copy?;
    if !status.success() {
        return Err(Error::io("Git could not read the staged blobs"));
    }
    Ok(())
}

fn verify(package: &Path, args: &[&str], files: &[PathBuf]) -> Result<()> {
    let status = Command::new(std::env::current_exe()?)
        .current_dir(package)
        .env_remove("KIO_DEBUG_TYPED_CACHE_ROOT")
        .arg("--no-cache")
        .args(args)
        .args(files)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::usage(format!(
            "staged `kio {}` failed. Fix and stage the changes before committing.",
            args.join(" ")
        )))
    }
}

pub(super) fn run(checks: Checks, prefix: &str) -> Result<ExitCode> {
    let prefix = relative(prefix.as_bytes())?;
    if !read_git(&["rev-parse", "--show-prefix"])?
        .iter()
        .all(u8::is_ascii_whitespace)
    {
        return Err(Error::usage(
            "run the Kio hook from the Git working tree root",
        ));
    }
    let mut changed = if checks.has(Fmt) {
        changed_kio(&prefix)?
    } else {
        Changed::new()
    };
    let fmt_only = checks.0 == [Fmt];
    if fmt_only && changed.is_empty() {
        row("Skip", "fmt  No staged Kio files");
        return Ok(ExitCode::Success);
    }
    let stage = Stage::new(&std::env::temp_dir(), "staged")?;
    let mut index = Index {
        root: stage.0.canonicalize()?.join("tree"),
        ignore_missing: false,
        required: Vec::new(),
    };
    fs::create_dir(&index.root)?;
    let package = index.root.join(&prefix);
    fs::create_dir_all(&package)?;
    cmd::progress::during("Reading staged files", || {
        copy_blobs(&index, &prefix, &mut changed, fmt_only)
    })?;
    if checks.has(Fmt) {
        if changed.is_empty() {
            row("Skip", "fmt  No staged Kio files");
        } else {
            let count = changed.len();
            let plural = if count == 1 { "" } else { "s" };
            row("Check", &format!("fmt  {count} staged Kio file{plural}"));
            let files = changed
                .values()
                .map(|path| {
                    Path::new(".").join(path.strip_prefix(&prefix).expect("inside the package"))
                })
                .collect::<Vec<_>>();
            for batch in files.chunks(64) {
                verify(&package, &["fmt", "--check"], batch)?;
            }
        }
    }
    if fmt_only {
        return Ok(ExitCode::Success);
    }
    crate::cache::policy::disable_for_process();
    let block = match cmd::cache::load_build_block(&package) {
        Ok((_, block)) => block,
        Err(error) => return Ok(error.report_build(&package)),
    };
    let docs = block.as_ref().and_then(|b| b.docs.as_ref());
    let auto = checks.has(Artifacts);
    let has_code = block.as_ref().is_some_and(|b| !b.targets.is_empty());
    if auto {
        fs::write(stage.0.join("empty"), b"")?;
        if !index
            .git()
            .args(["init", "--quiet", "--template="])
            .status()?
            .success()
        {
            return Err(Error::io("cannot prepare isolated Git ignore rules"));
        }
    }
    if let Some(doc) = docs {
        for source in std::iter::once(&doc.md).chain(&doc.support) {
            index.relative(&package.join(source))?;
        }
    }
    if checks.has(DocFmt) {
        row("Check", "doc-fmt");
        verify(&package, &["doc", "fmt", "--check"], &[])?;
    }
    if checks.has(Test) {
        row("Check", "test  Includes typechecking");
        verify(&package, &["test"], &[])?;
    } else if checks.has(Check) {
        row("Check", "check");
        verify(&package, &["check"], &[])?;
    }
    if checks.has(Sig) {
        row("Check", "sig");
        verify(&package, &["sig", "status"], &[])?;
    }
    let mut result = ExitCode::Success;
    if checks.has(Build) || (auto && has_code) {
        index.ignore_missing = auto && !checks.has(Build);
        row("Check", "build  All configured targets");
        result = cmd::build::check_staged(&package, index.clone());
    } else if auto {
        row("Skip", "build  No configured targets");
    }
    let requested = crate::kiodoc::Formats {
        html: checks.has(Html),
        md: checks.has(Md),
    };
    if requested.any() && docs.is_none() {
        return Err(Error::usage(
            "documentation output checks require a docs block",
        ));
    }
    let mut build_docs = None;
    if let Some(doc) = docs.filter(|_| requested.any() || auto) {
        let mut config = crate::kiodoc::DocsConfig::from_block(&package, doc);
        if let Some(message) = requested.missing_from(config.formats()) {
            return Err(Error::usage(message));
        }
        if let Some(block) = &block {
            crate::output_layout::Layout::check(&package, block)
                .map_err(|(_, message)| Error::usage(message))?;
        }
        if !auto {
            config.select(requested);
        }
        if config.formats().any() {
            build_docs = Some(config);
        }
    }
    if let Some(config) = build_docs {
        row("Check", "doc build  Includes documentation validation");
        index.ignore_missing = auto;
        index.required.extend(config.required_paths(requested));
        let mut cap = cmd::package_fanout::CapturedOutput::new();
        let next = crate::kiodoc::doc_build_one_package(&config, true, Some(&index), &mut cap);
        cap.replay_now();
        result = cmd::output_check::combine(result, next);
    } else {
        if auto {
            let reason = if docs.is_some() {
                "doc build  No enabled documentation outputs"
            } else {
                "doc build  No docs block"
            };
            row("Skip", reason);
        }
        if checks.has(DocCheck) {
            row("Check", "doc-check");
            verify(&package, &["doc", "check"], &[])?;
        }
    }
    Ok(result)
}
