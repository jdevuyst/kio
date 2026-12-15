//! A successful post-attach hook can still leave the editor without Kio.
//! Ask the same server that received the install request what it installed.
use super::{Verdict, Work, build_extension, run, schedule_root};
use crate::{
    checks::{artifact::Stage, repo},
    scratch::Scratch,
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

pub(in crate::checks) fn check(root: &Path) -> Verdict {
    let arch = match env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        arch => return Err(format!("no VS Code Server build for {arch}")),
    };
    let scratch = Scratch::create(root)?;
    let dir = scratch.work();
    let home = dir.join("home");
    let work = Work::acquire(&schedule_root(root)?)?;
    let server = server(&work, &home, arch)?;
    // vscode-e2e can be building at the same time. A second npm ci in
    // the checkout would remove its dependencies while they are in use.
    let extension = package_sources(root, &dir)?;
    build_extension(&work, &extension, &["package"])?;
    let vsix = extension.join("kio.vsix");
    if !vsix.is_file() {
        return Err("npm run package did not produce kio.vsix".into());
    }
    let mut attach = Command::new("sh");
    attach
        .current_dir(root)
        .env("HOME", &home)
        .env("KIO_DEVCONTAINER_VSIX", vsix)
        .env("KIO_DEVCONTAINER_CI", crate::checks::launcher::path()?)
        .arg(root.join(".devcontainer/post-attach.sh"));
    run(&work, attach, false)?;
    let mut list = Command::new(server);
    list.env("HOME", home).arg("--list-extensions");
    let installed = run(&work, list, false)?;
    installed_kio(&installed)
}

fn installed_kio(installed: &[u8]) -> Verdict {
    let names = String::from_utf8_lossy(installed);
    if !names
        .lines()
        .any(|line| line.eq_ignore_ascii_case("kio-lang.kio"))
    {
        return Err(format!(
            "post-attach did not install kio-lang.kio. Server extensions:\n{names}"
        ));
    }
    Ok("VS Code Server lists kio-lang.kio after post-attach".into())
}

fn package_sources(root: &Path, dir: &Path) -> Result<PathBuf, String> {
    let inputs = repo::paths(
        root,
        &[
            "--cached",
            "--others",
            "--exclude-standard",
            "--",
            "LICENSE-MIT",
            "LICENSE-APACHE",
            "tools/vscode-kio",
            "tools/textmate-kio",
            "tools/tree-sitter-kio",
        ],
    )?;
    for file in inputs {
        if file.extension().is_some_and(|ext| ext == "vsix")
            || file
                .iter()
                .any(|part| part == "node_modules" || part == ".vscode-test")
        {
            continue;
        }
        let source = root.join(&file);
        let dest = dir.join(&file);
        if !source.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
            return Err(format!(
                "expected a regular package input at {}",
                source.display()
            ));
        }
        fs::create_dir_all(dest.parent().expect("package source inside scratch"))
            .and_then(|()| fs::copy(&source, &dest))
            .map_err(|e| format!("copying {}: {e}", source.display()))?;
    }
    Ok(dir.join("tools/vscode-kio"))
}

fn server(work: &Work, home: &Path, arch: &str) -> Result<PathBuf, String> {
    let base = env::var_os("XDG_CACHE_HOME")
        .filter(|path| Path::new(path).is_absolute())
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|h| h.join(".cache")))
        .ok_or("no cache home for VS Code Server")?
        .join("kio/devcontainer");
    let dir = home.join(".vscode-server/bin/e2e");
    for path in [&dir, &base] {
        fs::create_dir_all(path).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    let archive = base.join(format!("vscode-server-linux-{arch}.tar.gz"));
    let extract = |path: &Path| {
        let mut tar = Command::new("tar");
        tar.arg("xzf")
            .arg(path)
            .arg("-C")
            .arg(&dir)
            .arg("--strip-components=1");
        run(work, tar, false)?;
        let server = dir.join("bin/code-server");
        if !server.is_file() {
            return Err(format!("{} lacks bin/code-server", path.display()));
        }
        Ok(server)
    };
    if archive.try_exists().map_err(|e| e.to_string())? {
        return extract(&archive);
    }
    // Only publish an archive after a successful extraction. Concurrent
    // checks have private downloads on the same filesystem as the cache.
    let staging = Stage::empty(base.join(format!(".download-{}-{}", arch, std::process::id())))?;
    let download = staging.0.join("server.tar.gz");
    let mut curl = Command::new("curl");
    curl.args(["-fsSL", "-o"]).arg(&download).arg(format!(
        "https://update.code.visualstudio.com/latest/server-linux-{arch}/stable"
    ));
    run(work, curl, false)?;
    let server = extract(&download)?;
    fs::rename(download, &archive).map_err(|e| format!("publishing {}: {e}", archive.display()))?;
    Ok(server)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_exact_installed_extension_counts() {
        for output in [
            "",
            "kio-lang.kio-more",
            "kio-langXkio",
            "success: kio-lang.kio",
        ] {
            assert!(installed_kio(output.as_bytes()).is_err());
        }
        installed_kio(b"other.extension\r\nKIO-LANG.KIO\r\n").unwrap();
    }
}
