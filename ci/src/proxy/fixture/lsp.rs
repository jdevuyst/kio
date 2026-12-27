mod client;

use client::{Client, file_uri};
use serde_json::{Value, json};
use std::{env, fs, path::Path};

pub(super) fn run(args: &[String]) -> Result<(), String> {
    let root =
        env::current_dir().map_err(|error| format!("reading the LSP workspace path: {error}"))?;
    let root_uri = file_uri(&root)?;
    let [scenario, inputs @ ..] = args else {
        return Err("expected an LSP scenario and its document paths".into());
    };
    match (scenario.as_str(), inputs) {
        ("auto-import-refresh", [consumer, provider]) => Client::run(&root_uri, |client| {
            auto_import_refresh(client, &root.join(consumer), &root.join(provider))
        }),
        ("rename-reopen", [consumer, provider]) => Client::run(&root_uri, |client| {
            rename_reopen(client, &root.join(consumer), &root.join(provider))
        }),
        ("independent-diagnostics", [parent, nested, manifest, reopened_name]) => {
            Client::run(&root_uri, |client| {
                independent_diagnostics(
                    client,
                    [&root.join(parent), &root.join(nested)],
                    &root.join(manifest),
                    reopened_name,
                )
            })
        }
        _ => Err(format!(
            "invalid LSP scenario or document arguments: {args:?}"
        )),
    }
    .map_err(|error| format!("{scenario}: {error}"))
}

struct Document {
    uri: String,
    source: String,
}

impl Document {
    fn read(path: &Path) -> Result<Self, String> {
        let source = fs::read_to_string(path)
            .map_err(|error| format!("reading {}: {error}", path.display()))?;
        Ok(Self {
            uri: file_uri(path)?,
            source: source.replace("\r\n", "\n").replace('\r', "\n"),
        })
    }
}

fn warning(diagnostic: &Value, name: &str) -> bool {
    diagnostic["severity"] == 2
        && diagnostic["message"]
            .as_str()
            .is_some_and(|message| message.contains(name))
}

fn unresolved(diagnostic: &Value, name: &str) -> bool {
    diagnostic["data"]["unresolvedName"] == name
}

fn final_unit_to_missing(source: &str) -> Result<String, String> {
    let (head, tail) = source
        .rsplit_once("()")
        .ok_or("expected a final unit expression")?;
    Ok(format!("{head}missing(){tail}"))
}

fn array<'a>(value: &'a Value, what: &str) -> Result<&'a [Value], String> {
    value
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| format!("expected an array for {what}, got {value}"))
}

fn one<'a>(mut items: impl Iterator<Item = &'a Value>, what: &str) -> Result<&'a Value, String> {
    match (items.next(), items.next()) {
        (Some(item), None) => Ok(item),
        _ => Err(format!("expected exactly one {what}")),
    }
}

fn auto_import_refresh(
    client: &mut Client,
    consumer: &Path,
    provider: &Path,
) -> Result<(), String> {
    let Document { uri, source } = Document::read(consumer)?;
    let provider = Document::read(provider)?;
    client.notify(Client::open(&provider.uri, 1, &provider.source))?;
    client.notify(Client::open(&uri, 1, &source))?;
    client.diagnostic(&uri, 1, "unused marker warning", |item| {
        warning(item, "marker")
    })?;

    client.notify(Client::change(&uri, 2, &final_unit_to_missing(&source)?))?;
    let reported = client.diagnostic(&uri, 2, "unresolved missing", |item| {
        unresolved(item, "missing")
    })?;
    let actions = client.request(
        "textDocument/codeAction",
        json!({
            "textDocument": {"uri": uri},
            "range": reported["range"],
            "context": {"diagnostics": [reported], "only": ["quickfix"]},
        }),
    )?;
    let action = one(
        array(&actions, "code actions")?
            .iter()
            .filter(|item| item["data"]["kind"] == "autoImport"),
        "auto-import quick fix",
    )?;
    let ready = client.request("codeAction/resolve", action.clone())?;
    let edit = one(
        array(
            &ready["edit"]["documentChanges"],
            "auto-import document changes",
        )?
        .iter(),
        "auto-import document change",
    )?;
    if edit["textDocument"] != json!({"uri": uri, "version": 2})
        || array(&edit["edits"], "auto-import edits")?
            .iter()
            .map(|item| &item["newText"])
            .ne([
                &json!("\nimport provider as provider;"),
                &json!("provider.missing"),
            ])
    {
        return Err(format!("unexpected auto-import edit: {ready}"));
    }

    let renamed = provider.source.replace("missing", "alternate");
    let private = provider.source.replace("pub fn missing", "fn missing");
    for (version, text) in [(2, renamed.as_str()), (3, private.as_str())] {
        client.notify(Client::change(&provider.uri, version, text))?;
        let stale = client.request("codeAction/resolve", action.clone())?;
        if !stale.is_object() || !stale["edit"].is_null() {
            return Err(format!(
                "resolved an auto-import after changing its provider to version {version}: {stale}"
            ));
        }
    }
    client.notify(Client::change(&provider.uri, 4, &provider.source))?;
    let restored = client.request("codeAction/resolve", action.clone())?;
    if restored["edit"] != ready["edit"] {
        return Err(format!(
            "restoring the provider did not restore the same edit: {restored}"
        ));
    }
    Ok(())
}

