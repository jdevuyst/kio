//! Rendering for human help pages shared by the library driver and the
//! offline documentation commands. File and protocol payloads bypass this.

use crate::diagnostic::{ColorMode, style_inline_code};

/// Print a help page using the output terminal’s color settings.
pub fn print(template: &str, prime_only: bool) {
    println!("{}", render(template, prime_only, ColorMode::for_stdout()));
}

/// Render a help template for the selected compiler and color mode.
pub fn render(template: &str, prime_only: bool, color: ColorMode) -> String {
    let mut text = crate::documentation_help(template);
    // Examples may refer to another shared command. Only the full
    // compiler provides the offline manual.
    if prime_only {
        let commands = crate::cmd::grammar::names(true);
        let mut parts = text.split("kio ");
        let mut rendered = parts.next().unwrap_or_default().to_owned();
        for part in parts {
            let command = part.split([' ', '\n', '`']).next().unwrap_or_default();
            if (rendered.is_empty() || rendered.ends_with([' ', '\n', '`']))
                && commands.contains(&command)
            {
                rendered.push_str("kio-prime ");
            } else {
                rendered.push_str("kio ");
            }
            rendered.push_str(part);
        }
        text = rendered;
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

    #[test]
    fn prime_help_only_rewrites_whole_command_names() {
        let page = "Usage: kio check\n\nkio checking, tokio build, `kio clean dep`";
        assert_eq!(
            render(page, true, ColorMode::Never),
            "Usage: kio-prime check\n\nkio checking, tokio build, `kio-prime clean dep`"
        );
    }
}
