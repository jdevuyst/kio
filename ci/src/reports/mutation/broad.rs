//! cargo-mutants edits sources in place so the package can use sibling fixtures.
//! A forced stop can bypass its restoration. Keep recoverable originals until
//! we have checked the bytes and never overwrite a concurrent editor's work.
use super::{Scope, campaign::Campaign, scope};
use crate::scratch;
use std::{fs, io, path::Path, time::Duration};

fn snapshot(root: &Path, backup: &Path, files: &[String]) -> io::Result<()> {
    for file in files {
        let copy = backup.join(file);
        fs::create_dir_all(copy.parent().unwrap())?;
        fs::copy(root.join(file), copy)?;
    }
    Ok(())
}

fn verify(root: &Path, backup: &Path, files: &[String]) -> Result<(), String> {
    for file in files {
        let same = fs::read(root.join(file))
            .and_then(|now| fs::read(backup.join(file)).map(|before| now == before));
        if !matches!(same, Ok(true)) {
            return Err(format!(
                "mutation: cannot confirm restoration of {file}. Compare the originals in {} before continuing",
                backup.display()
            ));
        }
    }
    fs::remove_dir_all(backup).map_err(|e| format!("cleaning {}: {e}", backup.display()))
}

#[derive(Debug, PartialEq, Eq)]
struct Counts {
    caught: u64,
    missed: u64,
    timeout: u64,
    unviable: u64,
}

impl Counts {
    fn parse(bytes: &[u8]) -> Result<Self, String> {
        let report: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        let count = |key: &str| {
            report[key]
                .as_u64()
                .ok_or_else(|| format!("invalid mutation count for {key}"))
        };
        let counts = Self {
            caught: count("caught")?,
            missed: count("missed")?,
            timeout: count("timeout")?,
            unviable: count("unviable")?,
        };
        if [
            counts.caught,
            counts.missed,
            counts.timeout,
            counts.unviable,
        ]
        .into_iter()
        .try_fold(0_u64, u64::checked_add)
            != Some(count("total_mutants")?)
        {
            return Err("inconsistent mutation counts".into());
        }
        Ok(counts)
    }

    fn describe(&self) -> String {
        let verdicts = self.caught + self.missed;
        let noun = if verdicts == 1 { "verdict" } else { "verdicts" };
        let mut summary = format!(
            "{verdicts} test {noun} ({} caught, {} missed), {} unviable, {} timed out",
            self.caught, self.missed, self.unviable, self.timeout
        );
        if verdicts == 0 {
            summary.push_str(". No evidence of test effectiveness");
        }
        summary
    }
}

fn results(path: &Path, code: i32) -> Result<String, String> {
    let counts = Counts::parse(&fs::read(path).map_err(|e| e.to_string())?)?;
    let expected = if counts.timeout > 0 {
        3
    } else if counts.missed > 0 {
        2
    } else {
        0
    };
    if code != 124 && code != expected {
        return Err("mutation status disagrees with outcomes".into());
    }
    Ok(counts.describe())
}

pub(super) fn run(root: &Path, seconds: u64) -> Result<i32, String> {
    let _edits = super::campaign::edit_lock(root)?;
    let scope = Scope::check(root)?;
    let campaign = Campaign::open(root)?;
    let mut command = campaign.command();
    let output = scratch::new_report(root, "mutation")?;
    eprintln!("mutation evidence: {}", output.display());
    command.args(["--in-place", "--output"]).arg(&output);
    scope.configure(&mut command);
    command.arg("--shuffle");
    campaign.prepare(&mut command)?;

    let project = root.join("kio-rs");
    let backup = output.join("mutation-sources");
    let files: Vec<_> = scope::sources(root)?.into_iter().collect();
    snapshot(&project, &backup, &files).map_err(|e| format!("saving {}: {e}", backup.display()))?;
    let path = output.join("mutants.out/outcomes.json");
    let status = if seconds == 0 {
        command.status().map(|status| status.code().unwrap_or(1))
    } else {
        kio_ci_scheduler::run_with_timeout(command, Duration::from_secs(seconds))
    };
    verify(&project, &backup, &files)?;
    let code = status.map_err(|e| format!("running cargo-mutants: {e}"))?;
    if !matches!(code, 0 | 2 | 3 | 124) {
        eprintln!("mutation: cargo-mutants failed with exit {code}");
        return Ok(code);
    }
    let summary = results(&path, code);
    if code == 124 {
        println!(
            "mutation: stopped after {seconds}s with partial coverage. {}",
            summary.unwrap_or_else(|e| format!("No usable totals ({e})"))
        );
    } else {
        println!("mutation: {}", summary?);
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_compiling_changes_with_test_results_count() {
        let data = br#"{"caught":1,"missed":0,"timeout":0,"unviable":3,"total_mutants":4}"#;
        let counts = Counts::parse(data).unwrap();
        assert!(
            counts
                .describe()
                .starts_with("1 test verdict (1 caught, 0 missed)")
        );
        assert!(
            Counts {
                caught: 0,
                timeout: 1,
                ..counts
            }
            .describe()
            .contains("No evidence")
        );
        assert!(
            Counts::parse(br#"{"caught":1,"missed":0,"timeout":0,"unviable":3,"total_mutants":5}"#)
                .is_err()
        );
    }

    #[test]
    fn distinguish_old_partial_and_inconsistent_results() {
        let dir =
            crate::scratch::new_directory(&std::env::temp_dir(), "mutation-results-").unwrap();
        let previous = scratch::new_report(&dir, "mutation").unwrap();
        fs::write(previous.join("outcomes.json"), "old").unwrap();
        let path = scratch::new_report(&dir, "mutation")
            .unwrap()
            .join("outcomes.json");
        assert!(results(&path, 124).is_err());
        fs::write(
            &path,
            br#"{"caught":1,"missed":2,"timeout":0,"unviable":3,"total_mutants":6}"#,
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(previous.join("outcomes.json")).unwrap(),
            "old"
        );
        assert!(results(&path, 124).unwrap().starts_with("3 test verdicts"));
        assert!(results(&path, 0).is_err());
        assert!(results(&path, 2).is_ok());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn restoration_preserves_a_concurrent_edit_and_the_original() {
        let dir = crate::scratch::new_directory(&std::env::temp_dir(), "mutation-source-").unwrap();
        let backup = dir.join("saved");
        let files = vec!["input.rs".into()];
        let path = dir.join("input.rs");
        fs::write(&path, "original").unwrap();
        snapshot(&dir, &backup, &files).unwrap();
        fs::write(&path, "editor").unwrap();
        assert!(verify(&dir, &backup, &files).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"editor");
        assert_eq!(fs::read(backup.join("input.rs")).unwrap(), b"original");
        fs::write(&path, "original").unwrap();
        verify(&dir, &backup, &files).unwrap();
        assert!(!backup.exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
