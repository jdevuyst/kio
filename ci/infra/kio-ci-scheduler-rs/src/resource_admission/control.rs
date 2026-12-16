//! Change compiler admission without rewriting a claim or stopping a child.
//! The compiler state lock serializes joins, edits and scans. Test runs hold
//! shared locks on a separate file, so a quiet queue and a dead owner can
//! be distinguished even after a crash. No child inherits the run lock.
use super::{
    ClaimSnapshot, ClaimStore, ResourceAdmissionError as Error, SchedulerResource, lock_state,
    remove_if_present,
};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::Write;
use std::num::NonZeroUsize;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CompilerSetting {
    pub jobs: Option<NonZeroUsize>,
    // Distinguish unchanged settings from a change and reversal between samples.
    revision: u64,
}

#[derive(Debug)]
pub struct CompilerStatus {
    pub setting: CompilerSetting,
    pub active: usize,
    pub waiting: usize,
    pub live: bool,
}

pub struct CompilerSession {
    store: ClaimStore,
    _membership: File,
    pub initial: CompilerSetting,
}

impl CompilerSession {
    pub fn join(root: PathBuf, jobs: Option<NonZeroUsize>) -> Result<Self, String> {
        let store = compiler_store(root)?;
        let _state = lock_state(&store.state_lock_path()).map_err(message)?;
        let membership = store.membership().map_err(message)?;
        // Reap a setting left behind by the previous group before joining.
        let current = store.scan().map_err(message)?.compiler;
        membership
            .lock_shared()
            .map_err(|e| format!("cannot join compiler queue: {e}"))?;
        let initial = match jobs {
            None => current,
            Some(_) => store.update(current, jobs).map_err(message)?,
        };
        Ok(Self {
            store,
            _membership: membership,
            initial,
        })
    }

    pub fn current(&self) -> Result<CompilerSetting, String> {
        let _state = lock_state(&self.store.state_lock_path()).map_err(message)?;
        self.store.read_setting(true).map_err(message)
    }
}

fn message(error: Error) -> String {
    error.to_string()
}

fn compiler_store(root: PathBuf) -> Result<ClaimStore, String> {
    ClaimStore::open(root, SchedulerResource::Compiler).map_err(message)
}

impl CompilerStatus {
    pub fn inspect(root: PathBuf) -> Result<Self, String> {
        Self::access(root, None)
    }

    pub fn set(root: PathBuf, jobs: Option<NonZeroUsize>) -> Result<Self, String> {
        Self::access(root, Some(jobs))
    }

    fn access(root: PathBuf, change: Option<Option<NonZeroUsize>>) -> Result<Self, String> {
        let store = compiler_store(root)?;
        let _state = lock_state(&store.state_lock_path()).map_err(message)?;
        let snapshot = store.scan().map_err(message)?;
        if snapshot.has_unknown_live_claim() {
            return Err("cannot identify all live compiler requests".into());
        }
        let active = snapshot.active_total();
        let waiting = snapshot.claims().len() - active;
        let live = active + waiting > 0 || store.has_runs().map_err(message)?;
        let setting = match change {
            None => snapshot.compiler,
            Some(_) if !live => return Err("compiler queue is idle, start a test run first".into()),
            Some(jobs) => store.update(snapshot.compiler, jobs).map_err(message)?,
        };
        Ok(Self {
            setting,
            active,
            waiting,
            live,
        })
    }
}

impl ClaimStore {
    fn membership(&self) -> Result<File, Error> {
        let path = self.resource_dir().join("runs.lock");
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| Error::io(&path, e))
    }

    fn has_runs(&self) -> Result<bool, Error> {
        let lease = self.membership()?;
        match lease.try_lock() {
            Ok(()) => Ok(false),
            Err(TryLockError::WouldBlock) => Ok(true),
            Err(TryLockError::Error(e)) => {
                Err(Error::io(&self.resource_dir().join("runs.lock"), e))
            }
        }
    }

    pub(super) fn scan_setting(&self, snapshot: &ClaimSnapshot) -> Result<CompilerSetting, Error> {
        self.read_setting(!snapshot.claims().is_empty() || snapshot.has_unknown_live_claim())
    }

    fn read_setting(&self, known_live: bool) -> Result<CompilerSetting, Error> {
        let path = self.resource_dir().join("limit-v1");
        let meta = match path.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(CompilerSetting::default());
            }
            Err(e) => return Err(Error::io(&path, e)),
            Ok(meta) => meta,
        };
        if !known_live && !self.has_runs()? {
            remove_if_present(&path)?;
            return Ok(CompilerSetting::default());
        }
        let invalid = || Error::invalid(path.clone(), "invalid live compiler setting");
        if !meta.is_file() || meta.len() > 48 {
            return Err(invalid());
        }
        let text = fs::read_to_string(&path).map_err(|e| Error::io(&path, e))?;
        let (revision, jobs) = text.split_once(' ').ok_or_else(invalid)?;
        Ok(CompilerSetting {
            revision: revision.parse().map_err(|_| invalid())?,
            jobs: NonZeroUsize::new(jobs.parse().map_err(|_| invalid())?),
        })
    }

    fn update(
        &self,
        current: CompilerSetting,
        jobs: Option<NonZeroUsize>,
    ) -> Result<CompilerSetting, Error> {
        if current.jobs == jobs {
            return Ok(current);
        }
        let path = self.resource_dir().join("limit-v1");
        let tmp = path.with_extension("tmp");
        let revision = current
            .revision
            .checked_add(1)
            .ok_or_else(|| Error::invalid(path.clone(), "compiler setting counter exhausted"))?;
        remove_if_present(&tmp)?;
        let mut file = File::create_new(&tmp).map_err(|e| Error::io(&tmp, e))?;
        write!(file, "{revision} {}", jobs.map_or(0, NonZeroUsize::get))
            .map_err(|e| Error::io(&tmp, e))?;
        drop(file);
        fs::rename(&tmp, &path).map_err(|e| Error::io(&path, e))?;
        Ok(CompilerSetting { jobs, revision })
    }
}
