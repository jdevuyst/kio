//! Check the diagnostic handbook using the compiler's two dependency-free
//! registries. Run from the repository root with rustc --test on this file.
#[path = "src/codes.rs"]
pub mod codes;
#[path = "src/exit_code.rs"]
pub mod exit_code;

use codes::ProblemCode;
use exit_code::ExitCode;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};
type Keywords = BTreeSet<String>;

struct Inventory {
    entries: Keywords,
    exits: BTreeMap<i32, Keywords>,
    denied: i32,
}

impl Inventory {
    fn compiler() -> Self {
        let mut entries = Keywords::new();
        let mut exits = BTreeMap::new();
        for code in ExitCode::ALL {
            assert!(
                exits.insert(code.as_i32(), Keywords::new()).is_none(),
                "duplicate exit status for {code:?}"
            );
        }
        for code in ProblemCode::ALL {
            let word = code.keyword();
            assert!(entries.insert(word.into()), "duplicate keyword {word}");
            if let Some(exit) = code.exit_category() {
                exits
                    .get_mut(&exit.as_i32())
                    .expect("compiler exit code")
                    .insert(word.into());
            }
        }
        Self {
            entries,
            exits,
            denied: ExitCode::WarningsDenied.as_i32(),
        }
    }

    fn articles(&self, articles: &BTreeMap<String, String>) -> Result<(), String> {
        compare(
            "handbook entries",
            &self.entries,
            &articles.keys().cloned().collect(),
        )?;
        for (word, text) in articles {
            if text.lines().next() != Some(&format!("# {word}")) {
                return Err(format!("{word}.md: expected article title \"# {word}\""));
            }
        }
        Ok(())
    }
    fn index(&self, text: &str) -> Result<(), String> {
        let mut entries = Keywords::new();
        let mut reference = false;
        for (label, path) in links(text) {
            if path == "exit-codes.md" {
                reference = true;
            } else if let Some(word) = article(path) {
                if label != word {
                    return Err(format!(
                        "index label {label} links to different article {word}"
                    ));
                }
                if !entries.insert(word.into()) {
                    return Err(format!("index repeats {word}"));
                }
            }
        }
        if !reference {
            return Err("missing exit-code reference in handbook index".into());
        }
        compare("handbook index", &self.entries, &entries)
    }

    fn reference(&self, text: &str) -> Result<(), String> {
        let mut sections = BTreeMap::new();
        let mut active = None;
        let mut warnings = false;
        for line in text.lines() {
            if let Some((number, title)) = line.strip_prefix("## ").and_then(|s| s.split_once(". "))
            {
                if title.trim().is_empty() {
                    return Err(format!("exit {number} has no title"));
                }
                let n = number
                    .parse::<i32>()
                    .map_err(|_| format!("invalid exit number {number}"))?;
                let std::collections::btree_map::Entry::Vacant(section) = sections.entry(n) else {
                    return Err(format!("duplicate section for exit {n}"));
                };
                active = Some((n, section.insert(Keywords::new())));
            }
            if let Some((n, words)) = &mut active {
                warnings |= *n == self.denied && line.contains("](README.md#warnings)");
                for (_, path) in links(line) {
                    if let Some(word) = article(path)
                        && !words.insert(word.into())
                    {
                        return Err(format!("exit {n} repeats {word}"));
                    }
                }
            }
        }
        if self.exits.keys().ne(sections.keys()) {
            return Err(format!(
                "exit sections {:?}, expected {:?}",
                sections.keys(),
                self.exits.keys()
            ));
        }
        if !warnings {
            return Err("warnings-denied section must link README.md#warnings".into());
        }
        for (n, words) in sections {
            compare(&format!("exit {n}"), &self.exits[&n], &words)?;
        }
        Ok(())
    }
}

fn compare(label: &str, expected: &Keywords, found: &Keywords) -> Result<(), String> {
    if expected == found {
        return Ok(());
    }
    Err(format!(
        "{label}: missing {:?}, extra {:?}",
        expected - found,
        found - expected
    ))
}

fn read(root: &Path, name: &str) -> Result<String, String> {
    fs::read_to_string(root.join(name)).map_err(|e| format!("{name}: {e}"))
}

fn article(path: &str) -> Option<&str> {
    path.strip_prefix("entries/")?.strip_suffix(".md")
}

