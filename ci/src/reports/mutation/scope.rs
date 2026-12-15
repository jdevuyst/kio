//! Mutate typechecking, macro registration, substitution, semantic
//! normalization, backend-neutral optimization and the Prime boundaries.
//! Dedicated checks own the front end, desugaring, resolution and backends.
//! Check the actual source trees and the optimizer catalog independently
//! of cargo-mutants so a renamed module or an empty glob fails visibly.
use super::{read, rows};
use std::{collections::BTreeSet, fs, path::Path, process::Command};

const OPTIMIZER: &str = "src/pass/optimize.rs";
const TARGETS: &[&str] = &[
    "src/pass/typecheck_core/**",
    "src/pass/typecheck_full.rs",
    "src/pass/typecheck_full/**",
    "src/pass/macro_registry.rs",
    "src/pass/substitute/**",
    "src/normalization.rs",
    "src/pass/optimize.rs",
    "src/prime/**",
];
const FILES: &[&str] = &[
    "src/pass/typecheck_full.rs",
    "src/pass/macro_registry.rs",
    "src/normalization.rs",
    "src/pass/optimize.rs",
];
const DIRS: &[&str] = &[
    "src/pass/typecheck_core",
    "src/pass/typecheck_full",
    "src/pass/substitute",
    "src/normalization",
    "src/prime",
];

// Test modules, optional metrics and residual-value rendering do not
// choose reductions. Each exclusion must point to an existing file.
const EXCLUDED: &[&str] = &[
    "src/pass/typecheck_full/annotation_plan_public_tests.rs",
    "src/normalization/execution/type_depth_tests.rs",
    "src/normalization/metrics.rs",
    "src/normalization/render.rs",
    "src/normalization/replay/tests.rs",
    "src/normalization/tests/differential_oracle.rs",
    "src/normalization/tests/nf_eq_properties.rs",
    "src/normalization/tests/reflection_memo.rs",
    "src/normalization/tests/render.rs",
    "src/normalization/tests/template_canonicalization.rs",
];
const SITES: &[&str] = &[
    "project_after_tuple",
    "compose_recovered_tail_access",
    "let_tuple_reconstruction",
    "propagate_bound_tuple_slots",
    "let_bound_tuple_projection",
    "recover_bound_conditional",
    "inject_then_match",
    "absurd_propagate",
    "match_fusion",
    "let_fuse",
    "beta_reduce_unary_iife",
    "beta_reduce_nullary_iife",
    "dead_code_elimination",
    "newtype_identity_elision",
    "constant_fold",
];

pub(super) fn firing_sites() {
    for site in SITES {
        println!("{OPTIMIZER}\t{site}");
    }
}

fn collect(root: &Path, dir: &str, files: &mut BTreeSet<String>) -> Result<(), String> {
    let entries = fs::read_dir(root.join(dir)).map_err(|e| format!("{dir}: {e}"))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| format!("invalid name in {dir}"))?;
        let path = format!("{dir}/{name}");
        if kind.is_dir() {
            collect(root, &path, files)?;
        } else if kind.is_file() && path.ends_with(".rs") {
            files.insert(path);
        }
    }
    Ok(())
}

pub(super) fn sources(repo: &Path) -> Result<BTreeSet<String>, String> {
    let root = repo.join("kio-rs");
    let mut files = BTreeSet::new();
    for file in FILES {
        if !root.join(file).is_file() {
            return Err(format!("missing mutation source: {file}"));
        }
        files.insert((*file).to_string());
    }
    for dir in DIRS {
        collect(&root, dir, &mut files)?;
    }
    Ok(files)
}

pub(super) fn production(repo: &Path) -> Result<BTreeSet<String>, String> {
    let mut files = sources(repo)?;
    for file in EXCLUDED {
        if !files.remove(*file) {
            return Err(format!("missing or redundant mutation exclusion: {file}"));
        }
    }
    Ok(files)
}

