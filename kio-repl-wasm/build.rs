use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

// Use the same membership rules when embedding the examples as when
// checking them, without linking a second compiler into the build script.
#[path = "../kio-rs/src/file_kind/names.rs"]
pub mod names;
#[path = "../kio-rs/src/file_kind/sources.rs"]
mod sources;
use sources::PackageSources;

fn main() {
    let manifest_dir =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let poc_dir = manifest_dir.join("../test-data/poc");
    println!("cargo:rerun-if-changed={}", poc_dir.display());

    let mut files = Vec::new();
    for entry in fs::read_dir(&poc_dir).expect("list POCs") {
        let root = entry.expect("read POC").path().join("workdir");
        if !root.is_dir() {
            continue;
        }
        let entries = entries_in(&root).expect("read POC package");
        let members =
            PackageSources::from_paths(&root, entries.iter().filter(|path| path.is_file()));
        assert_eq!(
            members.layout,
            names::ModuleLayout::Package,
            "{}",
            root.display()
        );
        collect(&poc_dir, &root, &members, entries, &mut files)
            .expect("collect embedded POC sources");
    }
    files.sort();

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let mut generated = String::from("pub const POC_SOURCES: &[(&str, &str)] = &[\n");
    for rel in files {
        println!("cargo:rerun-if-changed={}", poc_dir.join(&rel).display());
        let rel = rel.to_string_lossy().replace('\\', "/");
        generated.push_str("    (");
        generated.push_str(&format!("{rel:?}"));
        generated
            .push_str(", include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/../test-data/poc/");
        generated.push_str(&rel);
        generated.push_str("\"))),\n");
    }
    generated.push_str("];\n");
    fs::write(out_dir.join("poc_sources.rs"), generated).expect("write generated POC source table");
}

fn entries_in(dir: &Path) -> io::Result<Vec<PathBuf>> {
    fs::read_dir(dir)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect()
}

fn collect(
    poc: &Path,
    root: &Path,
    members: &PackageSources,
    entries: Vec<PathBuf>,
    out: &mut Vec<PathBuf>,
) -> io::Result<()> {
    for path in entries {
        let relative = path.strip_prefix(root).expect("entry below package");
        if path.is_dir() {
            if !path.is_symlink() && members.visits(relative) {
                let nested = entries_in(&path)?;
                if !nested.iter().any(|file| {
                    file.file_name()
                        .and_then(|s| s.to_str())
                        .is_some_and(names::is_package_file)
                        && file.is_file()
                }) {
                    collect(poc, root, members, nested, out)?;
                }
            }
        } else if members.includes(relative) && path.is_file() {
            out.push(
                path.strip_prefix(poc)
                    .expect("package below POC directory")
                    .to_owned(),
            );
        }
    }
    Ok(())
}
