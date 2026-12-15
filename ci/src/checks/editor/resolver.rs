//! Exercise the devcontainer hook with private local and Codespaces trees.
//! A forwarder may exit successfully while ignoring the install request.
use super::{Verdict, run, schedule_root};
use crate::scratch::Scratch;
use kio_ci_scheduler::Work;
use std::{fs, path::Path, process::Command};

pub(in crate::checks) fn check(root: &Path) -> Verdict {
    let scratch = Scratch::create(root)?;
    let dir = scratch.work();
    let work = Work::acquire(&schedule_root(root)?)?;
    let hooks = dir.join(".devcontainer");
    let empty = dir.join("empty");
    for folder in [&empty, &hooks] {
        fs::create_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    for file in ["find-code-cli.sh", "post-attach.sh", "refresh-kio.sh"] {
        fs::copy(root.join(".devcontainer").join(file), hooks.join(file))
            .map_err(|e| format!("staging {file}: {e}"))?;
    }

    let attach = fs::read_to_string(hooks.join("post-attach.sh")).map_err(|e| e.to_string())?;
    if !attach
        .lines()
        .filter_map(|line| line.split('#').next())
        .any(|code| code.contains("find-code-cli.sh"))
    {
        return Err("post-attach no longer uses find-code-cli.sh".into());
    }
    let home = dir.join("test home");
    let local = home.join(".vscode-server");
    let cloud = dir.join("vscode/vscode-server");
    let absent = dir.join("absent");
    let unpacking = dir.join("partial");
    let fallback = dir.join("bin");
    let local_server = local.join("bin/abc123/bin");
    let cloud_server = cloud.join("bin/linux-x64/def456/bin");
    for bin in [&local_server, &cloud_server] {
        plant(
            &bin.join("code-server"),
            "printf '%s\\n' \"$@\" > \"$HOME/installed\"",
            true,
        )?;
        plant(&bin.join("remote-cli/code"), "exit 0", true)?;
    }
    plant(
        &fallback.join("code"),
        r#"if [ "$1" = --install-extension ]; then touch "$HOME/forwarded"; fi
exit 0"#,
        true,
    )?;
    plant(
        &unpacking.join("bin/abc123/bin/code-server"),
        "exit 0",
        false,
    )?;

    let resolve = |path: &Path, roots: &[&Path], expected: Option<&Path>| {
        let mut command = Command::new("/bin/sh");
        command
            .env("PATH", path)
            .arg(hooks.join("find-code-cli.sh"))
            .args(roots);
        let result = work.output(command).map_err(|e| e.to_string())?;
        let text = result.stdout.strip_suffix(b"\n").unwrap_or(&result.stdout);
        let ok = match expected {
            Some(name) => result.status.success() && text == name.as_os_str().as_encoded_bytes(),
            None => result.status.code() == Some(1) && text.is_empty(),
        };
        if ok {
            Ok(())
        } else {
            Err(format!(
                "server resolution for {roots:?} with PATH {path:?} expected {expected:?}, got {result:?}"
            ))
        }
    };
    let server = local_server.join("code-server");
    resolve(&empty, &[&local, &absent], Some(&server))?;
    resolve(
        &empty,
        &[&absent, &cloud],
        Some(&cloud_server.join("code-server")),
    )?;
    resolve(&fallback, &[&local], Some(&server))?;
    resolve(&fallback, &[&absent], Some(Path::new("code")))?;
    resolve(&empty, &[&unpacking], None)?;
    resolve(&empty, &[&absent], None)?;

    // Keep a working code on PATH. Calling it directly would succeed
    // without ever delivering the VSIX to the server.
    let vsix = dir.join("extension under test.vsix");
    fs::write(&vsix, []).map_err(|e| e.to_string())?;
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut attach = Command::new("/bin/sh");
    attach
        .current_dir(&dir)
        .env("HOME", &home)
        .env(
            "PATH",
            std::env::join_paths(std::iter::once(fallback).chain(std::env::split_paths(&path)))
                .map_err(|e| e.to_string())?,
        )
        .env("KIO_DEVCONTAINER_VSIX", &vsix)
        .arg(hooks.join("post-attach.sh"));
    run(&work, attach, false)?;
    if home.join("forwarded").exists() {
        return Err("post-attach used the bare code forwarder".into());
    }
    let installed = fs::read(home.join("installed"))
        .map_err(|e| format!("server did not receive the install request: {e}"))?;
    if installed
        != [
            b"--install-extension\n".as_slice(),
            vsix.as_os_str().as_encoded_bytes(),
            b"\n--force\n",
        ]
        .concat()
    {
        return Err(format!(
            "wrong install request: {}",
            String::from_utf8_lossy(&installed)
        ));
    }
    Ok("local and Codespaces server selection, PATH fallback and post-attach installation".into())
}

fn plant(path: &Path, body: &str, executable: bool) -> Result<(), String> {
    fs::create_dir_all(path.parent().expect("fixture path inside scratch"))
        .and_then(|()| fs::write(path, format!("#!/bin/sh\n{body}\n")))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if executable { 0o755 } else { 0o644 };
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).map_err(|e| e.to_string())?;
    }
    #[cfg(not(unix))]
    let _ = executable;
    Ok(())
}
