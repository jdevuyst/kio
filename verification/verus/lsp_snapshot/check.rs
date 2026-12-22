//! Tie source authority, foreground leases and work admission to the editor.
#[path = "controls.rs"]
mod controls;
#[path = "schedule.rs"]
mod schedule;

use super::{Expect, Subject};
use crate::{Result, fingerprint, once, split, unique};

const FLAGS: &[&str] = &["--edition", "2024", "--triggers-mode", "silent"];
const POST: Expect<'static> = Expect::Rejected(&["postcondition not satisfied"]);

pub(super) fn check(subject: &Subject) -> Result {
    check_sources(subject)?;
    let state = subject.source("lsp/state.rs")?;
    let snapshot = subject.source("lsp/snapshot.rs")?;
    let worker = subject.source("lsp/worker.rs")?;
    model(subject)?;
    focused(subject, &state, &snapshot)?;
    schedule::verify(subject, &worker, &subject.source("lsp/mod.rs")?)?;
    controls::run(subject, &state, &snapshot, &worker)
}

// The source authority model depends on the editor's own decisions and on
// the complete package walk used for both analysis and rename validation.
// Keep reviewed digests independent of extraction of the proof programs.
fn check_sources(subject: &Subject) -> Result {
    let guards: &[(&str, &[(&str, &str)])] = &[
        (
            "package_collection.rs",
            &[
                (
                    "package_source_paths",
                    "30ebb2bf16f9e632d953c7175071df82b3fa2cf7d5eaef3b34f8992abe2c5b3c",
                ),
                (
                    "module::walk_with_overlay",
                    "90146a36b70400a9082d38aa9defaf70da8fed2b1a7a904a3afdb60ea9af0777",
                ),
                (
                    "module::walk_inputs",
                    "f652e8844aefdc20d60d235f424db7c58464e6af73f08caeb4298f1796d38bd4",
                ),
                (
                    "module::parse_package_files",
                    "fb1fad050ec0f845f6b78ea1693807a25a536ef3358f70630984bc691512ad85",
                ),
                (
                    "module::parse_package_sources",
                    "3b94a48a0b0dd6f457aac6dc9f01b23626c1b5726aa2ec864d5239fc2f0d3062",
                ),
                (
                    "module::parse_package_file_list_with_parser",
                    "91a597f8b6e7a6326125d201d47309be4bc8009343c181b827f395dc5416952f",
                ),
                (
                    "collect_kio_files",
                    "706c3b86021469e740092bab43a2880678f8bcfa2cc78d471e6e2e599761d1dd",
                ),
                (
                    "collect_current_kio_files",
                    "2e31d24c5917ae24e4183b8996c6d77f92caeb3a9f68e72eb63a057228a00385",
                ),
            ],
        ),
        (
            "lsp/state.rs",
            &[
                (
                    "open_sources",
                    "b119e660da0e94439deb59b517700b74bd5d37670498c6746ff94e0842b8903c",
                ),
                (
                    "version",
                    "87c3b3ca94d4a8ce085899832ba7d217dff4418c5a84dae602cb40a202213fb1",
                ),
                (
                    "text",
                    "689ed74926fc4edc2d301a1d14aa048dc56fa7c38ff0f785d18f8bb5b18ce59a",
                ),
                (
                    "source_matches_disk",
                    "e9502cb190b6c53299e45d01b9eca402add2c55691cec13a03138865dff92c72",
                ),
                (
                    "entry_sources_are_current",
                    "c05a3bcaa25f1542cf3312f25099c75599d0064ef7eebf86ea88adac67045c2d",
                ),
                (
                    "entry_covers_uri",
                    "770cd41daba706b0358d627dd563fbd0678cc28a6910dbe5f9ba063b20a3a1a4",
                ),
                (
                    "focused_worker_result_is_obsolete",
                    "90ef29f1c5d496de697326ff7e2b526f024b5ee15c925f78cd162302e51a2aa7",
                ),
                (
                    "worker_result_is_obsolete",
                    "74b45d668ad26fb8ad080e5521e254af4263e027709616bdde91f7d48b017ac5",
                ),
                (
                    "completion_analysis_for_file",
                    "9359aaf7fb747f5f23886894a1c7fbf3b59a1299e47fc8563721f40101f3da67",
                ),
                (
                    "rename_analysis_for_file",
                    "11bbf6ae2c6cd3df5557be67efa0e6c6fd6f3963b449e662aaa4d382e72052fe",
                ),
            ],
        ),
        (
            "lsp/mod.rs",
            &[
                (
                    "schedule_analysis",
                    "620e1e7d63c9c485272fcc259aa247977d0b0221e90dd3888538db3c06006e05",
                ),
                (
                    "analysis_package_root_for",
                    "170978ed8320122d9aba9c40c3a302d55f7039dd117ab680d9dccdc1c191425d",
                ),
                (
                    "schedule_reanalysis",
                    "5f0e146924200851d963c688be39cc5166db9105c6640f951b8f8b94884d6ea5",
                ),
                (
                    "rename_edit_sources_match_disk",
                    "0a3cbb69b42e3381db5418147645c79cc840976d57026a7d513dc32e0a28a06e",
                ),
            ],
        ),
        (
            "lsp/worker.rs",
            &[
                (
                    "requests_substitute",
                    "0de30ec52afb23cc43ff7801b36db793046c2732a05edf98edc4baa173154937",
                ),
                (
                    "covers_foreground_request",
                    "c1dc56d7207f5e4aa897a51309d3422b95fdef00189ee1ec796859754ee7f26d",
                ),
            ],
        ),
        (
            "lsp/snapshot.rs",
            &[
                (
                    "with_source_paths",
                    "e8d68037278e82bc4cf94b30af1d94531f7dde2afba792ed9edafc44638e4734",
                ),
                (
                    "same_editor_view",
                    "77bee5047ee8305b3f0bf0c0a4a5c92b37b620890a5773767bba4983fdd480bf",
                ),
                (
                    "covers",
                    "c056695ecf06d36cd0a9d9be0d4e18abaef3ef67782aa820bb634f7d1650bc6c",
                ),
                (
                    "source_path",
                    "1e14e60b3e75fb58b27d55c27671b4c57300edab9d01068b32cae2343432c847",
                ),
                (
                    "version",
                    "ceaf3db7590d90e71d3fea03f2cbbde9c9bbc936a0c5df6abf8c6cab8acf411d",
                ),
            ],
        ),
    ];
    for &(path, guards) in guards {
        let text = subject.source(path)?;
        for &(name, digest) in guards {
            let (indent, symbol) = match name.strip_prefix("module::") {
                Some(name) => ("", name),
                None => ("    |", name),
            };
            let pattern = format!(r"(?ms)^({indent})(?:pub(?:\(crate\))? )?fn {symbol}\(.*?^\1\}}");
            let body = unique(&text, &pattern)?;
            if fingerprint(&body[0]) != digest {
                return Err(
                    format!("{path}:{name} changed. Review its proof correspondence.").into(),
                );
            }
        }
    }
    Ok(())
}

