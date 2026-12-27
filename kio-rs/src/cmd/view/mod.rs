//! Read a saved file once or follow it in the terminal. The REPL supplies
//! an already checked, fixed document to the same display code.
mod page;
mod screen;

use super::{linger::Linger, query::describe};
use crate::{
    diagnostic::printable,
    exit_code::ExitCode,
    lsp::saved::{Cursor, Document, WalkExtent},
    path_display::report_path,
    repl_core::highlight::Palette,
};
use page::Page;
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};

const HELP: &str = "Usage: kio view [-P] [--linger[=DURATION]] <file.kio> [<line>:<column>]

Read a saved source file with line numbers and diagnostics. In a terminal,
move the cursor to see the type and documentation. Saved changes refresh
the file and its analysis together. Lines and columns start at 1.

  Arrows, hjkl   Move the cursor        Space, b     Page down or up
  g, G           First or last line    /            Search
  n, N           Next or previous hit  ], [         Next or previous diagnostic
  Tab            Toggle details        q            Quit

Options:
  -P                   Print once without opening the viewer (automatic in pipes)
  --linger[=DURATION]  Reuse analysis of saved files
  -h, --help           Show this help and exit

Example:
  kio view orders.kio 12:8

Exit codes (per {base}/specs/exit-codes.md): 0 if the last check shown
succeeded. A failed check returns its own status, including 11–16 for
source errors, 20 for bridge errors and 30 for dependency errors.
Invalid arguments, files or positions return 2. Display and internal
errors return 1.

See {base}/specs/cli.md#kio-view for full command behavior.";

pub(crate) fn run(args: &[String]) -> ExitCode {
    if args.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) {
        crate::help::print(HELP, false);
        return ExitCode::Success;
    }
    let (linger, args) = match Linger::extract(args) {
        Ok(args) => args,
        Err(status) => return status,
    };
    let mut unpaged = false;
    let mut rest = vec![];
    for arg in &args {
        if arg == "-P" && !unpaged {
            unpaged = true;
        } else if arg.starts_with('-') {
            eprintln!("error: unknown or repeated option {arg:?}. See 'kio view --help'.");
            return ExitCode::Usage;
        } else {
            rest.push(arg.as_str());
        }
    }
    let (file, at) = match rest.as_slice() {
        [file] => (*file, None),
        [file, at] => match at.parse::<Cursor>() {
            Ok(at) => (*file, Some(at)),
            Err(msg) => {
                eprintln!("error: {at:?}: {msg}");
                return ExitCode::Usage;
            }
        },
        _ => {
            eprintln!(
                "error: expected a source file and an optional position, for example 'kio view orders.kio 12:8'"
            );
            return ExitCode::Usage;
        }
    };
    let file = Path::new(file);
    let live = !unpaged && interactive();
    let mut reading = match Reading::open(file, linger, live) {
        Ok(r) => r,
        Err(code) => return code,
    };
    let at = at.unwrap_or(Cursor { line: 1, column: 1 });
    if let Err(message) = at.position(reading.doc.text()) {
        eprintln!("error: {}: {message}", report_path(file));
        return ExitCode::Usage;
    }
    let result = if live {
        screen::run(&mut reading, at)
    } else {
        print(&reading.page)
    };
    if let Err(err) = result
        && err.kind() != io::ErrorKind::BrokenPipe
    {
        eprintln!("error: cannot display {}: {err}", report_path(file));
        return ExitCode::Internal;
    }
    reading
        .doc
        .failure
        .as_ref()
        .map_or(ExitCode::Success, |f| f.primary_error().error.exit_code())
}

fn interactive() -> bool {
    io::stdin().is_terminal()
        && io::stdout().is_terminal()
        && std::env::var_os("TERM").as_deref() != Some(std::ffi::OsStr::new("dumb"))
}

fn print(page: &Page) -> io::Result<()> {
    page.print(&mut io::stdout().lock(), Palette::detect())
}

/// The terminal never owns the checked workspace. A reload replaces the
/// page and its answers together, or closes the view if the file is gone.
trait Source {
    fn page(&self) -> &Page;
    fn details(&mut self, at: Cursor) -> Option<String>;
    fn refresh(&mut self) -> io::Result<bool> {
        Ok(false)
    }
}

struct Reading {
    file: PathBuf,
    linger: Option<Linger>,
    doc: Document,
    page: Page,
    observed: Option<Inventory>,
    outputs: Vec<OutputWatch>,
}

