//! Check the all-features compiler and its reduced slices independently.
use super::{Verdict, Workspace, package};
use crate::{
    checks::memory::TestBuild,
    plan::{Endpoints, witness},
    scratch::Scratch,
    toolchain::CATALOG,
};
use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

fn features(workspace: &Workspace) -> Result<(), String> {
    for (tree, pattern) in [
        ("tests", r"not\s*\(\s*feature\s*="),
        (
            "src",
            r"#\[(cfg|cfg_attr)\([^]]*test[^]]*not\s*\(\s*feature\s*=|#\[(cfg|cfg_attr)\([^]]*not\s*\(\s*feature\s*=[^]]*test",
        ),
    ] {
        let mut search = Command::new("rg");
        search
            .current_dir(&workspace.dir)
            .args(["--no-config", "-n", pattern, tree]);
        let out = workspace
            .work
            .output(search)
            .map_err(|e| format!("rg {tree}: {e}"))?;
        match out.status.code() {
            Some(1) => (),
            Some(0) => {
                return Err(format!(
                    "negative feature gates are not allowed in kio-rs tests:\n{}",
                    String::from_utf8_lossy(&out.stdout)
                ));
            }
            _ => {
                return Err(format!(
                    "rg {tree} failed ({}): {}",
                    out.status,
                    String::from_utf8_lossy(&out.stderr)
                ));
            }
        }
    }
    Ok(())
}

// The first consumer builds once. Waiters do not occupy a work or
// compiler slot, and every consumer sees the same failure or binaries.
#[derive(Default)]
pub(in crate::checks) struct Build {
    full: OnceLock<Result<Snapshot, String>>,
    default: Binary,
    reduced: Binary,
}

pub(in crate::checks) struct Snapshot {
    scratch: Scratch,
    pub(in crate::checks) full: PathBuf,
    pub(in crate::checks) prime: PathBuf,
}

impl Snapshot {
    pub(in crate::checks) fn directory(&self) -> PathBuf {
        self.scratch.work()
    }
}

#[derive(Default)]
struct Binary(OnceLock<Result<(Scratch, PathBuf), String>>);

impl Binary {
    fn get(
        &self,
        root: &Path,
        build: fn(&Path, &Path) -> Result<PathBuf, String>,
    ) -> Result<&Path, String> {
        self.0
            .get_or_init(|| {
                let scratch = Scratch::create(root)?;
                let binary = build(root, &scratch.work())?;
                Ok((scratch, binary))
            })
            .as_ref()
            .map(|(_, bin)| bin.as_path())
            .map_err(Clone::clone)
    }
}

impl Build {
    pub(in crate::checks) fn default_binary(&self, root: &Path) -> Result<&Path, String> {
        self.default.get(root, super::tools::default_compiler)
    }

    pub(in crate::checks) fn reduced_binary(&self, root: &Path) -> Result<&Path, String> {
        self.reduced.get(root, super::tools::reduced)
    }

    pub(in crate::checks) fn get(&self, root: &Path) -> Result<&Snapshot, String> {
        self.full
            .get_or_init(|| {
                let scratch = Scratch::create(root)?;
                let [full, prime] = super::tools::full(root, &scratch.work())?;
                Ok(Snapshot {
                    scratch,
                    full,
                    prime,
                })
            })
            .as_ref()
            .map_err(Clone::clone)
    }
}

pub(in crate::checks) fn proofs(
    root: &Path,
    builds: &Build,
    environment: &crate::toolchain::Environment,
) -> Verdict {
    // The all-features build also produces a kio-prime. Only the reduced
    // build demonstrates that the verifier works without the surface compiler.
    let full = &builds.get(root)?.full;
    let reduced = builds.reduced_binary(root)?;
    let scratch = Scratch::create(root)?;
    let mut suite = Command::new(root.join("verification/check.sh"));
    environment.apply(&mut suite);
    suite
        .current_dir(root)
        .env("TMPDIR", scratch.work())
        .arg("--compilers")
        .arg(full)
        .arg(reduced);
    let work = kio_ci_scheduler::Work::acquire(&crate::exec::schedule_root(root)?)?;
    Workspace::success("verification/check.sh", work.compiler_output(suite)?)?;
    Ok("Lean and Verus proofs, negative controls and compiler comparisons".into())
}

