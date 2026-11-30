import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { join, resolve } from 'node:path';

const scratch = resolve(
  import.meta.dirname,
  '../../../../.octocode/tmp/chrome-audit/network-deep'
);
const recipe = resolve(
  import.meta.dirname,
  '../../dist/engine/cdp-checks/network-events-check.mjs'
);

function capture(script, inspect, env = {}) {
  mkdirSync(scratch, { recursive: true });
  const outputDir = mkdtempSync(join(scratch, 'events-'));
  try {
    const result = spawnSync(
      process.execPath,
      [
        '--input-type=module',
        '-e',
        `
      import { EventEmitter } from 'node:events';
      import { writeFileSync } from 'node:fs';
      import { join } from 'node:path';
      import { run } from ${JSON.stringify(recipe)};
      const cdp = new EventEmitter();
      cdp.outputDir = process.env.OUT;
      cdp.targetInfo = { type: 'page', url: 'https://page.test/' };
      const sent = [];
      ${script}
      try { await run(cdp); } catch (error) { writeFileSync(join(cdp.outputDir,'failure.txt'),error.message); }
      writeFileSync(join(cdp.outputDir,'state.json'),JSON.stringify({sent,listeners:cdp.eventNames().map(event=>({event,count:cdp.listenerCount(event)}))}));
    `,
      ],
      {
        encoding: 'utf8',
        timeout: 10000,
        env: {
          ...process.env,
          OUT: outputDir,
          NETEVENTS_MS: '1',
          NETEVENTS_URL: 'https://page.test/',
          ...env,
        },
      }
    );
    assert.equal(result.status, 0, result.stdout + result.stderr);
    const read = name => readFileSync(join(outputDir, name));
    const events = read('network-events.jsonl')
      .toString()
      .trim()
      .split('\n')
      .filter(Boolean)
      .map(JSON.parse);
    inspect({
      events,
      read,
      stdout: result.stdout,
      state: JSON.parse(read('state.json')),
    });
  } finally {
    rmSync(outputDir, { recursive: true, force: true });
  }
}

test('network events preserve same-id sessions, frame attribution, and enable-time events', () => {
  capture(
    `
    cdp.send = async (method, params, sessionId) => {
      sent.push({method,params,sessionId});
      if (method === 'Network.enable') {
        const meta = sessionId ? { sessionId } : {};
        const url = sessionId === 'worker' ? 'https://worker.test/socket' : sessionId ? 'https://frame.test/socket' : 'https://page.test/socket';
        cdp.emit('Network.webSocketCreated',{requestId:'same',url},meta);
      }
      if (method === 'Target.setAutoAttach' && params.autoAttach && !sessionId) {
        cdp.emit('Target.attachedToTarget',{sessionId:'child',targetInfo:{type:'iframe',targetId:'frame',url:'https://frame.test/'}});
        cdp.emit('Target.attachedToTarget',{sessionId:'worker',targetInfo:{type:'worker',targetId:'worker',url:'https://worker.test/'}});
      }
      if (method === 'Page.navigate') {
        cdp.emit('Network.webSocketFrameReceived',{requestId:'same',response:{opcode:1,payloadData:'parent'}});
        cdp.emit('Network.webSocketFrameReceived',{requestId:'same',response:{opcode:1,payloadData:'child'}},{sessionId:'child'});
        cdp.emit('Network.webSocketFrameReceived',{requestId:'same',response:{opcode:1,payloadData:'worker'}},{sessionId:'worker'});
        cdp.emit('Network.requestWillBeSent',{requestId:'http',frameId:'frame',request:{url:'https://frame.test/api',method:'GET'}},{sessionId:'child'});
        cdp.emit('Network.loadingFinished',{requestId:'http'},{sessionId:'child'});
      }
      return {};
    };
  `,
    ({ events, read, state }) => {
      const frames = events.filter(row => row.type === 'frame-received');
      assert.deepEqual(
        frames.map(row => [row.sessionId, row.url]),
        [
          [null, 'https://page.test/socket'],
          ['child', 'https://frame.test/socket'],
          ['worker', 'https://worker.test/socket'],
        ]
      );
      assert.equal(events.filter(row => row.type === 'created').length, 3);
      assert.equal(
        events.find(row => row.type === 'finished').frameId,
        'frame'
      );
      assert.equal(state.listeners.length, 0);
      const coverage = JSON.parse(read('network-events-coverage.json'));
      assert.equal(coverage.targetEvents.targets[0].targetId, 'frame');
      assert.equal(
        coverage.targetEvents.initialTargetEventsMayPrecedeAttachment,
        true
      );
    }
  );
});

