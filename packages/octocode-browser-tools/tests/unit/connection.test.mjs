import test from 'node:test';
import assert from 'node:assert/strict';
import { WebSocketServer } from 'ws';
import { connectCDP } from '../../dist/engine/cdp-connection.mjs';
import { noteClosed } from '../../dist/engine/target-events.mjs';
import { spawn } from 'node:child_process';

async function fixture(fn) {
  const server = new WebSocketServer({ host: '127.0.0.1', port: 0 });
  await new Promise(resolve => server.once('listening', resolve));
  server.on('connection', socket =>
    socket.on('message', bytes => {
      const call = JSON.parse(String(bytes));
      if (call.method === 'Test.pending') return;
      if (call.method === 'Test.detach') {
        socket.send(
          JSON.stringify({
            method: 'Target.detachedFromTarget',
            params: { sessionId: call.params.detach },
          })
        );
        socket.send(JSON.stringify({ id: call.id, result: {} }));
        return;
      }
      if (call.method === 'Test.crash') {
        socket.send(
          JSON.stringify({
            method: 'Inspector.targetCrashed',
            params: {},
            ...(call.params.sessionId
              ? { sessionId: call.params.sessionId }
              : {}),
          })
        );
        socket.send(JSON.stringify({ id: call.id, result: {} }));
        return;
      }
      if (call.method === 'Test.inspectorDetach') {
        socket.send(
          JSON.stringify({
            method: 'Inspector.detached',
            params: { reason: call.params.reason ?? 'target_closed' },
            ...(call.params.sessionId
              ? { sessionId: call.params.sessionId }
              : {}),
          })
        );
        socket.send(JSON.stringify({ id: call.id, result: {} }));
        return;
      }
      if (call.method === 'Test.close') {
        socket.close();
        return;
      }
      if (call.method === 'Test.answerThenClose') {
        socket.send(JSON.stringify({ id: call.id, result: {} }));
        socket.close();
        return;
      }
      if (call.method === 'Test.error')
        socket.send(
          JSON.stringify({
            id: call.id,
            error: {
              code: -32000,
              message: 'Rejected',
              data: { reason: 'complete evidence' },
            },
          })
        );
      else {
        socket.send(
          JSON.stringify({
            id: call.id,
            result: { params: call.params, sessionId: call.sessionId },
          })
        );
        socket.send(
          JSON.stringify({
            method: 'Test.event',
            params: { value: 7 },
            sessionId: call.sessionId,
          })
        );
      }
    })
  );
  const session = await connectCDP(`ws://127.0.0.1:${server.address().port}`, {
    timeoutMs: 1000,
  });
  try {
    await fn(session, `ws://127.0.0.1:${server.address().port}`);
  } finally {
    session.close();
    for (const socket of server.clients) socket.terminate();
    await new Promise(resolve => server.close(resolve));
  }
}
test('real WebSocket requests retain session routing, event metadata and protocol error evidence', () =>
  fixture(async session => {
    const event = new Promise(resolve =>
      session.on('Test.event', (data, meta) => resolve({ data, meta }))
    );
    assert.deepEqual(
      await session.send('Test.echo', { anchor: 'research' }, 'child'),
      { params: { anchor: 'research' }, sessionId: 'child' }
    );
    assert.deepEqual(await event, {
      data: { value: 7 },
      meta: { sessionId: 'child' },
    });
    await assert.rejects(session.send('Test.error'), error => {
      assert.deepEqual(error.protocolError, {
        code: -32000,
        message: 'Rejected',
        data: { reason: 'complete evidence' },
      });
      return true;
    });
  }));
