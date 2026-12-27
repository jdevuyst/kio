//! Compare the unpacked distribution with the compiler used by CI.
use crate::{
    compilers::{self, Features},
    digest::{self, Key},
    exec::schedule_root,
    git, presentation,
    scratch::Scratch,
};
use kio_ci_scheduler::Work;
use serde::{Deserialize, Serialize};
use std::{
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::Instant,
};

const RECEIPT: &str = "kio-ci-build.json";
const DOCS: &str = "https://github.com/jdevuyst/kio/blob/releases/v";

#[derive(Deserialize, Serialize)]
struct Receipt {
    revision: String,
    version: String,
    sha256: String,
    inputs: String,
    release: Features,
    test: Features,
}

fn sha256(path: &Path) -> Result<String, String> {
    let bytes = digest::checksum(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(digest::hex(bytes))
}

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    String::from_utf8(out.stdout).map_err(|e| e.to_string())
}

// Ignore only the compiler's version mirrors. Cargo resolves features at
// build time. Include both graphs so neither can drift away from the inputs.
pub(crate) fn inputs(
    root: &Path,
    release: &Features,
    test: &Features,
) -> Result<(String, String), String> {
    let dir = root.join("kio-rs");
    let mut key = Key::default();
    key.add("features", &serde_json::to_vec(&(release, test)).unwrap());
    let mut version = String::new();
    for name in [
        "Cargo.toml",
        "dist/Cargo.toml",
        "Cargo.lock",
        "dist/Cargo.lock",
    ] {
        let path = dir.join(name);
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut doc: serde_json::Value =
            toml::from_str(&text).map_err(|e| format!("{name}: {e}"))?;
        if name == "Cargo.toml" {
            version = doc["package"]["version"]
                .as_str()
                .ok_or("missing kio-lang version")?
                .to_owned();
        }
        let remove_version = |package: &mut serde_json::Value| {
            if matches!(package["name"].as_str(), Some("kio-lang" | "kio"))
                && package.get("source").is_none()
                && package["version"] == version
            {
                package["version"] = serde_json::Value::Null;
            }
        };
        if let Some(packages) = doc["package"].as_array_mut() {
            for package in packages {
                remove_version(package);
            }
        } else {
            remove_version(&mut doc["package"]);
        }
        key.add(name, &serde_json::to_vec(&doc).unwrap());
    }
    for file in [
        "build.rs",
        "dist/build.rs",
        "manual_build.rs",
        "manual_pack.rs",
    ] {
        key.file(&dir, file)?;
    }
    let sources = git(
        root,
        &["ls-files", "-z", "--cached", "--others", "--", "kio-rs/src"],
    )?;
    let manual = git(
        root,
        &[
            "ls-files",
            "-z",
            "--",
            "docs",
            "specs",
            "KIO-FOR-AGENTS.md",
            "TERMINOLOGY.md",
        ],
    )?;
    let mut paths: Vec<_> = sources
        .split_terminator('\0')
        .chain(manual.split_terminator('\0'))
        .collect();
    paths.sort_unstable();
    for name in paths {
        // The compiler walks the working tree. Its bundled manual uses
        // the Git index, so missing manual inputs still invalidate a build.
        if name.starts_with("kio-rs/src/")
            && !root
                .join(name)
                .try_exists()
                .map_err(|e| format!("{name}: {e}"))?
        {
            continue;
        }
        if name == "kio-rs/src/lib.rs" {
            let text = fs::read_to_string(root.join(name)).map_err(|e| format!("{name}: {e}"))?;
            let field = format!("pub const KIO_DOCS_BASE_URL: &str = \"{DOCS}{version}\";");
            key.add(
                name,
                text.replacen(&field, "pub const KIO_DOCS_BASE_URL", 1)
                    .as_bytes(),
            );
        } else {
            key.file(root, name)?;
        }
    }
    Ok((version, key.finish()))
}

pub(crate) fn record(
    root: &Path,
    debug: &Path,
    release: &Features,
    test: &Features,
    before: &(String, String),
) -> Result<(), String> {
    let result = inputs(root, release, test)?;
    if &result != before {
        return Err("compiler sources changed during the CI build, rerun the test".into());
    }
    let (version, inputs) = result;
    let receipt = Receipt {
        revision: git(root, &["rev-parse", "--verify", "HEAD"])
            .unwrap_or_default()
            .trim()
            .to_owned(),
        version,
        sha256: sha256(&compilers::executable(debug, "kio"))?,
        inputs,
        release: release.clone(),
        test: test.clone(),
    };
    let path = debug.join(RECEIPT);
    fs::write(&path, serde_json::to_vec_pretty(&receipt).unwrap())
        .map_err(|e| format!("{}: {e}", path.display()))
}