fn check_sites(optimizer: &str) -> Result<(), String> {
    let catalog: BTreeSet<_> = optimizer
        .lines()
        .skip_while(|line| !line.starts_with("fn optimize_expr_in_mode("))
        .take_while(|line| !line.starts_with('}'))
        .filter(|line| line.contains("&mut changed"))
        .filter_map(|line| {
            line.trim_start()
                .strip_prefix("e = ")?
                .split_once('(')
                .map(|pair| pair.0)
        })
        .collect();
    let declared: BTreeSet<_> = SITES.iter().copied().collect();
    if declared != catalog || declared.len() != SITES.len() {
        return Err(format!(
            "optimizer firing inventory disagrees with optimize_expr_in_mode: {:?}",
            declared.symmetric_difference(&catalog).collect::<Vec<_>>()
        ));
    }
    for site in SITES {
        let signature = format!("fn {site}(");
        if !optimizer.contains(&signature) {
            return Err(format!("missing optimizer function {site}"));
        }
    }
    Ok(())
}

pub(crate) struct Scope {
    pub(super) targets: Vec<String>,
}

fn covers(glob: &str, file: &str) -> bool {
    match glob.strip_suffix("**") {
        Some(prefix) => file.starts_with(prefix),
        None => file == glob,
    }
}

impl Scope {
    pub(super) fn load(root: &Path) -> Result<Self, String> {
        let inventory = read(&root.join("ci/reports/normalizer-semantic-sources.txt"))?;
        let mut targets: Vec<_> = TARGETS.iter().map(|s| s.to_string()).collect();
        targets.extend(rows(&inventory)?.into_iter().map(str::to_owned));
        Ok(Self { targets })
    }

    pub(crate) fn check(root: &Path) -> Result<Self, String> {
        let scope = Self::load(root)?;
        let files = production(root)?;
        if !files
            .iter()
            .filter(|f| f.starts_with("src/normalization/"))
            .eq(scope.targets.iter().skip(TARGETS.len()))
        {
            return Err(
                "normalizer source inventory disagrees with semantic mutation scope".into(),
            );
        }
        for file in &files {
            if !scope.targets.iter().any(|t| covers(t, file)) {
                return Err(format!("untargeted production source: {file}"));
            }
        }
        check_sites(&read(&root.join("kio-rs").join(OPTIMIZER))?)?;
        println!(
            "mutation: declared scope covers {} production sources and {} optimizer firing sites",
            files.len(),
            SITES.len()
        );
        Ok(scope)
    }

    pub(crate) fn configure(&self, command: &mut Command) {
        for target in &self.targets {
            command.arg("--file").arg(target);
        }
    }

    pub(crate) fn validate(&self, list: &str) -> Result<(), String> {
        let rows = rows(list)?;
        let candidates: Vec<_> = rows.iter().filter_map(|row| row.split_once(':')).collect();
        for target in &self.targets {
            let count = candidates
                .iter()
                .filter(|(file, _)| covers(target, file))
                .count();
            if count == 0 {
                return Err(format!("mutation target matches no candidates: {target}"));
            }
            println!("mutation:   {target:<36} {count} candidates");
        }
        for site in SITES {
            let mutation = format!("replace {site} ->");
            if !candidates
                .iter()
                .any(|&(path, action)| path == OPTIMIZER && action.contains(&mutation))
            {
                return Err(format!(
                    "cargo-mutants omitted required firing site: {OPTIMIZER}::{site}"
                ));
            }
        }
        println!(
            "mutation: candidate manifest covers every declared target and optimizer firing site"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_scope_requires_complete_target_and_optimizer_evidence() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let scope = Scope::check(repo).unwrap();
        let mut list = String::new();
        for target in &scope.targets {
            list.push_str(&format!(
                "{}:1: synthetic\n",
                target.replace("**", "one.rs")
            ));
        }
        for site in SITES {
            list.push_str(&format!("{OPTIMIZER}:2: replace {site} -> ()\n"));
        }
        scope.validate(&list).unwrap();
        let no_arm = list.replace("replace constant_fold ->", "replace another ->");
        assert!(
            scope
                .validate(&no_arm)
                .unwrap_err()
                .contains("constant_fold")
        );
        let no_module = list.replace("src/prime/one.rs", "src/primed/one.rs");
        assert!(
            scope
                .validate(&no_module)
                .unwrap_err()
                .contains("src/prime/**")
        );
        assert!(scope.validate(&list.repeat(2)).is_err());
    }
}
