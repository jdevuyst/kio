//! One question about a saved file. Reuse the editor operations and
//! translate between terminal coordinates and LSP positions at the edge.
use super::linger::Linger;
use crate::{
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

Exit codes: 0 for a completed query, including an empty result, 2 for invalid
arguments, or the check's exit code for a failed analysis.
See {base}/specs/cli.md#kio-query and {base}/specs/exit-codes.md.";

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
            let text = printable(&text);
            if crate::diagnostic::ColorMode::for_stdout() == crate::diagnostic::ColorMode::Always {
                for row in text.lines() {
                    let (lead, rest) = row.split_once("  ").unwrap_or((row, ""));
                    if matches!(op.as_str(), "completion" | "definition" | "references")
                        && !rest.is_empty()
                    {
                        println!("\x1b[1;36m{lead}\x1b[0m  {rest}");
                    } else {
                        println!(
                            "{}",
                            crate::diagnostic::style_inline_code(
                                row,
                                crate::diagnostic::ColorMode::Always
                            )
                        );
                    }
                }
            } else {
                println!("{text}");
            }
        }
        None => println!("No {op} result at {}:{at}.", report_path(file)),
    }
    ExitCode::Success
}

pub(crate) fn printable(text: &str) -> String {
    text.chars()
        .map(|ch| {
            if ch.is_control() && !matches!(ch, '\n' | '\t') {
                '�'
            } else {
                ch
            }
        })
        .collect()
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
    let declaration = (|| {
        let hits = definitions(analysis, uri, root, pos)?;
        let [hit] = hits.as_slice() else { return None };
        let path = source_path(analysis, &hit.uri)?;
        let source = analysis.sources.get(&path)?;
        let index = LineIndex::new(source);
        let offset = index.position_to_offset(LspPosition {
            line: hit.range.start.line,
            character: hit.range.start.character,
        });
        lsp::docs::doc_hover_at(source, offset, &index).map(hover_text)
    })();
    match (declaration, expression) {
        (Some(d), Some(e)) if d != e => Some(format!("{d}\n\nAt this use: {e}")),
        (d, e) => d.or(e),
    }
}

fn source_path(
    analysis: &super::check::LspAnalysis,
    uri: &lsp_types::Uri,
) -> Option<std::path::PathBuf> {
    let path = lsp::util::uri_to_path(uri)?;
    if analysis.sources.contains_key(&path) {
        Some(path)
    } else {
        lsp::util::uri_to_canonical(uri)
    }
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
