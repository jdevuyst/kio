//! One inspection of saved sources. The language services see the exact
//! text that produced the analysis, without starting a server or a worker.
use super::positions::{LineIndex, LspPosition};
use super::snapshot::{Snapshot, SnapshotIdGen};
use super::state::ServerState;
use crate::cmd::{
    check::{AnalysisFailure, LspAnalysis, analyze_saved_session},
    linger::Linger,
};
use crate::exit_code::ExitCode;
use crate::package_collection::{self, SourceOverlay};
use crate::path_display::report_path;
use lsp_types::{Position, TextDocumentIdentifier, TextDocumentPositionParams, Uri};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cursor {
    pub line: usize,
    pub column: usize,
}

impl std::str::FromStr for Cursor {
    type Err = &'static str;
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let parse = |s: &str| {
            s.parse::<usize>()
                .ok()
                .filter(|n| *n > 0 && s.bytes().all(|b| b.is_ascii_digit()))
        };
        text.split_once(':')
            .and_then(|(l, c)| {
                Some(Self {
                    line: parse(l)?,
                    column: parse(c)?,
                })
            })
            .ok_or("expected LINE:COLUMN, counting from 1, for example 12:8")
    }
}

impl Cursor {
    pub(crate) fn position(self, source: &str) -> Result<Position, String> {
        let Some(row) = source.split('\n').nth(self.line - 1) else {
            return Err(format!(
                "line {} is outside this file ({} lines)",
                self.line,
                source.split('\n').count()
            ));
        };
        let row = row.strip_suffix('\r').unwrap_or(row);
        let mut prefix = row.chars();
        let mut units = 0;
        for _ in 1..self.column {
            let Some(ch) = prefix.next() else {
                return Err(format!(
                    "column {} is outside line {}. The last cursor position is {}:{}",
                    self.column,
                    self.line,
                    self.line,
                    row.chars().count() + 1
                ));
            };
            units += ch.len_utf16();
        }
        Ok(Position::new((self.line - 1) as u32, units as u32))
    }

    /// Translate a location returned by a language service in the source
    /// that produced it. The same index serves every occurrence in the file.
    pub(crate) fn at(index: &LineIndex, pos: Position) -> Option<(Self, &str)> {
        let start = index.position_to_offset(LspPosition {
            line: pos.line,
            character: 0,
        }) as usize;
        let offset = index.position_to_offset(LspPosition {
            line: pos.line,
            character: pos.character,
        }) as usize;
        let column = index.source().get(start..offset)?.chars().count() + 1;
        let line = pos.line as usize + 1;
        let row = index
            .source()
            .get(start..)?
            .split('\n')
            .next()?
            .trim_end_matches('\r');
        Some((Self { line, column }, row))
    }
}

// Saved sources are checked in path order. A failed walk can establish
// only a prefix of the inventory, independently of the displayed file.
#[cfg(feature = "repl")]
#[derive(Eq, PartialEq)]
pub(crate) enum WalkExtent {
    Complete,
    Through {
        last: PathBuf,
        read_error: Option<String>,
    },
    Unavailable {
        path: PathBuf,
        reason: String,
    },
}

#[cfg(feature = "repl")]
impl WalkExtent {
    pub(crate) fn on_error(error: &package_collection::WalkError) -> Self {
        use package_collection::WalkError;
        match error {
            WalkError::Parse { path, .. } => Self::Through {
                last: path.clone(),
                read_error: None,
            },
            WalkError::ReadFile { path, source } => Self::Through {
                last: path.clone(),
                read_error: Some(source.to_string()),
            },
            WalkError::Io { path, source } | WalkError::CanonicalizeRoot { path, source } => {
                Self::Unavailable {
                    path: path.clone(),
                    reason: source.to_string(),
                }
            }
            WalkError::MultiplePackageFiles { .. } => Self::Complete,
        }
    }
}

pub(crate) struct Document {
    #[cfg(feature = "repl")]
    pub walk: WalkExtent,
    pub root: PathBuf,
    #[cfg(feature = "repl")]
    pub path: PathBuf,
    #[cfg(feature = "repl")]
    has_manifest: bool,
    #[cfg(feature = "repl")]
    root_matches_source: bool,
    pub uri: Uri,
    pub failure: Option<AnalysisFailure>,
    state: ServerState,
}

