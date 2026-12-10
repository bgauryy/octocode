#!/usr/bin/env python3
"""Check image integrity, CSP embedding and the real external MCP subprocess."""
import base64
import json
from pathlib import Path
import re
import struct
import subprocess
import sys
import zlib

package = Path(__file__).resolve().parents[1]
for name in ['icon.png', 'feature-map.png']:
    raw = (package / name).read_bytes()
    assert raw[:8] == b'\x89PNG\r\n\x1a\n'
    offset = 8
    while offset < len(raw):
        size = struct.unpack('>I', raw[offset:offset + 4])[0]
        chunk = raw[offset + 4:offset + 8 + size]
        crc = struct.unpack('>I', raw[offset + 8 + size:offset + 12 + size])[0]
        assert zlib.crc32(chunk) == crc, name
        offset += size + 12
    assert offset == len(raw)
page = (package / 'pages/settings.html').read_text()
embedded = re.search(r'data:image/png;base64,([^"\s]+)', page).group(1)
assert base64.b64decode(embedded) == (package / 'feature-map.png').read_bytes()
requests = [
    {'jsonrpc': '2.0', 'id': 1, 'method': 'initialize', 'params': {'protocolVersion': '2025-03-26'}},
    {'jsonrpc': '2.0', 'method': 'notifications/initialized'},
    {'jsonrpc': '2.0', 'id': 2, 'method': 'tools/list'},
    {'jsonrpc': '2.0', 'id': 3, 'method': 'tools/call', 'params': {'name': 'fixture_status', 'arguments': {}}},
]
run = subprocess.run([sys.executable, str(package / 'testing/mcp_server.py')],
                     input=''.join(json.dumps(r) + '\n' for r in requests), capture_output=True,
                     text=True, check=True, timeout=10)
replies = [json.loads(line) for line in run.stdout.splitlines()]
assert [r['id'] for r in replies] == [1, 2, 3]
assert replies[1]['result']['tools'][0]['name'] == 'fixture_status'
assert 'ready' in replies[2]['result']['content'][0]['text']
print('PASS: PNG chunk CRCs, exact embedded image, external MCP initialize/list/call')
