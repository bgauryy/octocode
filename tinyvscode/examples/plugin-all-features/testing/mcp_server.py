#!/usr/bin/env python3
"""Offline stdio MCP fixture. Add explicitly in Settings; plugins do not register it."""
import json
import sys

for line in sys.stdin:
    request = json.loads(line)
    if 'id' not in request:
        continue
    method = request.get('method')
    result = None
    error = None
    if method == 'initialize':
        result = {'protocolVersion': request.get('params', {}).get('protocolVersion', '2025-03-26'),
                  'capabilities': {'tools': {}}, 'serverInfo': {'name': 'feature-lab', 'version': '1.0.0'}}
    elif method == 'tools/list':
        result = {'tools': [{'name': 'fixture_status', 'description': 'Return the deterministic Feature Lab status.',
                            'inputSchema': {'type': 'object', 'properties': {}, 'additionalProperties': False},
                            'annotations': {'readOnlyHint': True}}]}
    elif method == 'tools/call' and request.get('params', {}).get('name') == 'fixture_status':
        result = {'content': [{'type': 'text', 'text': 'Feature Lab external MCP fixture is ready.'}]}
    elif method == 'ping':
        result = {}
    else:
        error = {'code': -32601, 'message': 'Method or fixture tool not found'}
    response = {'jsonrpc': '2.0', 'id': request['id']}
    response['error' if error else 'result'] = error if error else result
    print(json.dumps(response), flush=True)
