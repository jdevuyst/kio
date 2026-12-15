//! Runtime inputs for a batch. Read the files once before starting workers
//! so every generated case uses the same contents, including mutations.
use std::{fs, path::Path, sync::LazyLock};

#[path = "../../../src/poc.rs"]
mod poc;

pub struct MacroSources {
    pub(crate) common: Vec<(String, String)>,
    pub(crate) sequence: String,
}

impl MacroSources {
    fn read(directory: &Path) -> Result<Self, String> {
        let load = |name: &str| {
            let file = directory.join(name);
            fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))
        };
        let mut common = Vec::new();
        for name in [
            "macro_util.kio",
            "spine_macros.kio",
            "algebraic_macros.kio",
            "match.kio",
            "row_macros.kio",
            "control.kio",
        ] {
            common.push((format!("workdir/{name}"), load(name)?));
        }
        Ok(Self {
            common,
            sequence: load("sequence.kio")?,
        })
    }
}

/// Resolve fixtures from the generator's own checkout, even when the caller
/// runs from a different worktree or writes the output outside the repository.
pub fn macro_sources() -> Result<&'static MacroSources, &'static str> {
    static SOURCES: LazyLock<Result<MacroSources, String>> = LazyLock::new(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .ok_or("cannot locate the checkout containing ci/infra/kio-gen-rs")?;
        let libraries = poc::Libraries::read(root)?;
        MacroSources::read(&root.join(libraries.macros).join("workdir"))
    });
    SOURCES.as_ref().map_err(String::as_str)
}
