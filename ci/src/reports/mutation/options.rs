use super::Shard;
use std::{
    ffi::{OsStr, OsString},
    path::PathBuf,
};

pub(super) const DEFAULT_SECONDS: u64 = 900;
const HELP: &str = r#"Usage:
  kio-ci report run mutation [--timeout=<seconds>]
  kio-ci report run mutation --print-targets|--print-production-sources|--print-firing-sites
  kio-ci report run mutation --scope-self-test
  kio-ci report run mutation --validate-scope-manifest=<cargo-mutants-list>
  kio-ci report run mutation --equiv-manifest=<dir>
  kio-ci report run mutation --equiv-shard=K/N --manifest=<dir> --output=<dir>
  kio-ci report run mutation --equiv-validate --manifest=<dir> --shard-output=<dir> [...]

The default is the bounded, shuffled semantic-core report. The evaluator-only
forms create an authenticated clean-commit manifest, run a deterministic
zero-based modulo shard, or validate a complete set of shard artifacts offline.
Every missed, timed-out, or unviable mutant needs an equivalent, test-gap, or
unresolved row with a rationale in mutants.out/triage.tsv. Validation exits 3
while any test-gap or unresolved classification remains.

--timeout applies only to the broad report, defaults to 900 seconds, and uses
0 to disable that wall-clock cap. Bound deterministic work with smaller shards.
--print-targets prints the globs used to check scope coverage.
--print-production-sources lists the files passed to cargo-mutants.
--print-firing-sites lists the required optimizer rewrites.
--scope-self-test proves every claimed production source and optimizer catalog
arm is covered by the declared targets. --validate-scope-manifest additionally
checks that the candidates come from the production files and reach every
target and arm."#;

#[derive(Debug, PartialEq)]
pub(super) enum Mode {
    Help,
    Targets,
    Sites,
    Sources,
    Check,
    Candidates(PathBuf),
    Explore(u64),
    Manifest(PathBuf),
    Run {
        shard: Shard,
        manifest: PathBuf,
        output: PathBuf,
    },
    Validate {
        manifest: PathBuf,
        outputs: Vec<PathBuf>,
    },
}

fn path(value: &OsStr) -> Result<PathBuf, String> {
    if value.is_empty() {
        return Err("expected a nonempty path".into());
    }
    Ok(value.into())
}

impl Mode {
    pub(super) fn help() {
        println!("{HELP}");
    }
    pub(super) fn parse(args: &[OsString]) -> Result<Self, String> {
        match args {
            [] => return Ok(Self::Explore(DEFAULT_SECONDS)),
            [a] if a == "--help" || a == "-h" => return Ok(Self::Help),
            [a] if a == "--print-targets" => return Ok(Self::Targets),
            [a] if a == "--print-firing-sites" => return Ok(Self::Sites),
            [a] if a == "--print-production-sources" => return Ok(Self::Sources),
            [a] if a == "--scope-self-test" => return Ok(Self::Check),
            _ => {}
        }
        let mut validate = false;
        let mut shard = None;
        let mut manifest = None;
        let mut output = None;
        let mut outputs = Vec::new();
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            if arg == "--equiv-validate" && !validate {
                validate = true;
                continue;
            }
            let s = arg.to_str().ok_or("invalid option")?;
            let (key, inline) = s
                .split_once('=')
                .map_or((s, None), |(k, v)| (k, Some(OsStr::new(v))));
            let alone = || args.len() == if inline.is_some() { 1 } else { 2 };
            if !matches!(
                key,
                "--validate-scope-manifest"
                    | "--timeout"
                    | "--manifest"
                    | "--shard-output"
                    | "--output"
                    | "--equiv-manifest"
                    | "--equiv-shard"
            ) {
                return Err(format!("unknown mutation option: {s}\n{HELP}"));
            }
            let value = inline
                .or_else(|| it.next().map(|v| v.as_os_str()))
                .ok_or_else(|| format!("{key} needs a value"))?;
            match key {
                "--validate-scope-manifest" if alone() => {
                    return Ok(Self::Candidates(path(value)?));
                }
                "--timeout" if alone() => {
                    let digits = value
                        .to_str()
                        .filter(|s| s.bytes().all(|c| c.is_ascii_digit()))
                        .unwrap_or("");
                    return Ok(Self::Explore(
                        digits
                            .parse()
                            .map_err(|_| "timeout must be a non-negative integer")?,
                    ));
                }
                "--equiv-manifest" if alone() && inline.is_some() => {
                    return Ok(Self::Manifest(path(value)?));
                }
                "--equiv-shard" if shard.is_none() && inline.is_some() => {
                    shard = Some(Shard::parse(value.to_str().ok_or("invalid shard")?)?)
                }
                "--manifest" if manifest.is_none() => manifest = Some(path(value)?),
                "--output" if output.is_none() => output = Some(path(value)?),
                "--shard-output" => outputs.push(path(value)?),
                _ => return Err(format!("invalid combination of mutation options\n{HELP}")),
            }
        }
        match (validate, shard, manifest, output) {
            (false, Some(shard), Some(manifest), Some(output)) if outputs.is_empty() => {
                Ok(Self::Run {
                    shard,
                    manifest,
                    output,
                })
            }
            (true, None, Some(manifest), None) if !outputs.is_empty() => {
                Ok(Self::Validate { manifest, outputs })
            }
            _ => Err(HELP.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn budgets_apply_only_to_shuffled_runs() {
        let parse =
            |args: &[&str]| Mode::parse(&args.iter().map(OsString::from).collect::<Vec<_>>());
        assert_eq!(parse(&[]).unwrap(), Mode::Explore(900));
        assert_eq!(parse(&["--timeout", "0"]).unwrap(), Mode::Explore(0));
        for args in [
            vec!["--timeout=-1"],
            vec!["--timeout=2", "--timeout=4"],
            vec!["--equiv-manifest=out", "--timeout", "0"],
            vec!["--equiv-shard=0/2", "--manifest=dir", "--shard-output=a"],
            vec![
                "--equiv-shard=0/2",
                "--manifest=dir",
                "--output=out",
                "--timeout=0",
            ],
            vec![
                "--equiv-validate",
                "--manifest=dir",
                "--shard-output=a",
                "--output=x",
            ],
            vec!["--equiv-validate", "--manifest=dir", "--shard-output="],
            vec!["--print-targets", "--timeout=12"],
        ] {
            assert!(parse(&args).is_err(), "{args:?}");
        }
        assert!(matches!(
            parse(&["--output=out", "--equiv-shard=0/1", "--manifest", "my data"]),
            Ok(Mode::Run { .. })
        ));
    }
}