fn usage(message: impl std::fmt::Display) -> ExitCode {
    eprintln!("error: {message}");
    ExitCode::Usage
}

impl Document {
    fn standalone_root(path: &Path, source: &str) -> Option<PathBuf> {
        let parsed = crate::pass::parser::parse_module_file_lazy(source).ok()?;
        package_collection::source_root_from_module_path(path, &parsed.module.path).ok()
    }

    pub(crate) fn read(file: &Path, linger: Option<Linger>) -> Result<Self, ExitCode> {
        let path = super::util::source_identity(file)
            .map(|p| p.path)
            .map_err(|e| usage(format!("cannot open {}: {e}", report_path(file))))?;
        if !path.is_file()
            || !path
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(crate::file_kind::has_kio_extension)
        {
            return Err(usage(format!(
                "expected a Kio source file, got {}",
                report_path(file)
            )));
        }
        let package = package_collection::find_package_root(&path);
        #[cfg(feature = "repl")]
        let has_manifest = package.is_some();
        let root = package
            .or_else(|| {
                let source = std::fs::read_to_string(&path).ok()?;
                Self::standalone_root(&path, &source)
            })
            .unwrap_or_else(|| path.parent().expect("absolute file path").to_owned());
        let uri = super::diagnostics::path_to_uri(&path, &root).ok_or_else(|| {
            usage(format!(
                "cannot represent {} as a file URI",
                report_path(file)
            ))
        })?;
        let request = linger.map(|l| l.start(&root)).transpose()?;
        let inputs =
            package_collection::walk_inputs(&root, &SourceOverlay::empty(), request.as_ref());
        #[cfg(feature = "repl")]
        let walk = match &inputs {
            Ok(_) => WalkExtent::Complete,
            Err((error, _)) => WalkExtent::on_error(error),
        };
        let result = inputs
            .map_err(|(error, sources)| AnalysisFailure::from_walk_error(error, sources))
            .and_then(|parsed| {
                analyze_saved_session(parsed, &crate::cmd::check::LspUserMacroMemos::for_editor())
            });
        let outside = || {
            usage(format!(
                "{} is outside the sources of {}",
                report_path(file),
                report_path(&root)
            ))
        };
        let text = match &result {
            Ok(analysis) => analysis.sources.get(&path).cloned().ok_or_else(outside)?,
            Err(failure) => match failure.sources.get(&path) {
                Some(source) => source.clone(),
                None => {
                    // A parse error can leave a prefix of the inventory.
                    // A fallback read may display a later member, but must
                    // never admit an unrelated file or a saved original.
                    if package_collection::package_source_paths(&root)
                        .is_ok_and(|files| !files.contains(&path))
                    {
                        return Err(outside());
                    }
                    std::fs::read_to_string(&path)
                        .map_err(|e| usage(format!("cannot read {}: {e}", report_path(file))))?
                }
            },
        };
        // An atomic save between the header read and the walk can change
        // the inferred root even though the walk has the newest bytes.
        #[cfg(feature = "repl")]
        let root_matches_source = has_manifest
            || Self::standalone_root(&path, &text)
                .as_deref()
                .or_else(|| path.parent())
                == Some(root.as_path());
        let mut state = ServerState::for_saved_document();
        state.open(uri.clone(), text, 1);
        let failure = match result {
            Ok(analysis) => {
                let id = SnapshotIdGen::new().next();
                let snap = Snapshot::new(id, [(uri.clone(), 1)].into())
                    .with_source_paths([(uri.clone(), path.clone())].into());
                state.store_analysis(&root, snap, analysis);
                None
            }
            Err(error) => Some(error),
        };
        Ok(Self {
            #[cfg(feature = "repl")]
            walk,
            state,
            #[cfg(feature = "repl")]
            path,
            #[cfg(feature = "repl")]
            has_manifest,
            #[cfg(feature = "repl")]
            root_matches_source,
            root,
            uri,
            failure,
        })
    }

    // A new manifest above a standalone file can change its module name
    // without changing any source under the previously inferred root.
    #[cfg(feature = "repl")]
    pub(crate) fn same_package(&self) -> bool {
        self.root_matches_source
            && package_collection::find_package_root(&self.path).as_ref()
                == self.has_manifest.then_some(&self.root)
    }

