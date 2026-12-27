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
            "lsp/live_syntax.rs",
            &[
                (
                    "new",
                    "40888f05d21225f41d3c7cf0e7bcde7acc0f011dcb406509863862cc49d4f636",
                ),
                (
                    "for_request",
                    "cab1a571ff0f09a55745210607772754d3aec02fcae5cf8e46d3b5ca683e3218",
                ),
                (
                    "binder",
                    "8c0bf66deadaf2a0f05dca9987658e80cb4cbcef34a81b1e13728293ef8c6b50",
                ),
            ],
        ),
        (
            "lsp/state.rs",
            &[
                (
                    "open_sources",
                    "356d34ccef1025e8f9ec57fe5df99808d26751fa945c78329025419acb374ea7",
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
                    "84abf01c9896b03117492760d582e9676acdbf486a785eebaf314a338e602e3f",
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
                    "a692bc211372650593233646225e017f659669450df7d00b4163939adacf7d84",
                ),
                (
                    "completion_entry_for_file",
                    "d465d9a24122b069f7d41fcfab21d90bd5473de8b4ab56251f4ea946dae835d0",
                ),
                (
                    "block_label_query_is_current",
                    "db77b72be10b46426dc056a265b4cf35e9e58894473a0bf1140218b7f2eed559",
                ),
                (
                    "rename_analysis_for_file",
                    "a5d82ac6ce2b9f6fa1e879b230d412997a5d0c56f838dc42c5b081d5ad1325a9",
                ),
            ],
        ),
        (
            "lsp/mod.rs",
            &[
                (
                    "hover_at",
                    "65b5f29e39d500dc1a12c6d0a76cad0932056de227d226253337184b71a930df",
                ),
                (
                    "schedule_analysis",
                    "54693d559b60cee7d6dcd749d840c65c138783116e6275ee40f94d95a9f5a291",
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
                    "bind_rename_to_open_buffers",
                    "62af2b6f283685faa60d9210173f8eaf99eb0298bbfd35a83b9638da795459dc",
                ),
                (
                    "rename_edit_sources_match_disk",
                    "13c959fcf2169899f38ac4d8eccf456663a3a101c377f3291090859835d3152b",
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
            "lsp/util.rs",
            &[
                (
                    "source_identity",
                    "bfed00cc4b0eaa2594488cbab3c84ebbed86057a6eeec070b5003f15870f83c5",
                ),
                (
                    "uri_to_source",
                    "c63ab8f83d35febbf61cfa6a8597374f218801867cb63dd50aea3716a200760a",
                ),
                (
                    "uri_to_source_path",
                    "de6433737af8e09a9ddb8923097dd788c7fa23fb7064c47420b1e6808d08d01a",
                ),
            ],
        ),
        (
            "lsp/snapshot.rs",
            &[
                (
                    "with_source_identities",
                    "677dc3131c2c95c24d6f7371e710682140e0e162dab7796a7a99189108fb23a0",
                ),
                (
                    "source_identity",
                    "14c023bb097c939ec7abcaf41611cb7e0dd935cc15b5bdf2048d27702a4485de",
                ),
                (
                    "with_source_paths",
                    "4e7ae6f6175924c54702cd563d60b4ad70d214a9c1c101171a5aacfd9ec2e1ce",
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
                    "b2fb1e61895399b98bd9b90aed474045b244ec837c3af26459f520fae86ec55b",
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
    let retargeted = original
        .replacen("open[u].target == saved[u].target &&", "", 1)
        .replacen("saved[u].target == open[u].target &&", "", 1);
    subject.verify("ignored_link_target", &retargeted, FLAGS, POST)?;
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
