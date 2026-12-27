//! For each altered operation, first evaluate a witness of the wrong answer.
//! A failure only counts if Lean then rejects the expected proof.
mod backend;
mod prime;
mod surface;

use crate::{Result, once, read, split};
use std::{collections::BTreeSet, fs, path::Path, process::Command};

struct Module {
    file: &'static str,
    namespace: &'static str,
    cases: &'static [Mutation],
}

struct Mutation {
    name: &'static str,
    old: &'static str,
    new: &'static str,
    witness: &'static str,
    theorem: &'static str,
    until: &'static str,
}

struct Programs {
    witness: String,
    mutant: String,
    first: usize,
    last: usize,
}

impl Mutation {
    fn programs(&self, source: &str, namespace: &str) -> Result<Programs> {
        if self.old == self.new || self.witness.trim().is_empty() {
            return Err("expected a changed operation with a witness".into());
        }
        let mutant = once(source, self.old, self.new)?;
        let (prefix, _) = split(&mutant, self.theorem)?;
        let (through, _) = split(&mutant, self.until)?;
        let first = prefix.matches('\n').count() + 1;
        let last = through.matches('\n').count();
        if last < first {
            return Err("empty proof range".into());
        }
        let witness = format!("{prefix}{}\nend {namespace}\n", self.witness);
        Ok(Programs {
            witness,
            mutant,
            first,
            last,
        })
    }
}

impl Programs {
    fn fails_in_proof(&self, output: &str) -> bool {
        output.lines().any(|line| {
            line.strip_prefix("Mutant.lean:")
                .and_then(|s| s.split_once(':'))
                .is_some_and(|(n, detail)| {
                    detail.contains("error:")
                        && n.parse::<usize>()
                            .is_ok_and(|n| (self.first..=self.last).contains(&n))
                })
        })
    }

    fn run(&self, lean: &Path, cwd: &Path) -> Result {
        fs::create_dir(cwd)?;
        for (file, program, success) in [
            ("Witness.lean", &self.witness, true),
            ("Mutant.lean", &self.mutant, false),
        ] {
            fs::write(cwd.join(file), program)?;
            let out = Command::new(lean)
                .args(["-DwarningAsError=true", file])
                .current_dir(cwd)
                .env(
                    "LEAN_PATH",
                    cwd.parent().unwrap().join(".lake/build/lib/lean"),
                )
                .output()?;
            let log = format!(
                "{}\n{}",
                String::from_utf8(out.stdout)?,
                String::from_utf8(out.stderr)?
            );
            let valid = if success {
                out.status.success()
            } else {
                out.status.code() == Some(1) && self.fails_in_proof(&log)
            };
            if !valid {
                return Err(
                    format!("{file}: unexpected Lean result ({})\n{log}", out.status).into(),
                );
            }
        }
        Ok(())
    }
}

const PATTERN: Module = Module {
    file: "surface-let/PatternLet.lean",
    namespace: "PatternLet",
    cases: &[Mutation {
        name: "partial-pattern",
        old: "(decide (r.leftLeaf = .concrete) && decide (r.rightLeaf = .concrete))",
        new: "(decide (r.leftLeaf = .concrete) || decide (r.rightLeaf = .concrete))",
        witness: "\nexample : admit ⟨.concrete, .hole, false, true⟩ = true := by decide
example : ¬ Admitted ⟨.concrete, .hole, false, true⟩ := by
  intro h
  cases h with
  | check h => cases h
  | synth h => cases h",
        theorem: "theorem admit_iff",
        until: "private def leaves",
    }],
};

pub(super) fn run(w: &super::Workspace<'_>, lean: &Path, checked: &mut super::Coverage) -> Result {
    let mut seen = BTreeSet::new();
    for (file, modules) in [
        ("prime.rs", prime::MODULES),
        ("surface.rs", surface::MODULES),
        ("backend.rs", backend::MODULES),
        ("mod.rs", &[PATTERN][..]),
    ] {
        if modules.is_empty() {
            return Err(format!("empty mutation group {file}").into());
        }
        for module in modules {
            if module.cases.is_empty() {
                return Err(format!("no mutations in {}", module.file).into());
            }
            let source = read(w.suite.join(module.file))?;
            for case in module.cases {
                let name = case.name;
                if name.is_empty()
                    || !name
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
                    || !seen.insert(name)
                {
                    return Err(format!("duplicate or invalid mutation {name:?}").into());
                }
                case.programs(&source, module.namespace)
                    .and_then(|p| p.run(lean, &w.build.join(name)))
                    .map_err(|e| format!("{} {name}: {e}", module.file))?;
                println!(
                    "{name}: wrong result computed, {} rejected the mutation",
                    case.theorem
                );
            }
        }
        checked.record(Path::new("mutations").join(file))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_diagnostics_in_the_selected_proof_count() {
        let case = Mutation {
            name: "swap",
            old: "left",
            new: "right",
            witness: "example : side = right := rfl",
            theorem: "theorem pick",
            until: "theorem next",
        };
        let p = case
            .programs(
                "def side := left\ntheorem pick := by\n  exact ok\ntheorem next := by\n",
                "Side",
            )
            .unwrap();
        assert_eq!(
            p.witness,
            "def side := right\nexample : side = right := rfl\nend Side\n"
        );
        assert!(p.fails_in_proof("Mutant.lean:2:1: error: mismatch"));
        assert!(p.fails_in_proof("Mutant.lean:3:6: error: changed"));
        assert!(!p.fails_in_proof("Mutant.lean:1:6: error: changed"));
        assert!(!p.fails_in_proof("Mutant.lean:4:1: error: later proof"));
        assert!(!p.fails_in_proof("Mutant.lean:3:6: warning: later proof"));
        assert!(!p.fails_in_proof("Other.lean:3:6: error: wrong file"));
    }
}
