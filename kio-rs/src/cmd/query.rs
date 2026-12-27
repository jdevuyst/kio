//! One question about a saved file. Reuse the editor operations and
//! translate between terminal coordinates and LSP positions at the edge.
use super::linger::Linger;
use crate::{
    diagnostic::printable,
    exit_code::ExitCode,
    lsp::{
        self,
        saved::{Cursor, Document},
    },
    path_display::report_path,
};
use lsp::positions::{LineIndex, LspPosition};
use lsp_types::{GotoDefinitionResponse, HoverContents, Location, MarkedString, Position};
use std::path::Path;

pub(super) const OPERATIONS: &[&str] = &[
    "hover",
    "definition",
    "references",
    "completion",
    "signature-help",
];

const HELP: &str = "Usage: kio query [--linger[=DURATION]] <operation> <file.kio> <line>:<column>

Ask about a position in a saved Kio file. Lines and columns start at 1.
A column counts Unicode characters. Put the cursor on an identifier or,
for signature help, inside a call.

Operations:
  hover           Show type information and documentation
  definition      Show the declaration and its source location
  references      List uses with their source lines
  completion      List completion candidates at the cursor
  signature-help  Show the call signature and active parameter

Options:
  --linger[=DURATION]  Reuse analysis of saved files, for example --linger=5m
  -h, --help           Show this help and exit

Example:
  kio query definition orders.kio 12:8

Exit codes (per {base}/specs/exit-codes.md): 0 for a completed query,
including an empty result. An invalid operation, file or position returns 2.
A failed check returns its own status, including 11–16 for source errors,
20 for bridge errors and 30 for dependency errors. Internal errors return 1.

See {base}/specs/cli.md#kio-query for full command behavior.";

pub(crate) fn run(args: &[String]) -> ExitCode {
    if args.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) {
        crate::help::print(HELP, false);
        return ExitCode::Success;
    }
    let (linger, args) = match Linger::extract(args) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let [op, file, at] = args.as_slice() else {
        eprintln!(
            "error: expected an operation, a file and a position\n  kio query hover orders.kio 12:8\nSee `kio query --help` for all operations."
        );
        return ExitCode::Usage;
    };
    if !OPERATIONS.contains(&op.as_str()) {
        eprintln!(
            "error: unknown query {op:?}. Choose {}.",
            OPERATIONS.join(", ")
        );
        return ExitCode::Usage;
    }
    let cursor: Cursor = match at.parse() {
        Ok(value) => value,
        Err(e) => {
            eprintln!("error: {at:?}: {e}");
            return ExitCode::Usage;
        }
    };
    let mut doc = match Document::read(Path::new(file), linger) {
        Ok(doc) => doc,
        Err(e) => return e,
    };
    let pos = match cursor.position(doc.text()) {
        Ok(pos) => pos,
        Err(e) => {
            eprintln!("error: {}: {e}", report_path(file));
            return ExitCode::Usage;
        }
    };

    if let Some(error) = &doc.failure {
        return super::check::report_analysis_failure(error);
    }
    let result = match op.as_str() {
        "hover" => describe(&mut doc, &pos),
        "definition" => locations(&doc, pos, true),
        "references" => locations(&doc, pos, false),
        "completion" => doc.completions(&pos).map(|list| {
            list.items
                .into_iter()
                .map(|item| match item.detail {
                    Some(detail) if detail != item.label => format!("{}  {detail}", item.label),
                    _ => item.label,
                })
                .collect::<Vec<_>>()
                .join("\n")
        }),
        "signature-help" => doc.signature(pos).map(|help| {
            help.signatures
                .iter()
                .map(|sig| {
                    let mut text = sig.label.clone();
                    if let Some(index) = sig.active_parameter.or(help.active_parameter) {
                        text.push_str(&format!("\n  parameter {}", index + 1));
                        if let Some(lsp_types::ParameterLabel::Simple(name)) = sig
                            .parameters
                            .as_deref()
                            .and_then(|params| params.get(index as usize))
                            .map(|param| &param.label)
                        {
                            text.push_str("  ");
                            text.push_str(name);
                        }
                    }
                    text
                })
                .collect::<Vec<_>>()
                .join("\n")
        }),
        _ => unreachable!("query operation was validated"),
    };
    match result.filter(|s| !s.is_empty()) {
        Some(text) => {
            println!(
                "{}",
                display_result(op, &text, crate::diagnostic::ColorMode::for_stdout())
            );
        }
        None => println!("No {op} result at {}:{at}.", report_path(file)),
    }
    ExitCode::Success
}

