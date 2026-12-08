import json, re, sys

sync = json.loads(sys.argv[1])
docs = {}
changes = []
saves = []


def read():
    length = 0
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None, 0
        line = line.strip()
        if not line:
            break
        name, _, value = line.partition(b":")
        if name.lower() == b"content-length":
            length = int(value)
    raw = sys.stdin.buffer.read(length)
    return json.loads(raw), len(raw)


def write(message):
    body = json.dumps(message).encode()
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
    sys.stdout.buffer.flush()


def split_lsp_lines(text):
    lines = []
    pos = 0
    for match in re.finditer(r"\r\n|\n|\r", text):
        lines.append(text[pos : match.end()])
        pos = match.end()
    if pos < len(text):
        lines.append(text[pos:])
    return lines


def utf16_col_to_py_index(line_str, target_units):
    content = line_str.rstrip("\r\n")
    units = 0
    for idx, ch in enumerate(content):
        ch_units = 2 if ord(ch) > 0xFFFF else 1
        if units + ch_units > target_units:
            return idx
        units += ch_units
    return len(content)


def pos_to_py_index(text, pos):
    lines = split_lsp_lines(text)
    target_line = pos["line"]
    if target_line >= len(lines):
        return len(text)
    offset = sum(len(line) for line in lines[:target_line])
    return offset + utf16_col_to_py_index(lines[target_line], pos["character"])


def apply(text, change):
    if "range" not in change:
        return change["text"]
    start = pos_to_py_index(text, change["range"]["start"])
    end = pos_to_py_index(text, change["range"]["end"])
    return text[:start] + change["text"] + text[end:]


def report(uri, version):
    write(
        {
            "jsonrpc": "2.0",
            "method": "textDocument/publishDiagnostics",
            "params": {"uri": uri, "version": version, "diagnostics": []},
        }
    )


while True:
    message, raw_len = read()
    if message is None:
        break
    method, params = message.get("method"), message.get("params") or {}
    if method == "initialize":
        capabilities = {"hoverProvider": True}
        if sync is not None:
            capabilities["textDocumentSync"] = sync
        write(
            {
                "jsonrpc": "2.0",
                "id": message["id"],
                "result": {"capabilities": capabilities},
            }
        )
    elif method == "textDocument/didOpen":
        document = params["textDocument"]
        docs[document["uri"]] = document["text"]
        report(document["uri"], document["version"])
    elif method == "textDocument/didChange":
        document = params["textDocument"]
        content_changes = params["contentChanges"]
        changes.append(
            {
                "version": document["version"],
                "contentChanges": content_changes,
                "contentChangesBytes": len(
                    json.dumps(content_changes, separators=(",", ":")).encode()
                ),
                "frameBytes": raw_len,
            }
        )
        for change in content_changes:
            docs[document["uri"]] = apply(docs[document["uri"]], change)
        report(document["uri"], document["version"])
    elif method == "textDocument/didSave":
        saves.append({"hasText": "text" in params, "text": params.get("text")})
    elif method == "textDocument/didClose":
        docs.pop(params["textDocument"]["uri"], None)
    elif method == "textDocument/hover":
        uri = params["textDocument"]["uri"]
        pos = params["position"]
        doc = docs.get(uri)
        if pos["character"] == 1:
            state = {"text": doc, "changes": changes, "saves": saves}
        else:
            lines = split_lsp_lines(doc) if doc is not None else []
            sample_line = (
                lines[pos["line"]].rstrip("\r\n") if pos["line"] < len(lines) else None
            )
            state = {
                "docLen": len(doc.encode()) if doc is not None else None,
                "sampleLine": sample_line,
                "changes": changes,
                "saves": saves,
            }
        write(
            {
                "jsonrpc": "2.0",
                "id": message["id"],
                "result": {"contents": {"kind": "markdown", "value": json.dumps(state)}},
            }
        )
    elif method == "exit":
        break
