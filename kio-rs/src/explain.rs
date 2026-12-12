//! Offline explanations drawn from the bundled manual.

use std::io::{self, Write};

use kio_lang::codes::ProblemCode;
use kio_lang::diagnostic::{ColorMode, style_inline_code};

const USAGE: &str = "Usage: kio explain <keyword|number>";

const HELP: &str = "Explain a diagnostic keyword or process exit status using the bundled manual.

Exit codes (per {base}/specs/exit-codes.md): 0 on success, 2 for an unknown
keyword or status or an incorrect number of arguments, 1 for an I/O failure.

See {base}/specs/cli.md#kio-explain for full command behavior.";

fn exit_section(document: &str, number: u16) -> Option<&str> {
    let prefix = format!("## {number}. ");
    let start = document.match_indices(&prefix).find_map(|(index, _)| {
        (index == 0 || document.as_bytes()[index - 1] == b'\n').then_some(index)
    })?;
    let remainder = &document[start..];
    let end = remainder[3..]
        .find("\n## ")
        .map_or(remainder.len(), |index| index + 3);
    Some(&remainder[..end])
}

fn lookup(query: &str) -> Result<Option<Vec<u8>>, io::Error> {
    if let Some(code) = ProblemCode::from_keyword(query) {
        return super::manual::read_file(&code.manual_path()).map(Some);
    }
    if !query.is_empty() && query.bytes().all(|byte| byte.is_ascii_digit()) {
        let Ok(number) = query.parse::<u16>() else {
            return Ok(None);
        };
        let document = super::manual::read_file("docs/codes/exit-codes.md")?;
        let text = std::str::from_utf8(&document)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        return Ok(exit_section(text, number).map(|section| section.as_bytes().to_vec()));
    }
    Ok(None)
}

// The bundled diagnostic articles use headings, inline code and relative
// links. Keep the article intact when rendering a different Markdown form.
fn terminal_article(source: &str, query: &str) -> String {
    let base = if ProblemCode::from_keyword(query).is_some() {
        "docs/codes/entries"
    } else {
        "docs/codes"
    };
    let mut result = String::new();
    for line in source.split_inclusive('\n') {
        let body = line.trim_end_matches('\n');
        if let Some(title) = body.strip_prefix("# ").or_else(|| body.strip_prefix("## ")) {
            result.push_str(&format!("\x1b[1;36m{title}\x1b[0m"));
        } else {
            result.push_str(&style_inline_code(
                &article_links(body, base),
                ColorMode::Always,
            ));
        }
        if line.ends_with('\n') {
            result.push('\n');
        }
    }
    result
}

fn article_links(mut line: &str, base: &str) -> String {
    let mut out = String::new();
    while let Some((before, after)) = line.split_once("](")
        && let Some((text, label)) = before.rsplit_once('[')
        && let Some((link, tail)) = after.split_once(')')
    {
        out.push_str(text);
        out.push_str(label);
        let mut path: Vec<_> = base.split('/').collect();
        for part in link.split('/') {
            match part {
                "." => {}
                ".." => {
                    path.pop();
                }
                part => path.push(part),
            }
        }
        let reference = format!("{{base}}/{}", path.join("/"));
        out.push_str(" — ");
        out.push_str(&kio_lang::documentation_help(&reference));
        line = tail;
    }
    out.push_str(line);
    out
}

pub(crate) fn run(args: &[String]) -> i32 {
    if matches!(args, [arg] if arg == "--help" || arg == "-h") {
        crate::help::print(&format!("{USAGE}\n\n{HELP}"), false);
        return 0;
    }
    let [query] = args else {
        eprintln!("error: expected one diagnostic keyword or exit status\n\n{USAGE}");
        return 2;
    };
    match lookup(query) {
        Ok(Some(bytes)) => {
            let rendered;
            let contents = if ColorMode::for_stdout() == ColorMode::Always
                && let Ok(text) = std::str::from_utf8(&bytes)
            {
                rendered = terminal_article(text, query);
                rendered.as_bytes()
            } else {
                &bytes
            };
            match io::stdout().lock().write_all(contents) {
                Ok(()) => 0,
                Err(error) => {
                    eprintln!("error: writing explanation: {error}");
                    1
                }
            }
        }
        Ok(None) => {
            eprintln!(
                "error: unknown diagnostic keyword or exit status: {}",
                query.escape_debug()
            );
            2
        }
        Err(error) => {
            eprintln!("error: reading bundled explanation: {error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_links_are_relative_to_the_selected_article() {
        let keyword = terminal_article(
            "# type-error\nSee [help](../../../specs/package.md#errors).\n",
            "type-error",
        );
        assert!(keyword.contains("\x1b[1;36mtype-error"));
        assert!(keyword.contains("kio manual cat specs/package.md ("));
        assert!(keyword.contains("/specs/package.md#errors)."));
        let number = terminal_article("## 41. Files\nSee [pkg](../guides/pkg.md).", "41");
        assert!(number.contains("kio manual cat docs/guides/pkg.md ("));
    }

    #[test]
    fn extracts_only_exact_numeric_heading_and_section() {
        let source = "# Exit codes\n\n## 14. Type error\n\nType details.\n\n### Context\nMore.\n\n## 140. Other\nOther.\n";
        assert_eq!(
            exit_section(source, 14),
            Some("## 14. Type error\n\nType details.\n\n### Context\nMore.\n")
        );
        assert_eq!(exit_section(source, 1), None);
        assert_eq!(exit_section(source, 140), Some("## 140. Other\nOther.\n"));
    }
}
