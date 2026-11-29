import test from 'node:test';
import assert from 'node:assert/strict';
import { build } from 'esbuild';
import { cpSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { fixture, call } from './plan-fixture.mjs';

test('a browser-scoped attachment keeps commands and event listeners on its owning connection', async () => {
  const work = mkdtempSync(join(tmpdir(), 'chrome-session-owner-'));
  const root = resolve(import.meta.dirname, '../..');
  const engine = join(work, 'engine');
  try {
    cpSync(join(root, 'dist/engine'), engine, { recursive: true });
    await build({
      entryPoints: ['browser-execute', 'plan-protocol-ops'].map(name =>
        join(root, 'src/engine/cdp-checks', `${name}.mts`)
      ),
      outdir: join(engine, 'cdp-checks'),
      outExtension: { '.js': '.mjs' },
      bundle: false,
      platform: 'node',
      format: 'esm',
      target: 'node24',
    });
    const original = name =>
      pathToFileURL(join(root, 'dist/engine', name)).href;
    writeFileSync(
      join(engine, 'engine-io.mjs'),
      `export * from ${JSON.stringify(original('engine-io.mjs'))}; export async function cdpHttp(){return {webSocketDebuggerUrl:'ws://fixture/browser'}};`
    );
    writeFileSync(
      join(engine, 'cdp-connection.mjs'),
      `export * from ${JSON.stringify(original('cdp-connection.mjs'))};
      export const sent=[]; export let closes=0; const handlers=new Map();
      let readFailure=false; export const failReads=()=>{readFailure=true};
      export const listenerCount=()=>[...handlers.values()].reduce((n,group)=>n+group.size,0);
      export async function connectCDP(){return {
        targetInfo:{type:'browser'},outputDir:'',log(){},close(){closes++},
        on(event,handler){if(!handlers.has(event))handlers.set(event,new Set());handlers.get(event).add(handler)},
        off(event,handler){handlers.get(event)?.delete(handler)},
        async send(method,params={},sessionId,options){
          sent.push({method,params,sessionId,options});
          if(method==='Target.attachToTarget')return {sessionId:'browser-child'};
          if(method==='IO.read'){
            if(readFailure)throw Error('fixture stream read failed');
            return {data:'worker data',eof:true};
          }
          if(method==='Runtime.evaluate'){
            for(const handler of handlers.get('Runtime.consoleAPICalled')??[])handler({type:'log',args:[{value:'worker'}]},{sessionId});
            return {result:{value:'worker'}};
          }
          return {};
        }
      }};`
    );
    const { run } = await import(
      pathToFileURL(join(engine, 'cdp-checks/browser-execute.mjs'))
    );
    const browser = await import(
      pathToFileURL(join(engine, 'cdp-connection.mjs'))
    );
    await fixture(async ({ cdp, read, sent }) => {
      cdp.targetInfo.type = 'page';
      cdp.send = async (method, params, sessionId) => {
        sent.push({ method, params, sessionId });
        if (sessionId === 'browser-child')
          throw Error('Session belongs to the browser connection');
        return {};
      };
      const session = { $step: 1, pointer: '/sessionId' };
      const timeoutMs = 1000;
      await run(cdp, {
        steps: [
          call(
            'Target.attachToTarget',
            { targetId: 'worker', flatten: true },
            { scope: 'browser' }
          ),
          {
            op: 'listen',
            id: 'log',
            event: 'Runtime.consoleAPICalled',
            session,
          },
          call(
            'Runtime.evaluate',
            { expression: 'console.log("worker")' },
            { session, timeoutMs }
          ),
          { op: 'waitEvent', listener: 'log' },
          { op: 'readStream', handle: 'worker-stream', session },
          call(
            'Target.detachFromTarget',
            { sessionId: session },
            { scope: 'browser' }
          ),
        ],
      });
      const result = read('browser-result.json');
      assert.equal(result.ok, true, JSON.stringify(result.failure));
      assert.equal(result.eventCoverage[0].observed, 1);
      assert.ok(!sent.some(row => row.sessionId === 'browser-child'));
      assert.equal(
        browser.sent.find(row => row.method === 'Runtime.evaluate').sessionId,
        'browser-child'
      );
      assert.ok(
        browser.sent.find(row => row.method === 'Runtime.evaluate').options
          .timeoutMs <= timeoutMs
      );
      assert.equal(
        browser.sent.find(row => row.method === 'Target.detachFromTarget')
          .params.sessionId,
        'browser-child'
      );
      assert.equal(browser.closes, 1);
      assert.equal(browser.listenerCount(), 0);
      const cleanup = browser.sent.find(row => row.method === 'IO.close');
      assert.equal(cleanup?.sessionId, 'browser-child');
      assert.equal(cleanup?.options.timeoutMs, 1000);
      assert.ok(!sent.some(row => row.method === 'IO.close'));
    });
    browser.failReads();
    await fixture(async ({ cdp, sent, read }) => {
      cdp.targetInfo.type = 'page';
      await run(cdp, {
        steps: [
          call(
            'Target.attachToTarget',
            { targetId: 'worker', flatten: true },
            { scope: 'browser' }
          ),
          {
            op: 'readStream',
            handle: 'failed-stream',
            session: { $step: 1, pointer: '/sessionId' },
          },
        ],
      });
      const result = read('browser-result.json');
      assert.equal(result.ok, false);
      assert.match(result.failure.error, /fixture stream read failed/);
      assert.ok(!sent.some(row => row.method === 'IO.close'));
      assert.ok(
        browser.sent.some(
          row =>
            row.method === 'IO.close' &&
            row.params.handle === 'failed-stream' &&
            row.sessionId === 'browser-child'
        )
      );
    });
    const previousBrowserCalls = browser.sent.length;
    await fixture(async ({ cdp, sent, read }) => {
      cdp.targetInfo.type = 'page';
      await run(cdp, {
        steps: [
          call(
            'Runtime.evaluate',
            { expression: '42' },
            { session: 'existing-root-session' }
          ),
        ],
      });
      assert.equal(read('browser-result.json').ok, true);
      assert.equal(
        sent.find(row => row.method === 'Runtime.evaluate').sessionId,
        'existing-root-session'
      );
      assert.equal(
        browser.sent.length,
        previousBrowserCalls,
        'unknown supplied session ids keep their original root connection'
      );
    });
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
});