/// Strip control characters from the answer before adding any terminal styles.
/// Keep the source intact in redirected output.
fn display_result(operation: &str, text: &str, color: crate::diagnostic::ColorMode) -> String {
    use crate::tokens::style::terminal_fragment;
    let text = printable(text);
    if color == crate::diagnostic::ColorMode::Never {
        return text;
    }
    let mut leading = true;
    text.split('\n')
        .map(|line| {
            if line.is_empty() {
                leading = false;
            }
            match operation {
                "completion" | "definition" | "references" => {
                    if let Some((lead, rest)) = line.split_once("  ") {
                        format!("\x1b[1;36m{lead}\x1b[0m  {}", terminal_fragment(rest))
                    } else {
                        line.to_owned()
                    }
                }
                "signature-help" => terminal_fragment(line),
                "hover" if leading && !line.contains('`') => terminal_fragment(line),
                _ => crate::diagnostic::style_inline_code(line, color),
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn leading_kio(markdown: &str) -> Option<(&str, &str)> {
    markdown.strip_prefix("```kio\n")?.split_once("\n```")
}

fn hover_text(hover: lsp_types::Hover) -> String {
    fn content(s: MarkedString) -> String {
        match s {
            MarkedString::String(text) => text,
            MarkedString::LanguageString(s) => s.value,
        }
    }
    match hover.contents {
        HoverContents::Scalar(s) => content(s),
        HoverContents::Array(parts) => parts
            .into_iter()
            .map(content)
            .collect::<Vec<_>>()
            .join("\n"),
        HoverContents::Markup(m) => {
            // The editor wraps its leading Kio snippet for a Markdown
            // client. Preserve fences in the documentation that follows.
            if let Some((snippet, prose)) = leading_kio(&m.value) {
                format!("{snippet}{prose}")
            } else {
                m.value
            }
        }
    }
}

fn definitions(
    analysis: &super::check::LspAnalysis,
    uri: &lsp_types::Uri,
    root: &Path,
    pos: &Position,
) -> Option<Vec<Location>> {
    Some(
        match lsp::definition::handle_definition(uri, pos, analysis, None, root)? {
            GotoDefinitionResponse::Scalar(l) => vec![l],
            GotoDefinitionResponse::Array(items) => items,
            GotoDefinitionResponse::Link(links) => links
                .into_iter()
                .map(|l| Location {
                    uri: l.target_uri,
                    range: l.target_selection_range,
                })
                .collect(),
        },
    )
}

// A call has two useful views. Keep its inferred type even when the
// declaration has a more general signature.
pub(crate) fn describe(doc: &mut Document, pos: &Position) -> Option<String> {
    let hover = doc.hover(pos);
    describe_checked(doc.analysis()?, &doc.uri, &doc.root, pos, hover)
}

pub(crate) fn describe_checked(
    analysis: &super::check::LspAnalysis,
    uri: &lsp_types::Uri,
    root: &Path,
    pos: &Position,
    hover: Option<lsp_types::Hover>,
) -> Option<String> {
    describe_with(hover, || {
        let hits = definitions(analysis, uri, root, pos)?;
        let [hit] = hits.as_slice() else { return None };
        let path = source_path(analysis, &hit.uri)?;
        let source = analysis.sources.get(&path)?;
        let index = LineIndex::new(source);
        let offset = index.position_to_offset(LspPosition {
            line: hit.range.start.line,
            character: hit.range.start.character,
        });
        lsp::docs::doc_hover_at(source, offset, &index)
    })
}

pub(crate) fn describe_with(
    hover: Option<lsp_types::Hover>,
    get_declaration: impl FnOnce() -> Option<lsp_types::Hover>,
) -> Option<String> {
    // A macro hover already combines the public signature, the result at
    // this use and any documentation. Looking up the definition again can
    // duplicate the whole entry and expose the implementation signature.
    if let Some(lsp_types::Hover {
        contents: HoverContents::Markup(markup),
        ..
    }) = &hover
        && leading_kio(&markup.value).is_some_and(|(_, body)| body.starts_with("\n\nResult: `"))
    {
        return hover.map(hover_text);
    }
    let expression = hover.map(hover_text);
    let declaration = get_declaration().map(hover_text);

    match (declaration, expression) {
        (Some(d), Some(e)) if d != e => Some(format!("{d}\n\nAt this use: {e}")),
        (d, e) => d.or(e),
    }
}

fn source_path(
    analysis: &super::check::LspAnalysis,
    uri: &lsp_types::Uri,
) -> Option<std::path::PathBuf> {
    lsp::util::analysis_path(uri, analysis)
}

fn locations(doc: &Document, pos: Position, declaration: bool) -> Option<String> {
    let analysis = doc.analysis()?;
    let hits = if declaration {
        definitions(analysis, &doc.uri, &doc.root, &pos)?
    } else {
        lsp::references::handle_references(&doc.uri, &pos, false, analysis, None, &doc.root)?
    };
    let mut answers = Vec::new();
    let mut indices = std::collections::HashMap::new();
    for hit in hits {
        let path = source_path(analysis, &hit.uri)?;
        let source = analysis.sources.get(&path)?;
        let index = indices
            .entry(path.clone())
            .or_insert_with(|| LineIndex::new(source));
        let (cursor, row) = Cursor::at(index, hit.range.start)?;
        let path = report_path(path.strip_prefix(&doc.root).unwrap_or(&path));
        answers.push((path, cursor.line, cursor.column, row.to_owned()));
    }
    answers.sort_unstable();
    answers.dedup();
    Some(
        answers
            .into_iter()
            .map(|(path, l, c, row)| format!("{path}:{l}:{c}  {row}"))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn source_link_and_sibling_share_the_walk_paths() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("pkg");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(
            root.join("other.kio"),
            "mod other; pure fn refund(x: .) -> . { x }",
        )
        .unwrap();
        std::fs::write(
            root.parent().unwrap().join("value.txt"),
            "mod billing; pure fn amount(x: .) -> . { x } fn trial(){amount(())}",
        )
        .unwrap();
        std::os::unix::fs::symlink("../value.txt", root.join("billing.kio")).unwrap();
        for (file, name) in [("other.kio", "refund"), ("billing.kio", "amount")] {
            let mut doc = Document::read(&root.join(file), None).unwrap();
            let col = doc.text().find(name).unwrap() as u32;
            let hover = describe(&mut doc, &Position::new(0, col)).unwrap();
            assert!(hover.contains(name), "{hover}");
            if name == "amount" {
                let call = doc.text().rfind("amount(").unwrap() as u32;
                assert!(
                    doc.signature(Position::new(0, call + 7)).is_some(),
                    "no signature"
                );
                let use_hover = describe(&mut doc, &Position::new(0, call));
                assert!(use_hover.is_some_and(|s| s.contains("amount")));
            }
        }
    }

    #[test]
    fn literal_highlights_follow_written_order() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("demo.kio");
        let source = "mod demo; host type Num role(i32); lit truth=1; fn pick(a:Num,_b:Num) -> Num { a } fn run() -> Num { pick(truth[Num]).<truth[Num] }";
        std::fs::write(&file, source).unwrap();
        let doc = Document::read(&file, None).unwrap();
        let starts = source
            .match_indices("truth")
            .map(|(i, _)| i as u32)
            .collect::<Vec<_>>();
        let spans = lsp::highlight::handle_document_highlight(
            &doc.uri,
            &Position::new(0, starts[0]),
            doc.analysis().unwrap(),
            None,
        )
        .unwrap();
        assert_eq!(
            spans
                .iter()
                .map(|s| s.range.start.character)
                .collect::<Vec<_>>(),
            starts
        );
    }

    #[test]
    fn style_queried_code_without_interpreting_user_terminal_controls() {
        use crate::diagnostic::ColorMode;
        for (op, head) in [
            ("hover", ""),
            ("signature-help", ""),
            ("references", "p.kio:1:1  "),
            ("definition", "p.kio:1:1  "),
            ("completion", "f  "),
        ] {
            let result = format!("{head}fn f(x: .) -> .\n\n\x1b[2J");
            assert_eq!(
                display_result(op, &result, ColorMode::Never),
                result.replace('\x1b', "�")
            );
            let colored = display_result(op, &result, ColorMode::Always);
            assert!(colored.contains("\x1b[2m(\x1b[0m"), "{op}: {colored:?}");
            assert!(!colored.contains("\x1b[2J"));
        }
    }

    #[test]
    fn literal_references_respect_aliases_and_shadowing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let provider = root.join("values.kio");
        let file = root.join("demo.kio");
        std::fs::write(&provider,"mod values;\npub lit truth = 1;\nhost type Num role(i32);\nfn local() -> Num { truth[Num] }\n").unwrap();
        std::fs::write(
            &file,
            concat!(
                "mod demo;\n",
                "import values {lit truth; lit truth as other}\n",
                "host type Num role(i32);\n",
                "fn first() -> Num { truth[Num] }\n",
                "fn second() -> Num { other[Num] }\n",
                "fn third(truth:.) { truth }\n"
            ),
        )
        .unwrap();
        let doc = Document::read(&file, None).unwrap();
        let at = |line, column| lsp_types::Position::new(line - 1u32, column - 1u32);
        let refs = locations(&doc, at(4, 22), false).unwrap_or_default();
        assert_eq!(refs.lines().count(), 4, "{refs}");
        assert!(
            !refs.contains("second()") && !refs.contains("third("),
            "{refs}"
        );
        for pos in [at(2, 21), at(2, 32), at(4, 22)] {
            assert_eq!(locations(&doc, pos, false).as_deref(), Some(refs.as_str()));
            assert!(
                locations(&doc, pos, true)
                    .unwrap()
                    .contains("values.kio:2:9")
            );
        }
        let local = locations(&doc, at(2, 41), false).unwrap();
        assert_eq!(local.lines().count(), 1);
        assert!(local.contains("second()"), "{local}");
        let doc = Document::read(&provider, None).unwrap();
        assert_eq!(
            locations(&doc, at(2, 9), false).as_deref(),
            Some(refs.as_str())
        );
    }
}
