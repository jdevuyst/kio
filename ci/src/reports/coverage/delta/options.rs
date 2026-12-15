use std::{
    ffi::OsString,
    time::{SystemTime, UNIX_EPOCH},
};

pub(super) const HELP: &str = "Usage: kio-ci report run kio-gen-coverage-delta [options]
  --count=N                  Generated cases (500 by default, zero for a control)
  --seed=N                   Repeat a batch (default current Unix time)
  --impls=kio@js,kio@rust    Select JavaScript, Rust or both
  --all-impls                Include both hosts (default)
  --sample-impls             Draw one applicable host per program
  --jobs=N|auto              Limit concurrent work
  --keep-work                Retain the compiler, profiles, selections and reports";

pub(super) struct Options {
    pub count: usize,
    pub seed: u64,
    pub hosts: String,
    pub sample: bool,
    pub jobs: Option<usize>,
    pub keep: bool,
}

impl Options {
    pub fn parse(args: &[OsString]) -> Result<Self, String> {
        let mut args = args
            .iter()
            .map(|a| a.to_str().ok_or("expected UTF-8 report arguments"));
        let mut count = None;
        let mut seed = None;
        let mut hosts = None;
        let mut jobs = None;
        let mut sample = false;
        let mut keep = false;
        while let Some(arg) = args.next() {
            let arg = arg?;
            let (flag, inline) = arg
                .split_once('=')
                .map_or((arg, None), |(k, v)| (k, Some(v)));
            let mut value = || {
                inline
                    .or_else(|| args.next().and_then(Result::ok))
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| format!("{flag} needs a value"))
            };
            match flag {
                "--count" if count.is_none() => {
                    count = Some(
                        value()?
                            .parse()
                            .map_err(|_| "expected a nonnegative --count")?,
                    )
                }
                "--seed" if seed.is_none() => {
                    seed = Some(value()?.parse().map_err(|_| "expected a numeric --seed")?)
                }
                "--jobs" if jobs.is_none() => {
                    jobs = Some(match value()? {
                        "auto" => None,
                        n => Some(
                            n.parse::<usize>()
                                .ok()
                                .filter(|&n| n != 0)
                                .ok_or("expected --jobs=auto or a positive count")?,
                        ),
                    })
                }
                "--impls" if hosts.is_none() => {
                    let mut selected = Vec::new();
                    for name in value()?.split(',') {
                        let host = match name {
                            "kio@js" => "js",
                            "kio@rust" => "rust",
                            _ => {
                                return Err(format!(
                                    "unknown report implementation {name:?}\n{HELP}"
                                ));
                            }
                        };
                        if selected.contains(&host) {
                            return Err(format!("duplicate implementation {name}"));
                        }
                        selected.push(host);
                    }
                    hosts = Some(selected.join(","));
                }
                "--all-impls" if inline.is_none() && hosts.is_none() => {
                    hosts = Some("js,rust".to_owned())
                }
                "--sample-impls" if inline.is_none() && !sample => sample = true,
                "--keep-work" if inline.is_none() && !keep => keep = true,
                _ => return Err(format!("unexpected or repeated option {arg:?}\n{HELP}")),
            }
        }
        Ok(Self {
            count: count.unwrap_or(500),
            seed: match seed {
                Some(seed) => seed,
                None => SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_err(|e| e.to_string())?
                    .as_secs(),
            },
            hosts: hosts.unwrap_or_else(|| "js,rust".into()),
            sample,
            jobs: jobs.flatten(),
            keep,
        })
    }

    pub fn describe(&self) -> String {
        let mut hosts = self
            .hosts
            .split(',')
            .map(|s| format!("kio@{s}"))
            .collect::<Vec<_>>()
            .join(",");
        if self.sample {
            hosts.push_str(" (sampled)");
        }
        hosts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn choose_hosts_separately_from_sampling() {
        let parse =
            |s: &str| Options::parse(&s.split_whitespace().map(OsString::from).collect::<Vec<_>>());
        let default = parse("").unwrap();
        assert_eq!(default.count, 500);
        assert_eq!(default.describe(), "kio@js,kio@rust");
        let o = parse("--count=0 --seed 42 --jobs=auto --sample-impls --impls kio@js --keep-work")
            .unwrap();
        assert_eq!((o.count, o.seed, o.jobs, o.keep), (0, 42, None, true));
        assert_eq!(o.describe(), "kio@js (sampled)");
        for bad in [
            "--count=-1",
            "--jobs=0",
            "--impls=kio@ts",
            "--all-impls --impls=kio@js",
            "--impls=kio@js,kio@js",
            "--seed",
            "--keep-work=false",
            "--count=3 --count=3",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
