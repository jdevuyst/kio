"""Require renewed proof review when a guarded production decision changes."""
from hashlib import sha256
from pathlib import Path
import re
import sys

root = Path(sys.argv[1])
expected = {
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
        "rename_analysis_for_file": "b49a281958622bdcccaf3104633caca4c2fa1661935903186552060c144dcb1e",
    },
    "kio-rs/src/lsp/mod.rs": {
        "schedule_analysis": "a9ca7643871fca7b6656675c10c8c9388348496a1367cb2a872f3ef3d250870a",
        "rename_edit_sources_match_disk": "68e6cba5b3d75c4b7ce84a95301efd8283932c842fe791326edb3dbfe86b7c5f",
    },
    "kio-rs/src/lsp/snapshot.rs": {
        "with_source_paths": "e8d68037278e82bc4cf94b30af1d94531f7dde2afba792ed9edafc44638e4734",
        "covers": "c056695ecf06d36cd0a9d9be0d4e18abaef3ef67782aa820bb634f7d1650bc6c",
        "source_path": "1e14e60b3e75fb58b27d55c27671b4c57300edab9d01068b32cae2343432c847",
        "version": "ceaf3db7590d90e71d3fea03f2cbbde9c9bbc936a0c5df6abf8c6cab8acf411d",
    },
}
for file, methods in expected.items():
    text = (root / file).read_text()
    for name, digest in methods.items():
        matches = re.findall(r"^(?:    )?(?:pub(?:\(crate\))? )?fn " + re.escape(name)
                             + r"\(.*?^(?:    )?}", text, re.M | re.S)
        if len(matches) != 1 or sha256(matches[0].encode()).hexdigest() != digest:
            sys.exit(f"{file}:{name} changed; review proof correspondence and update this guard")
print("LSP proof's guarded source decisions match")
