//! Compare the same authored profiles with and without a generated batch.
mod evidence;
mod fixture;
mod options;
pub(crate) use fixture::self_test;

use super::{Build, Report, io};
use evidence::Coverage;
use options::{HELP, Options};
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const NAME: &str = "kio-gen-coverage-delta";

#[derive(Clone, Copy)]
enum Cohort {
    Authored,
    Generated(usize),
}

impl Cohort {
    fn suite(self) -> &'static str {
        match self {
            Self::Authored => "goldens",
            Self::Generated(_) => "generative-tests",
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Self::Authored => "baseline-golden",
            Self::Generated(_) => "with-kio-gen-gen",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Authored => "baseline",
            Self::Generated(_) => "with-kio-gen",
        }
    }

    fn log(self) -> &'static str {
        match self {
            Self::Authored => "baseline-goldens",
            Self::Generated(_) => "with-kio-gen-kio-gen",
        }
    }
}

pub(crate) fn run(root: &Path, args: &[OsString]) -> Result<i32, String> {
    if matches!(args, [x] if x == "-h" || x == "--help") {
        println!("{HELP}");
        return Ok(0);
    }
    let options = Options::parse(args)?;
    let hosts = options.describe();
    eprintln!(
        "coverage-delta: seed={} count={} impls={hosts}",
        options.seed, options.count
    );
    let report = Report::new(root, NAME, Build::Release)?;
    let compiler = compile(&report)?;
    // Only the measured kio may contribute profiles to either workload.
    eprintln!("coverage-delta: preparing uninstrumented kio-prime");
    let prime = crate::checks::retain_prime(root, &report.output.join("work"), |cmd| {
        report.rust.apply(cmd);
        super::clear(cmd);
    })?;
    let (before, after, delta) = compare(
        &report.target,
        options.count,
        |cohort| collect(&report, &options, &compiler, &prime, cohort),
        |label| measure(&report, label),
    )?;
    let mut verify = Command::new("git");
    verify
        .current_dir(root)
        .args(["hash-object", "--no-filters"])
        .arg(compiler);
    report.checked(verify, "verify-hash.log", Some("verified.hash"))?;
    if fs::read(report.output.join("compiler.hash")).map_err(io)?
        != fs::read(report.output.join("verified.hash")).map_err(io)?
    {
        return Err("executed compiler identity changed".into());
    }
    report.finish(options.keep)?;
    println!("\ncoverage-delta report");
    println!("  seed: {}", options.seed);
    println!("  generated cases: {}", options.count);
    println!("  impls: {hosts}");
    println!("  goldens-alone line coverage: {:.2}%", before.percent());
    println!("  goldens + kio-gen line coverage: {:.2}%", after.percent());
    println!("  kio-gen delta: {delta:+.2}%");
    if options.keep {
        println!("  logs: {}", report.output.display());
    }
    Ok(0)
}

// Reject a batch with no successful generated code before paying for
// the authored suite. Both exports consume the same saved golden bytes.
fn compare(
    target: &Path,
    count: usize,
    mut collect: impl FnMut(Cohort) -> Result<Vec<PathBuf>, String>,
    mut measure: impl FnMut(&str) -> Result<Coverage, String>,
) -> Result<(Coverage, Coverage, f64), String> {
    let clear = || -> Result<(), String> {
        for raw in evidence::profiles(target)? {
            fs::remove_file(raw).map_err(io)?;
        }
        Ok(())
    };
    clear()?;
    let generated = if count > 0 {
        let files = collect(Cohort::Generated(count))?;
        clear()?;
        files
    } else {
        Vec::new()
    };
    let baseline = collect(Cohort::Authored)?;
    let before = measure("baseline")?;
    clear()?;
    for raw in baseline.into_iter().chain(generated) {
        let name = raw.file_name().expect("saved profile");
        fs::copy(&raw, target.join(name)).map_err(io)?;
    }
    let after = measure("with-kio-gen")?;
    let delta = before.delta(&after, count == 0)?;
    Ok((before, after, delta))
}

fn compile(report: &Report<'_>) -> Result<PathBuf, String> {
    let flags = report.instrument()?;
    let mut build = report.compile(&flags, "build");
    build.args(["--locked", "--bin", "kio"]);
    report.checked(build, "compiler-build.log", None)?;
    let from = report.binary("kio");
    let mut hash = Command::new("git");
    hash.current_dir(report.root)
        .args(["hash-object", "--no-filters"])
        .arg(&from);
    report.checked(hash, "compiler-hash.log", Some("compiler.hash"))?;
    let bin = report.output.join("bin");
    fs::create_dir(&bin).map_err(io)?;
    let compiler = bin.join(from.file_name().expect("binary"));
    fs::copy(from, &compiler).map_err(io)?;
    fs::write(
        report.output.join("compiler.meta"),
        format!(
            "profile=release\nfeatures=default\ncompiler={}\n",
            compiler.display()
        ),
    )
    .map_err(io)?;
    Ok(compiler)
}

fn collect(
    report: &Report<'_>,
    options: &Options,
    compiler: &Path,
    prime: &Path,
    cohort: Cohort,
) -> Result<Vec<PathBuf>, String> {
    eprintln!("coverage-delta: running {}", cohort.suite());
    let mut cmd = report.tests(cohort.prefix());
    let mut cache = OsString::from("--cache-base=");
    cache.push(report.output.join("work").join(cohort.label()));
    cmd.env("KIO_BIN", compiler)
        .env("KIO_PRIME_BIN", prime)
        .arg(cohort.suite())
        .arg(cache)
        .arg(options.impls_arg())
        .arg(if options.sample {
            "--sample-impls"
        } else {
            "--all-impls"
        });
    if let Some(jobs) = options.jobs {
        cmd.arg(format!("--jobs={jobs}"));
    }
    match cohort {
        Cohort::Authored => {
            cmd.arg("--all-cases");
        }
        Cohort::Generated(n) => {
            cmd.args([
                format!("--gen-count={n}"),
                format!("--gen-seed={}", options.seed),
            ]);
        }
    }
    let log = format!("{}.log", cohort.log());
    let status = report.log(cmd, &log, None)?;
    let path = report.output.join(log);
    if status != 0 {
        return Err(format!(
            "{} exited with {status}, see {}",
            cohort.suite(),
            path.display()
        ));
    }
    let selection = evidence::selection(&fs::read_to_string(path).map_err(io)?, cohort)?;
    fs::write(
        report.output.join(format!("{}-selected.txt", cohort.log())),
        selection,
    )
    .map_err(io)?;
    evidence::preserve(&report.target, &report.output, cohort)
}

fn measure(report: &Report<'_>, label: &str) -> Result<Coverage, String> {
    let file = format!("{label}.lcov");
    report.export("lcov", &file)?;
    let coverage = Coverage::read(&report.output.join(file))?;
    fs::write(
        report.output.join(format!("{label}-denominator.txt")),
        coverage.denominator(),
    )
    .map_err(io)?;
    Ok(coverage)
}
