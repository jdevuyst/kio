//! Only profiles from this run may contribute to either measurement.
use super::{Cohort, io};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};

pub(super) fn profiles(target: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    for item in fs::read_dir(target).map_err(io)? {
        let path = item.map_err(io)?.path();
        if path.extension().is_some_and(|ext| ext == "profraw") {
            let metadata = path.symlink_metadata().map_err(io)?;
            if !metadata.is_file() || metadata.len() == 0 {
                return Err(format!("invalid raw profile {}", path.display()));
            }
            files.push(path);
        }
    }
    Ok(files)
}

pub(super) fn preserve(target: &Path, out: &Path, cohort: Cohort) -> Result<Vec<PathBuf>, String> {
    let dest = out.join(format!("{}-profiles", cohort.label()));
    fs::create_dir(&dest).map_err(io)?;
    let mut copies = Vec::new();
    let prefix = format!("{}-", cohort.prefix());
    for path in profiles(target)? {
        let name = path.file_name().expect("directory entry");
        if !name.to_string_lossy().starts_with(&prefix) {
            return Err(format!(
                "unexpected profile in {} measurement: {}",
                cohort.label(),
                path.display()
            ));
        }
        let copy = dest.join(name);
        fs::copy(&path, &copy).map_err(io)?;
        copies.push(copy);
    }
    if copies.is_empty() {
        return Err(format!("missing {} profiles", cohort.label()));
    }
    Ok(copies)
}

pub(super) fn selection(log: &str, cohort: Cohort) -> Result<String, String> {
    let mut rows = BTreeMap::new();
    let mut programs = BTreeSet::new();
    let mut comparisons = BTreeSet::new();
    let mut has_success = false;
    let mut sources = BTreeSet::new();
    let mut finished = None;
    for line in log.lines() {
        if let Some((n, _)) = line
            .split_once(" checks finished, 0 failed in ")
            .or_else(|| line.split_once(" check finished, 0 failed in "))
            && let Ok(n) = n.parse::<usize>()
            && finished.replace(n).is_some()
        {
            return Err("duplicate summary in coverage log".into());
        }
        let Some(row) = line.strip_prefix("PASS ") else {
            continue;
        };
        let (id, _) = row
            .split_once(": ")
            .ok_or("malformed result in coverage log")?;
        let relative = id
            .strip_prefix(cohort.suite())
            .and_then(|s| s.strip_prefix('/'))
            .ok_or_else(|| format!("unexpected check {id}"))?;
        if rows.insert(id, line).is_some() {
            return Err(format!("repeated check {id}"));
        }
        let (name, tags) = relative.split_at(relative.find(" [").unwrap_or(relative.len()));
        if name.is_empty() {
            return Err(format!("empty case name in {id}"));
        }
        let tags = match cohort {
            Cohort::Authored if tags == " [lint]" => {
                sources.insert(name);
                continue;
            }
            Cohort::Authored => tags
                .strip_prefix(" [suite]")
                .ok_or_else(|| format!("expected a suite verdict for {id}"))?,
            Cohort::Generated(_) => tags,
        };
        if !tags.is_empty() {
            let label = tags
                .strip_prefix(" [")
                .and_then(|s| s.strip_suffix(']'))
                .ok_or_else(|| format!("malformed verdict {id}"))?;
            let verification = label.strip_prefix("verify ");
            if crate::toolchain::CATALOG
                .get(verification.unwrap_or(label))
                .is_none()
            {
                return Err(format!("unexpected host in {id}"));
            }
            if verification.is_some() {
                if !matches!(cohort, Cohort::Authored) {
                    return Err(format!("unexpected comparison in {id}"));
                }
                comparisons.insert(name);
                continue;
            }
        }
        has_success |= name.starts_with("00_success/");
        programs.insert(match cohort {
            Cohort::Authored => name,
            Cohort::Generated(_) => name.rsplit('/').next().unwrap_or_default(),
        });
    }
    if !has_success {
        return Err(format!(
            "{} has no successful programs to exercise code generation",
            cohort.suite()
        ));
    }
    if programs.is_empty() || finished != Some(rows.len()) {
        return Err(format!(
            "incomplete {} verdicts: {} rows, summary {finished:?}",
            cohort.suite(),
            rows.len()
        ));
    }
    match cohort {
        Cohort::Authored if !comparisons.is_subset(&programs) => {
            return Err("missing golden body verdict for comparison".into());
        }
        Cohort::Authored if !programs.is_subset(&sources) => {
            return Err("missing golden source verdict".into());
        }
        Cohort::Generated(count)
            if programs.len() != count
                || (0..count)
                    .any(|index| !programs.contains(format!("prog_{index:06}").as_str())) =>
        {
            return Err("generated verdicts do not cover the requested batch".into());
        }
        _ => {}
    }
    Ok(rows.values().map(|line| format!("{line}\n")).collect())
}

#[derive(Debug)]
pub(super) struct Coverage {
    sources: BTreeMap<String, u64>,
    hit: u64,
    total: u64,
}

impl std::fmt::Display for Coverage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} of {} lines ({:.4}%)",
            self.hit,
            self.total,
            self.percent()
        )
    }
}

impl Coverage {
    pub fn read(path: &Path) -> Result<Self, String> {
        let mut sources = BTreeMap::new();
        let mut hit = 0u64;
        let mut total = 0u64;
        let (mut source, mut lines, mut hits) = (None, None, None);
        for line in BufReader::new(File::open(path).map_err(io)?).lines() {
            let line = line.map_err(io)?;
            if let Some(name) = line.strip_prefix("SF:") {
                if name.is_empty() || source.replace(name.to_owned()).is_some() {
                    return Err("invalid source record in LCOV".into());
                }
            } else if let Some(value) = line.strip_prefix("LF:") {
                if lines
                    .replace(value.parse::<u64>().map_err(|_| "invalid LF")?)
                    .is_some()
                {
                    return Err("duplicate LF".into());
                }
            } else if let Some(value) = line.strip_prefix("LH:") {
                if hits
                    .replace(value.parse::<u64>().map_err(|_| "invalid LH")?)
                    .is_some()
                {
                    return Err("duplicate LH".into());
                }
            } else if line == "end_of_record" {
                let name = source.take().ok_or("missing source in LCOV")?;
                let n = lines.take().ok_or("missing LF")?;
                let h = hits.take().ok_or("missing LH")?;
                if h > n || sources.insert(name.clone(), n).is_some() {
                    return Err(format!("invalid or duplicate LCOV record for {name}"));
                }
                total = total.checked_add(n).ok_or("LCOV line count overflow")?;
                hit = hit.checked_add(h).ok_or("LCOV hit count overflow")?;
            }
        }
        if total == 0 || source.is_some() || lines.is_some() || hits.is_some() {
            return Err("empty or incomplete LCOV denominator".into());
        }
        Ok(Self {
            sources,
            hit,
            total,
        })
    }

    pub fn denominator(&self) -> String {
        self.sources
            .iter()
            .map(|(name, count)| format!("SF:{name}\tLF:{count}\n"))
            .collect()
    }

    fn percent(&self) -> f64 {
        self.hit as f64 * 100.0 / self.total as f64
    }

    pub fn delta(&self, combined: &Self, control: bool) -> Result<f64, String> {
        if self.sources != combined.sources {
            return Err("coverage denominators differ between passes".into());
        }
        if combined.hit < self.hit || (control && self.hit != combined.hit) {
            return Err("combined coverage does not preserve the golden baseline".into());
        }
        Ok(combined.percent() - self.percent())
    }
}