// A symlink can join or separate two outputs without changing a source
// file. Keep the declarations from the checked text. Polling only needs
// to repeat the same read-only path checks as a fresh package load.
struct OutputWatch {
    build: crate::ast::BuildBlock,
    problem: Option<(crate::span::Span, String)>,
}

impl OutputWatch {
    fn changed(&self, root: &Path) -> bool {
        crate::output_layout::Layout::check(root, &self.build).err() != self.problem
    }
}

// Track contents even when a save preserves length and modification time.
// Check the observed files before each refresh, including known dependencies
// outside the source root. An edit while checking triggers another refresh.
type Inventory = std::collections::BTreeMap<PathBuf, Result<blake3::Hash, String>>;
type Scan = Result<Inventory, crate::package_collection::WalkError>;
fn inventory(root: &Path, extra: impl Iterator<Item = PathBuf>) -> Scan {
    let paths = crate::package_collection::package_source_paths(root)?;
    Ok(paths
        .into_iter()
        .chain(extra)
        .map(|path| {
            let hash = std::fs::read_to_string(&path)
                .map(|text| blake3::hash(text.as_bytes()))
                .map_err(|error| error.to_string());
            (path, hash)
        })
        .collect())
}

impl Reading {
    fn open(file: &Path, linger: Option<Linger>, live: bool) -> Result<Self, ExitCode> {
        let doc = Document::read(file, linger)?;
        let page = Page::saved(&doc, report_path(file));
        let (observed, outputs) = if live {
            Self::checked(&doc)
        } else {
            (None, Vec::new())
        };
        Ok(Self {
            file: file.to_owned(),
            linger: linger.map(Linger::rejoin),
            doc,
            page,
            observed,
            outputs,
        })
    }

    fn checked(doc: &Document) -> (Option<Inventory>, Vec<OutputWatch>) {
        let sources = doc
            .analysis()
            .map(|a| &a.sources)
            .or_else(|| doc.failure.as_ref().map(|f| f.sources.as_ref()));
        let mut observed = Inventory::new();
        let mut outputs = Vec::new();
        for (path, text) in sources.into_iter().flatten() {
            observed.insert(path.clone(), Ok(blake3::hash(text.as_bytes())));
            if path.parent() == Some(doc.root.as_path())
                && path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(crate::file_kind::is_package_file)
                && let Ok(entry) = crate::package_collection::parse_package_manifest(path, text)
                && let Some(build) = entry.package_file.build
            {
                // This manifest parsed. A parse error reported on it by the
                // walk records its layout at check time. Resampling here
                // could hide a repair made before the first poll.
                let problem = doc.failure.as_ref().and_then(|failure| {
                    let error = failure.primary_error();
                    match &error.error {
                        crate::error::Error::Parse(diag) if error.file_path == *path => {
                            Some((diag.span, diag.message.clone()))
                        }
                        _ => None,
                    }
                });
                outputs.push(OutputWatch { build, problem });
            }
        }
        match &doc.walk {
            WalkExtent::Unavailable { .. } => return (None, outputs),
            WalkExtent::Through {
                last,
                read_error: Some(error),
            } => {
                observed.insert(last.clone(), Err(error.clone()));
            }
            _ => {}
        }
        // A fallback read supplies display text. It must not overwrite
        // a read error that still needs a successful package check.
        observed
            .entry(doc.path.clone())
            .or_insert_with(|| Ok(blake3::hash(doc.text().as_bytes())));
        (Some(observed), outputs)
    }

    fn refresh_from(&mut self, same: bool, scan: Scan) -> io::Result<bool> {
        if same {
            let unchanged = match scan {
                Err(error) => {
                    WalkExtent::on_error(&error) == self.doc.walk
                        && std::fs::read(&self.doc.path)? == self.doc.text().as_bytes()
                }
                Ok(mut files) => {
                    if let WalkExtent::Through { last, .. } = &self.doc.walk {
                        files.retain(|path, _| path <= last || *path == self.doc.path);
                    }
                    self.observed.as_ref() == Some(&files)
                        && !self
                            .outputs
                            .iter()
                            .any(|watch| watch.changed(&self.doc.root))
                }
            };
            if unchanged {
                return Ok(false);
            }
        }
        // The file set can change between polling and checking. A file
        // missing from the check must stay missing from the new inventory,
        // so restoring it byte-for-byte still triggers a refresh.
        *self = Self::open(&self.file, self.linger, true)
            .map_err(|_| io::Error::other("cannot reopen the saved file"))?;
        Ok(true)
    }
}

