//! No compiler or optional report tools are needed to check pairing.
use super::{Cohort, Coverage, compare, evidence, io};
use crate::{exec::schedule_root, scratch::Scratch};
use kio_ci_scheduler::Work;
use std::{fs, path::Path};

const GOLDENS: &str = "\
PASS goldens/00_success/a [suite] [js]: built
PASS goldens/00_success/a [lint]: checked
PASS goldens/00_success/other [lint]: checked
PASS goldens/11_error/b [suite]: kio check
PASS goldens/11_error/b [suite] [verify js]: compared
PASS goldens/11_error/b [lint]: checked
6 checks finished, 0 failed in 61.00s
";
const GENERATED: &str =
    "PASS generative-tests/00_success/prog_000000: built\n1 check finished, 0 failed in 1s\n";

fn require(ok: bool, message: &str) -> Result<(), String> {
    if ok {
        Ok(())
    } else {
        Err(format!("coverage isolation: {message}"))
    }
}

fn record(dir: &Path, source: &str, hit: u32) -> Result<Coverage, String> {
    let file = dir.join("report.lcov");
    fs::write(
        &file,
        format!("SF:{source}\nLF:10\nLH:{hit}\nend_of_record\n"),
    )
    .map_err(io)?;
    Coverage::read(&file)
}

fn paired(dir: &Path, count: usize) -> Result<(), String> {
    let target = dir.join("coverage");
    fs::create_dir_all(&target).map_err(io)?;
    let mut visits = Vec::new();
    let (_, _, delta) = compare(
        &target,
        count,
        |cohort| {
            let label = cohort.prefix();
            visits.push(label);
            let log = match cohort {
                Cohort::Authored => GOLDENS,
                Cohort::Generated(_) => GENERATED,
            };
            evidence::selection(log, cohort)?;
            fs::write(target.join(format!("{label}-0.profraw")), label).map_err(io)?;
            evidence::preserve(&target, dir, cohort)
        },
        |phase| {
            let mut inputs = evidence::profiles(&target)?
                .into_iter()
                .map(|p| fs::read_to_string(p).map_err(io))
                .collect::<Result<Vec<_>, _>>()?;
            inputs.sort();
            let mut wanted = vec!["baseline-golden"];
            if phase == "with-kio-gen" && count != 0 {
                wanted.push("with-kio-gen-gen");
            }
            require(inputs == wanted, "incorrect profile mix")?;
            record(dir, "src/lib.rs", 4 + inputs.len() as u32)
        },
    )?;
    let expected = if count == 0 {
        vec!["baseline-golden"]
    } else {
        vec!["with-kio-gen-gen", "baseline-golden"]
    };
    require(visits == expected, "unexpected test rerun")?;
    require(
        delta == if count == 0 { 0.0 } else { 10.0 },
        "unexpected coverage delta",
    )
}

pub(crate) fn self_test(root: &Path) -> Result<String, String> {
    let _work = Work::acquire(&schedule_root(root)?)?;
    let scratch = Scratch::create(root)?;
    let dir = scratch.work();
    let sentinel = dir.join("ordinary.profraw");
    fs::write(&sentinel, "untouched").map_err(io)?;
    paired(&dir.join("treatment"), 1)?;
    paired(&dir.join("control"), 0)?;
    require(
        fs::read_to_string(&sentinel).map_err(io)? == "untouched",
        "unrelated profile changed",
    )?;
    let target = dir.join("empty");
    fs::create_dir(&target).map_err(io)?;
    for cohort in [Cohort::Authored, Cohort::Generated(1)] {
        require(
            evidence::preserve(&target, &dir, cohort).is_err(),
            "accepted missing profiles",
        )?;
        require(
            evidence::selection("", cohort).is_err(),
            "accepted missing verdicts",
        )?;
    }
    let progress = "60s elapsed  5/6 done  1 active  0 queued  3s since progress  longest goldens/00_success/a [suite] [js] (20s)";
    require(
        evidence::selection(&format!("{progress}\n{GOLDENS}"), Cohort::Authored)?
            == evidence::selection(GOLDENS, Cohort::Authored)?,
        "progress changed the measured checks",
    )?;
    let literals = GOLDENS
        .replace("/a [", "/source [")
        .replace("/b [", "/full [");
    evidence::selection(&literals, Cohort::Authored)?;
    let sources_only = GOLDENS.replace("00_success/a ", "11_error/a ");
    require(
        evidence::selection(&sources_only, Cohort::Authored).is_err(),
        "counted a source check as a successful program",
    )?;
    let repeated = format!("PASS goldens/11_error/b [suite]: kio check\n{GOLDENS}");
    require(
        evidence::selection(&repeated, Cohort::Authored).is_err(),
        "accepted duplicate check",
    )?;
    require(
        evidence::selection(&GOLDENS.replace("a [lint]", "c [lint]"), Cohort::Authored).is_err(),
        "accepted a missing golden source check",
    )?;
    for replacement in ["", " [js]", " [suite] [lint]", " [suite] [verify js]"] {
        let log = GOLDENS.replace(" [suite] [js]", replacement);
        require(
            evidence::selection(&log, Cohort::Authored).is_err(),
            "accepted a missing suite body",
        )?;
    }
    let orphan = GOLDENS.replace("b [suite] [verify js]", "other [suite] [verify js]");
    require(
        evidence::selection(&orphan, Cohort::Authored).is_err(),
        "accepted a comparison without its program",
    )?;
    evidence::selection(
        &GENERATED.replace(": built", " [js]: built"),
        Cohort::Generated(1),
    )?;
    for tag in [" [lint]", " [suite]", " [verify js]"] {
        let log = GENERATED.replace(": built", &format!("{tag}: built"));
        require(
            evidence::selection(&log, Cohort::Generated(1)).is_err(),
            "accepted a source or verification result as a generated program",
        )?;
    }
    let rejected = GENERATED.replace("00_success", "11_parse_error");
    require(
        evidence::selection(&rejected, Cohort::Generated(1)).is_err(),
        "accepted a batch with only rejections",
    )?;
    require(
        evidence::selection(GENERATED, Cohort::Generated(2)).is_err(),
        "accepted an incomplete generated batch",
    )?;
    require(
        evidence::selection(
            &GENERATED.replace("1 check", "2 checks"),
            Cohort::Generated(1),
        )
        .is_err(),
        "accepted incomplete verdict log",
    )?;
    let baseline = record(&dir, "src/lib.rs", 5)?;
    require(
        baseline
            .delta(&record(&dir, "src/other.rs", 6)?, false)
            .is_err(),
        "accepted a different source set",
    )?;
    require(
        baseline
            .delta(&record(&dir, "src/lib.rs", 6)?, true)
            .is_err(),
        "accepted a nonzero control",
    )?;
    let wrong = "export RUSTFLAGS='-C instrument-coverage'\nexport LLVM_PROFILE_FILE='elsewhere/x.profraw'\nexport CARGO_LLVM_COV_TARGET_DIR='elsewhere'\n";
    require(
        super::super::Instrument::parse(wrong, &target).is_err(),
        "accepted a different coverage directory",
    )?;
    Ok(
        "coverage isolation, cohort identity, generated runs, source counts and zero control"
            .into(),
    )
}
