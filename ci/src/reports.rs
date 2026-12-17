//! Optional analyses, selected independently of the test registry.
pub(crate) mod coverage;
pub(crate) mod fuzz;
pub(crate) mod mutation;

use std::{ffi::OsString, path::Path};

const HELP: &str = "Usage: kio-ci report list
       kio-ci report run <name> [report options...]
       kio-ci report run all

Use 'kio-ci report run <name> --help' for options and budgets.
'all' runs each report in sequence with its default budget.";

#[derive(Clone, Copy, PartialEq)]
enum Driver {
    Fuzz,
    Reachability,
    Mutation,
    Generated,
}

struct Report {
    driver: Driver,
    name: &'static str,
    description: &'static str,
}

const REPORTS: &[Report] = &[
    Report {
        driver: Driver::Reachability,
        name: "equiv-eval-reachability",
        description: "Locate normalizer functions and source ranges missed by tests",
    },
    Report {
        driver: Driver::Fuzz,
        name: "fuzz",
        description: "Exercise the lexer and parser with libFuzzer",
    },
    Report {
        driver: Driver::Generated,
        name: "kio-gen-coverage-delta",
        description: "Measure the coverage added by generated cases",
    },
    Report {
        driver: Driver::Mutation,
        name: "mutation",
        description: "Check which changes to the semantic core escape the tests",
    },
];

impl Report {
    fn run(&self, root: &Path, args: &[OsString]) -> Result<i32, String> {
        match self.driver {
            Driver::Fuzz => fuzz::run(root, args),
            Driver::Reachability => coverage::reachability(root, args),
            Driver::Mutation => mutation::run(root, args),
            Driver::Generated => coverage::generated(root, args),
        }
    }
}

pub fn report(from: &Path, args: &[OsString]) -> Result<i32, String> {
    match args {
        [verb] if verb == "-h" || verb == "--help" => {
            println!("{}", crate::presentation::help(HELP))
        }
        [verb] if verb == "list" => {
            for item in REPORTS {
                println!("{}\t{}", item.name, item.description);
            }
        }
        [verb, name, options @ ..] if verb == "run" => {
            if name != "all" {
                let item = REPORTS
                    .iter()
                    .find(|r| name == r.name)
                    .ok_or_else(|| format!("unknown report {name:?}\n{HELP}"))?;
                return item.run(&crate::git::worktree(from)?, options);
            }
            if !options.is_empty() {
                return Err(format!("choose a single report to pass options\n{HELP}"));
            }
            let root = crate::git::worktree(from)?;
            let mut failed = Vec::new();
            for item in REPORTS {
                println!(
                    "\n========== {} ==========",
                    crate::presentation::heading(item.name)
                );
                match item.run(&root, &[]) {
                    Ok(0) => continue,
                    Ok(status) => eprintln!("{} exited with status {status}", item.name),
                    Err(e) => eprintln!("{e}"),
                }
                failed.push(item.name);
            }
            if !failed.is_empty() {
                eprintln!("Failed reports: {}", failed.join(", "));
                return Ok(1);
            }
        }
        _ => return Err(HELP.into()),
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_report_is_registered_once() {
        assert!(REPORTS.windows(2).all(|w| w[0].name < w[1].name));
        for item in std::fs::read_dir("reports").unwrap() {
            let path = item.unwrap().path();
            assert!(
                !path.extension().is_some_and(|ext| ext == "sh"),
                "unregistered shell report {}",
                path.display()
            );
        }
    }
}