impl Source for Reading {
    fn page(&self) -> &Page {
        &self.page
    }
    fn details(&mut self, at: Cursor) -> Option<String> {
        let pos = at.position(self.doc.text()).ok()?;
        describe(&mut self.doc, &pos).map(|text| printable(&text))
    }
    fn refresh(&mut self) -> io::Result<bool> {
        let path = lsp::util::source_identity(&self.file)?.path;
        let same = path == self.doc.path && self.doc.same_package();
        let observed = inventory(
            &self.doc.root,
            self.observed
                .iter()
                .flat_map(|map| map.keys())
                .filter(|p| !p.starts_with(&self.doc.root))
                .cloned(),
        );
        self.refresh_from(same, observed)
    }
}

use crate::lsp::{
    self,
    positions::{LineIndex, LspPosition},
};
use crate::repl_core::{commands::ViewTarget, session::Session};

// The checked program can be older than the on-disk file. Keep its source
// and cursor mapping for the duration of this visit, including scratch.
struct Visit<'a> {
    session: &'a Session,
    target: ViewTarget,
    page: Page,
}

impl Source for Visit<'_> {
    fn page(&self) -> &Page {
        &self.page
    }
    fn details(&mut self, at: Cursor) -> Option<String> {
        let file = self.target.path.as_ref()?;
        let session = if self.target.scratch && self.session.current() == Some(&self.target.name) {
            self.session.helpers().unwrap_or(self.session)
        } else {
            self.session
        };
        let analysis = session.analysis()?;
        let source = analysis.sources.get(file)?;
        let root = session.package_root();
        let mut original = None;
        let uri = lsp::diagnostics::path_to_uri(file, root)?;
        let mut pos = at.position(&self.target.text).ok()?;
        if self.target.scratch {
            let offset = LineIndex::new(&self.target.text).position_to_offset(LspPosition {
                line: pos.line,
                character: pos.character,
            });
            let checked = session.checked_scratch_offset(offset as usize)?;
            if let Some(binder) = session.scratch_binder_at(checked)
                && let crate::pass::typecheck_full::ResolvedBinder::Fn { module_path, name } =
                    binder
                && let Some(binding) = session
                    .binding_signature(module_path, name)
                    .or_else(|| self.session.binding_signature(module_path, name))
            {
                return Some(printable(binding));
            }
            // Checking a helper grants it access to private declarations.
            // Read each provider's signature from its original snapshot.
            if let Some(saved) = self.session.analysis() {
                let site = session
                    .scratch_binder_at(checked)
                    .and_then(|binder| saved.position_index.declaration_site(binder))
                    .or_else(|| {
                        let owner = analysis.file_to_module.get(file)?;
                        let literal = analysis.import_aliases.literal_at(owner, checked)?;
                        let span = saved.import_aliases.literal_declaration(literal)?;
                        Some((literal.provider.as_str(), span))
                    });
                if let Some((module, span)) = site
                    && let Some(path) = self.session.module_file(module)
                    && let Some(source) = saved.sources.get(&path)
                {
                    let index = LineIndex::new(source);
                    original = Some(match self.session.module(module) {
                        Some(loaded) => lsp::docs::doc_hover_at_with_module(
                            source,
                            &loaded.module,
                            span.start,
                            &index,
                        ),
                        None => lsp::docs::doc_hover_at(source, span.start, &index),
                    });
                }
            }
            let encoded = LineIndex::new(source).to_position(checked);
            pos = lsp_types::Position::new(encoded.line, encoded.character);
        }
        let hover = lsp::hover::handle_hover_with_declarations(
            &uri,
            &pos,
            analysis,
            None,
            true,
            self.session.analysis(),
        );
        let result = if let Some(signature) = original {
            super::query::describe_with(hover, || signature)
        } else {
            super::query::describe_checked(analysis, &uri, root, &pos, hover)
        };
        result.map(|s| printable(&s))
    }
}

