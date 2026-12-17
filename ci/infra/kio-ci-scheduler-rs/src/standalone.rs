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
    Cargo,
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
    fn serialize(
        self,
        held: HeldResources,
        sample: impl FnOnce() -> Option<super::Memory>,
    ) -> bool {
        match self {
            Self::Compiler => false,
            Self::SerializedCargo => true,
            // Compiler admission can grow between Cargo's dependency checks
            // and its peak. Coordinate with retained builds before either
            // starts. Never acquire an earlier permit inside a compiler.
            Self::Cargo => {
                !held.contains(HeldResource::Compiler)
                    && sample().is_some_and(super::Memory::small_build_host)
            }
        }
    }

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
        let cargo = if self.serialize(held, super::Memory::read) {
            acquire_cargo(root, &mut held, &mut command)?
        } else {
            None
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinate_direct_cargo_before_compiler_admission() {
        let empty = HeldResources::default();
        let nested = HeldResources::parse(Some("work,compiler")).unwrap();
        let small = || {
            Some(crate::Memory {
                total: 8 << 30,
                available: 7 << 30,
                constrained: false,
            })
        };
        assert!(Standalone::Cargo.serialize(empty, small));
        assert!(Standalone::Cargo.serialize(HeldResources::parse(Some("work")).unwrap(), small));
        assert!(!Standalone::Cargo.serialize(nested, || panic!()));
        assert!(!Standalone::Cargo.serialize(empty, || None));
        assert!(!Standalone::Cargo.serialize(empty, || Some(crate::Memory {
            total: (8 << 30) + 1,
            available: 1,
            constrained: true,
        })));
        assert!(!Standalone::Compiler.serialize(empty, || panic!()));
        assert!(Standalone::SerializedCargo.serialize(empty, || panic!()));
    }
}
