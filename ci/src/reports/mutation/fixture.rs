//! Exercise the offline evidence reader with two independent shards.
//! Construct the expected partition and outcome hashes without the writer.
use super::evidence::{blob, validate};
use crate::{exec::schedule_root, scratch::Scratch};
use kio_ci_scheduler::Work;
use std::{fs, path::Path};

const A: &str = "src/normalization.rs:1: replace +";
const B: &str = "src/normalization.rs:2: replace -";
const C: &str = "src/normalization.rs:3: replace ==";
const D: &str = "src/normalization.rs:4: replace !=";

fn put(dir: &Path, name: &str, contents: &str) -> Result<(), String> {
    fs::write(dir.join(name), contents).map_err(|e| format!("cannot create {name}: {e}"))
}

pub(crate) fn self_test(root: &Path) -> Result<String, String> {
    let _work = Work::acquire(&schedule_root(root)?)?;
    let scratch = Scratch::create(root)?;
    let dir = scratch.work();
    let manifest = dir.join("manifest");
    let outputs = [dir.join("first"), dir.join("second")];
    let first = outputs[0].join("mutants.out");
    let second = outputs[1].join("mutants.out");
    for path in [&manifest, &first, &second] {
        fs::create_dir_all(path).map_err(|e| e.to_string())?;
    }
    let text = format!("{A}\n{B}\n{C}\n{D}\n");
    let json = format!("[\"{A}\",\"{B}\",\"{C}\",\"{D}\"]\n");
    put(&manifest, "manifest.txt", &text)?;
    put(&manifest, "manifest.json", &json)?;
    let common = format!(
        "schema=1\ncommit=sample\ncargo_mutants_version=fixture\nconfig_blob=config\nsource_blob=source\nfeatures=default\nmanifest_blob={}\nmanifest_json_blob={}\ncount=4\n",
        blob(root, text.as_bytes())?,
        blob(root, json.as_bytes())?
    );
    put(&manifest, "metadata", &common)?;
    let receipt = "equiv-shard.meta";
    for (index, path, selected, caught, missed, timeout, unviable, status, triage) in [
        (
            0,
            &first,
            format!("{A}\n{C}\n"),
            format!("{A}\n"),
            format!("{C}\n"),
            String::new(),
            String::new(),
            2,
            format!("equivalent\t{C}\tconstant branch\n"),
        ),
        (
            1,
            &second,
            format!("{B}\n{D}\n"),
            String::new(),
            String::new(),
            format!("{B}\n"),
            format!("{D}\n"),
            3,
            format!("equivalent\t{B}\tbounded input\nequivalent\t{D}\tunreachable\n"),
        ),
    ] {
        for (file, value) in [
            ("selection.txt", &selected),
            ("caught.txt", &caught),
            ("missed.txt", &missed),
            ("timeout.txt", &timeout),
            ("unviable.txt", &unviable),
            ("triage.tsv", &triage),
        ] {
            put(path, file, value)?;
        }
        let data = format!(
            "[caught]\n{caught}[missed]\n{missed}[timeout]\n{timeout}[unviable]\n{unviable}"
        );
        let hash = blob(root, data.as_bytes())?;
        put(
            path,
            receipt,
            &format!(
                "{common}shard={index}/2\ncommand_status={status}\nrun_complete=1\noutcomes_blob={hash}\n"
            ),
        )?;
    }
    let check = || validate(root, &manifest, &outputs);
    let control = || match check()? {
        0 => Ok(()),
        n => Err(format!("unexpected validation status {n}")),
    };
    control()?;
    if validate(root, &manifest, &outputs[..1]).is_ok()
        || validate(root, &manifest, &[outputs[0].clone(), outputs[0].clone()]).is_ok()
    {
        return Err("the validator accepted an incomplete partition".into());
    }
    let probe = |dir: &Path,
                 file: &str,
                 replacement: Option<&str>,
                 expected: Option<i32>|
     -> Result<(), String> {
        let path = dir.join(file);
        let saved = super::read(&path)?;
        if Some(saved.as_str()) == replacement {
            return Err(format!("ineffective mutation of {file}"));
        }
        if let Some(value) = replacement {
            put(dir, file, value)?;
        } else {
            fs::remove_file(&path).map_err(|e| e.to_string())?;
        }
        let verdict = check();
        put(dir, file, &saved)?;
        control()?;
        if verdict.as_ref().ok().copied() != expected {
            return Err(format!(
                "unexpected validation result for modified {file}: {verdict:?}"
            ));
        }
        Ok(())
    };
    let meta = super::read(&first.join(receipt))?;
    for (key, value) in [
        ("commit=sample", "commit=other"),
        ("command_status=2", "command_status=0"),
        ("run_complete=1", "run_complete=0"),
        ("shard=0/2", "shard=00/2"),
        ("schema=1", "schema=1\nschema=1"),
    ] {
        probe(&first, receipt, Some(&meta.replace(key, value)), None)?;
    }
    for bad in [
        format!("{A}\n"),
        format!("{A}\n{A}\n"),
        format!("{C}\n{A}\n"),
        format!("{A}\nforeign\n"),
    ] {
        probe(&first, "selection.txt", Some(&bad), None)?;
    }
    probe(&manifest, "manifest.json", None, None)?;
    probe(&manifest, "manifest.json", Some("[]"), None)?;
    probe(&first, "triage.tsv", None, None)?;
    probe(&first, "triage.tsv", Some(""), None)?;
    probe(
        &first,
        "triage.tsv",
        Some(&format!("equivalent\t{C}\t \n")),
        None,
    )?;
    for kind in ["test-gap", "unresolved"] {
        probe(
            &first,
            "triage.tsv",
            Some(&format!("{kind}\t{C}\texamine inputs\n")),
            Some(3),
        )?;
    }
    // Swapping categories preserves the union. The receipt must catch it.
    put(&first, "caught.txt", &format!("{C}\n"))?;
    put(&first, "missed.txt", &format!("{A}\n"))?;
    put(
        &first,
        "triage.tsv",
        &format!("equivalent\t{A}\tconstant branch\n"),
    )?;
    if check().is_ok() {
        return Err("changed outcome categories were accepted".into());
    }
    Ok("verified selection, receipts, outcome categories and triage".into())
}
