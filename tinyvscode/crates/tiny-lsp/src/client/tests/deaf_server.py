import json, sys, time
def write(message):
    body = json.dumps(message).encode()
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
    sys.stdout.buffer.flush()
def read():
    length = 0
    while True:
        line = sys.stdin.buffer.readline().strip()
        if not line: break
        name, _, value = line.partition(b":")
        if name.lower() == b"content-length": length = int(value)
    return json.loads(sys.stdin.buffer.read(length))
message = read()
write({"jsonrpc": "2.0", "id": message["id"], "result": {"capabilities": {}}})
read()
for i in range(20000):
    write({"jsonrpc": "2.0", "id": i, "method": "window/workDoneProgress/create", "params": {"token": i}})
write({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": {"uri": "file:///flooded", "diagnostics": []}})
time.sleep(600)
