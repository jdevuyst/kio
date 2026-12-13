//! Final warning accounting for a successful compiler command.

use crate::codes::ProblemCode;
use crate::exit_code::ExitCode;
use crate::unused_code::{PackageWarning, SourceWarningSelection};
use std::fmt::{self, Write as _};
use std::io::{self, Write};
use std::path::Path;
use std::sync::Mutex;

/// The warnings a caller suppresses for one command invocation.
#[derive(Default)]
pub(crate) struct WarningPolicy {
    ignored: Vec<ProblemCode>,
}

impl WarningPolicy {
    pub(crate) fn ignore(&mut self, value: Option<&str>) -> Result<(), String> {
        let value =
            value.ok_or_else(|| "`--ignore-warning` requires a warning keyword".to_owned())?;
        let code = ProblemCode::from_keyword(value).ok_or_else(|| {
            format!(
                "unknown warning keyword `{}`. See {}",
                value.escape_debug(),
                crate::documentation_help("{base}/docs/codes/README.md")
            )
        })?;
        if !code.is_warning() {
            return Err(format!(
                "`{}` names an error; --ignore-warning takes a warning keyword",
                code.keyword()
            ));
        }
        if !self.ignored.contains(&code) {
            self.ignored.push(code);
        }
        Ok(())
    }

    /// Check, test and dependency update have only switches and positional operands.
    pub(crate) fn extract(args: &[String]) -> Result<(Self, Vec<String>), ExitCode> {
        let mut policy = Self::default();
        let mut remaining = Vec::new();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            if arg == "--ignore-warning" {
                policy
                    .ignore(args.next().map(String::as_str))
                    .map_err(|message| {
                        eprintln!("error: {message}");
                        ExitCode::Usage
                    })?;
            } else {
                remaining.push(arg.clone());
            }
        }
        Ok((policy, remaining))
    }

    pub(crate) fn source_selection(&self) -> SourceWarningSelection {
        if std::env::var_os("KIO_DEBUG_CORPUS_WARNING_REPORT").is_some()
            && std::env::var_os("KIO_DEBUG_CORPUS_WARNING_SCOPE").as_deref()
                != Some(std::ffi::OsStr::new("operational-only"))
        {
            SourceWarningSelection::ALL
        } else {
            SourceWarningSelection::for_policy(self)
        }
    }

    pub(crate) fn visible(&self, code: ProblemCode) -> bool {
        !self.ignored.contains(&code)
    }

    pub(crate) fn write(
        &self,
        output: &mut String,
        code: ProblemCode,
        message: fmt::Arguments<'_>,
    ) {
        if self.visible(code) {
            writeln!(output, "warning[{}]: {message}", code.keyword()).expect("write to string");
        }
    }
}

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

impl NativeNamingIssue {
    pub(crate) fn code(&self) -> ProblemCode {
        match self {
            Self::Import => ProblemCode::UnimportableTargetName,
            Self::Windows => ProblemCode::NonportableTargetName,
        }
    }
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

#[derive(serde::Serialize)]
struct WarningReport<'a> {
    package: &'a str,
    #[serde(serialize_with = "crate::native_path::serialize")]
    root: &'a Path,
    arguments: Option<Vec<String>>,
    warnings: &'a [PackageWarning],
    operational: &'a OperationalWarnings,
}

fn append_report(path: &Path, report: &WarningReport<'_>) -> io::Result<()> {
    // Encode the whole record before appending. Several package roots can
    // complete in parallel inside this compiler process.
    let mut data = serde_json::to_vec(report)?;
    data.push(b'\n');
    static APPEND: Mutex<()> = Mutex::new(());
    let _guard = APPEND.lock().expect("warning report writer panicked");
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(&data)
}

impl OperationalWarnings {
    pub fn write_cache_diagnostics(&self, output: &mut String, policy: &WarningPolicy) {
        for warning in &self.cache_write {
            policy.write(
                output,
                ProblemCode::CacheWriteFailed,
                format_args!("{}", warning.message),
            );
        }
    }

    pub fn emit_cache_diagnostics(&self, policy: &WarningPolicy) {
        let mut output = String::new();
        self.write_cache_diagnostics(&mut output, policy);
        eprint!("{output}");
    }

    pub fn finish(
        &self,
        package_name: &str,
        root: &Path,
        warnings: &[PackageWarning],
        deny: bool,
        policy: &WarningPolicy,
    ) -> ExitCode {
        let report = std::env::var_os("KIO_DEBUG_CORPUS_WARNING_REPORT");
        let strict = deny || report.is_some();
        if let Some(path) = report {
            let record = WarningReport {
                package: package_name,
                root,
                arguments: std::env::args_os()
                    .skip(1)
                    .map(|arg| arg.into_string().ok())
                    .collect(),
                warnings,
                operational: self,
            };
            if let Err(error) = append_report(Path::new(&path), &record) {
                eprintln!(
                    "error: cannot record corpus warnings in {}: {error}",
                    Path::new(&path).display()
                );
                return ExitCode::Internal;
            }
        }
        if strict
            && (warnings.iter().any(|w| policy.visible(w.kind.code()))
                || (policy.visible(ProblemCode::CacheWriteFailed) && !self.cache_write.is_empty())
                || self
                    .native_naming
                    .iter()
                    .any(|w| policy.visible(w.issue.code()))
                || (policy.visible(ProblemCode::NonportableOutputPath)
                    && !self.output_portability.is_empty())
                || (policy.visible(ProblemCode::UnrecordedSignatureBreak) && self.signature)
                || (policy.visible(ProblemCode::SkippedUnsupportedTarget)
                    && !self.skipped_targets.is_empty()))
        {
            ExitCode::WarningsDenied
        } else {
            ExitCode::Success
        }
    }
}
