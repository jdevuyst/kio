//! A marked case must publish under its own empty cache and return
//! identical results after rebuilding. Keep the ordinary verdict as well.
use super::{Build, Invocation};
use crate::checks::{artifact::Stage, cases::Run, source};
use kio_ci_scheduler::Work;
use std::{fs, path::Path};

impl Build {
    pub(in crate::checks) fn verify_cache(
        &self,
        work: &Work,
        run: &Run,
        source: &Path,
        runner: &Path,
        program: &Invocation,
    ) -> Result<(), String> {
        let Some(kind) = program.cache_kind else {
            return Ok(());
        };
        self.each_version(|tool| {
            let scratch = Stage::empty(
                run.scratch
                    .work()
                    .join(format!("replay-{}-{}", self.target, self.ordinal)),
            )?;
            let stage =
                Stage::create(&run.fixtures, source, &scratch.0, self.target, self.ordinal)?;
            let root = scratch.0.join("cache");
            fs::create_dir(&root).map_err(|e| format!("{}: {e}", root.display()))?;
            let invoke = |step: &str| {
                let mut cmd = source::command(&run.compiler, &stage.0);
                cmd.args(["build", self.target])
                    .env("KIO_DEBUG_TYPED_CACHE_ROOT", scratch.0.join("typed"));
                let result = work.compiler_output(cmd)?;
                if !result.status.success() {
                    return Err(format!(
                        "cache check {step} failed ({})\n{}{}",
                        result.status,
                        String::from_utf8_lossy(&result.stdout),
                        String::from_utf8_lossy(&result.stderr)
                    ));
                }
                let (mut cmd, input) = program.command(runner, &stage.0)?;
                tool.environment.apply(&mut cmd);
                cmd.env("KIO_TEST_RUNNER_BUILD_CACHE_DIR", &root)
                    .env_remove("KIO_TEST_RUNNER_CACHE_DISABLE");
                isolate(&mut cmd, kind);
                work.output_from(cmd, input)
            };
            let cold = invoke("build")?;
            require_artifact(&root, kind)?;
            let warm = invoke("rebuild")?;
            crate::checks::warm::compare("runner cache", cold, warm)
        })
    }
}

pub(in crate::checks) fn isolate(cmd: &mut std::process::Command, kind: &str) {
    if kind == "java" {
        for key in [
            "CLASSPATH",
            "JDK_JAVAC_OPTIONS",
            "JDK_JAR_OPTIONS",
            "JDK_JAVA_OPTIONS",
            "JAVA_TOOL_OPTIONS",
            "_JAVA_OPTIONS",
            "IBM_JAVA_OPTIONS",
            "OPENJ9_JAVA_OPTIONS",
        ] {
            cmd.env_remove(key);
        }
    }
}

pub(in crate::checks) fn require_artifact(root: &Path, kind: &str) -> Result<(), String> {
    if !crate::cache::published(root, kind)
        .map_err(|e| format!("cannot inspect {kind} cache: {e}"))?
    {
        return Err(format!("cold run published no artifact in {kind} cache"));
    }
    Ok(())
}
