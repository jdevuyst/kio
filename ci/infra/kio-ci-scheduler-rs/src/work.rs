//! Hold one leaf work slot across a sequence of related commands.
//! Only compiler-producing commands request an additional compiler permit.
use super::{
    CompilerAdmission, FixedResourceAdmission, FixedResourcePermit, HeldResource, HeldResources,
    ResourceRequest, WorkMode, held_resources_from_env, prepare_fixed_permit, process_supervisor,
    schedule_disabled, work_capacity,
};
use std::{
    cell::Cell,
    path::Path,
    process::{Command, Output},
    sync::Arc,
    time::{Duration, Instant},
};

use process_supervisor::CaptureError;

#[derive(Clone, Copy, PartialEq)]
enum Attempts {
    None,
    RefusedForMemory,
    Other,
}

impl Attempts {
    fn observe(self, result: &Result<Output, CaptureError>) -> Self {
        match (self, result) {
            (Self::None, Err(CaptureError::Launch(e)))
                if e.kind() == std::io::ErrorKind::OutOfMemory =>
            {
                Self::RefusedForMemory
            }
            _ => Self::Other,
        }
    }
}

pub struct Work {
    attempts: Cell<Attempts>,
    children: WorkChildren,
    compiler: CompilerAdmission,
    service: Option<Cell<Option<Duration>>>,
}

/// Share the existing work slot with an embedded interpreter. Its
/// processes must inherit the same lease as directly launched commands.
#[derive(Clone, Default)]
pub struct WorkChildren {
    slot: Option<Arc<FixedResourcePermit>>,
    held: HeldResources,
}

impl WorkChildren {
    pub fn prepare(&self, command: &mut Command) -> Result<(), String> {
        if let Some(slot) = &self.slot {
            prepare_fixed_permit(slot, command)?;
            command
                .env("KIO_CI_SCHEDULE_DIR", slot.schedule_root())
                .env("KIO_CI_SCHEDULE_HELD", self.held.encode());
        }
        Ok(())
    }
}

impl Work {
    /// A child sharing its parent's work permit cannot multiply that permit.
    pub fn parallelism() -> Result<usize, String> {
        if held_resources_from_env()?.contains(HeldResource::Work) {
            Ok(1)
        } else {
            work_capacity(None)
        }
    }

    pub fn acquire(root: &Path) -> Result<Self, String> {
        let mut held = held_resources_from_env()?;
        let mut slot = None;
        if !schedule_disabled()?
            && held
                .request(HeldResource::Work)
                .map_err(|e| e.to_string())?
                == ResourceRequest::Acquire
        {
            slot = Some(
                FixedResourceAdmission::work(
                    root.to_owned(),
                    work_capacity(None)?,
                    WorkMode::Normal,
                )
                .and_then(|admission| admission.acquire())
                .map_err(|e| e.to_string())?,
            );
            held = held
                .with_requested(HeldResource::Work)
                .map_err(|e| e.to_string())?;
        }
        let compiler =
            CompilerAdmission::from_schedule_env(&held, Some(root)).map_err(|e| e.to_string())?;
        Ok(Self {
            children: WorkChildren {
                slot: slot.map(Arc::new),
                held,
            },
            compiler,
            service: None,
            attempts: Cell::new(Attempts::None),
        })
    }

    pub fn children(&self) -> &WorkChildren {
        &self.children
    }

    pub fn measure_service(&mut self) {
        self.service = Some(Cell::new(None));
    }
    pub fn service_time(&self) -> Option<Duration> {
        self.service.as_ref().and_then(Cell::get)
    }

    /// Only the first launch was attempted and the OS denied it for
    /// lack of memory. The caller still decides whether the job is safe
    /// to repeat. A read or wait error can follow arbitrary child effects.
    pub fn only_launch_refused_for_memory(&self) -> bool {
        self.attempts.get() == Attempts::RefusedForMemory
    }

    /// Time one admitted command or embedded script. Count a script once
    /// as a whole, including any waits inside the programs it invokes.
    pub fn time_step<T>(&self, run: impl FnOnce() -> T) -> T {
        let Some(elapsed) = &self.service else {
            return run();
        };
        let start = Instant::now();
        let result = run();
        elapsed.set(Some(elapsed.get().unwrap_or_default() + start.elapsed()));
        result
    }

    fn execute(
        &self,
        run: impl FnOnce() -> Result<Output, CaptureError>,
    ) -> Result<Output, String> {
        let result = self.time_step(run);
        self.attempts.set(self.attempts.get().observe(&result));
        result.map_err(|e| e.into_io().to_string())
    }

    pub fn compiler_output(&self, command: Command) -> Result<Output, String> {
        self.compiler_output_from(command, None)
    }

    pub fn compiler_output_from(
        &self,
        mut command: Command,
        input: Option<std::fs::File>,
    ) -> Result<Output, String> {
        self.children.prepare(&mut command)?;
        let permit = self
            .compiler
            .acquire_for(&mut command)
            .map_err(|e| e.to_string())?;
        self.execute(|| permit.capture(input))
    }

    /// Build into a shared target directory and retain the resulting
    /// artifacts before another build can replace them. The child launcher
    /// still owns compiler admission and cache readiness.
    pub fn retain_cargo_output<T>(
        &self,
        root: &Path,
        mut command: Command,
        retain: impl FnOnce(Output) -> Result<T, String>,
    ) -> Result<T, String> {
        self.children.prepare(&mut command)?;
        let mut held = self.children.held;
        let _cargo = super::standalone::acquire_cargo(root, &mut held, &mut command)?;
        let out = self.execute(|| process_supervisor::capture(&mut command, None))?;
        retain(out)
    }

    pub fn output(&self, command: Command) -> Result<Output, String> {
        self.output_from(command, None)
    }

    pub fn output_from(
        &self,
        mut command: Command,
        input: Option<std::fs::File>,
    ) -> Result<Output, String> {
        self.children.prepare(&mut command)?;
        self.execute(|| process_supervisor::capture(&mut command, input))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Error, ErrorKind};

    #[test]
    fn only_one_refused_launch_is_attributable() {
        let denied = Err(CaptureError::Launch(ErrorKind::OutOfMemory.into()));
        let waited = Err(CaptureError::Wait(ErrorKind::OutOfMemory.into()));
        let message = Err(CaptureError::Launch(Error::other("out of memory")));
        assert!(Attempts::None.observe(&denied) == Attempts::RefusedForMemory);
        for first in [&denied, &waited, &message] {
            let state = Attempts::None.observe(first);
            assert!(state.observe(&denied) == Attempts::Other);
        }
        for first in [&waited, &message] {
            assert!(Attempts::None.observe(first) == Attempts::Other);
        }
    }
}
