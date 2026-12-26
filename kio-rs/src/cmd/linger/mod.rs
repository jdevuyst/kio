//! Opt-in reuse of saved source analysis. A session owns no paths to read,
//! command output, warning choices, or REPL bindings. Every request starts
//! with the ordinary source walk, including the manifest and dependencies.
use super::config::IdleTimeout;
use crate::{error::Error, exit_code::ExitCode, pass::parser};
use std::path::Path;

#[cfg(any(unix, windows))]
mod idle;
#[cfg(any(unix, windows))]
mod local;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Linger {
    requested: Option<IdleTimeout>,
}

impl Linger {
    pub(crate) fn extract(args: &[String]) -> Result<(Option<Self>, Vec<String>), ExitCode> {
        let mut option = None;
        let mut rest = Vec::new();
        for arg in args {
            let requested = if arg == "--linger" {
                None
            } else if let Some(value) = arg.strip_prefix("--linger=") {
                Some(value.parse().map_err(|message: &str| {
                    eprintln!("error: --linger: {message}");
                    ExitCode::Usage
                })?)
            } else {
                rest.push(arg.clone());
                continue;
            };
            if option.replace(Self { requested }).is_some() {
                eprintln!("error: specify --linger only once");
                return Err(ExitCode::Usage);
            }
        }
        Ok((option, rest))
    }

    /// A later refresh rejoins the current session without undoing a
    /// timeout change made by another invocation.
    #[cfg(feature = "repl")]
    pub(crate) fn rejoin(self) -> Self {
        Self { requested: None }
    }

    pub(crate) fn start(self, root: &Path) -> Result<Request, ExitCode> {
        #[cfg(any(unix, windows))]
        {
            local::connect(root, self.requested)
                .map(Request)
                .map_err(|failure| {
                    eprintln!("error: --linger: {failure}");
                    if failure.kind() == std::io::ErrorKind::InvalidInput {
                        ExitCode::Usage
                    } else {
                        ExitCode::Internal
                    }
                })
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = (root, self.requested);
            eprintln!("error: saved-file sessions require a local socket");
            Err(ExitCode::Usage)
        }
    }
}

/// The connection stays open until analysis finishes, including all work
/// after parsing. Dropping it releases this request's hold on the idle timer.
pub(crate) struct Request(#[cfg(any(unix, windows))] local::Connection);

impl Request {
    pub(crate) fn observe(&mut self, recorder: &crate::timing::check::Recorder) {
        #[cfg(any(unix, windows))]
        {
            self.0.timings = Some(recorder.clone());
        }
        #[cfg(not(any(unix, windows)))]
        let _ = recorder;
    }

    pub(crate) fn previous(&self) -> Option<&str> {
        #[cfg(any(unix, windows))]
        return self.0.previous();
        #[cfg(not(any(unix, windows)))]
        None
    }

    pub(crate) fn parsed(&self, package: &crate::package_collection::ParsedPackage) {
        #[cfg(any(unix, windows))]
        if package.package_file.is_some() {
            self.0
                .parsed(crate::cache::package_check::source_hash(&package.sources).as_str());
        }
        #[cfg(not(any(unix, windows)))]
        let _ = package;
    }

    pub(crate) fn parse(&self, source: &str) -> Result<parser::ModuleFile, Error> {
        #[cfg(any(unix, windows))]
        if let Some(tree) = self.0.syntax(source) {
            return parser::parse_lazy_skeleton(&tree, source.len());
        }
        parser::parse_module_file_lazy(source)
    }
}

#[cfg(any(unix, windows))]
pub(crate) fn serve() -> ExitCode {
    match local::serve() {
        Ok(()) => ExitCode::Success,
        Err(error) => {
            eprintln!("error: cannot start saved-file analysis: {error}");
            ExitCode::Internal
        }
    }
}