pub(crate) fn from_prompt(session: &Session, target: ViewTarget) -> io::Result<()> {
    let mut page = Page::new(target.name.clone(), &target.text);
    if !target.scratch
        && let (Some(analysis), Some(path)) = (session.analysis(), target.path.as_ref())
    {
        page.warnings(analysis, path);
    }
    if !interactive() {
        return print(&page);
    }
    let index = LineIndex::new(&target.text);
    let pos = index.to_position(target.offset as u32);
    let at = Cursor::at(&index, lsp_types::Position::new(pos.line, pos.character))
        .expect("checked declaration starts in the selected source")
        .0;
    screen::run(
        &mut Visit {
            session,
            target,
            page,
        },
        at,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn adding_a_package_above_a_standalone_module_changes_its_expected_name() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let items = root.join("src/items");
        fs::create_dir_all(&items).unwrap();
        let file = items.join("line.kio");
        fs::write(&file, "mod line;\n\npub pure fn amount() -> . { () }\n").unwrap();
        let mut reading = Reading::open(&file, None, true).unwrap();
        assert_eq!(reading.doc.root, items);
        assert!(reading.page.notes.is_empty());
        assert!(!reading.refresh().unwrap());

        let manifest = root.join("shop.pkg.kio");
        fs::write(&manifest, "pkg shop;\n").unwrap();
        assert!(reading.refresh().unwrap());
        assert_eq!(reading.doc.root, root);
        assert!(
            reading
                .page
                .notes
                .iter()
                .any(|n| n.message.contains("items/line"))
        );
        assert!(!reading.refresh().unwrap());

        fs::remove_file(manifest).unwrap();
        assert!(reading.refresh().unwrap());
        assert_eq!(reading.doc.root, items);
        assert!(reading.page.notes.is_empty());
        assert!(!reading.refresh().unwrap());
    }

    #[test]
    fn a_failed_directory_scan_still_tracks_the_open_file_without_reloading_every_tick() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pkg.kio");
        fs::write(&path, "mod ;").unwrap();
        let mut reading = Reading::open(&path, None, true).unwrap();
        assert!(reading.doc.failure.is_some());

        // Model directory discovery failing while the selected file can
        // still be opened. This also works with elevated test permissions.
        let failure = |name: &str| crate::package_collection::WalkError::Io {
            path: dir.path().join(name),
            source: io::ErrorKind::PermissionDenied.into(),
        };
        let block = |r: &mut Reading| {
            r.doc.walk = WalkExtent::on_error(&failure("a"));
            r.observed = Reading::checked(&r.doc).0;
        };
        block(&mut reading);
        assert!(!reading.refresh_from(true, Err(failure("a"))).unwrap());
        assert!(reading.refresh_from(true, Err(failure("b"))).unwrap());
        block(&mut reading);
        fs::write(&path, "mod ; // still bad").unwrap();
        assert!(reading.refresh_from(true, Err(failure("a"))).unwrap());
        assert!(reading.doc.text().contains("bad"));
        assert!(!reading.refresh().unwrap());
        block(&mut reading);
        assert!(reading.refresh().unwrap());
        assert!(!reading.refresh().unwrap());
    }

    #[test]
    fn restored_import_refreshes_even_when_its_text_matches_the_previous_scan() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("src")).unwrap();
        let path = dir.path().join("src/main.kio");
        let imported = dir.path().join("src/rates.kio");
        let rates = "mod rates; pub pure fn currency() -> . { () }";
        fs::write(dir.path().join("shop.pkg.kio"), "pkg shop; bridge { main }").unwrap();
        fs::write(
            &path,
            "mod main; import rates as r; pub pure fn invoice() -> . { r.currency() }",
        )
        .unwrap();
        fs::write(&imported, rates).unwrap();
        let mut reading = Reading::open(&path, None, true).unwrap();
        assert!(reading.doc.analysis().is_some());
        fs::write(&path, format!("{} // saved", reading.doc.text())).unwrap();
        let scanned = inventory(&reading.doc.root, std::iter::empty());
        fs::remove_file(&imported).unwrap();
        assert!(reading.refresh_from(true, scanned).unwrap());
        assert!(reading.doc.failure.is_some());
        fs::write(&imported, rates).unwrap();
        assert!(reading.refresh().unwrap());
        assert!(reading.doc.analysis().is_some());
        assert!(!reading.refresh().unwrap());
    }

    #[test]
    fn an_earlier_error_restored_before_the_next_poll_is_seen_again() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("src")).unwrap();
        let root = dir.path().canonicalize().unwrap();
        let path = root.join("src/main.kio");
        let first = root.join("src/aaa.kio");
        let later = root.join("src/bbb.kio");
        fs::write(root.join("shop.pkg.kio"), "pkg shop;").unwrap();
        fs::write(&path, "mod main;").unwrap();
        fs::write(&first, "mod ;").unwrap();
        fs::write(&later, "mod ;").unwrap();
        let mut reading = Reading::open(&path, None, true).unwrap();
        let first_error = |r: &Reading| {
            r.doc
                .failure
                .as_ref()
                .unwrap()
                .primary_error()
                .file_path
                .clone()
        };
        assert_eq!(first_error(&reading), first);
        fs::write(&path, "mod main; // saved").unwrap();
        let scanned = inventory(&root, std::iter::empty());
        fs::remove_file(&first).unwrap();
        assert!(reading.refresh_from(true, scanned).unwrap());
        assert_eq!(first_error(&reading), later);
        fs::write(&first, "mod ;").unwrap();
        assert!(reading.refresh().unwrap());
        assert_eq!(first_error(&reading), first);
        assert!(!reading.refresh().unwrap());
    }

    #[test]
    fn displaying_the_file_after_a_read_error_does_not_hide_its_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap().join("pkg.kio");
        fs::write(&path, "mod pkg;").unwrap();
        let (opened, attempts) =
            crate::package_collection::import_grammar_with_denied_reads([path.clone()], || {
                Reading::open(&path, None, true)
            });
        assert_eq!(attempts, [path]);
        let mut reading = opened.unwrap();
        assert!(reading.doc.failure.is_some());
        assert_eq!(reading.doc.text(), "mod pkg;");
        assert!(reading.refresh().unwrap());
        assert!(reading.doc.analysis().is_some());
        assert!(!reading.refresh().unwrap());
    }

    #[test]
    fn invalid_utf8_in_another_file_is_quiet_until_repaired() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("main.kio");
        let other = dir.path().join("other.kio");
        fs::write(&path, "mod main;").unwrap();
        fs::write(&other, [0xff]).unwrap();
        let other = other.canonicalize().unwrap();
        let (opened, attempts) =
            crate::package_collection::import_grammar_with_denied_reads([other.clone()], || {
                Reading::open(&path, None, true)
            });
        assert_eq!(attempts, std::slice::from_ref(&other));
        let mut reading = opened.unwrap();
        assert!(reading.doc.failure.is_some());
        // A permission error gives way to invalid UTF-8, then stays put.
        assert!(reading.refresh().unwrap());
        assert!(reading.doc.failure.is_some());
        assert!(!reading.refresh().unwrap());
        fs::write(&other, "mod other;").unwrap();
        assert!(reading.refresh().unwrap());
        assert!(reading.doc.analysis().is_some());
        assert!(!reading.refresh().unwrap());
    }

    #[test]
    fn checked_text_wins_when_a_save_is_reverted_during_refresh() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pkg.kio");
        fs::write(&path, "mod pkg;").unwrap();
        let mut reading = Reading::open(&path, None, true).unwrap();
        let original = inventory(&reading.doc.root, std::iter::empty());
        fs::write(&path, "mod ;").unwrap();
        // Force reopening after a scan of the original bytes.
        reading.observed = None;
        assert!(reading.refresh_from(true, original).unwrap());
        assert!(reading.doc.failure.is_some());
        fs::write(&path, "mod pkg;").unwrap();
        assert!(reading.refresh().unwrap());
        assert!(reading.doc.analysis().is_some());
        assert!(!reading.refresh().unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn changing_only_an_output_symlink_updates_and_clears_layout_errors() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let manifest = root.join("pkg.pkg.kio");
        fs::write(
            &manifest,
            r#"pkg pkg;
build {
    target js { out "out/js/"; };
    target rust { out "out/rs/"; }
}
"#,
        )
        .unwrap();
        fs::write(root.join("pkg.kio"), "mod pkg; pub fn run() { () }").unwrap();
        fs::create_dir_all(root.join("out/js")).unwrap();
        let mut reading = Reading::open(&manifest, None, true).unwrap();
        assert!(reading.doc.analysis().is_some());
        assert!(!reading.refresh().unwrap());

        let alias = root.join("out/rs");
        std::os::unix::fs::symlink("js", &alias).unwrap();
        assert!(reading.refresh().unwrap());
        assert!(reading.doc.analysis().is_none());
        assert!(
            reading
                .page
                .notes
                .iter()
                .any(|note| note.message.contains("conflicting output directories"))
        );
        assert!(!reading.refresh().unwrap());

        fs::remove_file(alias).unwrap();
        // A repair between checking the manifest and displaying the error
        // must still be visible at the next poll.
        let (_, watches) = Reading::checked(&reading.doc);
        assert!(watches.iter().any(|watch| watch.changed(&reading.doc.root)));
        assert!(reading.refresh().unwrap());
        assert!(reading.doc.analysis().is_some());
        assert!(reading.page.notes.is_empty());
        assert!(!reading.refresh().unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn only_reached_manifests_can_change_the_first_error() {
        for (pkg, reached) in [("zzz", false), ("aaa", true)] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let manifest = root.join(format!("{pkg}.pkg.kio"));
            fs::write(
                &manifest,
                format!(
                    r#"pkg {pkg};
build {{ target js {{ out "out/js/"; }}; target rust {{ out "out/rs/"; }} }}
"#
                ),
            )
            .unwrap();
            fs::create_dir(root.join("src")).unwrap();
            let broken = root.join("src/broken.kio");
            fs::write(&broken, "mod broken; fn bad( {").unwrap();
            fs::create_dir_all(root.join("out/js")).unwrap();
            let mut reading = Reading::open(&manifest, None, true).unwrap();
            assert!(reading.doc.failure.is_some());
            assert!(!reading.refresh().unwrap());
            std::os::unix::fs::symlink("js", root.join("out/rs")).unwrap();
            assert_eq!(reading.refresh().unwrap(), reached, "{pkg}");
            assert_eq!(
                reading
                    .page
                    .notes
                    .iter()
                    .any(|note| note.message.contains("conflicting output directories")),
                reached
            );
            assert!(!reading.refresh().unwrap());
        }
    }

    #[test]
    fn macro_details_show_the_result_and_documentation_once() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("src")).unwrap();
        let path = dir.path().join("src/main.kio");
        fs::write(dir.path().join("shop.pkg.kio"), "pkg shop; bridge { main }").unwrap();
        fs::write(dir.path().join("src/helpers.kio"), concat!(
            "mod helpers;\nimport __comptime__;\n",
            "pure fn expand(_ct: __Comptime__, _ty: __Type__, x: __Checked_term__) -> __Checked_term__ { x }\n",
            "/// Return the input.\n",
            "pub macro keep : [A] A -> A { impl expand }\n",
        )).unwrap();
        let call = "pub fn run() { keep(()) }";
        fs::write(
            &path,
            format!("mod main;\nimport helpers {{ macro keep }}\n{call}\n"),
        )
        .unwrap();
        let mut source = Reading::open(&path, None, true).unwrap();
        let text = source
            .details(Cursor {
                line: 3,
                column: call.find("keep").unwrap() + 1,
            })
            .unwrap();
        assert!(text.contains("Result: `.`"), "{text}");
        assert_eq!(text.matches("macro keep").count(), 1, "{text}");
        assert_eq!(text.matches("Return the input.").count(), 1, "{text}");
    }

    #[test]
    fn nominal_hover_keeps_the_definition_and_its_documentation() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("src")).unwrap();
        let path = dir.path().join("src/main.kio");
        fs::write(
            dir.path().join("shop.pkg.kio"),
            "pkg shop; bridge { main; helpers }",
        )
        .unwrap();
        fs::write(
            dir.path().join("src/helpers.kio"),
            "mod helpers;\n/// A pair of units.\npub type Pair = . & .;\n",
        )
        .unwrap();
        let call = "pub fn take(p: Pair) -> Pair { p }";
        fs::write(
            &path,
            format!("mod main;\nimport helpers {{ type Pair }}\n{call}\n"),
        )
        .unwrap();
        let mut source = Reading::open(&path, None, true).unwrap();
        let text = source
            .details(Cursor {
                line: 3,
                column: call.find("Pair").unwrap() + 1,
            })
            .unwrap();
        assert!(
            text.contains("type Pair = . & .;") && text.contains("A pair of units."),
            "{text}"
        );
    }

    #[test]
    fn replacing_files_and_editing_imports_refresh_the_whole_page() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("src")).unwrap();
        let path = dir.path().join("src/main.kio");
        let imported = dir.path().join("src/rates.kio");
        fs::write(dir.path().join("shop.pkg.kio"), "pkg shop; bridge { main }").unwrap();
        let rate = |name: &str| {
            fs::write(
                &imported,
                format!("mod rates;\n/// {name}\npub pure fn currency(x: .) -> . {{ x }}\n"),
            )
            .unwrap()
        };
        rate("first");
        let call = "pub pure fn invoice() -> . { r.currency(()) }";
        let good = format!("mod main;\nimport rates as r;\n{call}\n");
        fs::write(&path, &good).unwrap();
        let mut source = Reading::open(&path, None, true).unwrap();
        let at = Cursor {
            line: 3,
            column: call.find("currency").unwrap() + 1,
        };
        assert!(source.details(at).unwrap().contains("first"));
        assert!(!source.refresh().unwrap());
        rate("other");
        assert!(source.refresh().unwrap());
        assert!(source.details(at).unwrap().contains("other"));
        assert!(!source.refresh().unwrap());
        let swap = dir.path().join("edit");
        fs::write(&swap, good.replace("currency", "missing")).unwrap();
        fs::rename(swap, &path).unwrap();
        assert!(source.refresh().unwrap());
        assert!(source.page.line(3).contains("missing"));
        assert!(
            source
                .page
                .notes
                .iter()
                .any(|n| n.message.contains("missing"))
        );
        assert!(source.details(at).is_none());
        assert!(!source.refresh().unwrap());
        fs::write(&path, &good).unwrap();
        assert!(source.refresh().unwrap());
        assert!(source.page.notes.is_empty());
        assert!(source.details(at).unwrap().contains("other"));
        fs::remove_file(path).unwrap();
        assert!(source.refresh().is_err());
    }
}

