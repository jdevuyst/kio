//! Pick a runner policy once while preparing the selected tools. No
//! compiler probes or environment mutation in case workers.
use crate::toolchain::{Environment, Installation, Origin};
use std::{env, fs, path::Path};

const SERIAL: &str = "KIO_TEST_RUNNER_JAVAC_SERIAL_GC";

#[derive(Clone, Copy, Default, Debug)]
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
    fn manual_policy_overrides_feedback_in_both_directions() {
        assert!(Policy::Low.low(|| panic!()));
        assert!(!Policy::Normal.low(|| panic!()));
        for low in [true, false] {
            assert_eq!(Policy::Auto.low(|| low), low);
        }
    }
}