fn position(source: &str, offset: Option<usize>, name: &str) -> Result<Value, String> {
    let offset = offset.ok_or_else(|| format!("expected {name} in rename fixture"))?;
    let prefix = &source[..offset];
    let line = prefix.bytes().filter(|&byte| byte == b'\n').count();
    let last_line = prefix.rsplit('\n').next().unwrap_or_default();
    Ok(json!({"line": line, "character": last_line.encode_utf16().count()}))
}

fn expect_local_rename(
    client: &mut Client,
    uri: &str,
    use_site: &Value,
    version: u32,
    expected: Option<(&str, Value)>,
) -> Result<(), String> {
    let cursor = json!({"textDocument": {"uri": uri}, "position": use_site});
    let prepared = client.request("textDocument/prepareRename", cursor.clone())?;
    match &expected {
        Some((name, _)) if prepared["placeholder"] == *name => {}
        None if prepared.is_null() => {}
        _ => {
            return Err(format!(
                "unexpected prepareRename at version {version}: {prepared}"
            ));
        }
    }
    let mut rename = cursor;
    rename["newName"] = json!("renamed");
    let result = client.request("textDocument/rename", rename)?;
    if let Some((_, declaration_site)) = expected {
        let change = one(
            array(&result["documentChanges"], "rename document changes")?.iter(),
            "rename document change",
        )?;
        if change["textDocument"] != json!({"uri": uri, "version": version})
            || array(&change["edits"], "rename edits")?
                .iter()
                .map(|item| &item["range"]["start"])
                .ne([&declaration_site, use_site])
        {
            return Err(format!(
                "unexpected local rename sites at version {version}: {result}"
            ));
        }
    } else if !result.is_null() {
        return Err(format!(
            "unexpected rename while the reopened document has errors: {result}"
        ));
    }
    Ok(())
}

fn provider_declaration_line(
    client: &mut Client,
    rename: &Value,
    uri: &str,
) -> Result<Option<u64>, String> {
    let result = client.request("textDocument/rename", rename.clone())?;
    if result.is_null() {
        return Ok(None);
    }
    let change = one(
        array(
            &result["documentChanges"],
            "provider rename document changes",
        )?
        .iter()
        .filter(|change| change["textDocument"]["uri"] == uri),
        "provider rename document change",
    )?;
    if !change["textDocument"]["version"].is_null() {
        return Err(format!(
            "an unopened provider got a versioned edit: {change}"
        ));
    }
    let edit = one(
        array(&change["edits"], "provider rename edits")?.iter(),
        "provider rename edit",
    )?;
    let line = edit["range"]["start"]["line"]
        .as_u64()
        .ok_or_else(|| format!("expected a provider declaration line in {edit}"))?;
    Ok(Some(line))
}