fn links(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.match_indices("](").filter_map(move |(i, _)| {
        let (_, label) = text[..i].rsplit_once('[')?;
        let (target, _) = text[i + 2..].split_once(')')?;
        Some((label, target.split('#').next()?))
    })
}

fn contract(text: &str) -> Result<(), String> {
    if !text.contains("](../docs/codes/exit-codes.md)") {
        return Err("exit-status contract must link the canonical numeric reference".into());
    }
    Ok(())
}

#[test]
fn handbook_agrees_with_the_compiler() -> Result<(), String> {
    let inventory = Inventory::compiler();
    let docs = Path::new("docs/codes");
    let dir = docs.join("entries");
    let mut articles = BTreeMap::new();
    for item in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let item = item.map_err(|e| e.to_string())?;
        let name = item
            .file_name()
            .into_string()
            .map_err(|_| "non-Unicode article name")?;
        if let Some(word) = name.strip_suffix(".md") {
            articles.insert(word.to_owned(), read(&dir, &name)?);
        }
    }
    inventory.articles(&articles)?;
    inventory.index(&read(docs, "README.md")?)?;
    contract(&read(Path::new("specs"), "exit-codes.md")?)?;
    inventory.reference(&read(docs, "exit-codes.md")?)?;
    println!(
        "handbook-inventory\t{}\t{}",
        inventory.entries.len(),
        inventory.exits.len()
    );
    Ok(())
}

fn example() -> Inventory {
    Inventory {
        entries: Keywords::from(["type-error".into(), "literal".into(), "unused".into()]),
        exits: BTreeMap::from([
            (14, Keywords::from(["type-error".into(), "literal".into()])),
            (90, Keywords::new()),
        ]),
        denied: 90,
    }
}

#[test]
fn article_titles_and_inventory_are_exact() {
    let inv = example();
    let mut articles = inv
        .entries
        .iter()
        .map(|word| (word.clone(), format!("# {word}\r\n")))
        .collect::<BTreeMap<_, _>>();
    inv.articles(&articles).unwrap();
    articles.insert("unused".into(), "# literal".into());
    assert!(inv.articles(&articles).unwrap_err().contains("unused.md"));
    articles.remove("unused");
    assert!(inv.articles(&articles).unwrap_err().contains("missing"));
    articles.insert("unused".into(), "# unused".into());
    articles.insert("extra".into(), "# extra".into());
    assert!(inv.articles(&articles).unwrap_err().contains("\"extra\""));
}

#[test]
fn links_pair_the_correct_text_and_article() {
    let inv = example();
    let index = "[type-error](entries/type-error.md) [literal](entries/literal.md) [unused](entries/unused.md) [exit](exit-codes.md#14)";
    inv.index(index).unwrap();
    for (bad, reason) in [
        (
            index.replace("[literal](", "[unused]("),
            "different article",
        ),
        (
            index.replace("[literal](entries/literal.md)", ""),
            "handbook index",
        ),
        (
            format!("{index} [literal](entries/literal.md)"),
            "repeats literal",
        ),
        (
            index.replace("exit-codes.md", "removed.md"),
            "exit-code reference",
        ),
    ] {
        assert!(inv.index(&bad).unwrap_err().contains(reason), "{bad}");
    }
    contract("[Reference](../docs/codes/exit-codes.md)").unwrap();
    assert!(contract("[Reference](../docs/codes/README.md)").is_err());
}

#[test]
fn each_status_links_to_its_own_keywords() {
    let inv = example();
    let reference = "## 14. Type\n[type-error](entries/type-error.md) [literal](entries/literal.md#examples)\n\n## 90. Warnings\n[warnings](README.md#warnings)\n";
    inv.reference(reference).unwrap();
    for (bad, reason) in [
        (reference.replace("## 90. Warnings", ""), "exit sections"),
        (
            reference.replace("README.md#warnings", "README.md"),
            "must link README",
        ),
        (
            reference
                .replace("[literal](entries/literal.md#examples)", "")
                .replace("[warnings]", "[literal](entries/literal.md) [warnings]"),
            "exit 14",
        ),
        (format!("{reference}\n## 14. Again\n"), "duplicate section"),
        (format!("{reference}[unused](entries/unused.md)"), "exit 90"),
    ] {
        assert!(inv.reference(&bad).unwrap_err().contains(reason), "{bad}");
    }
}