#[cfg(test)]
mod prompt_tests {
    use super::*;
    use crate::repl_core::{Prompt, commands::parse_command};

    #[test]
    fn prompt_helpers_show_the_private_macro_and_literal() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("billing.kio"),concat!(
            "mod billing; import __comptime__; host type I32 role(i32); lit rate=1;\n",
            "pure fn expand(ct: __Comptime__, _unit: __Checked_term__) -> __Checked_term__ { __term_unit__(ct); }\n",
            "macro unit : . -> . { impl expand }"
        )).unwrap();
        let mut session = Session::new(root);
        let mut prompt = Prompt::default();
        for input in [
            ":enter billing",
            "fn trial() -> I32 { let _x = unit(); rate[I32] }",
        ] {
            let out =
                parse_command(input)
                    .unwrap()
                    .run(&mut session, &mut prompt, Palette::plain());
            assert!(!out.output.contains("error"), "{out:?}");
        }
        let target = parse_command(":view trial")
            .unwrap()
            .run(&mut session, &mut prompt, Palette::plain())
            .view
            .unwrap();
        let page = Page::new(target.name.clone(), &target.text);
        let mut visit = Visit {
            session: prompt.scope(&session),
            target,
            page,
        };
        let mut hover = |word: &str| {
            let pos = LineIndex::new(&visit.target.text)
                .to_position(visit.target.text.find(word).unwrap() as u32);
            let at = Cursor::at(
                &LineIndex::new(&visit.target.text),
                lsp_types::Position::new(pos.line, pos.character),
            )
            .unwrap()
            .0;
            visit.details(at).unwrap_or_default()
        };
        let literal = hover("rate");
        let head = hover("unit");
        assert!(
            literal.starts_with("lit rate")
                && head.starts_with("macro unit")
                && head.contains("Result:"),
            "{literal} / {head}"
        );
    }

    #[test]
    fn prompt_helper_details_show_original_providers() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("billing.kio"), "mod billing; fn bang() { () }").unwrap();
        let mut session = Session::new(root);
        session.refresh().unwrap();
        let mut prompt = Prompt::default();
        for statement in [
            "let value = ();",
            ":enter billing",
            "import __scratch__ as s;",
            "fn trial() { let unused = s.value; bang() }",
        ] {
            let response =
                parse_command(statement)
                    .unwrap()
                    .run(&mut session, &mut prompt, Palette::plain());
            assert!(!response.output.contains("error"), "{response:?}");
        }
        let target = parse_command(":view trial")
            .unwrap()
            .run(&mut session, &mut prompt, Palette::plain())
            .view
            .unwrap();
        let page = Page::new(target.name.clone(), &target.text);
        let at = |word: &str| {
            Cursor::at(&LineIndex::new(&target.text), {
                let pos = LineIndex::new(&target.text)
                    .to_position(target.text.find(word).unwrap() as u32);
                lsp_types::Position::new(pos.line, pos.character)
            })
            .unwrap()
            .0
        };
        let (value, bang) = (at("value"), at("bang"));
        let parent = prompt.scope(&session);
        let mut visit = Visit {
            session: parent,
            target,
            page,
        };
        let sig = visit.details(value).unwrap();
        let private = visit.details(bang).unwrap();
        assert!(
            private.starts_with("fn bang(") && sig == "let value: .",
            "{private} / {sig}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn checked_hover_ignores_a_retargeted_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let path = root.join("billing.kio");
        std::fs::write(&path, "mod billing; pure fn amount(x: .) -> . { x }").unwrap();
        std::fs::write(
            root.join("another.kio"),
            "mod another; pure fn refund(x: .) -> . { x }",
        )
        .unwrap();
        let mut session = Session::new(root);
        let mut prompt = Prompt::default();
        parse_command(":enter billing")
            .unwrap()
            .run(&mut session, &mut prompt, Palette::plain());
        let target = parse_command(":view amount")
            .unwrap()
            .run(&mut session, &mut prompt, Palette::plain())
            .view
            .unwrap();
        let page = Page::new(target.name.clone(), &target.text);
        let mut visit = Visit {
            session: prompt.scope(&session),
            target,
            page,
        };
        let at = Cursor {
            line: 1,
            column: 22,
        };
        let before = visit.details(at).unwrap();
        assert!(before.contains("amount"), "{before}");
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink("another.kio", &path).unwrap();
        assert_eq!(visit.details(at).as_ref(), Some(&before));
    }

    #[test]
    fn scratch_hover_has_a_binding_instead_of_a_synthetic_function() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new(dir.path().canonicalize().unwrap());
        session.refresh().unwrap();
        let mut prompt = Prompt::default();
        for statement in [
            "let sample = ();",
            "pure fn copy() -> . { sample }",
            "pure fn echo(sample: .) -> . { sample }",
        ] {
            let response =
                parse_command(statement)
                    .unwrap()
                    .run(&mut session, &mut prompt, Palette::plain());
            assert!(!response.output.contains("error"), "{response:?}");
        }
        let target = parse_command(":view sample")
            .unwrap()
            .run(&mut session, &mut prompt, Palette::plain())
            .view
            .unwrap();
        let page = Page::new(target.name.clone(), &target.text);
        assert_eq!(target.offset, 4);
        let mut visit = Visit {
            session: prompt.scope(&session),
            target,
            page,
        };
        for (line, column) in [(1, 5), (2, 23)] {
            let result = visit.details(Cursor { line, column }).unwrap();
            assert_eq!(result, "let sample: .");
        }
        let local = visit
            .details(Cursor {
                line: 3,
                column: 32,
            })
            .unwrap();
        assert!(!local.contains("let sample"), "{local}");
    }

    #[test]
    fn visit_after_bad_save_keeps_exact_source_and_resolved_location() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let file = root.join("billing.kio");
        let source = "mod billing;\n\n// example\npure fn   amount(x: .) -> . { x }\n";
        std::fs::write(&file, source).unwrap();
        let mut session = Session::new(root);
        let mut prompt = Prompt::default();
        parse_command(":enter billing")
            .unwrap()
            .run(&mut session, &mut prompt, Palette::plain());
        std::fs::write(&file, "mod billing; fn amount() -> . { missing }").unwrap();
        assert!(session.refresh().is_err());
        let target = parse_command(":view amount")
            .unwrap()
            .run(&mut session, &mut prompt, Palette::plain())
            .view
            .unwrap();
        assert_eq!(target.text, source);
        assert_eq!(target.offset, source.find("amount").unwrap());
        assert_eq!(session.current(), Some("billing"));
        let edited = format!("// updated\n{source}");
        std::fs::write(&file, &edited).unwrap();
        session.refresh().unwrap();
        let target = parse_command(":view amount")
            .unwrap()
            .run(&mut session, &mut prompt, Palette::plain())
            .view
            .unwrap();
        assert_eq!(target.text, edited);
        assert_eq!(target.offset, edited.find("amount").unwrap());
    }
}