fn rename_reopen(client: &mut Client, consumer: &Path, provider_path: &Path) -> Result<(), String> {
    let Document { uri, source } = Document::read(consumer)?;
    client.notify(Client::open(&uri, 1, &source))?;
    client.diagnostic(&uri, 1, "unused other warning", |item| {
        warning(item, "other")
    })?;

    let use_site = position(&source, source.rfind("value"), "value use")?;
    let value_site = position(&source, source.find("value"), "value declaration")?;
    expect_local_rename(client, &uri, &use_site, 1, Some(("value", value_site)))?;

    let reopened = source.replace("let _ = value", "let _ = other");
    let broken = final_unit_to_missing(&reopened)?;
    client.notify(Client::close(&uri))?;
    client.notify(Client::open(&uri, 1, &broken))?;
    client.diagnostic(&uri, 1, "unresolved missing", |item| {
        unresolved(item, "missing")
    })?;
    expect_local_rename(client, &uri, &use_site, 1, None)?;

    client.notify(Client::change(&uri, 2, &reopened))?;
    client.diagnostic(&uri, 2, "unused value warning", |item| {
        warning(item, "value")
    })?;
    let other_site = position(&source, source.find("other"), "other declaration")?;
    expect_local_rename(client, &uri, &use_site, 2, Some(("other", other_site)))?;

    let provider = Document::read(provider_path)?;
    let provider_rename = json!({
        "textDocument": {"uri": uri},
        "position": position(&source, source.rfind("provide"), "provider use")?,
        "newName": "supplied",
    });
    let old_line = provider
        .source
        .lines()
        .position(|line| line == "pub fn provide() { () }")
        .ok_or("expected the provider declaration in the fixture")? as u64;
    let actual = provider_declaration_line(client, &provider_rename, &provider.uri)?;
    if actual != Some(old_line) {
        return Err(format!(
            "expected provider declaration at line {old_line}, got {actual:?}"
        ));
    }
    let provider_source = provider.source.replace(
        "pub fn provide",
        "pub fn unrelated() { () }\n\npub fn provide",
    );
    fs::write(provider_path, provider_source)
        .map_err(|error| format!("editing {}: {error}", provider_path.display()))?;
    if provider_declaration_line(client, &provider_rename, &provider.uri)?.is_some() {
        return Err("rename returned a provider edit while its analysis was stale".into());
    }
    client.diagnostic(
        &uri,
        2,
        "unused value warning after provider edit",
        |item| warning(item, "value"),
    )?;
    let actual = provider_declaration_line(client, &provider_rename, &provider.uri)?;
    if actual != Some(old_line + 2) {
        return Err(format!(
            "expected refreshed provider declaration at line {}, got {actual:?}",
            old_line + 2
        ));
    }
    Ok(())
}

fn independent_diagnostics(
    client: &mut Client,
    paths: [&Path; 2],
    manifest: &Path,
    reopened_name: &str,
) -> Result<(), String> {
    let [parent, nested] = [Document::read(paths[0])?, Document::read(paths[1])?];
    let docs = [&parent, &nested];
    let names = ["missing_parent", "missing_nested"];
    let edited: [String; 2] = std::array::from_fn(|index| {
        docs[index]
            .source
            .replace("{ () }", &format!("{{ {}() }}", names[index]))
    });
    for ((doc, text), name) in docs.into_iter().zip(&edited).zip(names) {
        if text == &doc.source {
            return Err(format!("expected a unit-returning function in {}", doc.uri));
        }
        client.notify(Client::open(&doc.uri, 1, text))?;
        client.expect_diagnostics(1, &[(&doc.uri, Some(name))])?;
        client.notify(Client::change(&doc.uri, 2, &doc.source))?;
        client.expect_diagnostics(2, &[(&doc.uri, None)])?;
    }

    client.notify_batch(&[
        Client::change(&parent.uri, 3, &edited[0]),
        Client::change(&nested.uri, 3, &edited[1]),
    ])?;
    client.expect_diagnostics(
        3,
        &[(&parent.uri, Some(names[0])), (&nested.uri, Some(names[1]))],
    )?;
    client.notify_batch(&[
        Client::change(&nested.uri, 4, &nested.source),
        Client::change(&parent.uri, 4, &parent.source),
    ])?;
    client.expect_diagnostics(4, &[(&parent.uri, None), (&nested.uri, None)])?;

    client.notify(Client::change(&nested.uri, 5, &edited[1]))?;
    client.expect_diagnostics(5, &[(&nested.uri, Some(names[1]))])?;
    fs::remove_file(manifest)
        .map_err(|error| format!("removing {}: {error}", manifest.display()))?;
    client.notify_batch(&[
        Client::close(&nested.uri),
        Client::open(
            &nested.uri,
            5,
            &nested
                .source
                .replace("mod main;", &format!("mod {reopened_name};")),
        ),
    ])?;
    client.expect_diagnostics(5, &[(&nested.uri, None)])
}
