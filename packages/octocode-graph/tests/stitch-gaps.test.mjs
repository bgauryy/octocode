import assert from 'node:assert/strict';
import test from 'node:test';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import { bindCalls } from '../src/runtime/stitch.ts';
import { tempDir } from './test-tmp.mjs';

const declaration = (file, name, kind = 'function') => ({
  id: `${file}#${name}`,
  file,
  name: name.split('.').at(-1),
  kind,
  exported: true,
});
const chunks = [
  { id: 'lib', path: 'lib', package: '@x/lib' },
  { id: 'app', path: 'app' },
];
const cross = [
  {
    source: 'app/main.ts',
    target: 'pkg:@x/lib',
    package: 'pkg:@x/lib',
    via: 'package',
    sourceChunk: 'app',
    targetChunk: 'lib',
    targetBuilt: true,
  },
];
const call = (targetName, reason, extra = {}) => ({
  from: 'main.ts#main',
  file: 'main.ts',
  line: 3,
  targetName,
  reason,
  ...extra,
});
const bind = (calls, { own = [], library = [], imports = cross } = {}) =>
  bindCalls({
    chunks,
    cross: imports,
    datas: new Map([
      [
        'lib',
        {
          declarations: [
            declaration('api.ts', 'run'),
            declaration('scene.ts', 'Scene', 'class'),
            declaration('scene.ts', 'Scene.mutateElement', 'method'),
            ...library,
          ],
        },
      ],
      ['app', { declarations: own, unresolvedCalls: calls }],
    ]),
  });

test('a bare other gap cannot select an unrelated imported package by name coincidence', () => {
  // import {run} from './missing'; import {unrelated} from '@x/lib'; run();
  const datas = new Map([
    [
      'lib',
      {
        declarations: [
          declaration('api.ts', 'run'),
          declaration('api.ts', 'unrelated'),
        ],
      },
    ],
    [
      'app',
      {
        outsideRoot: [{ file: 'main.ts', specifier: './missing', line: 1 }],
        externals: [{ id: 'pkg:@x/lib', files: ['main.ts'], count: 1 }],
        unresolvedCalls: [call('run', 'other')],
      },
    ],
  ]);
  assert.deepEqual(bindCalls({ chunks, datas, cross }), []);
});

test('an exact native receiver type reaches its member through an imported workspace package', () => {
  const rows = bind([
    call('scene.mutateElement', 'not-declared-in-repo', {
      receiverType: 'Scene',
    }),
  ]);
  assert.deepEqual(
    rows.map(row => [row.target, row.lines]),
    [['lib/scene.ts#Scene.mutateElement', [3]]]
  );
});

test('a multi-hop receiver uses its native receiver type, never its spelling alone', () => {
  const imports = [
    {
      source: 'app/main.ts',
      target: 'lib/scene.ts',
      via: 'relative',
      sourceChunk: 'app',
      targetChunk: 'lib',
      targetBuilt: true,
    },
  ];
  const rows = bind(
    [
      call('this.scene.mutateElement', 'not-declared-in-repo', {
        receiverType: 'Scene',
      }),
      call('this.unknown.mutateElement', 'not-declared-in-repo', { line: 4 }),
      call('this.other.mutateElement', 'not-declared-in-repo', {
        line: 5,
        receiverType: 'Other',
      }),
      call('getScene().mutateElement', 'not-declared-in-repo', {
        line: 6,
        receiverType: 'Scene',
      }),
    ],
    { imports }
  );
  assert.deepEqual(
    rows.map(row => [row.target, row.lines]),
    [['lib/scene.ts#Scene.mutateElement', [3]]]
  );
});

test('package reach keeps unimported, bare undeclared, shadowed and ambiguous names unresolved', () => {
  assert.deepEqual(bind([call('run', 'not-declared-in-repo')]), []);
  assert.deepEqual(bind([call('run', 'other')], { imports: [] }), []);
  assert.deepEqual(
    bind([call('run', 'other')], { own: [declaration('main.ts', 'run')] }),
    []
  );
  assert.deepEqual(
    bind([call('run', 'other')], {
      own: [declaration('main.ts', 'run', 'variable')],
    }),
    []
  );
  assert.deepEqual(bind([call('renamed', 'other')]), []);
  assert.deepEqual(
    bind([call('run', 'other')], {
      library: [declaration('second.ts', 'run')],
    }),
    []
  );
  assert.deepEqual(bind([call('other::run', 'external-package')]), []);
  assert.deepEqual(
    bind([call('scene.mutateElement', 'not-declared-in-repo')]),
    []
  );
  assert.deepEqual(
    bind(
      [
        call('scene.mutateElement', 'not-declared-in-repo', {
          receiverType: 'Scene',
        }),
      ],
      { library: [declaration('second.ts', 'Scene.mutateElement', 'method')] }
    ),
    []
  );
});

