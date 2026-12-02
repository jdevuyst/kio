#!/bin/sh
# The JS target selects the full compiler. The case uses its public LSP.
set -eu
cd workdir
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
    consumer = root / "main.kio"
    provider = root / "provider.kio"
    uri = consumer.as_uri()
    provider_uri = provider.as_uri()
    source = consumer.read_text()
    provider_source = provider.read_text()
    open_document(provider_uri, provider_source)
    open_document(uri, source)
    diagnostic(uri, 1, lambda item: item["severity"] == 2 and "marker" in item["message"])

    head, _, tail = source.rpartition("()")
    unresolved = head + "missing()" + tail
    change(uri, unresolved, 2)
    reported = diagnostic(uri, 2, lambda item: item.get("data", {}).get("unresolvedName") == "missing")
    actions = request("textDocument/codeAction", {
        "textDocument": {"uri": uri},
        "range": reported["range"],
        "context": {"diagnostics": [reported], "only": ["quickfix"]},
    })
    [action] = [item for item in actions if item.get("data", {}).get("kind") == "autoImport"]
    ready = request("codeAction/resolve", action)
    [edit] = ready["edit"]["documentChanges"]
    assert edit["textDocument"] == {"uri": uri, "version": 2}, ready
    assert [item["newText"] for item in edit["edits"]] == [
        "\nimport provider as provider;", "provider.missing",
    ]

    change(provider_uri, provider_source.replace("missing", "alternate"), 2)
    assert request("codeAction/resolve", action).get("edit") is None
    change(provider_uri, provider_source.replace("pub fn missing", "fn missing"), 3)
    assert request("codeAction/resolve", action).get("edit") is None
    change(provider_uri, provider_source, 4)
    assert request("codeAction/resolve", action)["edit"] == ready["edit"]
    request("shutdown")
    send("exit")
    assert server.wait() == 0
finally:
    watchdog.cancel()
    if server.poll() is None:
        server.kill()
        server.wait()
PY
