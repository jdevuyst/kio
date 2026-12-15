//! Verify the source metadata used by the blog index and pinned links.
use super::{Verdict, report};
use std::{fs, io, path::Path};

fn dated_slug(file: &str) -> bool {
    let Some(stem) = file.strip_suffix(".md") else {
        return false;
    };
    let mut fields = stem.splitn(4, '-');
    let digits = |s: &str, n| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    fields.next().is_some_and(|y| digits(y, 4))
        && fields
            .next()
            .is_some_and(|m| digits(m, 2) && ("01"..="12").contains(&m))
        && fields
            .next()
            .is_some_and(|d| digits(d, 2) && ("01"..="31").contains(&d))
        && fields.next().is_some_and(|slug| !slug.is_empty())
}

fn byline(line: &str) -> bool {
    let Some((author, url)) = line
        .trim_end()
        .strip_prefix("_By [")
        .and_then(|s| s.strip_suffix(")_"))
        .and_then(|s| s.split_once("]("))
    else {
        return false;
    };
    !author.is_empty()
        && !author.contains(']')
        && url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("http://"))
            .and_then(|host| {
                host.strip_prefix("www.")
                    .unwrap_or(host)
                    .strip_prefix("github.com/")
            })
            .is_some_and(|path| !path.is_empty() && !path.contains(')'))
}

fn inspect(name: &str, text: &str, errors: &mut Vec<String>) {
    if !dated_slug(name) {
        errors.push(format!(
            "docs/blog/{name} must be named YYYY-MM-DD-<slug>.md"
        ));
        return;
    }
    let mut titles = 0;
    let mut attributed = false;
    for (index, line) in text.lines().enumerate() {
        titles += usize::from(line.starts_with("# "));
        attributed |= byline(line);
        let location = || format!("docs/blog/{name}:{}", index + 1);
        if line.contains(['‘', '’', '“', '”']) {
            errors.push(format!(
                "{} use straight ASCII quotation marks and apostrophes",
                location()
            ));
        }
        for prefix in [
            "https://github.com/jdevuyst/kio/blob/",
            "https://github.com/jdevuyst/kio/tree/",
            "https://raw.githubusercontent.com/jdevuyst/kio/",
        ] {
            for suffix in line.split(prefix).skip(1) {
                let id = suffix
                    .split(|ch: char| ch == '/' || ch == ')' || ch.is_whitespace())
                    .next()
                    .unwrap();
                if !id.is_empty()
                    && (id.len() != 40
                        || !id
                            .bytes()
                            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f')))
                {
                    errors.push(format!("{} repository content link uses ref {id:?}, expected a full lowercase commit ID",location()));
                }
            }
        }
    }
    match titles {
        0 => errors.push(format!("docs/blog/{name} has no H1 title")),
        1 => (),
        _ => errors.push(format!("docs/blog/{name} has more than one H1 title")),
    }
    if !attributed {
        errors.push(format!("docs/blog/{name} has no standard byline"));
    }
}

pub(in crate::checks) fn check(root: &Path) -> Verdict {
    let files = match fs::read_dir(root.join("docs/blog")) {
        Ok(files) => files,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok("no blog directory".into()),
        Err(e) => return Err(format!("docs/blog: {e}")),
    };
    let mut errors = Vec::new();
    let mut posts = 0;
    for file in files {
        let file = file.map_err(|e| e.to_string())?;
        let name = file.file_name();
        if name.as_encoded_bytes().starts_with(b".") || !name.as_encoded_bytes().ends_with(b".md") {
            continue;
        }
        let text = fs::read_to_string(file.path())
            .map_err(|e| format!("{}: {e}", file.path().display()))?;
        inspect(&name.to_string_lossy(), &text, &mut errors);
        posts += 1;
    }
    errors.sort();
    report(format!("checked {posts} blog posts"), errors)
}
