import json, sys
def write(message):
    body = json.dumps(message).encode()
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
    sys.stdout.buffer.flush()
while True:
    length = None
    while True:
        line = sys.stdin.buffer.readline()
        if not line: sys.exit(0)
        line = line.strip()
        if not line: break
        name, _, value = line.partition(b":")
        if name.lower() == b"content-length": length = int(value)
    if length > (1 << 20):
        write({"jsonrpc": "2.0", "id": "ask", "method": "workspace/configuration", "params": {"items": [{}]}})
        for i in range(4000):
            write({"jsonrpc": "2.0", "method": "window/logMessage", "params": {"type": 4, "message": "x" * 200}})
    message = json.loads(sys.stdin.buffer.read(length))
    method = message.get("method")
    if method == "initialize":
        write({"jsonrpc": "2.0", "id": message["id"], "result": {"capabilities": {"hoverProvider": True}}})
    elif method == "textDocument/hover":
        write({"jsonrpc": "2.0", "id": message["id"], "result": {"contents": "still talking"}})
    elif method == "exit":
        break
