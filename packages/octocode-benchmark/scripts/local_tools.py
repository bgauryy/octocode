"""Additional macOS tree and TypeScript reference cases for the local comparison."""
import argparse
import csv
import ctypes as ct
from datetime import datetime, timezone
import json
from pathlib import Path
import platform
import signal
import subprocess
from unittest.mock import patch

import performance as bench


GROUPS = ('cart', 'orders')
CLIENTS = [f'{g}/{g}{i}.ts' for g in GROUPS for i in range(5)]
FILES = ['prices.ts', *CLIENTS]


def fixture(src):
    src.mkdir()
    (src.parent / 'tsconfig.json').write_text('{"include":["src/**/*.ts"]}')
    (src / 'prices.ts').write_text('export function priceFor(n: number) { return n * 3; }\n')
    for name in CLIENTS:
        file = src / name
        file.parent.mkdir(exist_ok=True)
        file.write_text('import { priceFor } from "../prices";\n'
                        f'export const amount = priceFor({file.stem[-1]});\n')


def local_call(arm, workload, src):
    if workload == 'tree':
        return ('localSearch' if arm == 'v19' else 'structureSearch',
                dict(operation='tree', path=str(src), maxDepth=2))
    path = str(src / 'prices.ts')
    if arm == 'v19':
        return 'lspGetSemantics', dict(type='references', uri=path, symbolName='priceFor', lineHint=1)
    return 'lspSearch', dict(operation='references', path=path, symbolName='priceFor', line=1)


def validate(arm, workload, result):
    if result.get('isError'):
        raise ValueError(f'{arm} failed {workload}')
    if arm == 'v19':
        [row] = result['structuredContent']['results']
        data = row['data']
    else:
        [item] = result['content']
        data = json.loads(item['text'])['data']
    if workload == 'tree':
        expected = FILES + [g + '/' for g in GROUPS]
        if arm == 'v19':
            found = [s.split(' (')[0] for s in data['files']] + [g + '/' for g in data['folders']]
        else:
            found = [folder.removeprefix('src/') + name for group in data['files']
                     for folder, names in group.items() for name in names]
    else:
        expected = [('prices.ts', 1)] + [(name, line) for name in CLIENTS for line in (1, 2)]
        if arm == 'v19':
            found = [(loc['path'], loc['displayRange']['startLine']) for loc in data['payload']['locations']]
        else:
            found = [(file['path'].removeprefix('src/'), int(hit.split(':')[0]))
                     for file in data['files'] for hit in file['matches']]
    if sorted(found) != sorted(expected):
        raise ValueError(f'{arm} {workload} returned missing, duplicate or unexpected evidence')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for flag in ('v19', 'v20', 'native', 'manifest', 'out'):
        parser.add_argument('--' + flag, type=Path, required=True)
    args = parser.parse_args()
    meta = json.loads(args.manifest.read_text())
    if platform.system() != 'Darwin' or args.out.suffix != '.csv':
        parser.error('Run on macOS with a CSV output path')
    for key in ('v19', 'v20', 'native'):
        if bench.digest(getattr(args, key)) != meta['sha256'][key]:
            raise ValueError(f'{key} differs from the local comparison')
    entries = {'v19': args.v19.resolve(), 'v20': args.v20.resolve()}
    bench.SCRATCH.mkdir(parents=True, exist_ok=True)
    signal.signal(signal.SIGALRM, bench.timeout)
    ratio = (ct.c_uint32 * 2)()
    if bench.LIB.mach_timebase_info(ct.byref(ratio)):
        raise OSError('mach_timebase_info failed')
    tick = ratio[0] / ratio[1] / 1e6
    started = datetime.now(timezone.utc).isoformat(timespec='seconds')
    rows = []
    # Keep the archived harness byte-identical. Only the fixture, query and
    # evidence checks change. MCP, counters and process cleanup run unmodified.
    pairs = dict(bench.trial_plan('v19', bench.ORDERS))['read']
    with patch.multiple(bench, local_fixture=fixture, local_call=local_call, validate_local=validate):
        for workload in ('tree', 'refs'):
            for n, order in enumerate(pairs, 1):
                print(workload, n, flush=True)
                for position, arm in enumerate(order, 1):
                    signal.alarm(120)
                    try:
                        with bench.private_home() as home:
                            run = bench.mcp(arm, entries[arm], meta['versions'][arm], None,
                                            None, tick, home, workload)
                            rows.extend((workload, n, position, arm, *sample) for sample in run)
                    finally:
                        signal.alarm(0)
    with args.out.open('w', newline='') as stream:
        writer = csv.writer(stream, lineterminator='\n')
        writer.writerow(bench.FIELDS.split())
        writer.writerows(rows)
    summary = dict(started=started, host=platform.platform(), rounds=len(pairs),
                   node=subprocess.check_output(['node', '--version'], text=True).strip(),
                   languageServerOnPath=subprocess.check_output(
                       ['typescript-language-server', '--version'], text=True).strip(),
                   sha256=dict(csv=bench.digest(args.out), manifest=bench.digest(args.manifest),
                               harness=bench.digest(Path(bench.__file__)), script=bench.digest(Path(__file__))))
    args.out.with_suffix('.json').write_text(json.dumps(summary, indent=2) + '\n')


if __name__ == '__main__':
    main()
