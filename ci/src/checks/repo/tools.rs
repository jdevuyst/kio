//! Lint repository sources with the installed command-line tools.
//! Pass paths as individual arguments, including for batched shell checks.
use super::{Verdict, report};
use crate::exec::schedule_root;
use kio_ci_scheduler::Work;
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

struct Tools<'a> {
    work: Work,
    root: &'a Path,
    errors: Vec<String>,
}

impl<'a> Tools<'a> {
    fn new(root: &'a Path) -> Result<Self, String> {
        Ok(Self {
            work: Work::acquire(&schedule_root(root)?)?,
            root,
            errors: Vec::new(),
        })
    }

    fn check(&mut self, label: &str, mut cmd: Command) {
        cmd.current_dir(self.root);
        match self.work.output(cmd) {
            Err(error) => self.errors.push(format!("{label}: {error}")),
            Ok(output) if !output.status.success() => self.errors.push(format!(
                "{label} failed ({})\n{}{}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            )),
            Ok(_) => {}
        }
    }
}

pub(in crate::checks) fn markdown(root: &Path) -> Verdict {
    let mut tools = Tools::new(root)?;
    let name = if cfg!(windows) {
        "markdownlint-cli2.cmd"
    } else {
        "markdownlint-cli2"
    };
    let mut cmd = Command::new(name);
    cmd.args([
        "*.md",
        "ai/**/*.md",
        "specs/**/*.md",
        "docs/**/*.md",
        "evidence/**/*.md",
    ]);
    tools.check("markdownlint-cli2", cmd);
    report(
        "checked root, guidance, specifications, docs and evidence".into(),
        tools.errors,
    )
}

// The heading validator is tested under several shell/awk pairs, and
// the cleanup skill publishes POSIX shell commands. Only the fixtures
// under test choose those interpreters. Brush drives both test scripts.
pub(in crate::checks) fn guidance(root: &Path, name: &str) -> Verdict {
    let mut scratch = crate::scratch::Scratch::create(root)?;
    let work = Work::acquire(&schedule_root(root)?)?;
    let script = root.join(format!("ci/fixtures/guidance/{name}.sh"));
    let mut config = Command::new(&script);
    let dir = scratch.work();
    config.current_dir(root).env("TMPDIR", &dir);
    let out = crate::shell::run(&work, &script, &config, &dir, &mut scratch.retained)?;
    if out.status != 0 {
        return Err(out.explain(format!(
            "{name} failed ({})\n{}{}",
            out.status,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn scripts(root: &Path) -> Result<Vec<PathBuf>, String> {
    // Include new sources before they are staged, without descending into
    // ignored build trees or following symlinks into unrelated directories.
    let candidates = super::paths(
        root,
        &[
            "--cached",
            "--others",
            "--exclude-standard",
            "--",
            ".devcontainer/*.sh",
            "ci/*.sh",
            "test-data/*.sh",
        ],
    )?;
    let mut paths = Vec::new();
    'script: for path in candidates {
        let mut cursor = root.to_owned();
        let mut parts = path.iter().peekable();
        while let Some(part) = parts.next() {
            cursor.push(part);
            match cursor.symlink_metadata() {
                Ok(meta) if parts.peek().is_some() && meta.is_dir() => {}
                Ok(meta) if parts.peek().is_none() && meta.is_file() => {}
                Ok(_) => continue 'script,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue 'script,
                Err(e) => return Err(format!("{}: {e}", cursor.display())),
            }
        }
        paths.push(path);
    }
    paths.sort();
    paths.dedup();
    Ok(paths)
}

pub(in crate::checks) fn shell(root: &Path) -> Verdict {
    let paths = scripts(root)?;
    if paths.is_empty() {
        return Err("no shell scripts found".into());
    }
    let mut tools = Tools::new(root)?;
    let mut rest = paths.as_slice();
    while !rest.is_empty() {
        // Leave room for the executable and quoting on Windows. Count
        // bytes as a conservative bound on the number of UTF-16 units.
        let mut size = 0;
        let count = rest
            .iter()
            .take_while(|path| {
                size += path.as_os_str().as_encoded_bytes().len() + 3;
                size <= 24000
            })
            .count()
            .max(1);
        let (batch, next) = rest.split_at(count);
        let mut cmd = Command::new("shellcheck");
        cmd.arg("--shell=sh").args(batch);
        tools.check("shellcheck", cmd);
        rest = next;
    }
    report(
        format!("checked {} shell scripts", paths.len()),
        tools.errors,
    )
}

pub(in crate::checks) fn handbook(root: &Path) -> Verdict {
    let scratch = crate::scratch::Scratch::create(root)?;
    let binary = scratch
        .work()
        .join(format!("handbook{}", std::env::consts::EXE_SUFFIX));
    let mut build = Command::new("rustc");
    build
        .current_dir(root)
        .args([
            "--edition=2024",
            "--test",
            "-Dwarnings",
            "kio-rs/handbook_test.rs",
            "-o",
        ])
        .arg(&binary);
    let work = Work::acquire(&schedule_root(root)?)?;
    let out = work.compiler_output(build)?;
    if !out.status.success() {
        return Err(format!(
            "compiling handbook checks failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let mut check = Command::new(binary);
    check.current_dir(root).arg("--show-output");
    let out = work.output(check)?;
    let report = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        return Err(format!(
            "handbook checks ({}): {report}{}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let counts = report
        .lines()
        .find_map(|line| line.strip_prefix("handbook-inventory\t"))
        .and_then(|row| row.split_once('\t'))
        .and_then(|(a, b)| Some((a.parse::<usize>().ok()?, b.parse::<usize>().ok()?)))
        .ok_or_else(|| format!("missing handbook inventory result: {report}"))?;
    Ok(format!(
        "{} diagnostic articles and {} exit sections agree with the compiler",
        counts.0, counts.1
    ))
}

pub(in crate::checks) fn github(root: &Path) -> Verdict {
    let dir = Path::new(".github/workflows");
    let mut files = Vec::new();
    for entry in fs::read_dir(root.join(dir)).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let file = dir.join(entry.file_name());
        // The release workflow is generated and checked with the pinned
        // generator. It still participates in the repository YAML check.
        if entry.file_name() != "release.yml"
            && matches!(
                file.extension().and_then(|e| e.to_str()),
                Some("yml" | "yaml")
            )
        {
            files.push(file);
        }
    }
    files.sort();
    let mut tools = Tools::new(root)?;
    if files.is_empty() {
        tools.errors.push("no hand-written workflows".into());
    } else {
        for name in ["actionlint", "zizmor"] {
            let mut cmd = Command::new(name);
            cmd.args(&files);
            tools.check(name, cmd);
        }
    }
    for (script, options) in [
        ("release-container", &["selftest"][..]),
        ("release-container-selftest", &[]),
        ("release-credentials-inventory", &[]),
        ("release-credentials-selftest", &[]),
        ("release-workflow-selftest", &[]),
        ("contrib-run-selftest", &[]),
        ("pr-policy-selftest", &[]),
    ] {
        let mut cmd = Command::new("node");
        cmd.arg(format!("ci/infra/{script}.cjs")).args(options);
        tools.check(script, cmd);
    }
    let mut yaml = Command::new("ryl");
    yaml.args([
        "check",
        "--offline",
        "--no-cache",
        "-c",
        ".ryl.toml",
        ".github",
    ]);
    tools.check("ryl", yaml);
    report(
        format!(
            "checked {} workflows, contribution policy, release automation and YAML",
            files.len()
        ),
        tools.errors,
    )
}
