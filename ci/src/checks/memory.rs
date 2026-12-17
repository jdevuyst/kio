//! A single request covers compiler preparation and test execution.
//! Plan JVM settings for the selected installation and the build of the
//! compiler test suite. Never mutate the process environment.
use crate::toolchain::{Environment, Installation, Origin};
use std::{env, fs, path::Path};

// Host scripts compile the whole loader. Building its generated Haskell
// also runs GHC. These estimates guide overlap until repeated local peaks
// are available. A sampled GC heap can include considerable spare space.
pub(super) fn loader_bytes(host: &str) -> u64 {
    // Calibration and limits of the sample are in evidence/ci-performance.md.
    let mib = if host == "haskell" { 6 * 1024 } else { 1792 };
    mib << 20
}

const SERIAL: &str = "KIO_TEST_RUNNER_JAVAC_SERIAL_GC";

#[derive(Clone, Copy, Default, Debug, Hash)]
pub(in crate::checks) enum Policy {
    #[default]
    Auto,
    Normal,
    Low,
}

impl Policy {
    pub(in crate::checks) fn parse(value: &str) -> Result<Self, String> {
        match value {
            "auto" => Ok(Self::Auto),
            "normal" => Ok(Self::Normal),
            "low" => Ok(Self::Low),
            _ => Err("--memory expects auto, normal or low".into()),
        }
    }

    fn low(self, pressure: impl FnOnce() -> bool) -> bool {
        match self {
            Self::Auto => pressure(),
            Self::Low => true,
            Self::Normal => false,
        }
    }

    pub(in crate::checks) fn prepare<'a>(self, tools: impl Iterator<Item = &'a mut Installation>) {
        let mut request = None;
        let mut reported = std::collections::BTreeSet::new();
        for tool in tools.filter(|t| t.host == "java") {
            let low =
                *request.get_or_insert_with(|| self.low(kio_ci_scheduler::memory_constrained));
            let env = match &mut tool.origin {
                Origin::Local(env)
                | Origin::Verified {
                    environment: env, ..
                } => env,
            };
            let reason = if !low {
                None
            } else if has_overrides(env) {
                Some("existing JVM options")
            } else if !hotspot(env) {
                Some("unverified JVM")
            } else {
                None
            };
            let serial = low && reason.is_none();
            env.variables
                .insert(SERIAL.into(), serial.then(|| "1".into()));
            if reported.insert((tool.version.to_string(), serial, reason)) {
                let mode = if serial {
                    "uses Serial GC"
                } else {
                    "keeps its GC settings"
                };
                let why = reason.map_or(String::new(), |s| format!(" ({s})"));
                let policy = match self {
                    Self::Auto => "auto",
                    Self::Normal => "normal",
                    Self::Low => "low",
                };
                eprintln!(
                    "With --memory={policy}, javac {} {mode}{why}. Runtime unchanged.",
                    tool.version
                );
            }
        }
    }
}

fn has_overrides(env: &Environment) -> bool {
    [
        "JDK_JAVAC_OPTIONS",
        "JDK_JAVA_OPTIONS",
        "JAVA_TOOL_OPTIONS",
        "_JAVA_OPTIONS",
    ]
    .iter()
    .any(|key| match env.variables.get(*key) {
        Some(v) => v.as_ref().is_some_and(|v| !v.is_empty()),
        None => env::var_os(key).is_some_and(|v| !v.is_empty()),
    })
}

