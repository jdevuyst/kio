//! Rendering for human help pages shared by the library driver and the
//! offline documentation commands. File and protocol payloads bypass this.

use crate::diagnostic::{ColorMode, style_inline_code};

pub(crate) fn print(template: &str, prime_only: bool) {
    println!("{}", render(template, prime_only, ColorMode::for_stdout()));
}

pub(crate) fn render(template: &str, prime_only: bool, color: ColorMode) -> String {
    let mut text = crate::documentation_help(template);
    // Keep cross-references to the full compiler's offline manual intact.
    if prime_only
        && let Some(command) = template
            .strip_prefix("Usage: kio ")
            .and_then(|rest| rest.split_whitespace().next())
    {
        text = text.replace(&format!("kio {command}"), &format!("kio-prime {command}"));
    }
    if color == ColorMode::Never {
        return text;
    }
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let body = line.strip_suffix('\n').unwrap_or(line);
        if matches!(body, "Package" | "Development" | "Tools" | "Help")
            || !body.starts_with(' ') && body.ends_with(':')
        {
            out.push_str("\x1b[1m");
            out.push_str(body);
            out.push_str("\x1b[0m");
        } else if let Some(usage) = body.strip_prefix("Usage: ") {
            out.push_str("\x1b[1mUsage:\x1b[0m ");
            out.push_str(usage);
        } else if let Some(entry) = body.strip_prefix("  ")
            && !entry.starts_with(' ')
            && let Some((key, rest)) = entry.split_once("  ")
        {
            out.push_str("  \x1b[1;36m");
            out.push_str(key);
            out.push_str("\x1b[0m  ");
            out.push_str(&style_inline_code(rest, color));
        } else {
            out.push_str(&style_inline_code(body, color));
        }
        if line.ends_with('\n') {
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_keeps_the_documentation_reader_and_command_distinct() {
        let page =
            "Usage: kio check\n\nOptions:\n  -h, --help  Show help\n\nSee {base}/specs/cli.md";
        let plain = render(page, true, ColorMode::Never);
        assert!(plain.starts_with("Usage: kio-prime check\n"));
        assert!(plain.contains("See kio manual cat specs/cli.md"));
        let styled = render(page, true, ColorMode::Always);
        assert!(styled.contains("\x1b[1;36m-h, --help"));
        assert_eq!(
            styled
                .replace("\x1b[1m", "")
                .replace("\x1b[1;36m", "")
                .replace("\x1b[0m", ""),
            plain
        );
    }
}
