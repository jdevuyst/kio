//! Run the pinned Lean proofs and compare their observations with production.
use crate::{Result, read};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use frontends::Compilers;
use inventory::Coverage;

// Record an executable comparison only after its assertions complete.
// Discovery on disk is independent of this registration.
macro_rules! comparisons {
    ($checked:expr, $folder:literal, $args:tt, $($driver:ident),+ $(,)?) => {{
        $(
            $driver::check $args ?;
            $checked.record(concat!($folder,"/",stringify!($driver),".rs"))?;
        )+
        Ok(())
    }};
}
mod frontends;
mod hosts;
mod inventory;
mod mutations;
mod native;
mod pattern;

fn copy_tree(src: &Path, dst: &Path) -> Result {
    std::fs::create_dir(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let to = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &to)?;
        } else if entry.file_type()?.is_file() {
            std::fs::copy(entry.path(), to)?;
        } else {
            return Err(format!("unexpected input {}", entry.path().display()).into());
        }
    }
    Ok(())
}

struct Workspace<'a> {
    root: &'a Path,
    suite: &'a Path,
    build: &'a Path,
    // A driver can compare multiple subjects. Check its inputs independently
    // of the registration, so skipping one subject also fails the suite.
    inputs: std::cell::RefCell<std::collections::BTreeSet<PathBuf>>,
}

impl Workspace<'_> {
    fn objects(&self) -> PathBuf {
        self.build.join(".lake/build/lib/lean")
    }

    fn prepare(&self) -> Result {
        for dir in ["KioPrime", "KioSurface"] {
            copy_tree(&self.suite.join(dir), &self.build.join(dir))?;
        }
        for file in [
            "Correspondence.lean",
            "lakefile.toml",
            "lake-manifest.json",
            "lean-toolchain",
        ] {
            fs::copy(self.suite.join(file), self.build.join(file))?;
        }
        Ok(())
    }
}

fn executable(path: &Path) -> bool {
    #[cfg(unix)]
    if rustix::fs::access(path, rustix::fs::Access::EXEC_OK).is_err() {
        return false;
    }
    path.is_file()
}

fn resolve(key: &str, name: &str) -> Result<PathBuf> {
    let program = PathBuf::from(
        env::var_os(key)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| name.into()),
    );
    let cwd = env::current_dir()?;
    if program.components().count() > 1 && executable(&program) {
        return Ok(cwd.join(program));
    }
    if program.components().count() == 1 {
        for dir in env::split_paths(&env::var_os("PATH").unwrap_or_default()) {
            let candidate = cwd.join(dir).join(&program);
            if executable(&candidate) {
                return Ok(candidate);
            }
        }
    }
    Err(format!("missing executable: {}", program.display()).into())
}

struct Tools {
    lean: PathBuf,
    lake: PathBuf,
}

impl Tools {
    fn identify(suite: &Path) -> Result<Self> {
        let lean = resolve("KIO_LEAN", "lean")?;
        let pin = read(suite.join("lean-toolchain"))?;
        let version = pin
            .trim()
            .strip_prefix("leanprover/lean4:v")
            .ok_or("invalid Lean pin")?;
        let out = Command::new(&lean)
            .arg("--version")
            .current_dir(suite)
            .output()?;
        if !out.status.success()
            || !String::from_utf8(out.stdout)?.starts_with(&format!("Lean (version {version},"))
        {
            return Err(
                format!("expected Lean {version} (see verification/lean/lean-toolchain)").into(),
            );
        }
        let prefix = Command::new(&lean)
            .arg("--print-prefix")
            .current_dir(suite)
            .output()?;
        if !prefix.status.success() {
            return Err("could not determine Lean prefix".into());
        }
        let lake = Path::new(String::from_utf8(prefix.stdout)?.trim()).join("bin/lake");
        Ok(Self { lean, lake })
    }

