use fancy_regex::Regex;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

mod go;
mod rust;
mod swift;

pub(super) fn run(args: &[String]) -> Result<(), String> {
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [operation @ ("inject" | "replace"), path, needle, payload] => {
            let path = Path::new(path);
            let mut source = read(path)?;
            change_source(&mut source, needle, payload, *operation == "inject")
                .map_err(|error| format!("{}: {error}", path.display()))?;
            fs::write(path, source).map_err(|error| format!("writing {}: {error}", path.display()))
        }
        ["strip", root] => strip(Path::new(root)),
        ["compare", host, documented, plain] => {
            compare(host, Path::new(documented), Path::new(plain))
        }
        ["markers", input, path, expectations @ ..] => {
            markers(&input_text(input, Path::new(path))?, expectations)
                .map_err(|error| format!("{path}: {error}"))
        }
        ["html-text", root, expectations @ ..] => {
            literals(&input_text("html", Path::new(root))?, expectations, root)
        }
        ["text", path, expectations @ ..] => {
            literals(&read_text(Path::new(path))?, expectations, path)
        }
        ["section", format, path, anchor, expectations @ ..] => {
            let html = read_text(Path::new(path))?;
            let context = format!("{path} at {anchor}");
            literals(
                section(format, &html, anchor, &context)?,
                expectations,
                &context,
            )
        }
        ["go-members", root, package, namespace, member, cases @ ..] => {
            go::members(Path::new(root), package, namespace, member, cases)
        }
        ["go-symbol", root, symbol, expectations @ ..] => {
            literals(&go::doc(Path::new(root), symbol)?, expectations, symbol)
        }
        ["rust-source", root] => rust::source(Path::new(root)),
        ["swift-source", root] => swift::source(Path::new(root)),
        ["swift-graph", path, expectations] => swift::graph(Path::new(path), expectations),
        _ => Err(format!("invalid docs arguments: {args:?}")),
    }
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|error| format!("reading {}: {error}", path.display()))
}

fn utf8(bytes: &[u8]) -> Result<&str, String> {
    std::str::from_utf8(bytes).map_err(|error| error.to_string())
}

fn read_text(path: &Path) -> Result<String, String> {
    String::from_utf8(read(path)?).map_err(|error| format!("reading {}: {error}", path.display()))
}

fn change_source(
    source: &mut Vec<u8>,
    needle: &str,
    payload: &str,
    append: bool,
) -> Result<(), String> {
    let payload: String = serde_json::from_str(payload)
        .map_err(|error| format!("invalid JSON string for injection: {error}"))?;
    let needle = needle.as_bytes();
    require(!needle.is_empty(), "empty source injection anchor")?;
    let mut matches = source
        .windows(needle.len())
        .enumerate()
        .filter_map(|(offset, window)| (window == needle).then_some(offset));
    let offset = matches
        .next()
        .filter(|_| matches.next().is_none())
        .ok_or("source injection anchor must occur exactly once")?;
    let end = offset + needle.len();
    source.splice(if append { end } else { offset }..end, payload.bytes());
    Ok(())
}

fn strip(root: &Path) -> Result<(), String> {
    let mut removed = false;
    for path in files(root, true, &|path| extension(path, "kio"), &|_| false)? {
        let source = read(&path)?;
        let plain = strip_doc_lines(&source, false, false);
        if plain != source {
            fs::write(&path, plain)
                .map_err(|error| format!("writing {}: {error}", path.display()))?;
            removed = true;
        }
    }
    require(
        removed,
        format!("{}: no authored doc lines to strip", root.display()),
    )
}

fn extension(path: &Path, suffix: &str) -> bool {
    path.extension()
        .is_some_and(|extension| extension == suffix)
}

fn files(
    root: &Path,
    recursive: bool,
    include: &impl Fn(&Path) -> bool,
    skip: &impl Fn(&Path) -> bool,
) -> Result<Vec<PathBuf>, String> {
    let mut paths = Vec::new();
    collect_files(root, recursive, include, skip, &mut paths)?;
    paths.sort();
    Ok(paths)
}

