import json, sys

cancelled = False
authenticated = False

def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

for raw in sys.stdin:
    msg = json.loads(raw)
    method = msg.get("method")
    mid = msg.get("id")
    params = msg.get("params") or {}
    if method == "initialize":
        send({
            "jsonrpc": "2.0",
            "id": mid,
            "result": {
                "protocolVersion": 1,
                "authMethods": [{"id":"fixture-login", "name":"Test account"}],
                "agentInfo": {"name": "fake-acp", "version": "1.2.0"},
                "agentCapabilities": {
                    "loadSession": True,
                    "sessionCapabilities": {"list": {}}
                }
            }
        })
    elif method == "authenticate":
        assert params["methodId"] == "fixture-login"
        authenticated = True
        send({"jsonrpc":"2.0","id":mid,"result":{}})
    elif method == "session/new":
        if not authenticated:
            send({"jsonrpc":"2.0","id":mid,"error":{"code":-32000,"message":"Authentication required"}})
            continue
        mcp = params.get("mcpServers") or []
        assert len(mcp) == 1 and mcp[0]["name"] == "tinyeditor"
        send({"jsonrpc": "2.0", "id": mid, "result": {"sessionId": "sess-1"}})
    elif method == "session/list":
        if "cursor" not in params:
            directory = params["cwd"]
            send({"jsonrpc":"2.0","id":mid,"result":{"sessions":[{"sessionId":"sess-new","cwd":directory},{"sessionId":"other","cwd":directory+"/other"}],"nextCursor":"older"}})
        else:
            assert params["cwd"] == directory and params["cursor"] == "older"
            send({"jsonrpc":"2.0","id":mid,"result":{"sessions":[{"sessionId":"sess-new","cwd":directory},{"sessionId":"unscoped"},{"sessionId":"sess-old","cwd":directory,"title":"Fix parser","updatedAt":"12:00"}],"_meta":{"tinyeditor/unreadableJournals":1}}})
    elif method == "session/load":
        sid = params["sessionId"]
        send({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": sid,
                "update": {
                    "sessionUpdate": "agent_message_chunk",
                    "content": {"type": "text", "text": "Restored history."}
                }
            }
        })
        send({"jsonrpc": "2.0", "id": mid, "result": {}})
    elif method == "session/cancel":
        cancelled = True
    elif method == "session/prompt":
        sid = params["sessionId"]
        text = params["prompt"][0]["text"]
        if text == "cancel-me":
            while True:
                line = sys.stdin.readline()
                if not line:
                    break
                inner = json.loads(line)
                if inner.get("method") == "session/cancel":
                    send({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "cancelled"}})
                    break
            continue
        # Unknown update variant must be ignored cleanly.
        send({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {"sessionId": sid, "update": {"sessionUpdate": "unknown_future_event"}}
        })
        send({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": sid,
                "update": {
                    "sessionUpdate": "agent_thought_chunk",
                    "content": {"type": "text", "text": "Checking file..."}
                }
            }
        })
        # Read unsaved editor text through fs/read_text_file.
        send({"jsonrpc": "2.0", "id": 91, "method": "fs/read_text_file", "params": {"path": "src/main.rs"}})
        read_reply = json.loads(sys.stdin.readline())
        current = read_reply["result"]["content"]
        # Ask permission before editing.
        send({
            "jsonrpc": "2.0",
            "id": 92,
            "method": "session/request_permission",
            "params": {
                "sessionId": sid,
                "toolCall": {"toolCallId": "tc-1", "title": "Write src/main.rs"},
                "options": [
                    {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
                    {"optionId": "deny", "name": "Deny", "kind": "reject_once"}
                ]
            }
        })
        perm_reply = json.loads(sys.stdin.readline())
        chosen = perm_reply["result"]["outcome"]["optionId"]
        if chosen == "allow":
            send({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {
                        "sessionUpdate": "tool_call",
                        "toolCallId": "tc-1",
                        "title": "Edit src/main.rs",
                        "status": "completed",
                        "locations": [{"path": "src/main.rs", "line": 2}],
                        "content": [{"type": "diff", "path": "src/main.rs"}]
                    }
                }
            })
            send({
                "jsonrpc": "2.0",
                "id": 93,
                "method": "fs/write_text_file",
                "params": {"path": "src/main.rs", "content": current + "// agent\n"}
            })
            _ = json.loads(sys.stdin.readline())
        send({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": sid,
                "update": {
                    "sessionUpdate": "agent_message_chunk",
                    "content": {"type": "text", "text": "Updated `src/main.rs`."}
                }
            }
        })
        send({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "end_turn"}})