    fn driver(
        &self,
        w: &Workspace<'_>,
        coverage: &mut Coverage,
        source: &str,
        report: &str,
        args: &[PathBuf],
    ) -> Result {
        let src = Path::new(source);
        let obj = w.build.join("drivers").join(src.with_extension("olean"));
        fs::create_dir_all(obj.parent().unwrap())?;
        if source.starts_with("surface-let/") {
            fs::create_dir(w.build.join("surface-let"))?;
        } else {
            let module = source
                .strip_suffix(".lean")
                .ok_or("expected a Lean driver")?
                .replace('/', ".");
            let cache = env::var_os("LAKE_CACHE_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| w.root.join("target/verification/lean-cache"));
            let status = Command::new(&self.lake)
                .current_dir(w.suite)
                .arg("-d")
                .arg(w.build)
                .env("LEAN_PATH", w.objects())
                .env("LAKE_CACHE_DIR", cache)
                .args(["--no-cache", "--rehash", "build"])
                .arg(format!("+{module}:deps"))
                .status()?;
            if !status.success() {
                return Err(format!("failed to restore imports for {module}: {status}").into());
            }
        }
        let out = Command::new(&self.lean)
            .current_dir(w.suite)
            .env("LEAN_PATH", w.objects())
            .args(["-DwarningAsError=true", "-o"])
            .arg(&obj)
            .args(["--run", source])
            .args(args)
            .output()?;
        let text = String::from_utf8(out.stdout)?.replace("\r\n", "\n");
        eprint!("{}", String::from_utf8_lossy(&out.stderr));
        if !out.status.success() {
            return Err(format!("{source}: {}\n{text}", out.status).into());
        }
        let expected = read(w.suite.join(report))?;
        if text != expected {
            return Err(format!(
                "{source}: unexpected proof assumptions\nexpected:\n{expected}\nobserved:\n{text}"
            )
            .into());
        }
        if source == "Correspondence.lean" {
            print!("{text}");
        }
        coverage.record(src)?;
        coverage.record(report)
    }
}

const DRIVERS: &[(&str, &str, &[&str])] = &[
    ("Correspondence.lean", "axioms.expected", &["cases"]),
    (
        "KioPrime/SumExamples.lean",
        "KioPrime/sum-axioms.expected",
        &["cases"],
    ),
    (
        "KioPrime/HeadReductionExamples.lean",
        "KioPrime/head-reduction-axioms.expected",
        &["cases"],
    ),
    (
        "KioPrime/ExecutionExamples.lean",
        "KioPrime/execution-axioms.expected",
        &[],
    ),
    (
        "KioPrime/BoundaryExamples.lean",
        "KioPrime/boundary-axioms.expected",
        &["constructors.tsv", "cases"],
    ),
    (
        "KioPrime/NormalizationExamples.lean",
        "KioPrime/normalization-axioms.expected",
        &["cases"],
    ),
    (
        "KioPrime/ModulesExamples.lean",
        "KioPrime/modules-axioms.expected",
        &["cases"],
    ),
    (
        "KioPrime/HeaderExamples.lean",
        "KioPrime/header-axioms.expected",
        &["header.tsv", "cases"],
    ),
    (
        "KioPrime/PositivityExamples.lean",
        "KioPrime/positivity-axioms.expected",
        &["variance.tsv", "cases"],
    ),
    (
        "KioSurface/PairExamples.lean",
        "KioSurface/pair-axioms.expected",
        &["macro-pairs.tsv"],
    ),
    (
        "KioSurface/MacroExamples.lean",
        "KioSurface/axioms.expected",
        &["macro-examples.tsv"],
    ),
    (
        "KioSurface/OrdinaryExamples.lean",
        "KioSurface/ordinary-axioms.expected",
        &["ordinary.tsv", "returned-stage.tsv", "nested-stage.tsv"],
    ),
    (
        "KioSurface/VisibilityExamples.lean",
        "KioSurface/visibility-axioms.expected",
        &["visible.tsv"],
    ),
    (
        "KioSurface/GoalUnionExamples.lean",
        "KioSurface/goal-union-axioms.expected",
        &["goal-union.tsv"],
    ),
    (
        "KioSurface/ZonkExamples.lean",
        "KioSurface/zonk-axioms.expected",
        &["zonk.tsv"],
    ),
    (
        "KioSurface/GoalOccursExamples.lean",
        "KioSurface/goal-occurs-axioms.expected",
        &["goal-occurs.tsv"],
    ),
    (
        "KioSurface/SpliceExamples.lean",
        "KioSurface/splice-axioms.expected",
        &["splice.tsv", "splice"],
    ),
    (
        "KioSurface/SelectingExamples.lean",
        "KioSurface/selecting-axioms.expected",
        &["selecting.tsv"],
    ),
    (
        "KioSurface/EditorExamples.lean",
        "KioSurface/editor-axioms.expected",
        &["editor.tsv"],
    ),
    (
        "KioSurface/EquivExamples.lean",
        "KioSurface/equiv-axioms.expected",
        &["equiv.tsv", "faults.tsv"],
    ),
    (
        "KioSurface/ResidualExamples.lean",
        "KioSurface/residual-axioms.expected",
        &["residual.tsv"],
    ),
    (
        "KioSurface/ReplExamples.lean",
        "KioSurface/repl-axioms.expected",
        &[],
    ),
    (
        "KioSurface/SavedExamples.lean",
        "KioSurface/saved-axioms.expected",
        &[],
    ),
    (
        "KioSurface/BackendExamples.lean",
        "KioSurface/backend-axioms.expected",
        &["allocations.tsv", "recorded.tsv"],
    ),
    (
        "KioSurface/ProjectionExamples.lean",
        "KioSurface/projection-axioms.expected",
        &["projections.tsv"],
    ),
    (
        "KioSurface/BranchExamples.lean",
        "KioSurface/branch-axioms.expected",
        &["branches.tsv"],
    ),
    (
        "KioSurface/PacketExamples.lean",
        "KioSurface/packets-axioms.expected",
        &["packets.tsv"],
    ),
    (
        "KioSurface/CarrierExamples.lean",
        "KioSurface/carrier-axioms.expected",
        &["carriers.tsv"],
    ),
    (
        "KioSurface/NominalExamples.lean",
        "KioSurface/nominal-axioms.expected",
        &["nominal.tsv", "members.tsv", "arguments.tsv"],
    ),
    (
        "KioSurface/SpellingExamples.lean",
        "KioSurface/spelling-axioms.expected",
        &["spelling.tsv"],
    ),
    (
        "KioSurface/BoundedExamples.lean",
        "KioSurface/bounded-axioms.expected",
        &["bounded.tsv"],
    ),
    (
        "KioSurface/BooleanExamples.lean",
        "KioSurface/boolean-axioms.expected",
        &["boolean.tsv"],
    ),
    (
        "KioSurface/ReceiverExamples.lean",
        "KioSurface/receiver-axioms.expected",
        &["receivers.tsv"],
    ),
    (
        "KioSurface/EnrichmentExamples.lean",
        "KioSurface/enrichment-axioms.expected",
        &["enrichment.tsv"],
    ),
    (
        "KioSurface/AdmissionExamples.lean",
        "KioSurface/admission-axioms.expected",
        &["admission.tsv"],
    ),
    (
        "KioSurface/RecoveryExamples.lean",
        "KioSurface/recovery-axioms.expected",
        &["recovery.tsv"],
    ),
    (
        "KioSurface/PropagationExamples.lean",
        "KioSurface/propagation-axioms.expected",
        &["propagation.tsv"],
    ),
    (
        "KioSurface/PurityExamples.lean",
        "KioSurface/purity-axioms.expected",
        &["purity.tsv"],
    ),
    (
        "KioSurface/OptimizerExamples.lean",
        "KioSurface/optimizer-axioms.expected",
        &["optimization.tsv"],
    ),
    (
        "KioSurface/AnnotationCases.lean",
        "KioSurface/annotation-axioms.expected",
        &["annotations.tsv"],
    ),
    (
        "KioSurface/TerminationExamples.lean",
        "KioSurface/termination-axioms.expected",
        &["loop.tsv"],
    ),
    (
        "KioSurface/FuelExamples.lean",
        "KioSurface/fuel-axioms.expected",
        &["fuel.tsv", "ropes.tsv"],
    ),
    (
        "KioSurface/AliasExamples.lean",
        "KioSurface/alias-axioms.expected",
        &["aliases.tsv", "imported-aliases.tsv"],
    ),
    (
        "KioSurface/FoldExamples.lean",
        "KioSurface/fold-axioms.expected",
        &["fold.tsv"],
    ),
    (
        "KioSurface/OperationExamples.lean",
        "KioSurface/operation-axioms.expected",
        &["operations.tsv"],
    ),
    (
        "KioSurface/ExtractionExamples.lean",
        "KioSurface/extraction-axioms.expected",
        &["extraction.tsv"],
    ),
    (
        "surface-let/PatternLet.lean",
        "surface-let/axioms.expected",
        &["surface-let/cases"],
    ),
];

fn suite(w: &Workspace<'_>, bins: Option<&Compilers<'_>>) -> Result {
    let tools = Tools::identify(w.suite)?;
    let mut checked = Coverage::default();
    w.prepare()?;
    if let Some(bins) = bins {
        native::observations(w, &mut checked)?;
        hosts::observations(w, bins, &mut checked)?;
    }
    for &(source, expected, outputs) in DRIVERS {
        let inputs = matches!(
            source,
            "KioSurface/ProjectionExamples.lean" | "KioSurface/BranchExamples.lean"
        );
        let args = if inputs && bins.is_none() {
            vec![PathBuf::from("--model-only")]
        } else {
            outputs.iter().map(|f| w.build.join(f)).collect()
        };
        tools.driver(w, &mut checked, source, expected, &args)?;
    }
    if let Some(bins) = bins {
        native::check(w, &mut checked)?;
        hosts::check(w, bins, &mut checked)?;
        frontends::check(w, bins, &mut checked)?;
        inventory::check(w, &tools.lean)?;
        checked.record("inventory/controls.rs")?;
    }
    pattern::check(w, bins)?;
    checked.record("pattern.rs")?;
    mutations::run(w, &tools.lean, &mut checked)?;
    checked.verify(w, &tools.lean, bins.is_none())
}

pub(super) fn run(root: &Path, args: &[String]) -> Result {
    let suite_dir = root.join("verification/lean");
    let build = tempfile::tempdir()?;
    let w = Workspace {
        root,
        suite: &suite_dir,
        build: build.path(),
        inputs: Default::default(),
    };
    match args {
        [] => {
            let full = resolve("KIO", "kio")?;
            let prime = resolve("KIO_PRIME", "kio-prime")?;
            suite(
                &w,
                Some(&Compilers {
                    full: &full,
                    prime: &prime,
                }),
            )
        }
        [arg] if arg == "--model-only" => suite(&w, None),
        _ => Err("usage: kio-verification lean [--model-only]".into()),
    }
}
