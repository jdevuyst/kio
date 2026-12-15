//! Keep reports for the case verdict even if a script catches a failure.
use super::option;
use std::{
    env,
    ffi::{OsStr, OsString},
    fs, io,
    path::PathBuf,
    process::Command,
};

pub(super) struct Report<'a> {
    dir: PathBuf,
    operation: &'a str,
    file: PathBuf,
    id: String,
    emitted: bool,
    raw: bool,
    deny: bool,
}

impl<'a> Report<'a> {
    pub fn start(
        op: &'a OsStr,
        args: &[OsString],
        cmd: &mut Command,
    ) -> Result<Option<Self>, String> {
        let Some(operation @ ("build" | "test" | "check")) = op.to_str() else {
            return Ok(None);
        };
        let Some(dir) = option("KIO_TEST_WARNING_DIR") else {
            return Ok(None);
        };
        let emitted = env::var_os("KIO_TEST_WARNING_INPUT").is_some_and(|s| s == "emitted-prime");
        let mut raw = false;
        let mut deny = false;
        let mut words = args.iter();
        while let Some(arg) = words.next() {
            match arg.to_str() {
                Some("-h" | "--help") => return Ok(None),
                Some("--") if operation == "build" => break,
                Some("--pkg" | "--package") if operation == "build" => {
                    words.next();
                }
                Some("--deny-warnings") if operation == "check" => deny = true,
                Some("--ignore-warning") => {
                    let warning = words.next().and_then(|w| w.to_str());
                    raw |= !emitted
                        || !matches!(
                            warning,
                            Some(
                                "unused-binding"
                                    | "unused-import"
                                    | "unused-private-declaration"
                                    | "unused-scoped-declaration"
                            )
                        );
                }
                _ => (),
            }
        }
        let (kind, scope) = if emitted {
            ("emitted", "operational-only")
        } else {
            ("report", "full")
        };
        // PID reuse must not overwrite an earlier compiler invocation.
        for n in 0u64.. {
            let id = format!("{}-{n}", std::process::id());
            let file = dir.join(format!("{kind}.{operation}.{id}"));
            match fs::File::create_new(&file) {
                Ok(_) => (),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("creating {}: {e}", file.display())),
            }
            cmd.env("KIO_DEBUG_CORPUS_WARNING_REPORT", &file)
                .env("KIO_DEBUG_CORPUS_WARNING_SCOPE", scope)
                .env_remove("KIO_TEST_WARNING_INPUT");
            return Ok(Some(Self {
                dir,
                operation,
                file,
                id: format!("{kind}-{operation}-{id}"),
                emitted,
                raw,
                deny,
            }));
        }
        unreachable!("all report identifiers exhausted")
    }

    pub fn finish(&self, status: i32) -> Result<Option<i32>, String> {
        match self.verify(status) {
            Ok(code) => Ok(Some(code)),
            Err(error) => {
                // A case may deliberately catch a compiler error. Keep
                // independent failure evidence for the final inventory.
                fs::write(
                    self.dir.join(format!("failed.{}", self.id)),
                    format!("{error}\n"),
                )
                .map_err(|e| format!("{error}\ncannot record warning failure: {e}"))?;
                eprintln!("{error}");
                Ok(None)
            }
        }
    }

    fn verify(&self, status: i32) -> Result<i32, String> {
        let case = option("KIO_TEST_WARNING_CASE").ok_or("missing warning case")?;
        if self.file.metadata().map_err(|e| e.to_string())?.len() == 0 {
            if status == 90 || status == 0 && self.emitted {
                return Err(format!(
                    "{} returned status {status} without a diagnostic report",
                    self.operation
                ));
            }
            if matches!(self.operation, "check" | "test") && matches!(status, 10..=16 | 20) {
                let current =
                    crate::diagnostics::resolve(env::current_dir().map_err(|e| e.to_string())?);
                fs::write(
                    self.dir.join(format!("invalid.{}", self.id)),
                    current.as_os_str().as_encoded_bytes(),
                )
                .map_err(|e| e.to_string())?;
            }
            return Ok(status);
        }
        if status != 0 || self.raw || case.join("expected.warnings.json").is_file() {
            let expected = crate::diagnostics::load(&case)?;
            crate::diagnostics::verify(&case, &expected, self.operation, &self.file, self.emitted)?;
            if status == 90 && !self.deny {
                return Ok(0);
            }
        }
        Ok(status)
    }
}
