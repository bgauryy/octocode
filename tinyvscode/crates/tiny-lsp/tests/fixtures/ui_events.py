"""Deterministic LSP peer for actual transport and native editor interaction tests."""
import json
import sys
from pathlib import Path


def send(value):
    body = json.dumps({"jsonrpc": "2.0", **value}).encode()
    sys.stdout.buffer.write(f"Content-Length: {len(body)}\r\n\r\n".encode() + body)
    sys.stdout.buffer.flush()


def event(method, params, request_id=None):
    value = {"method": method, "params": params}
    if request_id is not None:
        value["id"] = request_id
    send(value)


uri = None
while True:
    headers = {}
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            sys.exit(0)
        if line in (b"\r\n", b"\n"):
            break
        key, value = line.decode().split(":", 1)
        headers[key.lower()] = value.strip()
    msg = json.loads(sys.stdin.buffer.read(int(headers["content-length"])))
    method = msg.get("method")
    params = msg.get("params", {})
    if len(sys.argv) > 1:
        with Path(sys.argv[1]).open("a") as log:
            log.write(json.dumps(msg) + "\n")
    if method == "initialize":
        event("window/logMessage", {"type": 3, "message": "Server startup output"})
        send({"id": msg["id"], "result": {"capabilities": {
            "textDocumentSync": {"openClose": True, "change": 2},
            "semanticTokensProvider": {"legend": {"tokenTypes": ["function", "keyword"], "tokenModifiers": []}, "full": True, "range": True}
        }}})
    elif method == "initialized":
        event("window/showMessage", {"type": 2, "message": "LSP warning reached editor"})
        event("$/progress", {"token": "index", "value": {"kind": "begin", "title": "Indexing fixture", "cancellable": True, "percentage": 20}})
        event("window/showMessageRequest", {"type": 3, "message": "LSP action needed", "actions": [{"title": "Run LSP action", "tag": "preserved"}]}, "choice")
    elif method == "textDocument/didOpen":
        uri = params["textDocument"]["uri"]
    elif method in ("textDocument/semanticTokens/full", "textDocument/semanticTokens/range"):
        line = params.get("range", {}).get("start", {}).get("line", 0)
        send({"id": msg["id"], "result": {"data": [line, 0, 2, 1, 0, 0, 3, 4, 0, 0]}})
    elif method == "window/workDoneProgress/cancel":
        event("$/progress", {"token": params["token"], "value": {"kind": "end", "message": "Cancelled"}})
    elif method == "shutdown":
        send({"id": msg["id"], "result": None})
    elif method == "exit":
        sys.exit(0)
    elif method is None and msg.get("id") == "choice":
        event("window/showMessage", {"type": 3, "message": "LSP action accepted" if msg.get("result") else "LSP action dismissed"})
        if uri and msg.get("result"):
            event("window/showDocument", {"uri": uri, "takeFocus": True, "selection": {"start": {"line": 1, "character": 0}, "end": {"line": 1, "character": 0}}}, "open")
    elif method is None and msg.get("id") == "open" and msg.get("result", {}).get("success"):
        event("workspace/applyEdit", {"label": "Insert server comment", "edit": {"changes": {uri: [{"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}, "newText": "// applied by LSP\n"}]}}}, "edit")
    elif "id" in msg and method:
        send({"id": msg["id"], "result": None})
