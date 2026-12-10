#!/usr/bin/env python3
"""Verify the actual resource-only skill MCP endpoint without a model or account."""
import json
from pathlib import Path
import select
import subprocess
import sys

package = Path(__file__).resolve().parents[1]
server = subprocess.Popen([str(Path(sys.argv[1]).resolve()), '--share-skills', str(package / 'skills')],
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
try:
    def call(identifier, method, params):
        server.stdin.write(json.dumps({'jsonrpc': '2.0', 'id': identifier, 'method': method, 'params': params}) + '\n')
        server.stdin.flush()
        assert select.select([server.stdout], [], [], 15)[0], method
        reply = json.loads(server.stdout.readline())
        assert reply.get('id') == identifier and 'error' not in reply, reply
        return reply['result']
    init = call(1, 'initialize', {'protocolVersion': '2025-03-26', 'capabilities': {},
                                'clientInfo': {'name': 'feature-lab-test', 'version': '1'}})
    assert 'resources' in init['capabilities']
    skills = call(2, 'skills/list', {})['skills']
    assert len(skills) == 1, skills
    resources = call(3, 'resources/list', {})['resources']
    descriptor = next(r for r in resources if 'SKILL.md' in r['uri'])
    content = call(4, 'resources/read', {'uri': descriptor['uri']})['contents']
    assert content[0]['text'] == (package / 'skills/feature-lab/SKILL.md').read_text()
    print('PASS: headless skill catalog and exact descriptor resource')
finally:
    if server.poll() is None:
        server.terminate()
    server.wait(timeout=10)
