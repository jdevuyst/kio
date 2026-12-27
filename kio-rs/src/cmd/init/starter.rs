//! Fetch into a private package. The project plan keeps the bytes that were
//! reviewed, including the dependency lock, until the user accepts them.

use std::fs;
use std::io;
use std::path::Path;

use super::files::{self, Edit, Stage};
use super::options::Package;
use super::{Error, Result, project};
use crate::package_collection::PreparedFetch;

const DECLARATION: &str = "macros.dep.kio";
const LOCK: &str = "macros.lock.kio";

pub(super) fn check_destinations(root: &Path) -> Result<()> {
    for name in [
        DECLARATION,
        LOCK,
        "src/macros",
        "src/macros.kio",
        "deps/orig/macros",
        "deps/remapped/macros",
    ] {
        crate::path_comparison::check_output_entry(root, &root.join(name), &mut Default::default())
            .map_err(|e| Error::usage(e.to_string()))?;
        match root.join(name).symlink_metadata() {
            Ok(_) => {
                return Err(Error::usage(format!(
                    "cannot add the macros library: {name} already exists"
                )));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Cache {
    Private,
    Shared,
}

pub(super) fn fetch(package: &Package, cache: Cache) -> Result<Vec<Edit>> {
    let stage = Stage::new(&std::env::temp_dir(), "starter")?;
    let root = stage.0.join("package");
    fs::create_dir(&root)?;
    fs::write(
        root.join(format!("{}.pkg.kio", package.name)),
        project::package_source(package),
    )?;
    fs::create_dir(root.join("src"))?;
    fs::write(root.join("src/main.kio"), project::main_source())?;
    let declaration = format!(
        r#"dep macros;

source {{
  git "https://github.com/jdevuyst/kio/";
  ref "releases/v{}";
  path "test-data/poc/macros/workdir/macros.pkg.kio";
}}
"#,
        env!("CARGO_PKG_VERSION")
    );
    fs::write(root.join(DECLARATION), &declaration)?;
    let result = PreparedFetch::new(&root, None)
        .and_then(|fetch| match cache {
            Cache::Private => fetch.fetch_in(&stage.0.join("cache")),
            Cache::Shared => fetch.apply(false),
        })
        .map_err(|failure| Error {
            code: failure.error.exit_code(),
            message: format!("cannot fetch starter dependency: {}. Retry without --starter-deps to create the package offline.", failure.error.diag().1.escape_debug()),
        })?;
    let mut edits = vec![
        Edit::new(DECLARATION, declaration),
        Edit::new(LOCK, fs::read(root.join(LOCK))?),
    ];
    for path in &result.dependencies["macros"].writes {
        if !(path.starts_with("deps/orig/macros") || path.starts_with("deps/remapped/macros"))
            || path
                .components()
                .any(|part| !matches!(part, std::path::Component::Normal(_)))
        {
            return Err(Error::io("unexpected path in the macros dependency"));
        }
        let data = files::read(&root, path)?.ok_or_else(|| Error::io("missing starter module"))?;
        edits.push(Edit::new(path, data));
    }
    Ok(edits)
}
