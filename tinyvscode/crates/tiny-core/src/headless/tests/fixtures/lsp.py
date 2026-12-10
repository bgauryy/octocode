import json, os, sys, time
open(sys.argv[1], "w").write(str(os.getpid()))
def rd():
    n = 0
    while True:
        l = sys.stdin.buffer.readline()
        if not l: return None
        l = l.strip()
        if not l: break
        k, _, v = l.partition(b":")
        if k.lower() == b"content-length": n = int(v)
    return json.loads(sys.stdin.buffer.read(n))
def wr(m):
    b = json.dumps(m).encode()
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(b) + b); sys.stdout.buffer.flush()
def pub(u, v, t, tag):
    wr({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": {"uri": u, "version": v, "diagnostics": [
        {"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 5}}, "severity": 2,
         "message": "%s len=%d has_v2=%s" % (tag, len(t), "yes" if "42" in t else "no")}]}})
while True:
    m = rd()
    if m is None: break
    meth = m.get("method")
    if meth == "initialize":
        wr({"jsonrpc": "2.0", "id": m["id"], "result": {"capabilities": {"textDocumentSync": 1, "hoverProvider": True,
            "definitionProvider": True, "referencesProvider": True, "documentSymbolProvider": True, "workspaceSymbolProvider": True, "renameProvider": True, "documentFormattingProvider": True, "codeActionProvider": True}}})
    elif meth == "textDocument/didOpen":
        td = m["params"]["textDocument"]; pub(td["uri"], td.get("version", 1), td["text"], "open")
    elif meth == "textDocument/didChange":
        td = m["params"]["textDocument"]; time.sleep(0.06); pub(td["uri"], td.get("version", 2), m["params"]["contentChanges"][0]["text"], "edited")
    elif meth == "textDocument/references":
        u = m["params"]["textDocument"]["uri"]
        wr({"jsonrpc": "2.0", "id": m["id"], "result": [{"uri": u, "range": {"start": {"line": 0, "character": 3}, "end": {"line": 0, "character": 5}}}]})
    elif meth == "textDocument/documentSymbol":
        r = {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 10}}
        wr({"jsonrpc": "2.0", "id": m["id"], "result": [{"name": "hi", "kind": 12, "range": r, "selectionRange": r}]})
    elif meth in ("textDocument/rename", "textDocument/formatting", "textDocument/codeAction"):
        p = m["params"]; u = p["textDocument"]["uri"]
        edits = [{"range":{"start":{"line":0,"character":3},"end":{"line":0,"character":5}},"newText":p.get("newName", "formatted")}]
        result = {"changes":{u:edits}}
        if meth.endswith("formatting"):
            assert p["options"] == {"tabSize":2,"insertSpaces":True}
            result = edits
        elif meth.endswith("codeAction"):
            result = [{"title":"Fix name","edit":result}]
        wr({"jsonrpc":"2.0","id":m["id"],"result":result})
    elif meth == "shutdown": wr({"jsonrpc": "2.0", "id": m["id"], "result": None})
    elif meth == "exit": break
