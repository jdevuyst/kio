//! Require a test at the staged package or a byte-identical copy of
//! a case law. Selector coverage is still checked by the corpus audit.
use std::{env, fs, io, path::Path};

pub(super) fn observe(scope: &Path, status: i32) -> Result<(), String> {
    let inputs =
        fs::read_to_string(scope.join("inputs")).map_err(|e| format!("reading law inputs: {e}"))?;
    let mut lines = inputs.lines();
    let (Some(workdir), Some(sources), Some(expected), None) =
        (lines.next(), lines.next(), lines.next(), lines.next())
    else {
        return Err("invalid equivalence scope".into());
    };
    if status.to_string() != expected {
        return Ok(());
    }
    let cwd = env::current_dir().map_err(|e| e.to_string())?;
    if cwd == Path::new(workdir)
        || copied_law(&cwd, Path::new(sources)).map_err(|e| format!("checking copied laws: {e}"))?
    {
        fs::write(scope.join("discharged"), [])
            .map_err(|e| format!("recording test result: {e}"))?;
    }
    Ok(())
}

fn copied_law(cwd: &Path, sources: &Path) -> io::Result<bool> {
    for line in fs::read_to_string(sources)?.lines() {
        let source = Path::new(line);
        let Some(name) = source.file_name() else {
            continue;
        };
        let copy = cwd.join(name);
        if copy.is_file() && fs::read(&copy)? == fs::read(source)? {
            return Ok(true);
        }
    }
    Ok(false)
}
