use super::*;

pub(super) fn check(w: &Workspace<'_>, bins: &Compilers<'_>) -> Result {
    let cases = w.build.join("cases");
    let mut paths = fs::read_dir(&cases)?
        .map(|e| e.map(|e| e.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    paths.sort();
    if paths.is_empty() {
        return Err("empty Prime example directory".into());
    }
    let mut failures = 0;
    for path in &paths {
        let expected = read(path.join("expected.exit"))?.trim().parse::<i32>()?;
        let messages = path.join("expected.diagnostic");
        for bin in [bins.full, bins.prime] {
            let output = observe(bin, path, CHECK, expected, "", &[]).and_then(|log| {
                if messages.try_exists()?
                    && !read(&messages)?.lines().any(|line| log.contains(line))
                {
                    return Err(format!("expected diagnostic in {log}").into());
                }
                Ok(())
            });
            if let Err(err) = output {
                eprintln!("{} {}: {err}", path.display(), bin.display());
                failures += 1;
            }
        }
    }
    if failures > 0 {
        return Err(format!("{failures} failed Prime comparisons").into());
    }
    for side in ["left", "right"] {
        let dir = cases.join(format!("sum-{side}"));
        let file = dir.join("api.kio");
        let original = read(&file)?;
        for (branch, status, expected) in [
            ("selected", 0, PASS),
            ("other", 50, "fail equiv `dispatch`"),
        ] {
            let expr = read(dir.join(format!("{branch}.kio-expr")))?;
            let text = format!(
                "{original}\nhost type Opaque;\nequiv dispatch(payload: Opaque, backup: Opaque) {{ witness[Opaque](payload, backup); {expr} }}\n"
            );
            let result = bins.residual(&dir, &text, status, expected);
            fs::write(&file, &original)?;
            result?;
        }
    }
    println!(
        "Both compilers matched {} Prime examples and both branch comparisons passed",
        paths.len()
    );
    Ok(())
}
