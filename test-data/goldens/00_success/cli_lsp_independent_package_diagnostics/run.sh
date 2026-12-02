#!/bin/sh
# The JS target selects the full compiler. The case uses its public LSP.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/lsp-multiple-packages.XXXXXXXX")
trap 'rm -rf "$scratch"' EXIT
cp -R workdir "$scratch/project"
cd "$scratch/project"
python3 - <<'PY'
import json
import os
from pathlib import Path
import subprocess
import threading

root = Path.cwd()
nested = root / "nested"
nested.mkdir()
(nested / "nested.pkg.kio").write_text("pkg nested;\nbridge { main }\n")
(nested / "main.kio").write_text((root / "main.kio").read_text())
server = subprocess.Popen([os.environ["KIO_BIN"], "lsp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
watchdog = threading.Timer(15, server.kill)
watchdog.start()


def send(*messages):
    frames = []
    for method, params, request_id in messages:
        message = {"jsonrpc": "2.0", "method": method}
        if params is not None:
            message["params"] = params
        if request_id is not None:
            message["id"] = request_id
        body = json.dumps(message).encode()
        frames.append(b"Content-Length: %d\r\n\r\n" % len(body) + body)
    server.stdin.write(b"".join(frames))
    server.stdin.flush()


def receive():
    headers = {}
    while (line := server.stdout.readline()).strip():
        key, value = line.decode().split(":", 1)
        headers[key.lower()] = value.strip()
    assert "content-length" in headers, "LSP did not publish both packages' diagnostics"
    return json.loads(server.stdout.read(int(headers["content-length"])))


def wait_for_response(request_id):
    while (message := receive()).get("id") != request_id:
        pass
    assert "error" not in message, message


def expect_diagnostics(version, expected):
    pending = dict(expected)
    while pending:
        message = receive()
        if message.get("method") != "textDocument/publishDiagnostics":
            continue
        data = message["params"]
        uri = data["uri"]
        if data.get("version") == version and uri in pending:
            name = pending.pop(uri)
            if name is None:
                assert not data["diagnostics"], data
            else:
                assert any(d.get("data", {}).get("unresolvedName") == name
                           for d in data["diagnostics"]), data


def edit(uri, source, version):
    return ("textDocument/didChange", {
        "textDocument": {"uri": uri, "version": version},
        "contentChanges": [{"text": source}],
    }, None)


try:
    send(("initialize", {"rootUri": root.as_uri(), "capabilities": {}}, 1))
    wait_for_response(1)
    send(("initialized", {}, None))
    files = [root / "main.kio", nested / "main.kio"]
    uris = [file.as_uri() for file in files]
    good = [file.read_text() for file in files]
    names = ["missing_parent", "missing_nested"]
    bad = [text.replace("{ () }", f"{{ {name}() }}") for text, name in zip(good, names)]
    assert all(edited != original for edited, original in zip(bad, good))
    for uri, text, name, original in zip(uris, bad, names, good):
        send(("textDocument/didOpen", {
            "textDocument": {"uri": uri, "version": 1, "languageId": "kio", "text": text},
        }, None))
        expect_diagnostics(1, {uri: name})
        send(edit(uri, original, 2))
        expect_diagnostics(2, {uri: None})

    send(*(edit(uri, text, 3) for uri, text in zip(uris, bad)))
    expect_diagnostics(3, zip(uris, names))
    send(*(edit(uri, text, 4) for uri, text in zip(reversed(uris), reversed(good))))
    expect_diagnostics(4, dict.fromkeys(uris))

    send(edit(uris[1], bad[1], 5))
    expect_diagnostics(5, {uris[1]: names[1]})
    (nested / "nested.pkg.kio").unlink()
    send(
        ("textDocument/didClose", {"textDocument": {"uri": uris[1]}}, None),
        ("textDocument/didOpen", {"textDocument": {
            "uri": uris[1], "version": 5, "languageId": "kio",
            "text": good[1].replace("mod main;", "mod nested/main;"),
        }}, None),
    )
    expect_diagnostics(5, {uris[1]: None})

    send(("shutdown", None, 2))
    wait_for_response(2)
    send(("exit", None, None))
    assert server.wait() == 0
finally:
    watchdog.cancel()
    if server.poll() is None:
        server.kill()
        server.wait()
PY
