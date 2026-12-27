use super::*;

fn snapshot(root: &Path) -> Result<BTreeMap<PathBuf, Option<Vec<u8>>>> {
    let mut files = BTreeMap::new();
    let mut todo = vec![PathBuf::new()];
    while let Some(sub) = todo.pop() {
        for entry in fs::read_dir(root.join(sub))? {
            let entry = entry?;
            let path = entry.path().strip_prefix(root)?.to_owned();
            let bytes = if entry.file_type()?.is_dir() {
                todo.push(path.clone());
                None
            } else {
                Some(fs::read(entry.path())?)
            };
            files.insert(path, bytes);
        }
    }
    Ok(files)
}

pub(super) fn check(w: &Workspace<'_>, bins: &Compilers<'_>) -> Result {
    let mut names = proof_hosts(bins.full)?;
    names.push("kio-prime".into());
    let table = read(w.table("admission"))?;
    if table.lines().count() != 10 {
        return Err("expected ten admission cases".into());
    }
    let temp = tempfile::tempdir_in(w.build)?;
    let root = temp.path().join("package");
    fs::create_dir(&root)?;
    fs::create_dir(root.join("src"))?;
    let outputs = root.join("out");
    fs::write(
        root.join("app.pkg.kio"),
        format!(
            "pkg app; build {{ cache \"cache\"; {} }}; bridge {{ main; }}\n",
            targets(&names)
        ),
    )?;
    fs::write(
        root.join("src/main.kio"),
        "mod main; fn empty() -> . { () }\n",
    )?;
    let build = || {
        let mut cmd = Command::new(bins.full);
        cmd.current_dir(&root).env("KIO_DEBUG_TIMING", "build");
        cmd
    };
    success(build().arg("build"))?;
    let reference = snapshot(&outputs)?;
    for target in &names {
        for row in table.lines() {
            let fields = row.split_whitespace().collect::<Vec<_>>();
            let &[state, warm, expected] = fields.as_slice() else {
                return Err("invalid admission row".into());
            };
            let dest = outputs.join(target);
            let saved = temp.path().join("original");
            fs::rename(&dest, &saved)?;
            if state != "missing" {
                fs::create_dir(&dest)?;
            }
            if matches!(state, "matching" | "wrong" | "unmarked") {
                fs::write(dest.join("extra.bak"), "preserve if rejected")?;
            }
            if matches!(state, "matching" | "wrong") {
                let marker = if state == "matching" {
                    saved.clone()
                } else {
                    outputs.join(
                        names
                            .iter()
                            .find(|name| *name != target)
                            .ok_or("missing contrast marker")?,
                    )
                };
                fs::copy(marker.join(".kio-generated"), dest.join(".kio-generated"))?;
            }
            let before = snapshot(&outputs)?;
            let mut command = build();
            if warm == "0" {
                command.arg("--no-cache");
            }
            let out = command.args(["build", target]).output()?;
            let log = String::from_utf8(out.stdout)? + &String::from_utf8(out.stderr)?;
            let ok = if expected == "reject" {
                out.status.code() == Some(40)
                    && log.contains("without a matching")
                    && log.contains(".kio-generated")
                    && snapshot(&outputs)? == before
            } else {
                let hit = u8::from(expected == "restore");
                out.status.success()
                    && log.contains(&format!(
                        "target={target} backend={target} artifact_hit={hit} "
                    ))
                    && snapshot(&outputs)? == reference
            };
            if !ok {
                return Err(format!("{target}: {row}\n{log}").into());
            }
            fs::rename(
                &dest,
                temp.path().join(format!("result-{target}-{state}-{warm}")),
            )?;
            fs::rename(&saved, &dest)?;
        }
    }
    println!("Output admission matched on {} builds", names.len() * 10);
    Ok(())
}
