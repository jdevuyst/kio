//! The catalog consists of Choose a License text files. Parse only the
//! top-level scalar fields we use, and copy the license body verbatim apart
//! from the catalog's copyright placeholders.

mod source;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use super::files::Edit;
use super::{Error, Result, ask, hint, row};
use source::Catalog;

const FILENAME: &str = "LICENSE";

#[derive(Debug)]
struct Template {
    id: String,
    title: String,
    body: String,
    filename: String,
}

fn printable(s: &str) -> bool {
    !s.is_empty()
        && !s.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

fn malformed() -> Error {
    Error::io("cannot read the license catalog. The template format is unrecognized")
}

impl Template {
    fn parse(filename: &str, text: &str) -> Result<Option<Self>> {
        let (header, body) = text
            .strip_prefix("---\n")
            .and_then(|s| s.split_once("\n---\n"))
            .ok_or_else(malformed)?;
        let field = |prefix: &str| -> Result<Option<&str>> {
            let mut entries = header.lines().filter_map(|l| l.strip_prefix(prefix));
            let value = entries.next().map(str::trim);
            if entries.next().is_some() {
                return Err(malformed());
            }
            Ok(value)
        };
        if field("hidden:")? != Some("false") {
            return Ok(None);
        }
        let id = field("spdx-id:")?.ok_or_else(malformed)?;
        let title = field("title:")?.ok_or_else(malformed)?;
        let body = body.trim_start_matches('\n');
        if id.is_empty()
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".+-".contains(&b))
            || !printable(title)
            || body.trim().is_empty()
            || body
                .lines()
                .any(|line| !line.is_empty() && !printable(&line.replace('\t', " ")))
        {
            return Err(malformed());
        }
        // License appendices contain examples such as [yyyy]. Only actual
        // template fields in the copyright notice belong to the new package.
        for line in body.lines().take(6) {
            if line.contains('[')
                && line.to_ascii_lowercase().contains("copyright")
                && line
                    .replace("[fullname]", "")
                    .replace("[year]", "")
                    .contains('[')
            {
                return Err(malformed());
            }
        }
        Ok(Some(Self {
            id: id.into(),
            title: title.into(),
            body: body.into(),
            filename: filename.into(),
        }))
    }

    fn render(&self, holder: Option<&str>, year: u64) -> Result<String> {
        let mut text = self.body.replace("[year]", &year.to_string());
        if text.contains("[fullname]") {
            let name = holder.unwrap_or_default().trim();
            if !printable(name) {
                return Err(Error::usage(
                    "supply --copyright-holder with a nonempty name on one line, or use -i",
                ));
            }
            text = text.replace("[fullname]", name);
        } else if holder.is_some() {
            return Err(Error::usage(format!(
                "{} has no copyright holder field. Omit --copyright-holder.",
                self.id
            )));
        }
        Ok(text)
    }
}

fn year_utc(seconds: u64) -> u64 {
    let mut days = seconds / 86400;
    let mut year = 1970 + 400 * (days / 146097);
    days %= 146097;
    loop {
        let leap =
            year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
        let length = if leap { 366 } else { 365 };
        if days < length {
            return year;
        }
        days -= length;
        year += 1;
    }
}

pub(super) fn present(root: &Path) -> Result<bool> {
    for item in fs::read_dir(root)? {
        let name = item?.file_name().to_string_lossy().to_ascii_lowercase();
        let stem = name.split('.').next().unwrap();
        if matches!(stem, "license" | "licence" | "copying") {
            return Ok(true);
        }
    }
    Ok(false)
}

#[derive(Debug)]
pub(super) enum Choice {
    List,
    Pick,
    Id(String),
}

pub(super) struct License {
    pub edit: Edit,
    pub source: String,
    pub refresh: String,
}

fn display(catalog: &Catalog, choosing: bool) {
    if choosing {
        println!("Choose a license by ID");
    } else {
        hint("Run `kio setup -i --license` to choose a license.");
    }
    println!();
    let width = catalog
        .templates
        .values()
        .map(|item| item.id.len())
        .max()
        .unwrap_or(0);
    for template in catalog.templates.values() {
        row(
            &format!("{:<width$}", template.id),
            &format!("  {}", template.title),
        );
    }
    if choosing {
        return;
    }
    println!("\n{}", catalog.source("_licenses"));
    if let Some(command) = catalog.refresh_command() {
        hint(&command);
    }
}

pub(super) fn list(dry_run: bool) -> Result<()> {
    display(&source::load(dry_run)?, false);
    Ok(())
}

pub(super) fn select(
    choice: &Choice,
    holder: Option<&str>,
    interactive: bool,
    dry_run: bool,
) -> Result<License> {
    let catalog = source::load(dry_run)?;
    let template = match choice {
        Choice::List => unreachable!("listing does not create a project plan"),
        Choice::Id(id) => catalog
            .templates
            .get(&id.to_ascii_lowercase())
            .ok_or_else(|| {
                Error::usage(
                    "unknown license ID. Run `kio setup --license` to list available licenses.",
                )
            })?,
        Choice::Pick => {
            display(&catalog, true);
            loop {
                let id = ask("License ID", "")?;
                if let Some(template) = catalog.templates.get(&id.to_ascii_lowercase()) {
                    break template;
                }
                eprintln!("Choose an ID from the list.");
            }
        }
    };
    let entered;
    let holder = if holder.is_none() && interactive && template.body.contains("[fullname]") {
        entered = ask("Copyright holder", "")?;
        Some(entered.as_str())
    } else {
        holder
    };
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::io("invalid system time"))?
        .as_secs();
    let body = template.render(holder, year_utc(seconds))?;
    Ok(License {
        edit: Edit::new(FILENAME, body),
        source: format!(
            "{}  {}",
            template.id,
            catalog.source(&format!("_licenses/{}", template.filename))
        ),
        refresh: catalog.refresh_command().unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn license_fields_come_only_from_the_catalog_and_supplied_holder() {
        let text = "---\ntitle: Test license\nspdx-id: Test\nhidden: false\n---\n\nCopyright [year] [fullname]\n";
        let t = Template::parse("example.txt", text).unwrap().unwrap();
        assert!(t.render(None, 2030).is_err());
        assert!(t.render(Some("name\nmore"), 2030).is_err());
        assert_eq!(
            t.render(Some("Example Ltd"), 2030).unwrap(),
            "Copyright 2030 Example Ltd\n"
        );
        assert!(Template::parse("example.txt", &text.replace("[year]", "[project]")).is_err());
        assert!(Template::parse("example.txt", &text.replace("Test license", "\x1b[2J")).is_err());
        assert!(
            Template::parse("example.txt", &text.replace("hidden: false", ""))
                .unwrap()
                .is_none()
        );
        let body = "An appendix\nCopyright [yyyy] [name of copyright owner]\n";
        let t = Template::parse(
            "example.txt",
            &text.replace(
                "Copyright [year] [fullname]\n",
                &format!("1\n2\n3\n4\n5\n6\n{body}"),
            ),
        )
        .unwrap()
        .unwrap();
        assert!(t.render(None, 2030).unwrap().ends_with(body));
        assert_eq!(year_utc(0), 1970);
        assert_eq!(year_utc(978307199), 2000);
        assert_eq!(year_utc(978307200), 2001);
    }
}
