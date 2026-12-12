"""Encode a generated ASCII Prime tree for the runtime stdin of a loader golden."""
import json
from pathlib import Path
import sys

def main():
    root = Path(sys.argv[1])
    paths = sorted((path for path in root.rglob("*.kio") if path.is_file()),
                   key=lambda path: path.relative_to(root).as_posix())
    if not paths:
        raise SystemExit(f"no Prime sources in {root}")
    records = []
    for path in paths:
        name = path.relative_to(root).as_posix()
        try:
            name.encode("ascii")
            body = path.read_bytes().decode("ascii")
        except UnicodeError:
            raise SystemExit(f"{name!r} exceeds the runner's ASCII input contract") from None
        records.extend((json.dumps(name), json.dumps(body)))
    print("\n".join(records))

if __name__ == "__main__":
    main()
