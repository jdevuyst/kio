//! Compare complete process results on the two cache paths. The ordinary
//! case verdict still checks the expected result independently.
use super::{artifact::Stage, cases::Run, source};
use kio_ci_scheduler::Work;
use std::{path::Path, process::Output};

pub(super) fn check(work: &Work, run: &Run, dir: &Path, ordinal: usize) -> Result<(), String> {
    let stage = Stage::create(&run.fixtures, dir, &run.scratch.work(), "recheck", ordinal)?;
    let command = || {
        let mut cmd = source::command(&run.compiler, &stage.0);
        cmd.env_remove("KIO_DEBUG_TYPED_CACHE_ROOT");
        cmd
    };
    // Older compilers clear only the package cache and take no selector.
    let mut probe = command();
    probe.args(["cache", "info", "--help"]);
    let mut clear = command();
    clear.args(["cache", "clear"]);
    if work.output(probe)?.status.success() {
        clear.arg("pkg");
    }
    let reset = work.output(clear)?;
    if !reset.status.success() {
        return Err(format!(
            "could not clear copied package cache ({})\n{}",
            reset.status,
            String::from_utf8_lossy(&reset.stderr)
        ));
    }
    let invoke = || {
        let mut cmd = command();
        cmd.arg("check");
        work.compiler_output(cmd)
    };
    let cold = invoke()?;
    let warm = invoke()?;
    compare("kio check", cold, warm)
}

pub(super) fn compare(label: &str, cold: Output, warm: Output) -> Result<(), String> {
    if cold.status != warm.status || cold.status.code().is_none() {
        return Err(format!(
            "{label} exit status: cold {}, warm {}",
            cold.status, warm.status
        ));
    }
    for (stream, before, after) in [
        ("stdout", cold.stdout, warm.stdout),
        ("stderr", cold.stderr, warm.stderr),
    ] {
        if before != after {
            return Err(format!(
                "{label} {stream} changed\ncold: {}\nwarm: {}",
                String::from_utf8_lossy(&before),
                String::from_utf8_lossy(&after)
            ));
        }
    }
    Ok(())
}
