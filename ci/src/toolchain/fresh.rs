//! Prove that a clean installation works and that repeating it still works.
//! Bootstrap the launcher elsewhere. A pre-existing store invalidates this check.
use super::{install, managed::output, manager, recipe::Recipe, request::Request, smoke, store};
use std::{
    env,
    fs::{self, File},
    io::Write,
    path::Path,
    process::Command,
    time::Instant,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn inputs(repo: &Path, receipt: &Path) -> Result<()> {
    let paths = output(Command::new("git").current_dir(repo).args([
        "ls-files",
        "-z",
        "--",
        "ci/bootstrap.*",
        "ci/Cargo.toml",
        "ci/Cargo.lock",
        "ci/src/main.rs",
        "ci/src/digest.rs",
        "ci/src/toolchain.rs",
        "ci/src/toolchain",
        ".mise/config*.toml",
        ".mise/mise*.lock",
        "tools/toolchains",
        ".github/workflows/prepare-release.yml",
    ]))?;
    let mut file = File::create_new(receipt.join("inputs.sha256"))?;
    for name in paths.split_terminator('\0') {
        let hash = manager::checksum(&repo.join(name))?;
        for byte in hash {
            write!(file, "{byte:02x}")?;
        }
        writeln!(file, "  {name}")?;
    }
    Ok(())
}

fn disk(dir: &Path, size: bool) -> Result<String> {
    let mut cmd = if cfg!(windows) {
        let mut cmd = Command::new("pwsh");
        cmd.args(["-NoProfile","-NonInteractive","-Command", if size {
            "'store bytes: ' + (Get-ChildItem -Force -File -Recurse -ErrorAction Stop | Measure-Object Length -Sum).Sum"
        } else {
            "'free bytes: ' + (Get-Item .).PSDrive.Free"
        }]);
        cmd
    } else {
        let mut cmd = Command::new(if size { "du" } else { "df" });
        cmd.args([if size { "-sk" } else { "-Pk" }, "."]);
        cmd
    };
    Ok(output(cmd.current_dir(dir))?)
}

fn exercise(repo: &Path, root: &Path, receipt: &Path, log: &mut File) -> Result<()> {
    let source =
        output(
            Command::new("git")
                .current_dir(repo)
                .args(["rev-parse", "--verify", "HEAD"]),
        )?;
    writeln!(log, "source: {source}")?;
    writeln!(log, "platform: {} {}", env::consts::OS, env::consts::ARCH)?;
    writeln!(log, "store: {}", root.display())?;
    writeln!(
        log,
        "cache-policy: empty owned manager, download and installation state"
    )?;
    inputs(repo, receipt)?;
    let selection = Request::parse("install", &["--supported-set".into()])?;
    let pins = &selection.groups[0];
    let recipe = Recipe::load(repo, pins, &[])?;
    let mut plan = File::create_new(receipt.join("plan.txt"))?;
    writeln!(plan, "{} {}", recipe.platform, recipe.environment)?;
    for pin in pins {
        writeln!(plan, "{} {}", pin.host, pin.id)?;
    }
    for (tool, version) in &recipe.versions {
        writeln!(plan, "{tool}@{version}")?;
    }
    for package in &recipe.prerequisites {
        writeln!(plan, "{package}")?;
    }
    writeln!(log, "before: {}", disk(root, false)?)?;
    manager::bootstrap(repo)?;
    let mut previous = None;
    for pass in 1..=2 {
        let start = Instant::now();
        writeln!(log, "pass {pass} started")?;
        let tools = install::install(repo, root, pins, &recipe)?;
        let identity = tools
            .variables
            .get("KIO_TOOLCHAIN_IDENTITY")
            .and_then(|id| id.as_deref())
            .and_then(|id| id.to_str())
            .ok_or("missing configuration identity")?;
        writeln!(log, "configuration: {identity}")?;
        if let Some(first) = &previous
            && first != &tools
        {
            return Err("tool selection changed on the second installation".into());
        }
        smoke::check(repo, &tools, pins)?;
        writeln!(
            log,
            "pass {pass} succeeded in {:.2}s",
            start.elapsed().as_secs_f64()
        )?;
        previous = Some(tools);
    }
    Ok(())
}

pub(super) fn check(from: &Path, receipt: &Path) -> Result<()> {
    if !receipt.is_absolute() || env::var_os("KIO_TOOLCHAINS_ROOT").is_none_or(|p| p.is_empty()) {
        return Err(
            "provide an absolute receipt directory and a new absolute KIO_TOOLCHAINS_ROOT".into(),
        );
    }
    let repo = store::checkout(from)?;
    let root = store::resolve(&repo)?;
    if receipt.starts_with(&root) {
        return Err("keep the receipt outside the new store".into());
    }
    fs::create_dir_all(receipt)?;
    let mut log = File::create_new(receipt.join("receipt.txt"))?;
    let start = Instant::now();
    let created = fs::create_dir(&root).map_err(|e| {
        format!(
            "fresh installer requires a new store at {}: {e}",
            root.display()
        )
    });
    let result = match created {
        Err(e) => Err(e.into()),
        Ok(()) => {
            let result = exercise(&repo, &root, receipt, &mut log);
            for size in [true, false] {
                match disk(&root, size) {
                    Ok(report) => writeln!(log, "after: {report}")?,
                    Err(e) => writeln!(log, "storage probe unavailable: {e}")?,
                }
            }
            result
        }
    };
    if let Err(e) = &result {
        writeln!(log, "failure: {e}")?;
    }
    writeln!(log, "exit: {}", if result.is_ok() { 0 } else { 2 })?;
    writeln!(log, "elapsed-seconds: {:.2}", start.elapsed().as_secs_f64())?;
    result
}