pub(in crate::checks) fn lsp(root: &Path, tools: &Snapshot) -> Verdict {
    let workspace = Workspace::open(root, "kio-rs")?;
    let mut test = workspace.tool("cargo", &["test", "--test", "lsp_smoke"]);
    test.env("KIO_DEBUG_TEST_KIO_BIN", &tools.full);
    workspace.check(test)?;
    Ok("LSP smoke tests".to_owned())
}

pub(in crate::checks) fn raw_comments(root: &Path, batch: &Path, seed: u64) -> Result<(), String> {
    let workspace = Workspace::open(root, "kio-rs")?;
    let mut test = workspace.tool(
        "cargo",
        &[
            "test",
            "--all-features",
            "--test",
            "fmt_comment_conservation",
        ],
    );
    test.env("KIO_DEBUG_FMT_RAW_GENERATED_DIR", batch)
        .env("KIO_DEBUG_FMT_RAW_SEED", seed.to_string());
    workspace.check(test)?;
    Ok(())
}

fn all_features(
    root: &Path,
    workspace: &Workspace,
    Snapshot { full, prime, .. }: &Snapshot,
    build: TestBuild,
) -> Result<usize, String> {
    let mut inventory = Command::new(full);
    inventory
        .current_dir(&workspace.dir)
        .args(["debug", "baselines"]);
    let out = workspace.check(inventory)?;
    CATALOG.check_compiler(std::str::from_utf8(&out.stdout).map_err(|e| e.to_string())?)?;
    let pins = witness::catalog(root)?
        .iter()
        .map(|w| w.pins(Endpoints::Both).len())
        .sum();
    let mut test = workspace.tool("cargo", &["test", "--all-features"]);
    if build.optimize {
        test.args(["--config", "profile.test.package.kio-lang.opt-level=2"]);
    }
    test.args([
        "--config",
        "profile.test.debug-assertions=true",
        "--config",
        "profile.test.overflow-checks=true",
    ]);
    if let Some(n) = build.jobs {
        test.env("CARGO_BUILD_JOBS", n.to_string());
    }
    test.env("KIO_DEBUG_TEST_KIO_BIN", full)
        .env("KIO_DEBUG_TEST_KIO_PRIME_BIN", prime);
    workspace.check(test)?;
    Ok(pins)
}

fn deny_warnings(cmd: &mut Command) {
    // Cargo gives encoded flags precedence over ordinary RUSTFLAGS.
    let (key, sep) = if env::var_os("CARGO_ENCODED_RUSTFLAGS").is_some() {
        ("CARGO_ENCODED_RUSTFLAGS", "\x1f")
    } else {
        ("RUSTFLAGS", " ")
    };
    let mut flags = env::var_os(key).unwrap_or_default();
    if !flags.is_empty() {
        flags.push(sep);
    }
    flags.push("-Dwarnings");
    cmd.env(key, flags);
}

pub(in crate::checks) fn check(root: &Path, tools: &Snapshot, build: TestBuild) -> Verdict {
    let workspace = Workspace::open(root, "kio-rs")?;
    workspace.format()?;
    let mut node = Command::new("node");
    node.current_dir(&workspace.dir)
        .arg("src/backends/js/value_runtime.test.mjs");
    workspace.check(node)?;
    features(&workspace)?;
    workspace.lint(&["--all-features"])?;
    let pins = all_features(root, &workspace, tools, build)?;
    package::check(root, &workspace)?;
    for slice in ["", "surface", "prime", "prime,cli", "repl-core"] {
        let mut cmd = workspace.tool("cargo", &["check", "--no-default-features"]);
        if !slice.is_empty() {
            cmd.args(["--features", slice]);
        }
        cmd.arg("--all-targets");
        deny_warnings(&mut cmd);
        workspace.check(cmd)?;
    }
    Ok(format!(
        "compiler tests, {pins} baseline pins, packaged manual and five reduced builds"
    ))
}