fn model(subject: &Subject) -> Result {
    let original = subject.template("guard.rs")?;
    subject.verify("guard", &original, FLAGS, Expect::Verified(5))?;
    let first = "    (forall |u: int| saved.contains_key(u)";
    let comment = "    // Conversely every currently open";
    let second = "    && (forall |u: int| open.contains_key(u)";
    let (prefix, rest) = split(&original, first)?;
    let (_, after) = split(rest, comment)?;
    let (through, rest) = split(&original, second)?;
    let (_, tail) = rest
        .split_once("\n}\n")
        .ok_or("missing source relation end")?;
    subject.verify(
        "missing_saved_to_open",
        &format!("{prefix}    true\n{comment}{after}"),
        FLAGS,
        POST,
    )?;
    subject.verify(
        "missing_open_to_saved",
        &format!("{through}    && true\n}}\n{tail}"),
        FLAGS,
        POST,
    )?;
    for (name, test, failure) in [
        (
            "missing_inventory_size",
            "disk.dom().len() == sources.dom().len()",
            "precondition not satisfied",
        ),
        (
            "missing_closed_bytes",
            "disk[p] == sources[p]",
            "assertion failed",
        ),
    ] {
        subject.verify(
            name,
            &once(&original, test, "true")?,
            FLAGS,
            Expect::Rejected(&[failure]),
        )?;
    }
    Ok(())
}

fn method<'a>(source: &'a str, name: &str, visibility: &str) -> Result<&'a str> {
    let pattern = format!(r"(?ms)^    {visibility}fn {name}\(.*?^    \}}");
    Ok(unique(source, &pattern)?.get(0).unwrap().as_str())
}

fn focused(subject: &Subject, state: &str, snapshot: &str) -> Result {
    let document = once(
        method(state, "document", "pub ")?,
        "-> Option<&OpenDocument> {",
        r#"-> (ret: Option<&OpenDocument>)
        requires btree_map_wf(&self.documents),
        ensures
            ret is Some <==> self.documents@.contains_key(*uri),
    {"#,
    )?;
    let id = once(
        method(snapshot, "id", "pub ")?,
        "-> SnapshotId {",
        "-> (id: SnapshotId) ensures id == self.id_model() {",
    )?;
    let focus = once(
        method(state, "focused_worker_result_is_obsolete", "pub ")?,
        "-> bool {",
        r#"-> (obsolete: bool)
        requires
            btree_map_wf(&self.documents),
            btree_map_wf(&self.focused_by_uri),
        ensures
            !self.documents@.contains_key(*uri) ==> obsolete,
            !self.focused_by_uri@.contains_key(*uri) ==> obsolete,
            self.focused_by_uri@.contains_key(*uri) && *file_path != *self.focused_by_uri@[*uri].file_path ==> obsolete,
            self.focused_by_uri@.contains_key(*uri)
                && snapshot.id_model() < self.focused_by_uri@[*uri].freshness_watermark
                ==> obsolete,
    {"#,
    )?;
    let mut proof = subject.template("focused.rs.in")?;
    for (key, code) in [
        ("VERSION_GETTER", method(state, "version", "pub ")?),
        ("ID_GETTER", &id),
        ("COVERS", method(snapshot, "covers", "pub ")?),
        ("DOCUMENT", &document),
        ("FOCUS", &focus),
    ] {
        proof = once(&proof, key, code.trim_start())?;
    }
    let proof = proof.replace("    pub fn ", "    fn ");
    subject.verify("original", &proof, FLAGS, Expect::Verified(5))?;
    let mutant = once(
        &proof,
        "            || snapshot.id() < focused.freshness_watermark\n",
        "",
    )?;
    subject.verify("negative", &mutant, FLAGS, POST)
}
