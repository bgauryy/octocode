import json, sys
sync = json.loads(sys.argv[1])
docs = {}
log = []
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
def offset(units, position):
    at, line = 0, 0
    while line < position["line"]:
        if at >= len(units): return len(units)
        if units[at] == 10: line += 1
        elif units[at] == 13:
            if at + 1 < len(units) and units[at + 1] == 10: at += 1
            line += 1
        at += 1
    end = at
    while end < len(units) and units[end] not in (10, 13): end += 1
    return min(at + position["character"], end)
def apply(text, change):
    if "range" not in change: return change["text"]
    raw = text.encode("utf-16-le")
    units = [int.from_bytes(raw[i:i + 2], "little") for i in range(0, len(raw), 2)]
    start, end = offset(units, change["range"]["start"]), offset(units, change["range"]["end"])
    return (raw[:2 * start] + change["text"].encode("utf-16-le") + raw[2 * end:]).decode("utf-16-le")
def report(uri, version):
    write({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": {"uri": uri, "version": version, "diagnostics": []}})
while True:
    message = read()
    if message is None: break
    method, params = message.get("method"), message.get("params") or {}
    if method == "initialize":
        capabilities = {"hoverProvider": True}
        if sync is not None: capabilities["textDocumentSync"] = sync
        write({"jsonrpc": "2.0", "id": message["id"], "result": {"capabilities": capabilities}})
    elif method == "textDocument/didOpen":
        document = params["textDocument"]
        docs[document["uri"]] = document["text"]
        log.append(["open", document["version"]])
        report(document["uri"], document["version"])
    elif method == "textDocument/didChange":
        document = params["textDocument"]
        for change in params["contentChanges"]:
            docs[document["uri"]] = apply(docs[document["uri"]], change)
            log.append(["change", document["version"], "range" if "range" in change else "full"])
        report(document["uri"], document["version"])
    elif method == "textDocument/didSave":
        log.append(["save", params.get("text")])
    elif method == "textDocument/didClose":
        docs.pop(params["textDocument"]["uri"], None)
        log.append(["close"])
    elif method == "textDocument/hover":
        state = {"text": docs.get(params["textDocument"]["uri"]), "log": log}
        write({"jsonrpc": "2.0", "id": message["id"], "result": {"contents": {"kind": "markdown", "value": json.dumps(state)}}})
    elif method == "exit":
        break
