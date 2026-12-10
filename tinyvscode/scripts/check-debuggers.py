#!/usr/bin/env python3
"""Real adapter regression through start.sh and the workspace debug tool.

Run from the monorepo root: python3 tinyvscode/scripts/check-debuggers.py [--dev]
Requires Node, repository TypeScript, Rust, and system lldb-dap (macOS: Xcode CLT).
Uses an isolated home under .octocode/tmp. No optional downloads occur here.
"""
import json
import os
from pathlib import Path
import queue
import socket
import subprocess
import sys
import threading
import time

ROOT = Path(__file__).resolve().parents[2]
BASE = ROOT / '.octocode/tmp/tiny-debugger-live'
HOME, WS = Path(os.environ.get('TINYEDITOR_TEST_HOME', BASE / 'home')), BASE / 'workspace'
def prepare_fixtures():
    for directory in (HOME, WS):
        directory.mkdir(parents=True, exist_ok=True)
    (WS / 'package.json').write_text('{"type":"commonjs"}')
    (WS / 'main.js').write_text('let answer = 41;\nanswer += 1;\nconsole.log(answer);\n')
    (WS / 'main.ts').write_text('let answer: number = 41;\nanswer += 1;\nconsole.log(answer);\n')
    (WS / 'tsconfig.json').write_text(json.dumps({'compilerOptions': {
        'sourceMap': True, 'outDir': 'out', 'types': [], 'target': 'es2020'}, 'files': ['main.ts']}))
    subprocess.run(['node', str(ROOT / 'node_modules/typescript/bin/tsc'), '-p', str(WS)], check=True)
    (WS / 'main.rs').write_text('fn main() {\n    let mut answer = 41;\n    answer += 1;\n    println!("{}", answer);\n}\n')
    subprocess.run(['node', str(ROOT / 'packages/octocode-native/scripts/build-slot.cjs'), '--',
                    'rustc', '-g', str(WS / 'main.rs'), '-o', str(WS / 'rust-example')],
                   env=dict(os.environ, OCTOCODE_LANE='tiny-debug-rust-fixture'), check=True)

class Workspace:
    def __init__(self, root=WS, home=HOME):
        started = time.perf_counter()
        Path(home).mkdir(parents=True, exist_ok=True)
        args = [str(ROOT / 'tinyvscode/start.sh')]
        if '--dev' in sys.argv:
            args += ['--dev']
        self.process = subprocess.Popen(args + ['--trust', '--headless', str(root)],
            env=dict(os.environ, TINYEDITOR_HOME=str(home), TINYEDITOR_HEADLESS_READY='1',
                     TINYEDITOR_HEADLESS_MAX_SECS='180'), stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE, text=True)
        self.logs = queue.Queue()
        def read():
            for line in self.process.stderr:
                self.logs.put(line)
        threading.Thread(target=read, daemon=True).start()
        deadline = time.monotonic() + 30
        while True:
            line = self.logs.get(timeout=max(.1, deadline - time.monotonic()))
            if 'socket=' in line:
                self.path = line.strip().split('socket=')[1]
                break
        self.startup_ms = (time.perf_counter() - started) * 1000
        self.socket = socket.socket(socket.AF_UNIX)
        self.socket.connect(self.path)
        self.socket.settimeout(20)
        self.reader = self.socket.makefile('r')
        self.seq = 0
        self.rpc('initialize', dict(protocolVersion='2025-06-18', capabilities={},
                                   clientInfo={'name': 'debugger-live-regression'}))
    def rpc(self, method, params):
        self.seq += 1
        self.socket.sendall((json.dumps(dict(jsonrpc='2.0', id=self.seq, method=method, params=params))+'\n').encode())
        while True:
            result = json.loads(self.reader.readline())
            if result.get('id') == self.seq:
                return result
    def tool(self, args):
        result = self.rpc('tools/call', {'name': 'debug', 'arguments': args})
        assert 'error' not in result, result
        result = result['result']
        assert not result.get('isError'), result
        return json.loads(result['content'][0]['text'])
    def status(self):
        return self.tool({'action': 'status'})
    def action(self, name, **kwargs):
        status = self.status()
        return self.tool(dict(action=name, sessionId=status['sessionId'], generation=status['generation'], **kwargs))
    def wait(self, predicate):
        deadline = time.monotonic() + 25
        while time.monotonic() < deadline:
            status = self.status()
            if predicate(status):
                return status
            time.sleep(.02)
        raise AssertionError({k: status[k] for k in ('status', 'pending', 'targets')})
    def paused(self):
        return self.wait(lambda s: s['status'] == 'Paused' and not s['pending'])
    def value(self, name):
        for scope in self.action('scopes')['items']:
            result = self.action('variables', reference=scope['variablesReference'])
            while True:
                for value in result['items']:
                    if value['name'] == name:
                        return value['value']
                if 'next' not in result:
                    break
                result = self.tool(result['next'])
        raise AssertionError(f'Missing variable {name}')
    def stop(self):
        self.action('stop')
        self.wait(lambda s: not any(t['active'] for t in s['targets']))
    def close(self):
        try:
            self.stop()
        finally:
            self.reader.close()
            self.socket.close()
            self.process.terminate()
            try:
                self.process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()

def exercise(workspace, label, adapter, source, program, line, extra=None):
    args = dict(program=program, stopOnEntry=True)
    args.update(extra or {})
    workspace.tool(dict(action='start', adapter=adapter, arguments=args))
    workspace.paused()
    workspace.action('breakpoints', path=source, lines=[line])
    status = workspace.paused()
    points = status['breakpoints'][str(WS / source)]
    assert any(p['verified'] and p['line'] == line for p in points), points
    workspace.action('continue')
    status = workspace.paused()
    frame = workspace.action('stack')['items'][0]
    assert Path(frame['source']['path']) == WS / source, frame
    assert frame['line'] == line, frame
    assert workspace.value('answer') == '41'
    workspace.action('next')
    workspace.paused()
    assert workspace.value('answer') == '42'
    workspace.stop()
    print(f'PASS {label}: verified breakpoint, mapped source, locals 41 → 42, step, stop', flush=True)

if __name__ == '__main__':
    prepare_fixtures()
    workspace = Workspace()
    try:
        js = dict(type='pwa-node', console='internalConsole', sourceMaps=True)
        exercise(workspace, 'JavaScript', 'javascript', 'main.js', 'main.js', 2)
        exercise(workspace, 'TypeScript', 'javascript', 'main.ts', 'out/main.js', 2,
                 dict(js, outFiles=[str(WS / 'out/**/*.js')]))
        adapter = os.environ.get('TINYEDITOR_TEST_RUST_ADAPTER', 'xcrun lldb-dap' if sys.platform == 'darwin' else 'lldb-dap')
        exercise(workspace, 'Rust', adapter, 'main.rs', 'rust-example', 3, dict(program=str(WS / 'rust-example'), cwd=str(WS)))
    finally:
        workspace.close()