test('all non-text WebSocket opcodes decode whole bytes, with text and SSE payloads unchanged', () => {
  const bytes = Buffer.from([0, 255, 128, 1, 2]);
  capture(
    `
    cdp.send = async (method,params,sessionId) => {
      sent.push({method,params,sessionId});
      if (method === 'Page.navigate') {
        cdp.emit('Network.webSocketCreated',{requestId:'socket',url:'wss://page.test/socket'});
        for (const opcode of [0,2,8,9,10])
          cdp.emit('Network.webSocketFrameReceived',{requestId:'socket',response:{opcode,payloadData:${JSON.stringify(bytes.toString('base64'))}}});
        cdp.emit('Network.webSocketFrameReceived',{requestId:'socket',response:{opcode:1,payloadData:'héllo'}});
        cdp.emit('Network.requestWillBeSent',{requestId:'sse',request:{url:'https://page.test/sse',method:'GET'}});
        cdp.emit('Network.eventSourceMessageReceived',{requestId:'sse',data:'λ'.repeat(65536),eventName:'update',eventId:'1'});
      }
      return {};
    };
  `,
    ({ events, read }) => {
      for (const row of events.filter(event => event.opcode !== undefined)) {
        assert.deepEqual(
          read(row.payloadFile),
          row.opcode === 1 ? Buffer.from('héllo') : bytes
        );
        assert.equal(row.payloadBytes, read(row.payloadFile).length);
      }
      const sse = events.find(row => row.kind === 'sse');
      assert.equal(read(sse.payloadFile).toString(), 'λ'.repeat(65536));
    }
  );
});

test('navigation failure releases event subscriptions and discloses iframe enable refusal', () => {
  capture(
    `
    cdp.send = async (method,params,sessionId) => {
      sent.push({method,params,sessionId});
      if(method==='Target.setAutoAttach'&&params.autoAttach&&!sessionId)
        cdp.emit('Target.attachedToTarget',{sessionId:'child',targetInfo:{type:'iframe',targetId:'frame',url:'https://frame.test/'}});
      if(method==='Network.enable'&&sessionId)throw Error('frame refused');
      if(method==='Page.navigate')throw Error('navigation failed');
      return {};
    };
  `,
    ({ read, state }) => {
      assert.equal(read('failure.txt').toString(), 'navigation failed');
      assert.equal(state.listeners.length, 0);
      const coverage = JSON.parse(read('network-events-coverage.json'));
      assert.equal(coverage.targetEvents.errors[0].error, 'frame refused');
      assert.equal(coverage.observationCompleted, false);
    }
  );
});

test('URL filters retain ordered extra-info without inventing an associated redirect URL', () => {
  capture(
    `
    cdp.send = async (method,params,sessionId) => {
      sent.push({method,params,sessionId});
      if(method==='Page.navigate') {
        cdp.emit('Network.requestWillBeSentExtraInfo',{requestId:'request',headers:{A:'first'}});
        cdp.emit('Network.requestWillBeSent',{requestId:'request',request:{url:'https://page.test/wanted',method:'GET'}});
        cdp.emit('Network.requestWillBeSent',{requestId:'request',request:{url:'https://page.test/elsewhere',method:'GET'},redirectResponse:{status:302}});
        cdp.emit('Network.responseReceivedExtraInfo',{requestId:'request',statusCode:302,headers:{A:'last'}});
      }
      return {};
    };
  `,
    ({ events, read }) => {
      assert.deepEqual(
        events.map(row => row.type),
        ['request-extra', 'request', 'response-extra']
      );
      for (const row of events.filter(event => event.type.endsWith('-extra'))) {
        assert.equal(row.url, null);
        assert.equal(row.urlAssociation, 'unresolved-redirect-hop');
        assert.equal(row.urlFilter, 'unresolved');
      }
      assert.equal(
        JSON.parse(read('network-events-coverage.json')).unresolvedUrlEvents,
        2
      );
    },
    { NETEVENTS_MATCH: '/wanted' }
  );
});