const HELP: &str = "Usage: kio-ci verify-release-binary PATH --expected-version=X.Y.Z

Compare an unpacked release kio with this checkout's tested CI compiler.
Checks provenance, versions, resolved features, help, init, check and build.
Run kio-ci test run builtin-docs first if no shared CI build is available.
This command never builds a compiler. It ignores KIO_BIN.";

fn parse(version: &str) -> Result<[u64; 3], String> {
    let invalid = || format!("expected a numeric X.Y.Z version, got {version:?}");
    let mut parts = version.split('.');
    let mut numbers = [0; 3];
    for slot in &mut numbers {
        let part = parts.next().ok_or_else(invalid)?;
        if (part.len() > 1 && part.starts_with('0')) || !part.bytes().all(|n| n.is_ascii_digit()) {
            return Err(invalid());
        }
        *slot = part.parse().map_err(|_| invalid())?;
    }
    if parts.next().is_some() {
        return Err(invalid());
    }
    Ok(numbers)
}

fn versions<'a>(ci: &'a str, candidate: &str, expected: &str) -> Result<&'a str, String> {
    let target = parse(expected)?;
    if candidate != format!("kio {expected}") {
        return Err("candidate must report exactly the expected release version".into());
    }
    let ci = ci.strip_prefix("kio ").ok_or("invalid CI kio version")?;
    let base = if let Some((number, suffix)) = ci.split_once("-dev (") {
        let revision = suffix.strip_suffix(')').ok_or("invalid CI kio revision")?;
        let hash = revision.strip_suffix("-dirty").unwrap_or(revision);
        if !(8..=64).contains(&hash.len()) || !hash.bytes().all(|n| n.is_ascii_hexdigit()) {
            return Err("invalid CI kio revision".into());
        }
        number
    } else {
        ci
    };
    let from = parse(base)?;
    if target == from
        || (0..3).any(|i| {
            target[..i] == from[..i]
                && from[i].checked_add(1) == Some(target[i])
                && target[i + 1..].iter().all(|n| *n == 0)
        })
    {
        Ok(base)
    } else {
        Err(
            "CI version must equal the release or precede it by one patch, minor or major bump"
                .into(),
        )
    }
}

struct Compiler {
    binary: PathBuf,
    package: PathBuf,
}

