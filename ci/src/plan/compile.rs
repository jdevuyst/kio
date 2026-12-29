//! Compile-only workloads select names before checking host applicability.
//! Frontend verdicts still apply when a package cannot emit for this host.
use crate::corpus::{Body, Entry, Mode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Check,
    Test,
    CompilerScript,
    TestAndBuild,
    Build,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exclusion {
    OutsideSelection,
    NeedsHostScript,
    TargetAbsent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Run(Action),
    Skip(Exclusion),
}

pub fn route(entry: &Entry<'_>, target: &str) -> Route {
    use Route::{Run, Skip};
    if entry.body == Body::Omitted {
        return Skip(Exclusion::OutsideSelection);
    }
    match entry.case.mode {
        Mode::CheckOnly => Run(Action::Check),
        Mode::TestOnly if !entry.case.builds() => Run(Action::Test),
        Mode::CompilerScript => Run(Action::CompilerScript),
        Mode::HostScript | Mode::DocCheck => Skip(Exclusion::NeedsHostScript),
        Mode::TestOnly | Mode::Arguments | Mode::ComparePrime | Mode::Observation => {
            if !entry.case.targets.includes(target) {
                return Skip(Exclusion::TargetAbsent);
            }
            if entry.case.prime || entry.case.mode == Mode::Observation {
                Run(Action::Build)
            } else {
                Run(Action::TestAndBuild)
            }
        }
    }
}