fn hotspot(env: &Environment) -> bool {
    let Some(Some(home)) = env.variables.get("JAVA_HOME") else {
        return false;
    };
    fs::read_to_string(Path::new(home).join("release"))
        .is_ok_and(|text| text.lines().any(|line| line == r#"JVM_VARIANT="Hotspot""#))
}

pub(in crate::checks) fn serial(env: &Environment) -> bool {
    matches!(env.variables.get(SERIAL), Some(Some(_)))
}

// The compiler's library and its test harness can compile concurrently.
// Budget for their combined footprint before Cargo starts either job.
// This is an estimate for the pair, not a cap on an individual process.
const COMPILER_JOB_BYTES: u64 = 5 * 1024 * 1024 * 1024;

// The optimized test harness alone can exceed 8 GiB during codegen.
// Use capacity for this decision so transient pressure does not invalidate
// a warm build. Available memory only affects parallelism.
const SMALL_MACHINE_BYTES: u64 = 8 * 1024 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(super) struct TestBuild {
    pub optimize: bool,
    pub jobs: Option<u64>,
}

impl TestBuild {
    pub(super) fn report(self) {
        let mode = if self.optimize {
            "opt-level 2 for kio-lang"
        } else {
            "ordinary Cargo test profile"
        };
        eprintln!("Compiler tests: {mode}");
        if let Some(n) = self.jobs {
            eprintln!("Cargo concurrency limit for compiler tests: {n}");
        }
    }
}

impl Policy {
    fn test_build(self, sample: impl FnOnce() -> Option<kio_ci_scheduler::Memory>) -> TestBuild {
        let normal = TestBuild {
            optimize: true,
            jobs: None,
        };
        match self {
            Self::Normal => normal,
            Self::Low => TestBuild {
                optimize: false,
                jobs: Some(1),
            },
            Self::Auto => {
                let Some(memory) = sample() else {
                    return normal;
                };
                let usable = memory.available.saturating_sub(memory.total / 10);
                let jobs = if memory.constrained {
                    1
                } else {
                    (usable / COMPILER_JOB_BYTES).max(1)
                };
                TestBuild {
                    optimize: memory.total > SMALL_MACHINE_BYTES,
                    jobs: Some(jobs),
                }
            }
        }
    }

    pub(super) fn compiler_tests(self) -> TestBuild {
        let mut build = self.test_build(kio_ci_scheduler::Memory::read);
        // A caller's jobserver controls concurrency, independently of the profile.
        let existing = ["CARGO_BUILD_JOBS", "CARGO_MAKEFLAGS", "MAKEFLAGS"]
            .iter()
            .any(|key| env::var_os(key).is_some());
        build.jobs = build.jobs.filter(|jobs| {
            !existing
                && kio_ci_scheduler::available_parallelism::get().is_ok_and(|n| *jobs < n as u64)
        });
        build
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_and_removed_jvm_options_have_different_effects() {
        let mut tool = Environment {
            program: "javac".into(),
            search: Default::default(),
            variables: [
                "JDK_JAVAC_OPTIONS",
                "JDK_JAVA_OPTIONS",
                "JAVA_TOOL_OPTIONS",
                "_JAVA_OPTIONS",
            ]
            .map(|key| (key.to_string(), None))
            .into(),
        };
        assert!(!has_overrides(&tool));
        assert!(!hotspot(&tool));
        tool.variables
            .insert("JAVA_TOOL_OPTIONS".into(), Some("-XX:+UseG1GC".into()));
        assert!(has_overrides(&tool));
    }

    #[test]
    fn compiler_test_build_uses_the_scheduler_memory_budget() {
        // Increasing the CPU count must not create memory for another
        // simultaneous compiler build.
        let host = |total, available, constrained| {
            Some(kio_ci_scheduler::Memory {
                total: total * 1024u64.pow(3),
                available: available * 1024u64.pow(3),
                constrained,
            })
        };
        let ordinary = TestBuild {
            optimize: false,
            jobs: Some(1),
        };
        let normal = TestBuild {
            optimize: true,
            jobs: None,
        };
        let auto = |total, free, pressure| Policy::Auto.test_build(|| host(total, free, pressure));
        assert_eq!(Policy::Low.test_build(|| panic!()), ordinary);
        assert_eq!(Policy::Normal.test_build(|| panic!()), normal);
        assert_eq!(Policy::Auto.test_build(|| None), normal);
        for free in [1u64, 4, 7, 8] {
            assert_eq!(auto(8u64, free, false), ordinary);
        }
        assert_eq!(auto(4, 2, true), ordinary);
        let serial = TestBuild {
            jobs: Some(1),
            ..normal
        };
        assert_eq!(auto(9, 8, false), serial);
        assert_eq!(auto(10, 10, false), serial);
        assert_eq!(
            auto(16, 12, false),
            TestBuild {
                jobs: Some(2),
                ..normal
            }
        );
        assert_eq!(auto(16, 12, true), serial);
    }

    #[test]
    fn manual_policy_overrides_feedback_in_both_directions() {
        assert!(Policy::Low.low(|| panic!()));
        assert!(!Policy::Normal.low(|| panic!()));
        for low in [true, false] {
            assert_eq!(Policy::Auto.low(|| low), low);
        }
    }
}