test('a locally declared receiver type cannot borrow an imported type with the same name', () => {
  assert.deepEqual(
    bind(
      [
        call('this.scene.mutateElement', 'not-declared-in-repo', {
          receiverType: 'Scene',
        }),
      ],
      { own: [declaration('main.ts', 'Scene', 'class')] }
    ),
    []
  );
});

test('an explicitly qualified native receiver type is not shadowed by a local final-name coincidence', () => {
  const datas = new Map([
    [
      'lib',
      {
        declarations: [
          declaration('scene.ts', 'Scene.mutateElement', 'method'),
        ],
      },
    ],
    [
      'app',
      {
        declarations: [declaration('main.ts', 'Scene', 'class')],
        unresolvedCalls: [
          call('this.scene.mutateElement', 'not-declared-in-repo', {
            receiverType: 'scene_lib::Scene',
          }),
        ],
      },
    ],
  ]);
  const rows = bindCalls({
    chunks,
    datas,
    cross: [],
    crateItem: name =>
      name === 'scene_lib::Scene::mutateElement'
        ? { file: 'lib/scene.ts', rest: ['Scene', 'mutateElement'] }
        : null,
  });
  assert.deepEqual(
    rows.map(row => row.target),
    ['lib/scene.ts#Scene.mutateElement']
  );
});

test('overlapping import routes keep one target and every call site; distinct owners stay ambiguous', () => {
  const direct = {
    source: 'app/main.ts',
    target: 'lib/scene.ts',
    via: 'relative',
    sourceChunk: 'app',
    targetChunk: 'lib',
    targetBuilt: true,
  };
  const typed = (line = 3) =>
    call('scene.mutateElement', 'other', { line, receiverType: 'Scene' });
  const rows = bind([typed(), typed(8)], {
    imports: [...cross, direct],
  });
  assert.deepEqual(
    rows.map(row => [row.target, row.lines, row.count]),
    [['lib/scene.ts#Scene.mutateElement', [3, 8], 2]]
  );
  assert.deepEqual(
    bind([typed()], {
      imports: [...cross, { ...direct, target: 'lib/second.ts' }],
      library: [declaration('second.ts', 'Scene.mutateElement', 'method')],
    }),
    []
  );
});

test('an imported package cannot override a different owner reached through a local facade', () => {
  const scopedChunks = [
    { id: 'a', path: 'a' },
    { id: 'b', path: 'b', package: '@x/b' },
    { id: 'app', path: 'app' },
  ];
  const datas = new Map([
    ['a', { declarations: [declaration('api.ts', 'run')] }],
    ['b', { declarations: [declaration('api.ts', 'run')] }],
    [
      'app',
      {
        imports: [{ source: 'main.ts', target: 'facade.ts' }],
        unresolvedCalls: [call('run', 'other')],
      },
    ],
  ]);
  const facade = {
    source: 'app/facade.ts',
    target: 'a/api.ts',
    via: 'relative',
    sourceChunk: 'app',
    targetChunk: 'a',
    targetBuilt: true,
  };
  const packageImport = {
    source: 'app/main.ts',
    target: 'pkg:@x/b',
    package: 'pkg:@x/b',
    via: 'package',
    sourceChunk: 'app',
    targetChunk: 'b',
    targetBuilt: true,
  };
  assert.deepEqual(
    bindCalls({ chunks: scopedChunks, datas, cross: [facade] }).map(
      row => row.target
    ),
    ['a/api.ts#run']
  );
  assert.deepEqual(
    bindCalls({
      chunks: scopedChunks,
      datas,
      cross: [facade, packageImport],
    }).map(row => row.target),
    ['a/api.ts#run']
  );
  datas.set('a', {
    declarations: [declaration('api.ts', 'Scene.mutateElement', 'method')],
  });
  datas.set('b', {
    declarations: [declaration('api.ts', 'Scene.mutateElement', 'method')],
  });
  datas.get('app').unresolvedCalls = [
    call('scene.mutateElement', 'other', { receiverType: 'Scene' }),
  ];
  assert.deepEqual(
    bindCalls({ chunks: scopedChunks, datas, cross: [facade] }).map(
      row => row.target
    ),
    ['a/api.ts#Scene.mutateElement']
  );
  assert.deepEqual(
    bindCalls({ chunks: scopedChunks, datas, cross: [facade, packageImport] }),
    []
  );
});

