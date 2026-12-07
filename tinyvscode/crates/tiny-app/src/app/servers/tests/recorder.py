# A language server that records what it is told, one line per message, in the log file named
# by its first argument: "<pid> <tag> <event> ...". It asks for whole-text sync. A definition
# request is held until the next didClose, then answered with def.ts beside the closed file.
import json, os, sys
log_path, tag = sys.argv[1], (sys.argv[2] if len(sys.argv) > 2 else "-")
pid = os.getpid()
held = []
def log(*parts):
    with open(log_path, "a") as f:
        f.write(" ".join([str(pid), tag] + [str(p) for p in parts]) + "\n")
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
while True:
    message = read()
    if message is None: break
    method, params = message.get("method"), message.get("params") or {}
    document = params.get("textDocument") or {}
    if method == "initialize":
        log("init")
        write({"jsonrpc": "2.0", "id": message["id"], "result": {"capabilities": {
            "textDocumentSync": {"openClose": True, "change": 1, "save": {"includeText": False}},
            "definitionProvider": True}}})
    elif method == "textDocument/didOpen":
        log("open", document["uri"], document["languageId"], document["version"])
    elif method == "textDocument/didChange":
        log("change", document["uri"], document["version"])
    elif method == "textDocument/didSave":
        log("save", document["uri"])
    elif method == "textDocument/didClose":
        log("close", document["uri"])
        target = document["uri"].rsplit("/", 1)[0] + "/def.ts"
        for held_id in held:
            write({"jsonrpc": "2.0", "id": held_id, "result": {"uri": target, "range": {
                "start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}}})
        held = []
    elif method == "textDocument/definition":
        log("definition", document["uri"])
        held.append(message["id"])
    elif method == "exit":
        break
    elif "id" in message and method:
        write({"jsonrpc": "2.0", "id": message["id"], "result": None})
