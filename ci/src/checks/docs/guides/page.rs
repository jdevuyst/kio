//! Each guide contains a buildable greeter, a second package shared by all
//! guides, and host code. Keep source locations through host compilation.
use std::collections::BTreeMap;

pub(super) struct Snippet {
    pub line: usize,
    pub text: String,
}

#[derive(Default)]
pub(super) struct Page {
    pub files: BTreeMap<String, String>,
    pub examples: Vec<Snippet>,
    pub text: Vec<String>,
    pub contacts: String,
    pub callback: Option<String>,
}

fn path(body: &str) -> Option<String> {
    let header = body
        .lines()
        .map(str::trim_start)
        .find(|s| !s.is_empty() && !s.starts_with("//"))?;
    if let Some(name) = super::super::declaration(header, "mod") {
        return Some(format!("src/{name}.kio"));
    }
    let name = super::super::declaration(header, "pkg")?;
    (!name.contains('/')).then(|| format!("{name}.pkg.kio"))
}

impl Page {
    pub fn parse(input: &str, host: &str, shared: &str) -> Result<Self, String> {
        let mut page = Self::default();
        let mut pending = None;
        let mut contact_source = false;
        let mut lines = input.lines().enumerate();
        while let Some((i, raw)) = lines.next() {
            let line = i + 1;
            let open = raw.trim_start_matches([' ', '\t']);
            if open.is_empty() {
                continue;
            }
            if pending.is_none()
                && matches!(
                    open,
                    "<!-- contacts-source -->"
                        | "<!-- contacts-host -->"
                        | "<!-- callback-source -->"
                )
            {
                pending = Some(open);
                continue;
            }
            let indent = raw.len() - open.len();
            let hidden = open.starts_with("<!--kio");
            let (info, end) = if hidden {
                (&open[4..], "-->")
            } else if let Some(c @ ('`' | '~')) = open.chars().next()
                && open.chars().take_while(|&x| x == c).count() >= 3
            {
                let info = open.trim_start_matches(c);
                (info, &open[..open.len() - info.len()])
            } else if let Some(marker) = pending {
                return Err(format!("line {line}: expected fence after {marker}"));
            } else {
                continue;
            };
            let info = info.trim();
            let mut text = String::new();
            let mut closed = false;
            for (_, row) in lines.by_ref() {
                if row.trim().strip_prefix(end).is_some_and(|tail| {
                    tail.is_empty() || (!hidden && tail.chars().all(|c| end.starts_with(c)))
                }) {
                    closed = true;
                    break;
                }
                let strip = indent.min(row.len() - row.trim_start_matches([' ', '\t']).len());
                text.push_str(&row[strip..]);
                text.push('\n');
            }
            if !closed {
                return Err(format!("line {line}: unclosed fence"));
            }
            let attrs = info.strip_prefix("kio").map(str::trim_start);
            match pending.take() {
                Some("<!-- contacts-source -->")
                    if attrs == Some("{variant=module}") && !contact_source =>
                {
                    if text != shared {
                        return Err(format!(
                            "line {line}: contacts source differs from ci/fixtures/host-docs/contacts.kio"
                        ));
                    }
                    contact_source = true;
                }
                Some("<!-- contacts-host -->")
                    if info == host && page.contacts.is_empty() && !text.trim().is_empty() =>
                {
                    page.contacts = text
                }
                Some("<!-- callback-source -->")
                    if host == "python"
                        && attrs == Some("{variant=module}")
                        && page.callback.is_none() =>
                {
                    page.callback = Some(text)
                }
                Some(marker) => {
                    return Err(format!(
                        "line {line}: duplicate or invalid fence for {marker}"
                    ));
                }
                None if info == host => page.examples.push(Snippet { line, text }),
                None if info == "text" => page.text.push(text),
                None => {
                    if let Some(attrs) = attrs
                        && !attrs.contains("harness=")
                        && (attrs.starts_with("{@")
                            || attrs.split(['{', '}', ' ', '\t']).any(|a| a == "file"))
                    {
                        let file = path(&text)
                            .ok_or_else(|| format!("line {line}: expected a Kio file header"))?;
                        if page.files.insert(file.clone(), text).is_some() {
                            return Err(format!("line {line}: duplicate {file}"));
                        }
                    }
                }
            }
        }
        if pending.is_some() || !contact_source || page.contacts.is_empty() {
            return Err("expected a contacts source and one host fence".into());
        }
        if page.files.is_empty() || page.examples.is_empty() {
            return Err(format!(
                "expected a buildable example and at least one {host} fence"
            ));
        }
        Ok(page)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const GUIDE: &str = "<!--kio {file}\npkg greeter;\n-->\n<!--kio {harness=main file}\nmod api;\n-->\n```kio {@main}\nmod api;\n```\n<!-- contacts-source -->\n```kio {variant=module}\nmod contacts;\n```\n<!-- contacts-host -->\n```js\nrun();\n```\n  ```js\n  foo();\n  ```\n";
    #[test]
    fn isolate_hidden_inputs_and_marked_examples() {
        let page = Page::parse(GUIDE, "js", "mod contacts;\n").unwrap();
        assert_eq!(page.files.len(), 2);
        assert_eq!(page.files["src/api.kio"], "mod api;\n");
        assert_eq!(page.files["greeter.pkg.kio"], "pkg greeter;\n");
        assert_eq!(page.contacts, "run();\n");
        assert_eq!(page.examples.len(), 1);
        assert_eq!(page.examples[0].text, "foo();\n");
    }
    #[test]
    fn incomplete_unsafe_and_ambiguous_guides_cannot_pass() {
        for bad in [
            GUIDE.replace("mod contacts;", "mod other;"),
            GUIDE.replace("pkg greeter;", "pkg ../outside;"),
            GUIDE.replace("mod api;", "mod /abs;"),
            GUIDE.replace("harness=main ", ""),
            GUIDE.replace("<!-- contacts-host -->", ""),
            GUIDE.replace("  ```js", "  ```text"),
            format!("{GUIDE}<!-- contacts-host -->"),
            format!("{GUIDE}```js\n"),
        ] {
            assert!(Page::parse(&bad, "js", "mod contacts;\n").is_err(), "{bad}");
        }
    }
}
