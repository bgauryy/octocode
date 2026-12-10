#!/usr/bin/env python3
"""Benchmark real Next.js router code in a complete source checkout.

Usage from monorepo root: python3 tinyvscode/scripts/check-debugger-repo.py /path/to/next.js
No dependencies are installed. Uses the workspace TypeScript compiler, Node and start.sh.
Generated harness/output live in the supplied disposable checkout's tinyeditor-debug-audit.
Times are client-observed wall time including status polling (20 ms interval), not CPU time.
"""
import importlib.util
import json
import re
from pathlib import Path
import statistics
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location('live', Path(__file__).with_name('check-debuggers.py'))
live = importlib.util.module_from_spec(spec)
spec.loader.exec_module(live)
REPO = Path(sys.argv[1]).resolve()
BASE = ROOT / '.octocode/tmp/tiny-debugger-large'
OUT = REPO / 'tinyeditor-debug-audit'
OUT.mkdir(exist_ok=True)
UTILS = REPO / 'packages/next/src/shared/lib/router/utils'
PREFIX = UTILS / 'add-path-prefix.ts'
PARSE = UTILS / 'parse-path.ts'
(OUT / 'package.json').write_text('{"type":"commonjs"}')
(OUT / 'tsconfig.json').write_text(json.dumps({'compilerOptions': {
    'module': 'commonjs', 'target': 'es2020', 'sourceMap': True, 'types': [],
    'rootDir': str(UTILS), 'outDir': str(OUT / 'out')},
    'files': [str(PREFIX), str(PARSE)]}))
subprocess.run(['node', str(ROOT / 'node_modules/typescript/bin/tsc'), '-p', str(OUT)], check=True)
HARNESS = OUT / 'run.cjs'
HARNESS.write_text('const { addPathPrefix } = require("./out/add-path-prefix.js");\n'
    'const inputs = [{path:"/products?page=2#reviews",prefix:"/store",meta:{count:3}}];\n'
    'const result = addPathPrefix(inputs[0].path, inputs[0].prefix);\n'
    'console.log(JSON.stringify({result,inputs}));\n'
    'setInterval(() => {}, 1000);\n')
prefix_line = next(i for i,l in enumerate(PREFIX.read_text().splitlines(),1) if 'const { pathname' in l)
metrics = {}
def timed(label, action):
    start=time.perf_counter(); result=action()
    metrics.setdefault(label,[]).append(round((time.perf_counter()-start)*1000,2))
    return result

def control(ws, name):
    ws.action(name); return ws.paused()
def variables(ws, reference):
    ws.action('variables',reference=reference)
    ws.paused()
    return ws.action('variables',reference=reference)['items']
def inspect(ws):
    frame=ws.action('stack')['items'][0]
    assert Path(frame['source']['path']) == PREFIX and frame['line']==prefix_line, frame
    assert ws.value('path').strip('"\'') == '/products?page=2#reviews'
    assert ws.value('prefix').strip('"\'') == '/store'
    timed('step_into_ms',lambda:control(ws,'stepIn'))
    frames=ws.action('stack')['items']
    assert Path(frames[0]['source']['path'])==PARSE, frames[0]
    stale=ws.status()
    caller=next(f for f in frames if f.get('source',{}).get('path')==str(PREFIX))
    timed('select_frame_ms',lambda:(ws.action('frame',frameId=caller['id']),ws.paused()))
    ws.paused(); assert ws.value('prefix').strip('"\'')=='/store'
    bad=ws.rpc('tools/call',{'name':'debug','arguments':{'action':'next','sessionId':stale['sessionId'],'generation':stale['generation']}})
    assert bad.get('error') or bad.get('result',{}).get('isError'), bad
    ws.action('frame',frameId=frames[0]['id']); ws.paused()
    timed('step_over_ms',lambda:control(ws,'next'))
    assert ws.value('hashIndex') == str('/products?page=2#reviews'.index('#'))
    timed('step_out_ms',lambda:control(ws,'stepOut'))
    frame=ws.action('stack')['items'][0]
    assert Path(frame['source']['path'])==PREFIX, frame
    # Stop at the caller after the return, then inspect a nested object in its local scope.
    ws.action('breakpoints',path=str(HARNESS.relative_to(REPO)),lines=[4])
    ws.paused(); timed('continue_to_caller_ms',lambda:control(ws,'continue'))
    frame=ws.action('stack')['items'][0];assert frame['line']==4 and Path(frame['source']['path'])==HARNESS,frame
    assert ws.value('result').strip('"\'')=='/store/products?page=2#reviews'
    local=ws.action('scopes')['items'][0]['variablesReference']
    values=variables(ws,local); inputs=next(v for v in values if v['name']=='inputs')
    items=variables(ws,inputs['variablesReference']); first=next(v for v in items if v['name']=='0')
    fields=variables(ws,first['variablesReference']);meta=next(v for v in fields if v['name']=='meta')
    assert next(v for v in variables(ws,meta['variablesReference']) if v['name']=='count')['value']=='3'
    page=ws.action('variables',reference=local,limit=1);seen=[]
    while True:
        seen.extend(v['name'] for v in page['items'])
        if 'next' not in page:break
        page=ws.tool(page['next'])
    assert len(seen)==len(set(seen)) and 'inputs' in seen and 'result' in seen,seen
    timed('step_to_output_ms',lambda:control(ws,'next'))
    output=ws.action('output')['items'];assert any('/store/products?page=2#reviews' in v.get('output','') for v in output),output
    ws.action('breakpoints',path=str(PREFIX.relative_to(REPO)),lines=[]);ws.paused()
    assert not ws.status()['breakpoints'].get(str(PREFIX)),ws.status()['breakpoints']