fn collect_files(
    root: &Path,
    recursive: bool,
    include: &impl Fn(&Path) -> bool,
    skip: &impl Fn(&Path) -> bool,
    paths: &mut Vec<PathBuf>,
) -> Result<(), String> {
    for entry in
        fs::read_dir(root).map_err(|error| format!("reading {}: {error}", root.display()))?
    {
        let entry = entry.map_err(|error| format!("reading {}: {error}", root.display()))?;
        let path = entry.path();
        if skip(&path) {
            continue;
        }
        let kind = entry
            .file_type()
            .map_err(|error| format!("reading {}: {error}", path.display()))?;
        if (kind.is_file() || (kind.is_symlink() && path.is_file())) && include(&path) {
            paths.push(path);
        } else if kind.is_dir() && recursive {
            collect_files(&path, recursive, include, skip, paths)?;
        }
    }
    Ok(())
}

fn is_swift_source(path: &Path) -> bool {
    extension(path, "swift") && path.file_name() != Some(OsStr::new("Package.swift"))
}

fn input_text(kind: &str, root: &Path) -> Result<String, String> {
    let (recursive, include): (bool, fn(&Path) -> bool) = match kind {
        "file" => return read_text(root),
        "html" => (true, |path| extension(path, "html")),
        "rust" => (false, |path| extension(path, "rs")),
        "swift" => (false, is_swift_source),
        _ => return Err(format!("unknown documentation input kind {kind:?}")),
    };
    let paths = files(root, recursive, &include, &|_| false)?;
    require(
        !paths.is_empty(),
        format!("{}: no {kind} input files", root.display()),
    )?;
    paths
        .iter()
        .map(|path| read_text(path))
        .collect::<Result<Vec<_>, _>>()
        .map(|texts| texts.join("\n"))
}

fn require(condition: bool, error: impl Into<String>) -> Result<(), String> {
    if condition { Ok(()) } else { Err(error.into()) }
}

fn regex(pattern: &str) -> Result<Regex, String> {
    Regex::new(pattern).map_err(|error| format!("invalid pattern {pattern:?}: {error}"))
}

fn marker_count(text: &str, marker: &str) -> usize {
    let bytes = text.as_bytes();
    let is_marker =
        |byte: Option<&u8>| byte.is_some_and(|byte| byte.is_ascii_uppercase() || *byte == b'-');
    text.match_indices(marker)
        .filter(|(index, _)| {
            !is_marker(index.checked_sub(1).and_then(|i| bytes.get(i)))
                && !is_marker(bytes.get(index + marker.len()))
        })
        .count()
}

fn markers(text: &str, expectations: &[&str]) -> Result<(), String> {
    let mut mode = "";
    let mut checked = false;
    for &arg in expectations {
        if arg.starts_with("--") {
            require(
                matches!(
                    arg,
                    "--require" | "--once" | "--twice-text" | "--forbid" | "--forbid-marker"
                ),
                format!("unknown marker expectation mode {arg:?}"),
            )?;
            mode = arg;
            continue;
        }
        let count = if matches!(mode, "--twice-text" | "--forbid") {
            text.matches(arg).count()
        } else {
            marker_count(text, arg)
        };
        let valid = match mode {
            "--require" => count > 0,
            "--once" => count == 1,
            "--twice-text" => count == 2,
            "--forbid" | "--forbid-marker" => count == 0,
            _ => return Err(format!("unknown marker expectation mode {mode:?}")),
        };
        require(valid, format!("{mode} {arg:?} failed ({count} matches)"))?;
        checked = true;
    }
    require(checked, "missing marker expectations")
}

fn literals(text: &str, expectations: &[&str], context: &str) -> Result<(), String> {
    let mut forbidden = false;
    require(
        expectations
            .iter()
            .any(|value| !value.is_empty() && *value != "--"),
        format!("{context}: missing text expectations"),
    )?;
    for &expectation in expectations {
        if expectation == "--" {
            forbidden = true;
            continue;
        }
        require(
            text.contains(expectation) != forbidden,
            format!(
                "{context}: {} {expectation:?}",
                if forbidden { "unexpected" } else { "missing" }
            ),
        )?;
    }
    Ok(())
}

fn section<'a>(
    format: &str,
    html: &'a str,
    anchor: &str,
    context: &str,
) -> Result<&'a str, String> {
    let (opening, closing) = match format {
        "haddock" => (format!("id=\"{anchor}\""), "id=\""),
        "javadoc-method" => (
            format!("<section class=\"detail\" id=\"{anchor}\">"),
            "</section>",
        ),
        "javadoc-class" => (
            format!("<section class=\"class-description\" id=\"{anchor}\">"),
            "</section>",
        ),
        "rustdoc-method" => (format!("id=\"method.{anchor}\""), "<section id=\"method."),
        _ => return Err(format!("unknown documentation section format {format:?}")),
    };
    let (_, section) = html
        .split_once(&opening)
        .ok_or_else(|| format!("{context}: missing section"))?;
    match section.split_once(closing) {
        Some((body, _)) => Ok(body),
        None if format.starts_with("javadoc-") => Err(format!("{context}: unterminated section")),
        None => Ok(section),
    }
}