test('pending requests reject on deadline, unexpected close and explicit cleanup', async () => {
  await fixture(async session => {
    await assert.rejects(
      session.send('Test.pending', {}, undefined, { timeoutMs: 30 }),
      /CDP timeout.*Test.pending/
    );
  });
  // Explicit per-call timeoutMs larger than connectCDP's default is honored instead of clamped.
  const wss = new WebSocketServer({ port: 0, host: '127.0.0.1' });
  await new Promise(resolve => wss.once('listening', resolve));
  wss.on('connection', ws =>
    ws.on('message', raw => {
      const call = JSON.parse(String(raw));
      setTimeout(
        () =>
          ws.send(JSON.stringify({ id: call.id, result: { waited: true } })),
        90
      );
    })
  );
  const shortDefaultSession = await connectCDP(
    `ws://127.0.0.1:${wss.address().port}`,
    { timeoutMs: 40 }
  );
  try {
    const ok = await shortDefaultSession.send('Test.slow', {}, undefined, {
      timeoutMs: 300,
    });
    assert.deepEqual(ok, { waited: true });
  } finally {
    shortDefaultSession.close();
    for (const s of wss.clients) s.terminate();
    await new Promise(resolve => wss.close(resolve));
  }
  await fixture(async session => {
    await assert.rejects(
      session.send('Test.close'),
      /WebSocket closed unexpectedly/
    );
    await assert.rejects(session.send('Test.echo'), /Session already closed/);
  });
  await fixture(async session => {
    const request = session.send('Test.pending');
    session.close();
    await assert.rejects(request, /Session closed/);
  });
});
test('a call issued after the connection closed names what closed it, not only that it is closed', () =>
  fixture(async session => {
    // Answered, then closed with nothing pending: no call sees the close itself.
    await session.send('Test.answerThenClose');
    // Until a call is issued after the close (not written): one pending then names the close.
    let error;
    while (!error?.notSent)
      error = await session.send('Test.echo').then(
        () => undefined,
        failure => failure
      );
    assert.match(error.message, /Session already closed/);
    assert.equal(error.notSent, true);
    assert.equal(error.closedBy, 'WebSocket closed unexpectedly');
    // A capture records that cause as the closure's reason.
    const bound = {};
    assert.equal(noteClosed(bound, error), true);
    assert.equal(bound.closed.reason, 'WebSocket closed unexpectedly');
  }));
test('a detached target rejects its pending requests at once and leaves other sessions alone', () =>
  fixture(async session => {
    const started = Date.now();
    const detached = session.send('Test.pending', {}, 'child');
    const sibling = session.send('Test.pending', {}, 'sibling', {
      timeoutMs: 200,
    });
    const root = session.send('Test.pending', {}, undefined, {
      timeoutMs: 200,
    });
    // Settle the expectations before the sends reject so no rejection goes unhandled.
    const outcomes = Promise.allSettled([detached, sibling, root]);
    await session.send('Test.detach', { detach: 'child' });
    const [child, other, top] = await outcomes;
    assert.match(child.reason.message, /Session child detached/);
    assert.match(other.reason.message, /CDP timeout.*Test.pending/);
    assert.match(top.reason.message, /CDP timeout.*Test.pending/);
    assert.ok(Date.now() - started >= 150, 'siblings kept their own deadline');
  }));
test('event failures from another JavaScript realm keep the handler error evidence', () =>
  fixture(async (_session, url) => {
    const module = new URL(
      '../../dist/engine/cdp-connection.mjs',
      import.meta.url
    ).href;
    const script = `import {connectCDP} from ${JSON.stringify(module)};import {runInNewContext} from 'node:vm';const session=await connectCDP(${JSON.stringify(url)});session.on('Test.event',()=>runInNewContext('Promise.reject(new Error("foreign failure"))'));await session.send('Test.echo');setTimeout(()=>session.close(),30);`;
    const outcome = await new Promise((resolve, reject) => {
      const child = spawn(
        process.execPath,
        ['--input-type=module', '-e', script],
        { stdio: ['ignore', 'ignore', 'pipe'] }
      );
      let stderr = '';
      const deadline = setTimeout(() => {
        child.kill('SIGKILL');
        reject(Error('Foreign handler fixture timed out'));
      }, 5000);
      child.stderr.on('data', bytes => (stderr += bytes));
      child.once('error', error => {
        clearTimeout(deadline);
        reject(error);
      });
      child.once('close', code => {
        clearTimeout(deadline);
        resolve({ code, stderr });
      });
    });
    assert.equal(outcome.code, 1);
    assert.match(
      outcome.stderr,
      /CDP_HANDLER_ERROR.*Test.event.*foreign failure/
    );
  }));

