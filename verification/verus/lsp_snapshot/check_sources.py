"""Require renewed proof review when a guarded production decision changes."""
from hashlib import sha256
from pathlib import Path
import re
import sys

root = Path(sys.argv[1])
expected = {
    "kio-rs/src/package_collection.rs": {
        "package_source_paths": "30ebb2bf16f9e632d953c7175071df82b3fa2cf7d5eaef3b34f8992abe2c5b3c",
        # Follow the editor into the common file inventory. Its overlay
        # is authoritative and it never joins a saved-file session.
        "module::walk_with_overlay": "90146a36b70400a9082d38aa9defaf70da8fed2b1a7a904a3afdb60ea9af0777",
        "module::walk_inputs": "85c6a502bd073998dda27863e4af0dab19356c9cc936a4997370aa15c793befc",
        "module::parse_package_files": "7cc9921804d60d024dc776d147ff39c0290474f5e9f5adc081484888a009d2f5",
        "module::parse_package_sources": "0c022f114293e22c9aba8b69d4580753dc0576e42f2d55fbca4f72332729ab21",
        # Both package analysis and rename validation must visit every
        # package directory. Documentation has a separate filtered walk.
        "collect_kio_files": "706c3b86021469e740092bab43a2880678f8bcfa2cc78d471e6e2e599761d1dd",
        "collect_current_kio_files": "2e31d24c5917ae24e4183b8996c6d77f92caeb3a9f68e72eb63a057228a00385",
    },
    "kio-rs/src/lsp/state.rs": {
        "open_sources": "b119e660da0e94439deb59b517700b74bd5d37670498c6746ff94e0842b8903c",
        "version": "87c3b3ca94d4a8ce085899832ba7d217dff4418c5a84dae602cb40a202213fb1",
        "text": "689ed74926fc4edc2d301a1d14aa048dc56fa7c38ff0f785d18f8bb5b18ce59a",
        "source_matches_disk": "e9502cb190b6c53299e45d01b9eca402add2c55691cec13a03138865dff92c72",
        "entry_sources_are_current": "c05a3bcaa25f1542cf3312f25099c75599d0064ef7eebf86ea88adac67045c2d",
        "entry_covers_uri": "770cd41daba706b0358d627dd563fbd0678cc28a6910dbe5f9ba063b20a3a1a4",
        "focused_worker_result_is_obsolete": "90ef29f1c5d496de697326ff7e2b526f024b5ee15c925f78cd162302e51a2aa7",
        "worker_result_is_obsolete": "74b45d668ad26fb8ad080e5521e254af4263e027709616bdde91f7d48b017ac5",
        "completion_analysis_for_file": "9359aaf7fb747f5f23886894a1c7fbf3b59a1299e47fc8563721f40101f3da67",
        "rename_analysis_for_file": "11bbf6ae2c6cd3df5557be67efa0e6c6fd6f3963b449e662aaa4d382e72052fe",
    },
    "kio-rs/src/lsp/mod.rs": {
        "schedule_analysis": "620e1e7d63c9c485272fcc259aa247977d0b0221e90dd3888538db3c06006e05",
        "analysis_package_root_for": "170978ed8320122d9aba9c40c3a302d55f7039dd117ab680d9dccdc1c191425d",
        "schedule_reanalysis": "5f0e146924200851d963c688be39cc5166db9105c6640f951b8f8b94884d6ea5",
        "rename_edit_sources_match_disk": "0a3cbb69b42e3381db5418147645c79cc840976d57026a7d513dc32e0a28a06e",
    },
    "kio-rs/src/lsp/worker.rs": {
        "requests_substitute": "0de30ec52afb23cc43ff7801b36db793046c2732a05edf98edc4baa173154937",
        "covers_foreground_request": "c1dc56d7207f5e4aa897a51309d3422b95fdef00189ee1ec796859754ee7f26d",
    },
    "kio-rs/src/lsp/snapshot.rs": {
        "with_source_paths": "e8d68037278e82bc4cf94b30af1d94531f7dde2afba792ed9edafc44638e4734",
        "same_editor_view": "77bee5047ee8305b3f0bf0c0a4a5c92b37b620890a5773767bba4983fdd480bf",
        "covers": "c056695ecf06d36cd0a9d9be0d4e18abaef3ef67782aa820bb634f7d1650bc6c",
        "source_path": "1e14e60b3e75fb58b27d55c27671b4c57300edab9d01068b32cae2343432c847",
        "version": "ceaf3db7590d90e71d3fea03f2cbbde9c9bbc936a0c5df6abf8c6cab8acf411d",
    },
}
for file, methods in expected.items():
    text = (root / file).read_text()
    for name, digest in methods.items():
        indent = "" if name.startswith("module::") else "    |"
        pattern = rf"^(?P<indent>{indent})(?:pub(?:\(crate\))? )?fn " + re.escape(name.removeprefix("module::"))
        matches = list(re.finditer(pattern + r"\(.*?^(?P=indent)}", text, re.M | re.S))
        if len(matches) != 1 or sha256(matches[0].group().encode()).hexdigest() != digest:
            sys.exit(f"{file}:{name} changed; review proof correspondence and update this guard")
print("LSP proof's guarded source decisions match")
