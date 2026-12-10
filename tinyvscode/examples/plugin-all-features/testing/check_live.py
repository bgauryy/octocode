#!/usr/bin/env python3
"""Install in scratch, then exercise actual plugin MCP tools through a headless host."""
import json
import os
from pathlib import Path
import select
import shutil
import subprocess
import sys
import tomllib

package = Path(__file__).resolve().parents[1]
repo = package.parents[2]
binary = Path(sys.argv[1]).resolve()
source = package / 'headless' if '--headless-only' in sys.argv[2:] else package
plugin_id = tomllib.loads((source / 'plugin.toml').read_text())['id']
work = repo / '.octocode/tmp/feature-lab-live' / plugin_id
home, workspace = work / 'home', work / 'workspace'
home.mkdir(parents=True, exist_ok=True)
workspace.mkdir(exist_ok=True)
shutil.copyfile(package / 'fixture.afdemo', workspace / 'fixture.afdemo')
env = dict(os.environ, TINYEDITOR_HOME=str(home), GIT_CEILING_DIRECTORIES=str(work),
           TINYEDITOR_HEADLESS_READY='1', TINYEDITOR_HEADLESS_MAX_SECS='30')
subprocess.run([str(binary), '--plugin', 'install', '--yes', str(source)], env=env, check=True)
host = subprocess.Popen([str(binary), '--headless', '--trust', str(workspace)], env=env,
                        cwd=workspace, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
proxy = None
try:
    if not select.select([host.stderr], [], [], 15)[0]:
        raise AssertionError('Headless readiness timed out')
    assert 'headless ready' in host.stderr.readline()
    proxy = subprocess.Popen([str(binary), '--mcp', str(workspace)], cwd=workspace, env=env,
                             stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    def call(identifier, method, params):
        proxy.stdin.write(json.dumps({'jsonrpc': '2.0', 'id': identifier, 'method': method, 'params': params}) + '\n')
        proxy.stdin.flush()
        assert select.select([proxy.stdout], [], [], 15)[0], method
        response = json.loads(proxy.stdout.readline())
        assert response.get('id') == identifier and 'error' not in response, response
        return response['result']
    call(1, 'initialize', {'protocolVersion': '2025-03-26', 'capabilities': {}, 'clientInfo': {'name': 'feature-lab-test', 'version': '1'}})
    names = {t['name'] for t in call(2, 'tools/list', {})['tools']}
    assert {f'plugin__{plugin_id}__inspect_workspace', f'plugin__{plugin_id}__record_note'} <= names
    def tool(identifier, name, args):
        result = call(identifier, 'tools/call', {'name': name, 'arguments': args})
        assert not result.get('isError'), result
        return json.loads(next(c['text'] for c in result['content'] if c['type'] == 'text'))
    saved = tool(3, f'plugin__{plugin_id}__record_note', {'note': 'real headless MCP'})
    assert saved['saved_note'] == 'real headless MCP', saved
    state = tool(4, f'plugin__{plugin_id}__inspect_workspace', {})
    assert state['note'] == 'real headless MCP' and state['files'] == 1, state
    subprocess.run([str(binary), '--plugin', 'uninstall', plugin_id], env=env, check=True)
    removed = {t['name'] for t in call(5, 'tools/list', {})['tools']}
    assert not any(n.startswith(f'plugin__{plugin_id}__') for n in removed), removed
    subprocess.run([str(binary), '--plugin', 'install', '--yes', str(source)], env=env, check=True)
    restored = {t['name'] for t in call(6, 'tools/list', {})['tools']}
    assert f'plugin__{plugin_id}__inspect_workspace' in restored
    state = tool(7, f'plugin__{plugin_id}__inspect_workspace', {})
    assert state['note'] == 'real headless MCP', state
    print('PASS: live tools, uninstall/reinstall reconciliation and retained workspace storage')
finally:
    for process in [proxy, host]:
        if process is not None:
            if process.poll() is None:
                process.terminate()
            process.wait(timeout=10)
