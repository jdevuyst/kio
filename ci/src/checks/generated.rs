//! Materialize seeded batches for the formatter and differential checks.
pub(super) mod observation;
mod programs;
use super::{Verdict, hygiene, options::Options};
use crate::{exec::schedule_root, scratch::Scratch};
use kio_ci_scheduler::Work;
pub(super) use programs::Programs;
use std::{
    fmt::Write,
    fs,
    ops::Range,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::SystemTime,
};

pub(super) struct Batch {
    pub count: usize,
    seed: u64,
}
impl Batch {
    pub fn resolve(options: &mut Options<'_>, default_count: usize) -> Result<Self, String> {
        let seed = match options.gen_seed {
            Some(n) => n,
            None => {
                let n = SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .map_err(|e| e.to_string())?
                    .as_nanos() as u64;
                options.gen_seed = Some(n);
                n
            }
        };
        Ok(Self {
            count: options.gen_count.map_or(default_count, |n| n.get()),
            seed,
        })
    }
    pub fn retry_options(&self) -> Vec<String> {
        vec![
            format!("--gen-count={}", self.count),
            format!("--gen-seed={}", self.seed),
        ]
    }
    pub fn description(&self) -> String {
        format!("count={} seed={}", self.count, self.seed)
    }

    fn generate(
        &self,
        root: &Path,
        scratch: &Scratch,
        valid_only: bool,
    ) -> Result<PathBuf, String> {
        let dir = scratch.work();
        let batch = dir.join("programs");
        let generator = hygiene::tools::generator(root, &dir)?;
        let mut generate = Command::new(generator);
        generate
            .current_dir(root)
            .arg("--output")
            .arg(&batch)
            .arg("--count")
            .arg(self.count.to_string())
            .arg("--seed")
            .arg(self.seed.to_string());
        if valid_only {
            generate.args(["--valid-fraction", "1.0"]);
        }
        generate.args(["--jobs", "1"]);
        let out = Work::acquire(&schedule_root(root)?)?.output(generate)?;
        if !out.status.success() {
            return Err(format!(
                "kio-gen failed ({}): {}{}",
                out.status,
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        Ok(batch)
    }

    pub fn comments(&self, root: &Path, tools: &hygiene::compiler::Snapshot) -> Verdict {
        let scratch = Scratch::create(root)?;
        let dir = scratch.work();
        let batch = self.generate(root, &scratch, true)?;
        // Release the generation slot before Cargo requests its own.
        hygiene::compiler::raw_comments(root, &batch, self.seed)?;
        let mut paths = Vec::new();
        sources(&batch, &mut paths).map_err(|e| format!("reading generated batch: {e}"))?;
        paths.sort();
        let work = Work::acquire(&schedule_root(root)?)?;
        let mut next = 1usize;
        let mut errors = Vec::new();
        let mut checked = 0;
        let injected = dir.join("injected.kio");
        let format = |path: &Path| -> Result<Output, String> {
            let file = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let mut cmd = Command::new(&tools.full);
            cmd.current_dir(root).args(["fmt", "-"]);
            work.compiler_output_from(cmd, Some(file))
        };
        for path in paths {
            match check_file(&path, &injected, &mut next, format) {
                Ok(true) => checked += 1,
                Ok(false) => (),
                Err(e) => errors.push(format!(
                    "{}: {e}",
                    path.strip_prefix(&batch).unwrap().display()
                )),
            }
        }
        if !errors.is_empty() {
            return Err(errors.join("\n"));
        }
        if checked == 0 {
            return Err("no formattable files in batch".into());
        }
        Ok(format!(
            "{}, raw boundaries and {} markers across {checked} files",
            self.description(),
            next - 1
        ))
    }
}

fn sources(path: &Path, paths: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            sources(&entry.path(), paths)?
        } else if kind.is_file() && entry.path().extension().is_some_and(|x| x == "kio") {
            paths.push(entry.path());
        }
    }
    Ok(())
}

fn formatted(step: &str, out: Output) -> Result<String, String> {
    if !out.status.success() {
        return Err(format!(
            "{step} failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    String::from_utf8(out.stdout).map_err(|e| format!("{step}: {e}"))
}

fn check_file(
    path: &Path,
    injected: &Path,
    next: &mut usize,
    format: impl Fn(&Path) -> Result<Output, String>,
) -> Result<bool, String> {
    let first = format(path)?;
    if first.status.code() == Some(11) {
        return Ok(false);
    }
    let source = formatted("initial formatter", first)?;
    let start = *next;
    let mut text = String::with_capacity(source.len());
    for line in source.lines() {
        text.push_str(line);
        if !line.is_empty() {
            write!(text, " // comment{next}").unwrap();
            *next += 1;
        }
        text.push('\n');
    }
    fs::write(injected, text).map_err(|e| format!("writing injected file: {e}"))?;
    let output = formatted("formatter after injection", format(injected)?)?;
    markers(&output, start..*next)?;
    Ok(*next > start)
}

fn markers(output: &str, mut expected: Range<usize>) -> Result<(), String> {
    for tail in output.split("comment").skip(1) {
        let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            continue;
        }
        let id = &tail[..digits];
        let Some(want) = expected.next() else {
            return Err(format!("extra marker {id}"));
        };
        if id != want.to_string() {
            return Err(format!("expected marker {want}, found {id}"));
        }
    }
    if let Some(id) = expected.next() {
        return Err(format!("missing marker {id}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compare_exact_ids_even_across_files() {
        markers("commentary\n// comment9 // comment10\n", 9..11).unwrap();
        for output in [
            "comment9",
            "comment10 comment9",
            "comment9 comment9",
            "comment9 comment10 comment11",
            "comment1 comment2",
            "comment10 comment11",
            "comment99 comment100",
        ] {
            assert!(markers(output, 9..11).is_err(), "{output}");
        }
    }
}