test('Inspector.targetCrashed and Inspector.detached drain pending requests immediately without waiting for timeout', async () => {
  await fixture(async session => {
    const started = Date.now();
    const childPending = session.send('Test.pending', {}, 'crashed-child', {
      timeoutMs: 900,
    });
    const rootPending = session.send('Test.pending', {}, undefined, {
      timeoutMs: 900,
    });
    const crashChild = Promise.allSettled([childPending]);
    await session.send('Test.crash', { sessionId: 'crashed-child' });
    const [childResult] = await crashChild;
    assert.equal(childResult.status, 'rejected');
    assert.match(childResult.reason.message, /Inspector\.targetCrashed/);
    assert.ok(Date.now() - started < 400);

    const detachRoot = Promise.allSettled([rootPending]);
    await session
      .send('Test.inspectorDetach', {
        reason: 'Render process gone',
      })
      .catch(() => {});
    const [rootResult] = await detachRoot;
    assert.equal(rootResult.status, 'rejected');
    assert.match(
      rootResult.reason.message,
      /Inspector detached \(Render process gone\)/
    );
    assert.ok(Date.now() - started < 400);
  });
});

test('acceptWebSocket enforces RFC 6455 control frame and fragmentation invariants while passing fragmented messages with interleaved ping', async () => {
  const { acceptWebSocket } =
    await import('../../dist/engine/cdp-proxy-ws.mjs');
  const { PassThrough } = await import('node:stream');
  const maskedFrame = (fin, opcode, text) => {
    const body = Buffer.from(text);
    const mask = Buffer.from([1, 2, 3, 4]);
    const masked = Buffer.from(body);
    for (let i = 0; i < masked.length; i++) masked[i] ^= mask[i & 3];
    return Buffer.concat([
      Buffer.from([(fin ? 0x80 : 0) | opcode, 0x80 | body.length]),
      mask,
      masked,
    ]);
  };
  const makePeer = () => {
    const sock = new PassThrough();
    const received = [];
    let closed = false;
    const peer = acceptWebSocket(
      {
        headers: {
          'sec-websocket-key':
            Buffer.from('0123456789abcdef').toString('base64'),
          'sec-websocket-version': '13',
          upgrade: 'websocket',
        },
      },
      sock,
      Buffer.alloc(0),
      {
        message: text => received.push(text),
        close: () => {
          closed = true;
        },
      }
    );
    return { sock, peer, received, isClosed: () => closed };
  };

  // Valid fragmented text message with interleaved ping frame succeeds
  const ok = makePeer();
  ok.sock.emit('data', maskedFrame(false, 0x1, '{"ok":'));
  ok.sock.emit('data', maskedFrame(true, 0x9, 'hi'));
  ok.sock.emit('data', maskedFrame(true, 0x0, 'true}'));
  assert.deepEqual(ok.received, ['{"ok":true}']);
  assert.equal(ok.isClosed(), false);

  // Orphan continuation frame (0x0 with no active message) closes with protocol error
  const orphan = makePeer();
  orphan.sock.emit('data', maskedFrame(true, 0x0, 'bad'));
  assert.equal(orphan.isClosed(), true);

  // Fragmented ping control frame (FIN=0 on 0x9) closes with protocol error
  const badPing = makePeer();
  badPing.sock.emit('data', maskedFrame(false, 0x9, 'ping'));
  assert.equal(badPing.isClosed(), true);
});