fn strip_doc_lines(source: &[u8], preserve_carrier_note: bool, split_cr: bool) -> Vec<u8> {
    let mut plain = Vec::with_capacity(source.len());
    let mut remaining = source;
    while !remaining.is_empty() {
        let end = remaining
            .iter()
            .position(|&byte| byte == b'\n' || (split_cr && byte == b'\r'))
            .map_or(remaining.len(), |index| {
                index
                    + 1
                    + usize::from(
                        remaining[index] == b'\r' && remaining.get(index + 1) == Some(&b'\n'),
                    )
            });
        let (line, rest) = remaining.split_at(end);
        let prefix = line
            .iter()
            .take_while(|byte| byte.is_ascii_whitespace() || **byte == 0x0b)
            .count();
        let note = &line[prefix..];
        if !note.starts_with(b"///") {
            plain.extend_from_slice(line);
        } else if preserve_carrier_note
            && note.starts_with(b"/// Exact ")
            && note
                .windows(b" carrier for Kio newtype ".len())
                .any(|window| window == b" carrier for Kio newtype ")
        {
            // Keep the generated carrier note even when it joins the authored doc block.
            plain.extend_from_slice(&line[..prefix]);
            plain.extend_from_slice(&note[1..]);
        }
        remaining = rest;
    }
    plain
}

fn text_lines(source: &str) -> impl Iterator<Item = &str> {
    source.split_terminator([
        '\n', '\r', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}',
    ])
}

