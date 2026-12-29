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
    let cwd = env::current_dir().map_err(|e| e.to_string())?;
    // A scripted host can run the guest's tests successfully without
    // testing the separately staged interpreter.
    let loader = scope.join("loader-sources");
    let staged = loader.is_file();
    if staged {
        let private = scope
            .parent()
            .ok_or("missing private invocation directory")?;
        let private = private.canonicalize().map_err(|e| e.to_string())?;
        if !cwd
            .canonicalize()
            .map_err(|e| e.to_string())?
            .starts_with(private)
        {
            return Ok(());
        }
    }
    if status == 0
        && staged
        && copied_law(&cwd, &loader, true).map_err(|e| format!("checking loader laws: {e}"))?
    {
        fs::write(scope.join("loader-discharged"), [])
            .map_err(|e| format!("recording loader test result: {e}"))?;
    }
    if status.to_string() != expected {
        return Ok(());
    }
    if cwd == Path::new(workdir)
        || copied_law(&cwd, Path::new(sources), staged)
            .map_err(|e| format!("checking copied laws: {e}"))?
    {
        fs::write(scope.join("discharged"), [])
            .map_err(|e| format!("recording test result: {e}"))?;
    }
    Ok(())
}

fn copied_law(cwd: &Path, sources: &Path, own_modules_only: bool) -> io::Result<bool> {
    let package = crate::corpus::has_package(cwd)?;
    let roots = if own_modules_only {
        if !package {
            return Ok(false);
        }
        &["src"][..]
    } else if package {
        &["src", "deps/remapped"][..]
    } else {
        &[""][..]
    };
    for line in fs::read_to_string(sources)?.lines() {
        let source = Path::new(line);
        let Some(name) = source.file_name() else {
            continue;
        };
        // Loose templates contribute a filename. A staged module keeps its
        // whole logical path, including any dependency name.
        let relative = match crate::corpus::module_path(source)? {
            Some((root, _)) if own_modules_only && !source.starts_with(root.join("src")) => {
                continue;
            }
            Some((_, path)) => path,
            None => Path::new(name),
        };
        for root in roots {
            let copy = cwd.join(root).join(relative);
            if copy.is_file()
                && (!package || crate::corpus::module_path(&copy)? == Some((cwd, relative)))
                && fs::read(&copy)? == fs::read(source)?
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}
