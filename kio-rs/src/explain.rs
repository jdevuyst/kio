//! Offline explanations drawn from the bundled manual.

use std::io::{self, Write};

use kio_lang::codes::ProblemCode;

const HELP: &str = "Usage: kio explain <keyword|number>\n\nExplain a diagnostic keyword or process exit status using the bundled manual.";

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

pub(crate) fn run(args: &[String]) -> i32 {
    if matches!(args, [arg] if arg == "--help" || arg == "-h") {
        println!("{HELP}");
        return 0;
    }
    let [query] = args else {
        eprintln!("error: expected one diagnostic keyword or exit status\n\n{HELP}");
        return 2;
    };
    match lookup(query) {
        Ok(Some(bytes)) => match io::stdout().lock().write_all(&bytes) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("error: writing explanation: {error}");
                1
            }
        },
        Ok(None) => {
            eprintln!("error: unknown diagnostic keyword or exit status: {query}");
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