ws=live.Workspace(REPO,BASE/'home')
metrics['headless_workspace_ready_ms']=[round(ws.startup_ms,2)]
try:
    for run in range(3):
        ws.action('breakpoints',path=str(PREFIX.relative_to(REPO)),lines=[prefix_line])
        timed('launch_to_entry_ms',lambda:(ws.tool({'action':'start','adapter':'javascript','arguments':{
            'program':str(HARNESS),'stopOnEntry':True,'outFiles':[str(OUT/'out/**/*.js')]}}),ws.paused()))
        ws.action('breakpoints',path=str(PREFIX.relative_to(REPO)),lines=[prefix_line]);ws.paused()
        # Imported modules have not loaded at entry: an initially unbound point is valid.
        timed('continue_to_source_breakpoint_ms',lambda:control(ws,'continue'))
        points=ws.status()['breakpoints'][str(PREFIX)]
        assert any(p['verified'] and p['line']==prefix_line for p in points),points
        inspect(ws)
        timed('stop_group_ms',ws.stop)
        print(f'PASS run {run+1}: real TS source map, breakpoint, step into/over/out, frame selection, nested values, pagination, stale refusal, stdout, clear breakpoint, group stop',flush=True)
    # Attach to an independently owned process; stopping must detach, not kill it.
    ws.action('breakpoints',path=str(HARNESS.relative_to(REPO)),lines=[])
    process = subprocess.Popen(['node', '--inspect-brk=127.0.0.1:0', str(HARNESS)],
        cwd=REPO, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    try:
        address = process.stderr.readline()
        port = int(re.search(r'ws://127\.0\.0\.1:(\d+)/', address).group(1))
        ws.action('breakpoints',path=str(PREFIX.relative_to(REPO)),lines=[prefix_line])
        timed('attach_to_first_pause_ms',lambda:(ws.tool({'action':'start','adapter':'javascript',
            'attach':True,'arguments':{'port':port,'outFiles':[str(OUT/'out/**/*.js')]}}),ws.paused()))
        frame=ws.action('stack')['items'][0]
        if Path(frame['source']['path']) != PREFIX:
            timed('attach_to_source_breakpoint_ms',lambda:control(ws,'continue'))
            frame=ws.action('stack')['items'][0]
        assert Path(frame['source']['path'])==PREFIX and frame['line']==prefix_line,frame
        timed('detach_group_ms',ws.stop)
        assert process.poll() is None, 'Detach terminated an independently owned process'
        print('PASS attach: original TypeScript breakpoint; detach preserves debuggee',flush=True)
    finally:
        process.terminate()
        try:process.wait(timeout=10)
        except subprocess.TimeoutExpired:process.kill();process.wait()
        process.stdout.close();process.stderr.close()
    for label,values in metrics.items():
        print(label,values,'median',round(statistics.median(values),2),flush=True)
    (BASE/'timings.json').write_text(json.dumps(metrics,indent=2))
finally:
    ws.close()