    pub(crate) fn text(&self) -> &str {
        self.state
            .document(&self.uri)
            .expect("the inspected source is open")
            .text()
    }

    pub(crate) fn analysis(&self) -> Option<&LspAnalysis> {
        self.state.analysis_for_package_root(&self.root)
    }

    pub(crate) fn hover(&mut self, position: &Position) -> Option<lsp_types::Hover> {
        super::hover_at(&self.uri, position, &mut self.state)
    }

    pub(crate) fn signature(&mut self, position: Position) -> Option<lsp_types::SignatureHelp> {
        super::signature_at(
            &TextDocumentPositionParams {
                text_document: TextDocumentIdentifier {
                    uri: self.uri.clone(),
                },
                position,
            },
            Some(&self.root),
            &mut self.state,
        )
    }

    pub(crate) fn completions(&self, position: &Position) -> Option<lsp_types::CompletionList> {
        super::completion::handle_completion_request(
            &self.uri,
            position,
            Some(&self.root),
            &self.state,
            self.analysis(),
        )
        .map(|r| r.list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_requests_keep_the_provider_that_was_checked() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("pkg.pkg.kio"), "pkg pkg;\n").unwrap();
        std::fs::create_dir(root.join("src")).unwrap();
        let provider = root.join("src/provider.kio");
        let declarations = concat!(
            "mod provider; import __comptime__;\n",
            "pure fn build(ct: __Comptime__, _input: __Checked_term__) -> __Checked_term__ { __term_unit__(ct) }\n",
            "pub macro choose : (. -> .) -> . { block thunk; impl build }\n",
        );
        std::fs::write(&provider, declarations).unwrap();
        let path = root.join("src/pkg.kio");
        let source = "mod pkg; import provider { macro choose; } fn run() { choose { () } } fn bare(chosen: .) -> . { chosen }";
        std::fs::write(&path, source).unwrap();
        let mut document = Document::read(&path, None).unwrap();
        assert!(document.analysis().is_some(), "{:?}", document.failure);
        let at = |s| Position::new(0, source.rfind(s).unwrap() as u32);
        let signature = at("() }");
        let completion = at("ose {");
        let ask = |doc: &mut Document| {
            let labels = doc
                .completions(&completion)
                .unwrap()
                .items
                .into_iter()
                .map(|item| item.label)
                .collect::<Vec<_>>();
            let help = doc
                .signature(signature)
                .map(|s| s.signatures[0].label.clone());
            (labels, help)
        };
        let bare = document.completions(&at("osen }")).unwrap();
        assert!(bare.items.iter().any(|item| item.label == "chosen"));
        assert!(!bare.items.iter().any(|item| item.label == "choose"));
        let before = ask(&mut document);
        assert!(before.0.iter().any(|s| s == "choose"), "{before:?}");
        assert!(
            before.1.as_ref().is_some_and(|s| s.contains("thunk block")),
            "{before:?}"
        );
        std::fs::write(&provider, declarations.replace("choose", "other")).unwrap();
        assert_eq!(ask(&mut document), before);
        std::fs::remove_file(provider).unwrap();
        assert_eq!(ask(&mut document), before);
    }

    #[test]
    fn terminal_and_editor_positions_round_trip_across_surrogate_pairs() {
        let source = "α\r\n👤é\tname\r\n";
        let index = LineIndex::new(source);
        for (at, encoded, row) in [
            ("1:2", (0, 1), "α"),
            ("2:2", (1, 2), "👤é\tname"),
            ("2:4", (1, 4), "👤é\tname"),
            ("2:8", (1, 8), "👤é\tname"),
            ("3:1", (2, 0), ""),
        ] {
            let cursor: Cursor = at.parse().unwrap();
            let pos = cursor.position(source).unwrap();
            assert_eq!(pos, Position::new(encoded.0, encoded.1));
            assert_eq!(Cursor::at(&index, pos), Some((cursor, row)));
        }
        for at in ["1:3", "2:9", "4:1"] {
            assert!(at.parse::<Cursor>().unwrap().position(source).is_err());
        }
        for at in ["0:1", "1:0", "0", "2:-4", "3:2:1", "+2:1", "1:", "1:4 "] {
            assert!(at.parse::<Cursor>().is_err());
        }
    }
}
