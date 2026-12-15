//! One foreground compiler invocation. It may inherit a work slot but
//! never takes one while waiting for a Cargo or compiler permit.

use super::{
    CompilerAdmission, FixedResourceAdmission, FixedResourcePermit, HeldResource, HeldResources,
    ResourceRequest, held_resources_from_env, prepare_fixed_permit, run_supervised,
    schedule_disabled, stdin_is_open,
};
use std::{path::Path, process::Command};

#[derive(Debug, Clone, Copy)]
pub enum Standalone {
    Compiler,
    SerializedCargo,
}

pub(super) fn acquire_cargo(
    root: &Path,
    held: &mut HeldResources,
    command: &mut Command,
) -> Result<Option<FixedResourcePermit>, String> {
    if !schedule_disabled()?
        && held
            .request(HeldResource::Cargo)
            .map_err(|e| e.to_string())?
            == ResourceRequest::Acquire
    {
        let permit = FixedResourceAdmission::cargo(root.to_owned())
            .and_then(|admission| admission.acquire())
            .map_err(|e| e.to_string())?;
        prepare_fixed_permit(&permit, command)?;
        *held = held
            .with_requested(HeldResource::Cargo)
            .map_err(|e| e.to_string())?;
        command.env("KIO_CI_SCHEDULE_HELD", held.encode());
        return Ok(Some(permit));
    }

    Ok(None)
}

impl Standalone {
    /// Call from the foreground process that owns signal forwarding.
    /// The caller supplies the same schedule directory and readiness
    /// commands it would use for the equivalent CI job.
    pub fn run(
        self,
        root: &Path,
        mut command: Command,
        probes: impl IntoIterator<Item = Command>,
    ) -> Result<i32, String> {
        let stdin = stdin_is_open().map_err(|e| format!("cannot inspect standard input: {e}"))?;
        let mut held = held_resources_from_env()?;
        let cargo = match self {
            Self::SerializedCargo => acquire_cargo(root, &mut held, &mut command)?,
            Self::Compiler => None,
        };
        let admission =
            CompilerAdmission::from_schedule_env(&held, Some(root)).map_err(|e| e.to_string())?;
        let compiler = admission
            .acquire_for_program(command.get_program())
            .map_err(|e| e.to_string())?;
        if !held.contains(HeldResource::Compiler) {
            for probe in probes {
                compiler.check_readiness(probe).map_err(|e| e.to_string())?;
            }
        }
        compiler
            .prepare_for(&mut command)
            .map_err(|e| e.to_string())?;
        let program = command.get_program().to_owned();
        let result =
            run_supervised(command, stdin).map_err(|e| format!("cannot run {program:?}: {e}"));
        drop(compiler);
        drop(cargo);
        result
    }
}
