use super::{input_text, literals, marker_count, read_text, regex, require, text_lines};
use serde::Deserialize;
use std::collections::BTreeSet;
use std::path::Path;

pub(super) fn source(root: &Path) -> Result<(), String> {
    let source = input_text("swift", root)?;
    require(
        source.contains("[\x60literal_indented\x60]"),
        "indented code payload was rewritten",
    )?;
    require(
        source.contains("[\x60literal_nested\x60]"),
        "nested-list code payload was rewritten",
    )?;
    require(
        !source.contains("\x60\x60\x60a\x60b"),
        "native fence info cannot contain a backtick",
    )?;
    require(
        source.contains("func archived("),
        "retained negative must execute",
    )?;
    require(
        !source.contains('\0'),
        "native NUL warning must not be introduced",
    )?;
    require(
        text_lines(&source)
            .filter(|line| line.trim_start().starts_with("///"))
            .all(|line| line == line.trim_end()),
        "doc framing has trailing whitespace",
    )
}

#[derive(Deserialize)]
struct Expectations {
    symbols: Vec<ExpectedSymbol>,
    members: Vec<(String, String)>,
    native_marker: String,
}

#[derive(Deserialize)]
struct ExpectedSymbol(String, String, String, Option<Vec<String>>);

#[derive(Deserialize)]
struct SymbolGraph {
    symbols: Vec<Symbol>,
    relationships: Vec<Relationship>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Symbol {
    names: Names,
    kind: Kind,
    identifier: Identifier,
    path_components: Vec<String>,
    #[serde(default)]
    declaration_fragments: Vec<Fragment>,
    doc_comment: Option<Comment>,
}

#[derive(Deserialize)]
struct Names {
    title: String,
}

#[derive(Deserialize)]
struct Kind {
    identifier: String,
}

#[derive(Deserialize)]
struct Identifier {
    precise: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fragment {
    precise_identifier: Option<String>,
}

#[derive(Deserialize)]
struct Comment {
    lines: Vec<Line>,
}

#[derive(Deserialize)]
struct Line {
    text: String,
}

#[derive(Deserialize)]
struct Relationship {
    kind: String,
    source: String,
    target: String,
}

impl Symbol {
    fn docs(&self) -> String {
        self.doc_comment
            .iter()
            .flat_map(|comment| &comment.lines)
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub(super) fn graph(path: &Path, expectations: &str) -> Result<(), String> {
    let expected: Expectations = serde_json::from_str(expectations)
        .map_err(|error| format!("invalid Swift graph expectations: {error}"))?;
    let graph: SymbolGraph = serde_json::from_str(&read_text(path)?)
        .map_err(|error| format!("reading {}: {error}", path.display()))?;
    let documents: Vec<_> = graph.symbols.iter().map(Symbol::docs).collect();
    let mut by_marker = std::collections::BTreeMap::new();
    for symbol in &graph.symbols {
        let title = &symbol.names.title;
        require(
            ![
                "KioNewtype_",
                "KioNewtypeMk_",
                "KioHostTypeMk_",
                "KioHostTypeIdentity_",
            ]
            .iter()
            .any(|prefix| title.starts_with(prefix)),
            format!("encoded nominal declaration {title} escaped into the public symbol graph"),
        )?;
    }
    for ExpectedSymbol(marker, kind, title, parent) in &expected.symbols {
        let mut selected = graph
            .symbols
            .iter()
            .zip(&documents)
            .filter(|(_, docs)| marker_count(docs, marker) > 0);
        let Some((symbol, docs)) = selected.next().filter(|_| selected.next().is_none()) else {
            return Err(format!("expected exactly one Swift symbol with {marker}"));
        };
        require(
            symbol.kind.identifier == *kind && symbol.names.title.contains(title),
            format!(
                "{marker}: expected {kind} {title}, got {} {}",
                symbol.kind.identifier, symbol.names.title
            ),
        )?;
        if let Some(parent) = parent {
            require(
                symbol
                    .path_components
                    .split_last()
                    .is_some_and(|(_, owner)| owner == parent),
                format!(
                    "{marker}: unexpected Swift symbol path {:?}",
                    symbol.path_components
                ),
            )?;
        }
        by_marker.insert(marker.as_str(), (symbol, docs));
    }
    let (_, native) = by_marker
        .get(expected.native_marker.as_str())
        .ok_or("missing native Swift doc expectation")?;
    validate_native_prose(native)?;
    let classes: BTreeSet<_> = graph
        .symbols
        .iter()
        .filter(|symbol| symbol.kind.identifier == "swift.class")
        .map(|symbol| symbol.identifier.precise.as_str())
        .collect();
    for (field, marker) in &expected.members {
        let mut properties = graph.symbols.iter().filter(|symbol| {
            symbol.kind.identifier == "swift.property" && symbol.names.title == *field
        });
        let Some(property) = properties.next().filter(|_| properties.next().is_none()) else {
            return Err(format!("expected exactly one Swift property named {field}"));
        };
        let owners: BTreeSet<_> = property
            .declaration_fragments
            .iter()
            .filter_map(|fragment| fragment.precise_identifier.as_deref())
            .filter(|identifier| classes.contains(identifier))
            .collect();
        require(
            owners.len() == 1,
            format!("{field}: expected one Swift class owner, got {owners:?}"),
        )?;
        let (method, _) = by_marker
            .get(marker.as_str())
            .ok_or_else(|| format!("{field}: missing Swift method expectation for {marker}"))?;
        require(
            graph.relationships.iter().any(|relation| {
                relation.kind == "memberOf"
                    && relation.source == method.identifier.precise
                    && owners.contains(relation.target.as_str())
            }),
            format!("{marker}: Swift method must belong to the class exposed by {field}"),
        )?;
    }
    Ok(())
}

fn validate_native_prose(native: &str) -> Result<(), String> {
    literals(
        native,
        &["Metadata", "Snippet", "missingSymbol", "param absent"],
        "native Swift prose",
    )?;
    let inert = "\x60\x60\x60text\n@Metadata { @TechnologyRoot }\n\x60\x60\x60";
    require(
        native.contains(inert),
        "hostile fence must retain its code payload in a valid fence",
    )?;
    let prose = native.replace(inert, "");
    let active_directive = regex(r"(?m)^\s*[@\\]+(?:Metadata|Snippet|param)")?;
    require(
        !active_directive
            .is_match(&prose)
            .map_err(|error| error.to_string())?,
        "native Swift documentation contains an active directive",
    )?;
    let native_link = regex(r"(?<!\x60)\x60\x60(?!\x60)")?;
    require(
        !native_link
            .is_match(native)
            .map_err(|error| error.to_string())?,
        "native Swift documentation contains an active symbol link",
    )
}
