use super::{input_text, read_text, regex, require, text_lines};
use std::path::Path;

pub(super) fn source(root: &Path) -> Result<(), String> {
    let source = input_text("rust", root)?;
    require(
        source.contains("[`literal_indented`]"),
        "indented code payload was rewritten",
    )?;
    require(
        source.contains("[`literal_nested`]"),
        "nested-list code payload was rewritten",
    )?;
    require(
        read_text(&root.join("host.rs"))?.contains("fn archived("),
        "retained negative must execute",
    )?;
    for (filename, marker, declaration) in [
        ("host.rs", "HOST-TYPE-DOC", r"    type String:"),
        ("host.rs", "HOST-FN-DOC", r"    fn print\("),
        ("lib.rs", "EXPORT-DOC", r"\s+pub fn main\("),
        ("lib.rs", "NATIVE-DOC", r"\s+pub fn example\("),
        ("shapes.rs", "NEWTYPE-DOC", r"        pub struct Token<"),
    ] {
        let pattern = regex(&format!(
            r"(?m)^\s*/// {marker}[^\n]*\n(?:\s*///[^\n]*\n)*(?:\s*#\[[^\n]*\n)*\n?{declaration}"
        ))?;
        let file = read_text(&root.join(filename))?
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        require(
            pattern.is_match(&file).map_err(|error| error.to_string())?,
            format!("{filename}: {marker} is not attached to declaration {declaration:?}"),
        )?;
    }
    require(
        source.contains("::std::rc::Rc") && source.contains("T: 'static"),
        "native Rust fixture lost its host type requirements",
    )?;
    require(
        text_lines(&source)
            .filter(|line| line.trim_start().starts_with("///"))
            .all(|line| line == line.trim_end()),
        "doc framing has trailing whitespace",
    )
}
