//! Operator control for the current group of runs sharing a scheduler.
use kio_ci_scheduler::CompilerStatus;
use std::num::NonZeroUsize;
use std::path::Path;

const HELP: &str = "Usage: kio-ci scheduler status
       kio-ci scheduler set --compiler-jobs=N|auto

Change compiler admission across worktrees until the last participant exits.
Running compilers finish normally. Use auto to resume adaptive scheduling.";

pub(crate) fn positive(flag: &str, value: &str) -> Result<NonZeroUsize, String> {
    if value.bytes().all(|b| b.is_ascii_digit())
        && let Ok(value) = value.parse()
    {
        Ok(value)
    } else {
        Err(format!("{flag} requires a positive integer"))
    }
}

pub(crate) fn label(value: Option<NonZeroUsize>) -> String {
    value.map_or_else(|| "auto".into(), |n| n.to_string())
}

pub fn command(root: &Path, args: &[String]) -> Result<i32, String> {
    let status = match args {
        [flag] if matches!(flag.as_str(), "-h" | "--help") => {
            println!("{}", crate::presentation::help(HELP));
            return Ok(0);
        }
        [action] if action == "status" => {
            CompilerStatus::inspect(crate::exec::schedule_root(root)?)?
        }
        [action, flag] if action == "set" => {
            let jobs = match flag.strip_prefix("--compiler-jobs=").ok_or(HELP)? {
                "auto" => None,
                value => Some(positive("--compiler-jobs", value)?),
            };
            CompilerStatus::set(crate::exec::schedule_root(root)?, jobs)?
        }
        _ => return Err(HELP.into()),
    };
    println!(
        "{} {}. Limit: {}. Active: {}. Waiting: {}.",
        crate::presentation::heading("Shared compiler queue:"),
        if status.live { "live" } else { "idle" },
        label(status.setting.jobs),
        status.active,
        status.waiting
    );
    Ok(0)
}
