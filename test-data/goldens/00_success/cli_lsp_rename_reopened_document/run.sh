#!/bin/sh
# The JS target selects the full compiler. The case uses its public LSP.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/lsp-rename.XXXXXXXX")
trap 'rm -rf "$scratch"' EXIT
cp -R workdir "$scratch/project"
cd "$scratch/project"
python3 - <<'PY'
import json
import os
import subprocess
import threading
from pathlib import Path

root = Path.cwd()
server = subprocess.Popen([os.environ["KIO_BIN"], "lsp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
watchdog = threading.Timer(15, server.kill)
watchdog.start()
request_id = 0


def send(method, params=None, id=None):
    msg = {"jsonrpc": "2.0", "method": method, "params": params}
    if id is not None:
        msg["id"] = id
    body = json.dumps(msg).encode()
    server.stdin.write(f"Content-Length: {len(body)}\r\n\r\n".encode() + body)
    server.stdin.flush()


def wait_for(predicate):
    while True:
        headers = {}
        while (line := server.stdout.readline()).strip():
            key, value = line.decode().split(":", 1)
            headers[key.lower()] = value.strip()
        assert "content-length" in headers, "LSP stopped before its expected reply"
        message = json.loads(server.stdout.read(int(headers["content-length"])))
        if predicate(message):
            return message


def request(method, params=None):
    global request_id
    request_id += 1
    send(method, params, request_id)
    reply = wait_for(lambda msg: msg.get("id") == request_id)
    assert "error" not in reply, reply
    return reply["result"]


def open_document(uri, text, version=1):
    send("textDocument/didOpen", {
        "textDocument": {"uri": uri, "languageId": "kio", "version": version, "text": text},
    })


def change(uri, text, version):
    send("textDocument/didChange", {
        "textDocument": {"uri": uri, "version": version},
        "contentChanges": [{"text": text}],
    })


def diagnostic(uri, version, matches):
    def is_expected(message):
        params = message.get("params", {})
        return (message.get("method") == "textDocument/publishDiagnostics"
                and params.get("uri") == uri and params.get("version") == version
                and any(matches(item) for item in params["diagnostics"]))
    return next(item for item in wait_for(is_expected)["params"]["diagnostics"] if matches(item))


try:
    request("initialize", {"rootUri": root.as_uri(), "capabilities": {}})
    send("initialized", {})
    path = root / "main.kio"
    uri = path.as_uri()
    source = path.read_text()
    open_document(uri, source)
    diagnostic(uri, 1, lambda item: item["severity"] == 2 and "other" in item["message"])

    def rename_sites():
        edit = request("textDocument/rename", {**position, "newName": "renamed"})
        if edit is None:
            return None
        [change] = edit["documentChanges"]
        assert change["textDocument"] == {"uri": uri, "version": version}, edit
        return [entry["range"]["start"] for entry in change["edits"]]

    def at(offset):
        prefix = source[:offset]
        return {"line": prefix.count("\n"), "character": len(prefix.rsplit("\n", 1)[-1])}

    use = at(source.rfind("value"))
    position = {"textDocument": {"uri": uri}, "position": use}
    version = 1
    prepared = request("textDocument/prepareRename", position)
    assert prepared["placeholder"] == "value", prepared
    assert rename_sites() == [at(source.index("value")), use]

    reopened = source.replace("let _ = value", "let _ = other")
    head, _, tail = reopened.rpartition("()")
    broken = head + "missing()" + tail
    send("textDocument/didClose", {"textDocument": {"uri": uri}})
    open_document(uri, broken, version)
    diagnostic(uri, version, lambda item: item.get("data", {}).get("unresolvedName") == "missing")
    assert request("textDocument/prepareRename", position) is None
    assert rename_sites() is None

    version = 2
    change(uri, reopened, version)
    diagnostic(uri, version, lambda item: item["severity"] == 2 and "value" in item["message"])
    prepared = request("textDocument/prepareRename", position)
    assert prepared["placeholder"] == "other", prepared
    assert rename_sites() == [at(source.index("other")), use]

    provider = root / "provider.kio"
    provider_uri = provider.as_uri()
    provider_source = provider.read_text()
    provider_rename = {
        "textDocument": {"uri": uri},
        "position": at(source.rfind("provide")),
        "newName": "supplied",
    }

    def provider_declaration_line():
        edit = request("textDocument/rename", provider_rename)
        if edit is None:
            return None
        [change] = [change for change in edit["documentChanges"]
                    if change["textDocument"]["uri"] == provider_uri]
        assert change["textDocument"].get("version") is None
        [replacement] = change["edits"]
        return replacement["range"]["start"]["line"]

    old_line = provider_source.splitlines().index("pub fn provide() { () }")
    assert provider_declaration_line() == old_line
    provider.write_text(provider_source.replace(
        "pub fn provide", "pub fn unrelated() { () }\n\npub fn provide",
    ))
    assert provider_declaration_line() is None
    diagnostic(uri, version, lambda item: item["severity"] == 2 and "value" in item["message"])
    assert provider_declaration_line() == old_line + 2
    request("shutdown")
    send("exit")
    assert server.wait() == 0
finally:
    watchdog.cancel()
    if server.poll() is None:
        server.kill()
        server.wait()
PY
