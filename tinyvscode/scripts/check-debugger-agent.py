#!/usr/bin/env python3
"""ACP Tiny Agent + deterministic local provider + real bundled JS adapter.
Run from repository root after building: python3 tinyvscode/scripts/check-debugger-agent.py [--dev]
No external provider or API key is used. Trusted workspace UI controls run under the current agent permission policy.
"""
import http.server
import importlib.util
import json
import os
import queue
import subprocess
import sys
import threading
from pathlib import Path

spec = importlib.util.spec_from_file_location('debug_probe', Path(__file__).with_name('check-debuggers.py'))
probe = importlib.util.module_from_spec(spec)
spec.loader.exec_module(probe)
probe.prepare_fixtures()
action = None
sent = False
catalog_checked = False
class Provider(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass
    def do_POST(self):
        global sent, catalog_checked
        body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        assert any(t.get('function', {}).get('name') == 'debug' for t in body['tools'])
        catalog_checked = True
        if not sent:
            sent = True
            delta = {'tool_calls': [{'index': 0, 'id': 'debug_check', 'type': 'function',
                'function': {'name': 'debug', 'arguments': json.dumps(action)}}]}
            reason = 'tool_calls'
        else:
            delta, reason = {'content': 'Debug command completed.'}, 'stop'
        data = 'data: '+json.dumps({'choices': [{'index': 0, 'delta': delta, 'finish_reason': reason}]})+'\n\ndata: [DONE]\n\n'
        self.send_response(200)
        self.send_header('Content-Type', 'text/event-stream')
        self.send_header('Content-Length', str(len(data.encode())))
        self.end_headers()
        self.wfile.write(data.encode())

server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Provider)
threading.Thread(target=server.serve_forever, daemon=True).start()
(probe.HOME / 'config.toml').write_text(f'''[agent]
default_profile = "debug-check"
[agent.profiles.debug-check]
kind = "api"
wire = "openai-chat"
base_url = "http://127.0.0.1:{server.server_port}/v1"
auth = "none"
models = ["fixture"]
default_model = "fixture"
''')
workspace = probe.Workspace()
args = [str(probe.ROOT / 'tinyvscode/start.sh')] + (['--dev'] if '--dev' in sys.argv else [])
process = subprocess.Popen(args + ['--agent-api', 'debug-check'],
    env=dict(os.environ, TINYEDITOR_HOME=str(probe.HOME), TINYEDITOR_SOCKET=workspace.path),
    stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, cwd=probe.WS)
rows = queue.Queue()
threading.Thread(target=lambda: [rows.put(line) for line in process.stdout], daemon=True).start()
seq = 0
approvals = 0
updates = []
def send(value):
    process.stdin.write(json.dumps(value)+'\n')
    process.stdin.flush()
def rpc(method, params):
    global seq, approvals
    seq += 1
    send(dict(jsonrpc='2.0', id=seq, method=method, params=params))
    while True:
        row = json.loads(rows.get(timeout=30))
        if row.get('method') == 'session/request_permission':
            approvals += 1
            options = row['params']['options']
            choice = next(o['optionId'] for o in options if o['kind'] == 'allow_once')
            send(dict(jsonrpc='2.0', id=row['id'], result={'outcome': {'outcome': 'selected', 'optionId': choice}}))
        elif row.get('id') == seq:
            assert 'error' not in row, row
            return row['result']
        else:
            updates.append(row)
def command(name, **kwargs):
    global action, sent
    status = workspace.status()
    action = dict(action=name, sessionId=status['sessionId'], generation=status['generation'], **kwargs)
    sent = False
    before = approvals
    start = len(updates)
    rpc('session/prompt', {'sessionId': sid, 'prompt': [{'type': 'text', 'text': 'Perform the requested debug check.'}]})
    assert approvals == before, ('trusted workspace UI control unexpectedly prompted', name, approvals, before)
    failures = [r for r in updates[start:] if r.get('params', {}).get('update', {}).get('status') == 'failed']
    assert not failures, failures
try:
    rpc('initialize', {'protocolVersion': 1, 'clientCapabilities': {}})
    sid = rpc('session/new', {'cwd': str(probe.WS), 'mcpServers': []})['sessionId']
    command('start', adapter='javascript', arguments=dict(program=str(probe.WS / 'main.js'), cwd=str(probe.WS), type='pwa-node', stopOnEntry=True, console='internalConsole'))
    workspace.paused()
    command('breakpoints', path='main.js', lines=[2])
    workspace.paused()
    command('continue')
    workspace.paused()
    assert workspace.value('answer') == '41'
    command('next')
    workspace.paused()
    assert workspace.value('answer') == '42'
    command('stop')
    workspace.wait(lambda s: not any(t['active'] for t in s['targets']))
    assert catalog_checked
    print(f'PASS Tiny Agent ACP: advertised debug tool; {approvals} approvals; real JS breakpoint, locals, step and stop')
finally:
    process.terminate()
    try:
        process.wait(timeout=10)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait()
    workspace.close()
    server.shutdown()