test('section collection retains native file-level unresolved sources when redundant path is omitted', () => {
  const dir = tempDir('section-call-gap-'),
    root = join(dir, 'source'),
    out = join(dir, 'output');
  mkdirSync(root);
  const file = 'entry#variant.rs';
  writeFileSync(join(root, file), 'run();');
  const fake = join(dir, 'native.cjs');
  writeFileSync(
    fake,
    `
const args=process.argv.slice(2);if(args[0]==='__graph')args.shift();
const input=JSON.parse(args.find(x=>x.startsWith('{'))??'{}');
const file=${JSON.stringify(file)},root=process.env.WORKSPACE_ROOT;
if(args[0]==='config')console.log(JSON.stringify({key:'WORKSPACE_ROOT',value:root}));
else if(args[0]==='graphBuild')console.log(JSON.stringify({results:[{index:0,data:{graph:'snapshot',root,counts:{nodes:1,edges:0}}}]}));
else {
 const gaps = [
   {from:file,targetName:'run',line:1,reason:'other'},
   {from:file+'#f',path:file,targetName:'run',line:2,reason:'other'},
   ...['lib::module::run','x.run','run'].map(targetName=>({from:file+'#f',path:file,targetName,line:3,reason:'member-unknown-receiver-in-repo'})),
 ];
 console.log(JSON.stringify({results:input.queries.map((row,index)=>({index,data:{graph:{id:'snapshot',root},rows:row.operation==='find'?[{id:file,kind:'file'}]:row.operation==='unresolved'?gaps.filter(g=>row.reasons.includes(g.reason)):[],summary:{health:{},byDetector:{}}}}))}));
}
`
  );
  const entry = new URL('../src/runtime/section.ts', import.meta.url).href;
  const script = `import {buildSection} from ${JSON.stringify(entry)};const result=await buildSection(process.env.WORKSPACE_ROOT,{out:process.env.TEST_OUT,cross:true,maxTargets:2,graphBatch:4});console.log(JSON.stringify(result.unresolvedCalls));`;
  const result = spawnSync(
    process.execPath,
    ['--input-type=module', '-e', script],
    {
      encoding: 'utf8',
      env: {
        ...process.env,
        OCTOCODE_CLI: `${process.execPath} ${fake}`,
        WORKSPACE_ROOT: root,
        TEST_OUT: out,
      },
    }
  );
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(JSON.parse(result.stdout), [
    { from: file, file, targetName: 'run', line: 1, reason: 'other' },
    { from: `${file}#f`, file, targetName: 'run', line: 2, reason: 'other' },
    {
      from: `${file}#f`,
      file,
      targetName: 'lib::module::run',
      line: 3,
      reason: 'member-unknown-receiver-in-repo',
    },
  ]);
});

test('an unknown receiver gap binds only through an explicit workspace crate path', () => {
  const gap = targetName =>
    call(targetName, 'member-unknown-receiver-in-repo', {
      from: 'main.rs#main',
      file: 'main.rs',
    });
  const rows = bindCalls({
    chunks,
    cross: [
      {
        source: 'app/main.rs',
        target: 'lib/module.rs',
        via: 'relative',
        sourceChunk: 'app',
        targetChunk: 'lib',
        targetBuilt: true,
      },
    ],
    datas: new Map([
      [
        'lib',
        {
          declarations: [
            declaration('module.rs', 'run'),
            declaration('module.rs', 'Scene.open', 'method'),
          ],
        },
      ],
      [
        'app',
        {
          unresolvedCalls: [
            'lib::module::run',
            'Scene::open',
            'other::run',
            'x.run',
            'run',
          ].map(gap),
        },
      ],
    ]),
    crateItem: name =>
      name === 'lib::module::run'
        ? { file: 'lib/module.rs', rest: ['run'] }
        : null,
  });
  assert.deepEqual(
    rows.map(row => [row.target, row.count, row.resolution]),
    [['lib/module.rs#run', 1, ['stitched-import', 'crate-path']]]
  );
});