fn normalize(host: &str, source: &[u8]) -> Result<Vec<u8>, String> {
    let plain = match host {
        "rust" => strip_doc_lines(source, false, true),
        "swift" => strip_doc_lines(source, true, true),
        "go" => text_lines(utf8(source)?)
            .filter(|line| !line.trim().is_empty() && !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n")
            .into_bytes(),
        "haskell" => without_haddock(utf8(source)?)?.into_bytes(),
        "java" => {
            let source = regex(r"(?s)/\*\*.*?\*/")?
                .try_replacen(utf8(source)?, 0, "")
                .map_err(|error| error.to_string())?;
            text_lines(&source)
                .filter(|line| !line.trim().is_empty())
                .collect::<Vec<_>>()
                .join("\n")
                .into_bytes()
        }
        _ => return Err(format!("unknown generated host {host:?}")),
    };
    Ok(plain)
}

fn without_haddock(source: &str) -> Result<String, String> {
    let mut lines = Vec::new();
    let mut field_prefix = None;
    for line in text_lines(source) {
        if line.trim().is_empty() || line.trim_start().starts_with("--") {
            continue;
        }
        if let Some((prefix, _)) = line.split_once("-- |")
            && matches!(prefix.trim(), "{" | ",")
        {
            require(
                field_prefix.is_none(),
                "Haddock field documentation is missing its declaration",
            )?;
            field_prefix = Some(prefix);
            continue;
        }
        if let Some(prefix) = field_prefix.take() {
            let field = line
                .strip_prefix("    ")
                .ok_or("unexpected Haddock field indentation")?;
            lines.push(format!("{prefix}{field}"));
        } else {
            lines.push(line.to_owned());
        }
    }
    require(
        field_prefix.is_none(),
        "Haddock field documentation is missing its declaration",
    )?;
    Ok(lines.join("\n"))
}

fn tree(host: &str, root: &Path) -> Result<BTreeMap<PathBuf, Vec<u8>>, String> {
    let (recursive, include): (bool, fn(&Path) -> bool) = match host {
        "rust" => (true, |_| true),
        "go" => (true, |path| extension(path, "go")),
        "haskell" => (true, |path| extension(path, "hs")),
        "java" => (true, |path| extension(path, "java")),
        "swift" => (false, is_swift_source),
        _ => return Err(format!("unknown generated host {host:?}")),
    };
    let skip = |path: &Path| {
        host == "rust"
            && path.parent() == Some(root)
            && (path.ends_with("target") || path.ends_with("Cargo.lock"))
    };
    files(root, recursive, &include, &skip)?
        .into_iter()
        .map(|path| {
            Ok((
                path.strip_prefix(root)
                    .expect("collected below root")
                    .to_owned(),
                read(&path)?,
            ))
        })
        .collect()
}

fn compare(host: &str, documented: &Path, plain: &Path) -> Result<(), String> {
    let documented = tree(host, documented)?;
    let plain = tree(host, plain)?;
    require(
        !documented.is_empty(),
        format!("no generated {host} artifacts"),
    )?;
    if !documented.keys().eq(plain.keys()) {
        let missing: Vec<_> = documented
            .keys()
            .filter(|path| !plain.contains_key(*path))
            .collect();
        let unexpected: Vec<_> = plain
            .keys()
            .filter(|path| !documented.contains_key(*path))
            .collect();
        return Err(format!(
            "different {host} artifact trees: missing {missing:?}, unexpected {unexpected:?}"
        ));
    }
    let authored_marker = regex(r"[A-Z]+(?:-[A-Z]+)*-DOC")?;
    for (path, documented) in documented {
        let plain = &plain[&path];
        let leaked = if matches!(host, "rust" | "swift") {
            plain.windows(4).any(|window| window == b"-DOC")
        } else {
            authored_marker
                .is_match(utf8(plain)?)
                .map_err(|error| error.to_string())?
        };
        require(
            !leaked,
            format!("{}: plain build retained authored docs", path.display()),
        )?;
        let normalize =
            |bytes| normalize(host, bytes).map_err(|error| format!("{}: {error}", path.display()));
        require(
            normalize(&documented)? == normalize(plain)?,
            format!("{}: documentation changed generated code", path.display()),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_edit_requires_a_unique_anchor_and_preserves_control_bytes() {
        let mut source = b"/// Example\r\nfn next()\r\n".to_vec();
        change_source(&mut source, "Example", r#""\r\u0000\ufeff""#, true).unwrap();
        assert_eq!(source, b"/// Example\r\0\xef\xbb\xbf\r\nfn next()\r\n");
        assert_eq!(strip_doc_lines(&source, false, false), b"fn next()\r\n");
        assert!(change_source(&mut source, "absent", r#""payload""#, false).is_err());
        let mut duplicate = b"repeated repeated".to_vec();
        assert!(change_source(&mut duplicate, "repeated", r#""different""#, false).is_err());
        assert_eq!(duplicate, b"repeated repeated");
    }

    #[test]
    fn marker_boundaries_do_not_accept_a_longer_marker() {
        assert!(markers("HOST-GENERIC-DOC", &["--require", "GENERIC-DOC"]).is_err());
        assert!(markers("HOST-GENERIC-DOC", &["--forbid-marker", "GENERIC-DOC"]).is_ok());
        assert!(markers("GENERIC-DOC GENERIC-DOC-OTHER", &["--once", "GENERIC-DOC"]).is_ok());
        assert!(markers("GENERIC-DOC GENERIC-DOC", &["--once", "GENERIC-DOC"]).is_err());
        assert!(
            markers(
                "GENERIC-DOC GENERIC-DOC GENERIC-DOC-OTHER",
                &["--twice-text", "GENERIC-DOC"]
            )
            .is_err()
        );
    }

    #[test]
    fn following_declaration_cannot_satisfy_rustdoc_attachment_check() {
        let html = r#"<section id="method.same"></section><section id="method.next">ATTACHED-DOC</section>"#;
        let body = section("rustdoc-method", html, "same", "rustdoc").unwrap();
        assert!(literals(body, &["ATTACHED-DOC"], "rustdoc").is_err());
        assert!(section("rustdoc-method", html, "missing", "rustdoc").is_err());
    }

    #[test]
    fn normalizing_documentation_keeps_the_underlying_contract() {
        let expected = b"data Host = Host\n  { field :: Int\n  , next :: Bool";
        let haddock = b"data Host = Host\n  { -- | Field docs\n    field :: Int\n  , -- | Next docs\n    next :: Bool";
        assert_eq!(normalize("haskell", haddock).unwrap(), expected);
        assert!(normalize("haskell", b"  { -- | Missing field").is_err());
        let swift = b"    /// Authored doc.\n    /// Exact storage carrier for Kio newtype N.\n    struct N {}\n";
        assert_eq!(
            normalize("swift", swift).unwrap(),
            b"    // Exact storage carrier for Kio newtype N.\n    struct N {}\n"
        );
    }
}
