//! Final warning accounting for a successful compiler command.

use crate::exit_code::ExitCode;
use crate::unused_code::PackageWarning;
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

#[derive(serde::Serialize)]
pub(crate) struct CacheWriteWarning {
    pub package: String,
    #[serde(skip)]
    pub message: String,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum NativeNamingIssue {
    Import,
    Windows,
}

#[derive(serde::Serialize)]
pub(crate) struct NativeNamingWarning {
    pub target: String,
    pub field: String,
    pub value: String,
    pub issue: NativeNamingIssue,
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct OutputPortabilityWarning {
    pub target: String,
    pub out: String,
    pub other_package: String,
    #[serde(skip)]
    pub other_root: std::path::PathBuf,
    pub other_target: String,
    pub other_out: String,
}

#[derive(Default, serde::Serialize)]
pub(crate) struct OperationalWarnings {
    pub cache_write: Vec<CacheWriteWarning>,
    pub native_naming: Vec<NativeNamingWarning>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub output_portability: Vec<OutputPortabilityWarning>,
    pub signature: bool,
    pub skipped_targets: Vec<String>,
}

impl OperationalWarnings {
    pub fn write_cache_diagnostics(&self, output: &mut String) {
        for warning in &self.cache_write {
            output.push_str(&warning.message);
            output.push('\n');
        }
    }

    pub fn emit_cache_diagnostics(&self) {
        for warning in &self.cache_write {
            eprintln!("{}", warning.message);
        }
    }

    pub fn finish(
        &self,
        package_name: &str,
        root: &Path,
        warnings: &[PackageWarning],
        deny: bool,
    ) -> ExitCode {
        let report = std::env::var_os("KIO_DEBUG_CORPUS_WARNING_REPORT");
        let strict = deny || report.is_some();
        if let Some(path) = report {
            // A single compiler process can build multiple package roots in parallel.
            // The harness gives each process a separate report.
            static APPEND: Mutex<()> = Mutex::new(());
            let arguments: Option<Vec<_>> = std::env::args_os()
                .skip(1)
                .map(|arg| arg.into_string().ok())
                .collect();
            let record = serde_json::json!({
                "package": package_name, "root": root, "arguments": arguments,
                "warnings": warnings, "operational": self
            });
            let data = format!("{record}\n");
            let _guard = APPEND.lock().expect("warning report writer panicked");
            let result = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .and_then(|mut file| file.write_all(data.as_bytes()));
            if let Err(error) = result {
                eprintln!(
                    "error: cannot record corpus warnings in {}: {error}",
                    Path::new(&path).display()
                );
                return ExitCode::Internal;
            }
        }
        if strict
            && (!warnings.is_empty()
                || !self.cache_write.is_empty()
                || !self.native_naming.is_empty()
                || !self.output_portability.is_empty()
                || self.signature
                || !self.skipped_targets.is_empty())
        {
            ExitCode::WarningsDenied
        } else {
            ExitCode::Success
        }
    }
}