impl Compiler {
    fn run(&self, args: &[&str], work: Option<&Work>) -> Result<Output, String> {
        let mut cmd = Command::new(&self.binary);
        cmd.current_dir(&self.package)
            .args(args)
            .stdin(Stdio::null())
            .env("NO_COLOR", "1")
            .env("TERM", "dumb");
        let out = if let Some(work) = work {
            work.compiler_output(cmd)
        } else {
            cmd.output().map_err(|e| e.to_string())
        }
        .map_err(|e| format!("{} {}: {e}", self.binary.display(), args.join(" ")))?;
        if !out.status.success() {
            return Err(format!(
                "{} {} failed ({}): {}{}",
                self.binary.display(),
                args.join(" "),
                out.status,
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        Ok(out)
    }

    fn version(&self) -> Result<String, String> {
        let out = self.run(&["--version"], None)?;
        let text = String::from_utf8(out.stdout).map_err(|e| e.to_string())?;
        if !out.stderr.is_empty() {
            return Err(format!(
                "{text:?} with unexpected stderr: {}",
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        Ok(text
            .strip_suffix("\r\n")
            .or_else(|| text.strip_suffix('\n'))
            .unwrap_or(&text)
            .into())
    }
}

fn compare(label: &str, ci: &[u8], candidate: &[u8]) -> Result<(), String> {
    if ci == candidate {
        return Ok(());
    }
    let offset = ci.iter().zip(candidate).take_while(|(a, b)| a == b).count();
    let snippet = |s: &[u8]| {
        String::from_utf8_lossy(&s[offset.saturating_sub(32)..s.len().min(offset + 100)])
            .into_owned()
    };
    Err(format!(
        "{label} differs at byte {offset}\nCI: {:?}\nCandidate: {:?}",
        snippet(ci),
        snippet(candidate)
    ))
}

fn compare_cli(
    root: &Path,
    ci: &Compiler,
    candidate: &Compiler,
    base: &str,
    expected: &str,
) -> Result<(), String> {
    let help = |args: &[&str]| {
        let label = args.join(" ");
        let out = ci.run(args, None)?;
        let other = candidate.run(args, None)?;
        let text = String::from_utf8(out.stdout).map_err(|e| e.to_string())?;
        if text.is_empty() {
            return Err(format!("empty help for {label}"));
        }
        let text = text.replace(&format!("{DOCS}{base}/"), &format!("{DOCS}{expected}/"));
        compare(&format!("{label} stdout"), text.as_bytes(), &other.stdout)?;
        compare(&format!("{label} stderr"), &out.stderr, &other.stderr)?;
        Ok(text)
    };
    let usage = help(&["--help"])?;
    let commands: Vec<_> = usage
        .split_once("Subcommands:")
        .and_then(|(_, s)| s.split_once("Options:"))
        .ok_or("missing command list in kio --help")?
        .0
        .lines()
        .filter_map(|line| line.strip_prefix("  ")?.split_whitespace().next())
        .collect();
    if commands.is_empty() {
        return Err("empty command list in kio --help".into());
    }
    for command in &commands {
        help(&[command, "--help"])?;
    }
    println!(
        "Matched root help and {} commands: {}",
        commands.len(),
        commands.join(", ")
    );

    let work = Work::acquire(&schedule_root(root)?)?;
    for args in [
        [
            "init",
            "greeting",
            "--no-git",
            "--no-readme",
            "--no-skill",
            "--target",
            "kio-prime",
        ]
        .as_slice(),
        &["--no-cache", "check"],
        &["--no-cache", "build"],
    ] {
        let out = ci.run(args, Some(&work))?;
        let other = candidate.run(args, Some(&work))?;
        let label = args.join(" ");
        compare(&format!("{label} stdout"), &out.stdout, &other.stdout)?;
        compare(&format!("{label} stderr"), &out.stderr, &other.stderr)?;
        println!("Matched {label}");
    }
    let files = |dir: &Path| {
        let mut key = Key::default();
        for file in [
            "greeting.pkg.kio",
            "src/main.kio",
            "out/kio-prime/greeting.pkg.kio",
            "out/kio-prime/src/main.kio",
            "out/kio-prime/.kio-generated",
        ] {
            if !dir.join(file).is_file() {
                return Err(format!("missing {file} in {}", dir.display()));
            }
        }
        key.directory(dir, ".", true, |_| true)?;
        Ok::<_, String>(key.finish())
    };
    if files(&ci.package)? != files(&candidate.package)? {
        return Err("generated package or emitted Kio' files differ".into());
    }
    println!("Matched the generated package and emitted Kio' files");
    Ok(())
}

fn verify(root: &Path, path: &Path, expected: &str) -> Result<(), String> {
    let scratch = Scratch::create(root)?;
    let debug = root.join("kio-rs").join(compilers::TARGET).join("debug");
    let ci = Compiler {
        binary: compilers::executable(&debug, "kio"),
        package: scratch.work().join("ci"),
    };
    let candidate = Compiler {
        binary: std::path::absolute(path).map_err(|e| e.to_string())?,
        package: scratch.work().join("candidate"),
    };
    for tool in [&ci, &candidate] {
        fs::create_dir(&tool.package).map_err(|e| e.to_string())?;
    }
    let left = ci.version();
    let right = candidate.version();
    let show = |version: &Result<String, String>| match version {
        Ok(v) => presentation::plain(v).into_owned(),
        Err(e) => format!("unavailable ({})", presentation::plain(e)),
    };
    println!(
        "CI: {}\nCandidate: {}\nExpected: {}",
        show(&left),
        show(&right),
        presentation::plain(expected)
    );
    println!(
        "Platform: {} {}\nCandidate: {}",
        env::consts::OS,
        env::consts::ARCH,
        candidate.binary.display()
    );
    let advice = "Run kio-ci test run builtin-docs to refresh the CI compiler.";
    let left = left.map_err(|e| format!("{e}\n{advice}"))?;
    let right = right?;
    let ci_hash = sha256(&ci.binary)?;
    let candidate_hash = sha256(&candidate.binary)?;
    println!("CI SHA-256: {ci_hash}\nCandidate SHA-256: {candidate_hash}");
    let base = versions(&left, &right, expected)?;
    let read = || {
        let bytes = fs::read(debug.join(RECEIPT)).map_err(|e| e.to_string())?;
        serde_json::from_slice::<Receipt>(&bytes).map_err(|e| e.to_string())
    };
    let receipt = read().map_err(|e| format!("missing or invalid {RECEIPT}: {e}\n{advice}"))?;
    println!(
        "CI build revision: {}\nCheckout: {}",
        receipt.revision,
        git(root, &["rev-parse", "--verify", "HEAD"])?.trim()
    );
    println!(
        "CI features: {:?}\nRelease features: {:?}",
        receipt.test, receipt.release
    );
    compilers::compare_features(receipt.release.clone(), &receipt.test)?;
    if receipt.revision.is_empty()
        || receipt.version != base
        || receipt.sha256 != ci_hash
        || receipt.inputs != inputs(root, &receipt.release, &receipt.test)?.1
    {
        return Err(format!(
            "CI compiler, features or source inputs do not match the build receipt. {advice}"
        ));
    }
    if ci_hash == candidate_hash {
        return Err("candidate is the CI binary, expected the unpacked release kio".into());
    }
    compare_cli(root, &ci, &candidate, base, expected)?;
    if ci_hash != sha256(&ci.binary)? || candidate_hash != sha256(&candidate.binary)? {
        return Err("compiler changed during the comparison".into());
    }
    Ok(())
}

pub fn command(from: &Path, args: &[OsString]) -> Result<i32, String> {
    if matches!(args,[arg] if arg == "--help" || arg == "-h") {
        println!("{}", presentation::help(HELP));
        return Ok(0);
    }
    let [file, flag] = args else {
        return Err(HELP.into());
    };
    let expected = flag
        .to_str()
        .and_then(|arg| arg.strip_prefix("--expected-version="))
        .ok_or(HELP)?;
    let root = git::worktree(from)?;
    let start = Instant::now();
    let result = verify(&root, Path::new(file), expected);
    let outcome = if result.is_ok() { "PASS" } else { "FAIL" };
    println!(
        "{} verify-release-binary ({:.3}s)",
        presentation::heading(outcome),
        start.elapsed().as_secs_f64()
    );
    match result {
        Ok(()) => Ok(0),
        Err(error) => {
            presentation::error(&error);
            Ok(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_equal_or_one_numeric_bump_with_lower_components_reset() {
        for (ci, release) in [
            ("0.3.5", "0.3.5"),
            ("0.3.5", "0.3.6"),
            ("0.3.5", "0.4.0"),
            ("0.3.5", "1.0.0"),
            ("0.9.9", "0.9.10"),
            ("0.9.99", "0.10.0"),
            ("9.9.99", "10.0.0"),
            ("1.18446744073709551615.0", "2.0.0"),
        ] {
            let candidate = format!("kio {release}");
            for suffix in ["", "-dev (facade12)", "-dev (facade12-dirty)"] {
                assert_eq!(
                    versions(&format!("kio {ci}{suffix}"), &candidate, release).unwrap(),
                    ci
                );
            }
        }
        for invalid in [
            "0.3.3",
            "0.3.4",
            "0.3.7",
            "0.4.1",
            "0.5.0",
            "1.0.1",
            "1.1.0",
            "2.0.0",
            "0.3.18446744073709551616",
            "+0.3.6",
            "0.03.6",
            "0.3.06",
            "0.3.",
            "0.3.6.0",
            "0.3.6-dev",
            "v0.3.6",
            "0.3",
            " 0.3.6",
            "0.3.6\n",
            "0.3.+6",
        ] {
            assert!(
                versions(
                    "kio 0.3.5-dev (12345678)",
                    &format!("kio {invalid}"),
                    invalid
                )
                .is_err(),
                "{invalid}"
            );
        }
        for ci in [
            "kio 0.3.4-dev (12345678)",
            "kio 0.3.7",
            "kio 0.3.5-dev",
            "kio 0.3.5-dev (bad)",
            "kio 0.3.5-dev (1234567x)",
            "kio 0.3.5-dev (12345678-dirty)\n",
            "kio 0.3.5-beta",
            "kio 0.3.18446744073709551615",
            "kio-prime 0.3.5",
            "kio 18446744073709551616.3.5",
        ] {
            assert!(versions(ci, "kio 0.3.6", "0.3.6").is_err(), "{ci}");
        }
        for candidate in [
            "kio 0.3.5",
            "kio 0.3.6-dev (12345678)",
            "kio 0.3.6 ",
            "kio-prime 0.3.6",
        ] {
            assert!(versions("kio 0.3.5", candidate, "0.3.6").is_err());
        }
    }
}
