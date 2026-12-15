//! Install just the manager, before resolving any language tools.
//! Check downloads and restored executables before asking for a version.
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub(super) struct Manager {
    pub version: String,
    pub platform: String,
    expected: [u8; 32],
}

impl Manager {
    pub fn load(repo: &Path) -> Result<Self, String> {
        let platform = super::recipe::platform()?;
        let dir = repo.join("tools/toolchains");
        let read =
            |file: &str| fs::read_to_string(dir.join(file)).map_err(|e| format!("{file}: {e}"));
        let version = read("mise.version")?.trim().to_owned();
        if version.split('.').count() != 3
            || version
                .split('.')
                .any(|n| n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()))
        {
            return Err("invalid mise version".into());
        }
        let pins = read("mise.sha256")?;
        let mut rows = pins
            .lines()
            .map(str::split_whitespace)
            .filter(|row| row.clone().next() == Some(&platform));
        let Some(mut row) = rows.next() else {
            return Err(format!("no verified mise bootstrap for {platform}"));
        };
        let hash = row.nth(1).unwrap_or_default();
        if rows.next().is_some()
            || row.next().is_some()
            || hash.len() != 64
            || !hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(format!("expected one mise checksum for {platform}"));
        }
        let mut expected = [0; 32];
        for (i, byte) in expected.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hash[2 * i..2 * i + 2], 16)
                .map_err(|_| "invalid mise checksum")?;
        }
        Ok(Self {
            version,
            platform,
            expected,
        })
    }

    fn verify(&self, path: &Path) -> Result<(), String> {
        let digest = checksum(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if digest != self.expected {
            return Err(format!("mise checksum mismatch at {}", path.display()));
        }
        let output = Command::new(path)
            .env("MISE_SELF_UPDATE_AVAILABLE", "0")
            .env("MISE_NO_CONFIG", "1")
            .env("MISE_OFFLINE", "1")
            .arg("--version")
            .output()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if !output.status.success()
            || String::from_utf8_lossy(&output.stdout)
                .split_whitespace()
                .next()
                != Some(&self.version)
        {
            return Err(format!(
                "expected mise {} at {}",
                self.version,
                path.display()
            ));
        }
        Ok(())
    }

    pub(super) fn installed(&self, root: &Path) -> Result<PathBuf, String> {
        let path = root
            .join("bootstrap")
            .join(&self.version)
            .join(format!("mise{}", env::consts::EXE_SUFFIX));
        if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
            return Err(format!("missing installed manager at {}", path.display()));
        }
        self.verify(&path)?;
        Ok(path)
    }

    pub(super) fn install(
        &self,
        root: &Path,
        writer: &super::store::Writer,
    ) -> Result<PathBuf, String> {
        let dir = directory(&directory(root, "bootstrap")?, &self.version)?;
        let suffix = env::consts::EXE_SUFFIX;
        let path = dir.join(format!("mise{suffix}"));
        match path.symlink_metadata() {
            Ok(metadata) if metadata.is_file() => self.verify(&path)?,
            Ok(_) => return Err(format!("expected a regular file: {}", path.display())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let url = format!(
                    "https://github.com/jdx/mise/releases/download/v{}/mise-v{}-{}{suffix}",
                    self.version, self.version, self.platform
                );
                // mise also acts as a shim. It needs its installed name
                // when we probe it before publishing the download.
                let staged = writer.staging().join(format!("mise{suffix}"));
                let file =
                    File::create_new(&staged).map_err(|e| format!("{}: {e}", staged.display()))?;
                let result = self.download(&url, file, &staged).and_then(|()| {
                    fs::rename(&staged, &path)
                        .map_err(|e| format!("cannot publish {}: {e}", path.display()))
                });
                if let Err(reason) = result {
                    if let Err(e) = fs::remove_file(&staged) {
                        return Err(format!("{reason}. Cannot remove {}: {e}", staged.display()));
                    }
                    return Err(reason);
                }
            }
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
        Ok(path)
    }

    fn download(&self, url: &str, file: File, staged: &Path) -> Result<(), String> {
        download("mise", url, file)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(staged, fs::Permissions::from_mode(0o755))
                .map_err(|e| e.to_string())?;
        }
        self.verify(staged)
    }
}

pub(super) fn download(name: &str, url: &str, file: File) -> Result<(), String> {
    let status = Command::new("curl")
        .args([
            "-q",
            "--proto",
            "=https",
            "--fail",
            "--location",
            "--silent",
            "--show-error",
            "--retry",
            "2",
            "--",
            url,
        ])
        .stdin(Stdio::null())
        .stdout(file)
        .status()
        .map_err(|e| format!("cannot download {name}: {e}"))?;
    if !status.success() {
        return Err(format!("{name} download failed ({status})"));
    }
    Ok(())
}

pub(super) fn checksum(path: &Path) -> io::Result<[u8; 32]> {
    let mut input = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 32 * 1024];
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            return Ok(hash.finalize().into());
        }
        hash.update(&buffer[..n]);
    }
}

pub(super) fn directory(parent: &Path, name: &str) -> Result<PathBuf, String> {
    let dir = parent.join(name);
    match fs::create_dir(&dir) {
        Ok(()) => Ok(dir),
        Err(e)
            if e.kind() == io::ErrorKind::AlreadyExists
                && dir.symlink_metadata().is_ok_and(|m| m.is_dir()) =>
        {
            Ok(dir)
        }
        Err(e) => Err(format!("cannot create {}: {e}", dir.display())),
    }
}

pub(super) fn bootstrap(from: &Path) -> Result<i32, String> {
    let repo = super::store::checkout(from)?;
    let manager = Manager::load(&repo)?;
    let root = super::store::resolve(&repo)?;
    eprintln!("Tool store: {}", root.display());
    let writer = super::store::Writer::acquire(&root)?;
    let path = manager.install(&root, &writer)?;
    println!("{}", path.to_str().ok_or("non-UTF-8 manager path")?);
    Ok(0)
}
