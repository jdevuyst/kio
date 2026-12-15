//! Scope queries and offline evidence checks never start a mutation campaign.
mod broad;
mod campaign;
mod evidence;
mod fixture;
mod options;
mod scope;
pub(crate) use fixture::self_test;
use options::Mode;
pub(crate) use scope::Scope;
use std::{collections::BTreeSet, ffi::OsString, fs, path::Path};

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn rows(input: &str) -> Result<Vec<&str>, String> {
    let mut seen = BTreeSet::new();
    let mut list = Vec::new();
    for line in input.split_terminator('\n') {
        if line.trim().is_empty() || line.contains(['\r', '\t']) || !seen.insert(line) {
            return Err(format!("invalid or duplicate mutation row: {line:?}"));
        }
        list.push(line);
    }
    if list.is_empty() {
        return Err("empty mutation manifest".into());
    }
    Ok(list)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Shard {
    index: usize,
    count: usize,
}
impl Shard {
    fn parse(spec: &str) -> Result<Self, String> {
        let invalid = || format!("expected zero-based shard K/N, got {spec:?}");
        let (index, count) = spec.split_once('/').ok_or_else(invalid)?;
        let number = |part: &str| {
            part.parse::<usize>()
                .ok()
                .filter(|v| v.to_string() == part)
                .ok_or_else(invalid)
        };
        let shard = Self {
            index: number(index)?,
            count: number(count)?,
        };
        if shard.index >= shard.count {
            return Err(invalid());
        }
        Ok(shard)
    }
}

pub(super) fn run(root: &Path, args: &[OsString]) -> Result<i32, String> {
    match Mode::parse(args)? {
        Mode::Help => Mode::help(),
        Mode::Sites => scope::firing_sites(),
        Mode::Targets => println!("{}", Scope::load(root)?.targets.join("\n")),
        Mode::Sources => {
            for file in scope::production(root)? {
                println!("{file}")
            }
        }
        Mode::Check => {
            Scope::check(root)?;
        }
        Mode::Candidates(path) => Scope::check(root)?.validate(&read(&path)?)?,
        Mode::Validate { manifest, outputs } => {
            let code = evidence::validate(root, &manifest, &outputs)?;
            if code == 3 {
                eprintln!("mutation: complete shard evidence has unresolved or test-gap triage");
            } else {
                println!(
                    "mutation: complete shard evidence validated. All non-caught mutants are equivalent."
                );
            }
            return Ok(code);
        }
        Mode::Manifest(path) => return campaign::Campaign::open(root)?.create_manifest(&path),
        Mode::Run {
            shard,
            manifest,
            output,
        } => return campaign::Campaign::open(root)?.run_shard(&manifest, shard, &output),
        Mode::Explore(seconds) => return broad::run(root, seconds),
    }
    Ok(0)
}
