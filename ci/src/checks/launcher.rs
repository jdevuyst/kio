//! Cargo can replace the executable it built during bootstrap when it
//! materializes the integration-test binary. Keep the original launcher
//! for the entire run, including checks dispatched after that replacement.
use crate::scratch::Scratch;
use std::{
    cell::OnceCell,
    env, fs,
    path::{Path, PathBuf},
};

thread_local! {
    static WORKER: OnceCell<PathBuf> = const { OnceCell::new() };
}

pub(super) struct Snapshot {
    _scratch: Scratch,
    binary: PathBuf,
}

impl Snapshot {
    pub(super) fn capture(root: &Path) -> Result<Self, String> {
        let scratch = Scratch::create(root)?;
        let binary = scratch
            .work()
            .join(format!("kio-ci{}", env::consts::EXE_SUFFIX));
        let source = env::current_exe().map_err(|e| e.to_string())?;
        fs::copy(&source, &binary)
            .map_err(|e| format!("retaining {} for CI checks: {e}", source.display()))?;
        Ok(Self {
            _scratch: scratch,
            binary,
        })
    }

    // Both ordinary and retry workers belong to a single scoped run.
    pub(super) fn bind(&self) {
        WORKER.with(|slot| {
            slot.get_or_init(|| self.binary.clone());
        });
    }
}

pub(super) fn path() -> Result<PathBuf, String> {
    WORKER.with(|slot| match slot.get() {
        Some(binary) => Ok(binary.clone()),
        None => env::current_exe().map_err(|e| e.to_string()),
    })
}
