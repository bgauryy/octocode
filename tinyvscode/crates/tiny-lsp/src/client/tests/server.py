import json, sys
client = {}
root_uri = "file:///"
held = []
replies = []
def answer(message, result):
    return {"jsonrpc": "2.0", "id": message["id"], "result": result}
def echo(message):
    return json.dumps(message["params"].get("context"), sort_keys=True)
def read():
    length = 0
    while True:
        line = sys.stdin.buffer.readline()
        if not line: return None
        line = line.strip()
        if not line: break
        name, _, value = line.partition(b":")
        if name.lower() == b"content-length": length = int(value)
    return json.loads(sys.stdin.buffer.read(length))
def write(message):
    body = json.dumps(message).encode()
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
    sys.stdout.buffer.flush()
def report(uri, text):
    write({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": {"uri": uri, "diagnostics": [
        {"range": {"start": {"line": 1, "character": 4}, "end": {"line": 1, "character": 5}}, "severity": 1, "message": "length %d" % len(text)},
        {"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}, "severity": 2, "message": "a warning"}]}})
while True:
    message = read()
    if message is None: break
    method = message.get("method")
    if method == "initialize":
        client = message["params"]["capabilities"]
        root_uri = message["params"].get("rootUri") or "file:///"
        write({"jsonrpc": "2.0", "id": 99, "method": "workspace/configuration", "params": {"items": [{"section": "a"}, {"section": "b"}]}})
        write({"jsonrpc": "2.0", "id": 98, "method": "custom/unknown", "params": {}})
        write({"jsonrpc": "2.0", "id": "progress", "method": "window/workDoneProgress/create", "params": {"token": "t"}})
        write({"jsonrpc": "2.0", "id": 96, "method": "workspace/applyEdit", "params": {"edit": {}}})
        write({"jsonrpc": "2.0", "id": None, "method": "window/logMessage", "params": {"type": 3, "message": "a notification with a null id"}})
        write(answer(message, {"capabilities": {
            "hoverProvider": True, "definitionProvider": {"workDoneProgress": False},
            "workspaceSymbolProvider": {"workDoneProgress": True},
            "completionProvider": {"triggerCharacters": [".", ":"], "resolveProvider": True},
            "signatureHelpProvider": {"triggerCharacters": ["(", ","], "retriggerCharacters": [")"]}}}))
    elif method == "textDocument/hover":
        line = message["params"]["position"]["line"]
        if line == 9:
            held.append(message["id"])
        elif line == 8:
            sys.exit(0)
        elif line == 7:
            sys.stdout.buffer.write(b"Content-Length: 5\r\n\r\nnot j")
            write(answer(message, {"contents": [{"language": "rust", "value": "fn f()"}]}))
        elif line == 11:
            sys.stdout.buffer.write(b"X-No-Length: 1\r\n\r\n")
            sys.stdout.buffer.flush()
        elif line == 6:
            write(answer(message, {"contents": {"kind": "markdown", "value": json.dumps(sorted(replies, key=lambda r: str(r.get("id"))), sort_keys=True)}}))
        elif line == 5:
            write(answer(message, {"contents": {"kind": "markdown", "value": json.dumps(client["textDocument"], sort_keys=True)}}))
        elif line == 0:
            write(answer(message, None))
        else:
            write(answer(message, {"contents": [{"language": "rust", "value": "fn f()"}, "docs"],
                "range": {"start": {"line": line, "character": 2}, "end": {"line": line, "character": 4}}}))
    elif method == "textDocument/completion":
        write(answer(message, {"isIncomplete": True, "items": [
            {"label": "push", "insertTextFormat": 2, "insertText": "push(${1:v})$0", "detail": echo(message), "data": 7}]}))
    elif method == "completionItem/resolve":
        item = message["params"]
        write(answer(message, dict(item, documentation={"kind": "markdown", "value": "resolved %s" % item.get("data")})))
    elif method == "textDocument/signatureHelp":
        write(answer(message, {"activeParameter": 1, "signatures": [{"label": "fn foo(a: u8, b: &str)",
            "documentation": {"kind": "markdown", "value": echo(message)},
            "parameters": [{"label": [7, 12]}, {"label": "b: &str"}]}]}))
    elif method == "$/cancelRequest":
        cancelled = message["params"]["id"]
        if cancelled in held:
            held.remove(cancelled)
            write({"jsonrpc": "2.0", "id": cancelled, "error": {"code": -32800, "message": "cancelled"}})
        write({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": {"uri": "file:///cancelled", "diagnostics": [
            {"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}, "message": "cancelled %d" % cancelled}]}})
    elif method == "textDocument/didOpen":
        document = message["params"]["textDocument"]
        if document["uri"].endswith("/exit-now.rs"): sys.exit(0)
        report(document["uri"], document["text"])
    elif method == "textDocument/didChange":
        report(message["params"]["textDocument"]["uri"], message["params"]["contentChanges"][0]["text"])
    elif method == "textDocument/definition":
        uri = message["params"]["textDocument"]["uri"]
        if message["params"]["position"]["line"] == 0:
            write({"jsonrpc": "2.0", "id": message["id"], "result": None})
        else:
            target = uri.rsplit("/", 1)[0] + "/other.rs"
            write({"jsonrpc": "2.0", "id": message["id"], "result": [{"uri": target, "range": {"start": {"line": 2, "character": 4}, "end": {"line": 2, "character": 9}}}]})
    elif method == "workspace/symbol":
        query = message["params"].get("query", "")
        if query == "Null":
            write(answer(message, None))
        else:
            symbols = [
                {"name": "AlphaStruct", "kind": 23, "containerName": "alpha_mod",
                    "location": {"uri": root_uri + "/src/alpha.rs",
                        "range": {"start": {"line": 4, "character": 11}, "end": {"line": 4, "character": 22}}}},
                {"name": "alpha_fn", "kind": 12,
                    "location": {"uri": root_uri + "/src/alpha.rs"}},
                {"name": "BetaConst", "kind": 14,
                    "location": {"uri": root_uri + "/src/beta.rs",
                        "range": {"start": {"line": 0, "character": 6}, "end": {"line": 0, "character": 15}}}},
            ]
            write(answer(message, [s for s in symbols if query.lower() in s["name"].lower()]))
    elif method == "exit":
        break
    elif method is None:
        replies.append(message)
