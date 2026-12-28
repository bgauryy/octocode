import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
import { test, type TestContext } from 'node:test';

const sql = readFileSync(new URL('../assets/schema.sql', import.meta.url), 'utf8');

/** Source-schema checks need no generated bundle or filesystem database. */
function fixture(t: TestContext) {
  const db = new DatabaseSync(':memory:', { enableForeignKeyConstraints: true });
  t.after(() => db.close());
  db.exec(sql);
  db.exec("INSERT INTO workspaces VALUES('/workspace','/workspace'),('/other','/other');");
  const session = db.prepare('INSERT INTO sessions(id,workspace,name,vendor,expiresAt) VALUES(?,?,?,?,?)');
  for (const id of ['alice', 'bob', 'carol']) session.run(id, '/workspace', id, 'generic', 1000);
  session.run('outside', '/other', 'outside', 'generic', 1000);
  let sequence = 0;
  const message = () => {
    const id = db.prepare('INSERT INTO messages(sender,target,parts,key,expiresAt,reasoning) VALUES(?,?,?,?,?,?)')
      .run('alice', 'bob', '[{"text":"Evidence"}]', `message-${++sequence}`, 1000, 'Check SQL protocol invariants').lastInsertRowid;
    db.prepare('INSERT INTO deliveries(message,recipient) VALUES(?,?)').run(id, 'bob');
    return id;
  };
  const count = () => db.prepare('SELECT count(*) AS n FROM records').get()!.n;
  return { db, message, count };
}

type State = 'staged' | 'submitted' | 'uncertain' | 'ready';
type Receipt = readonly [State, number | null, string | null];
const malformed: readonly Receipt[] = [
  ['submitted', null, null], ['submitted', 1000, 'Unknown receipt'],
  ['staged', 1000, null], ['staged', null, 'Unknown receipt'],
  ['uncertain', 1000, 'Unknown receipt'], ['uncertain', null, null],
  ['ready', 1000, null],
];

test('SQL rejects inconsistent dispatch inserts without appending misleading audit', t => {
  const { db, message, count } = fixture(t);
  const insert = db.prepare("INSERT INTO dispatches(message,recipient,token,transport,state,attemptedAt,submittedAt,error) VALUES(?,'bob','attempt','raw',?,1000,?,?)");
  for (const [state, submittedAt, error] of malformed) {
    const id = message(), before = count();
    assert.throws(() => insert.run(id, state, submittedAt, error), /CHECK/, `${state}/${submittedAt}/${error}`);
    assert.equal(count(), before);
    assert.equal(db.prepare('SELECT count(*) AS n FROM dispatches WHERE message=?').get(id)!.n, 0);
  }
});

test('SQL rejects inconsistent dispatch updates and rolls back their audit', t => {
  const { db, message, count } = fixture(t), id = message();
  db.prepare("INSERT INTO dispatches(message,recipient,token,transport,state,attemptedAt) VALUES(?,'bob','attempt','raw','staged',1000)").run(id);
  const before = db.prepare('SELECT * FROM dispatches').get(), records = count();
  const update = db.prepare('UPDATE dispatches SET state=?,submittedAt=?,error=?');
  for (const row of malformed) {
    assert.throws(() => update.run(...row), /CHECK/);
    assert.deepEqual(db.prepare('SELECT * FROM dispatches').get(), before);
    assert.equal(count(), records);
  }
});

test('coherent direct SQL receipts record their actual state and uncertainty evidence', t => {
  const { db, message } = fixture(t);
  const states: readonly Receipt[] = [['staged', null, null], ['submitted', 1000, null], ['uncertain', null, 'Receipt unknown'], ['ready', null, 'Inspected by operator'], ['ready', null, null]];
  const insert = db.prepare("INSERT INTO dispatches(message,recipient,token,transport,state,attemptedAt,submittedAt,error) VALUES(?,'bob','attempt','raw',?,1000,?,?)");
  for (const [state, submittedAt, error] of states) {
    insert.run(message(), state, submittedAt, error);
    const event = db.prepare('SELECT type,data FROM records ORDER BY id DESC LIMIT 1').get()!;
    assert.equal(event.type, `dispatch.${state}`);
    if (error !== null) assert.equal(JSON.parse(String(event.data)).error, error);
  }
});

test('deferred and uncertain attempts can retry while accepted receipts remain terminal', t => {
  const { db, message } = fixture(t), id = message();
  const stage = db.prepare("INSERT INTO dispatches(message,recipient,token,transport,state,attemptedAt) VALUES(?,'bob',?,'raw','staged',1000) ON CONFLICT(message,recipient) DO UPDATE SET token=excluded.token,state='staged',attemptedAt=excluded.attemptedAt,submittedAt=NULL,error=NULL");
  stage.run(id, 'first');
  db.exec("UPDATE dispatches SET state='ready',error='Deferred before submission'");
  stage.run(id, 'second');
  db.exec("UPDATE dispatches SET state='uncertain',error='Unknown host receipt'");
  db.exec("UPDATE dispatches SET state='ready',error='Host confirmed safe to retry'");
  stage.run(id, 'third');
  db.exec("UPDATE dispatches SET state='submitted',submittedAt=1000");
  const receipt = db.prepare('SELECT * FROM dispatches').get();
  db.exec("UPDATE dispatches SET state='submitted',submittedAt=1000");
  assert.deepEqual(db.prepare('SELECT * FROM dispatches').get(), receipt);
  for (const state of ['staged', 'uncertain', 'ready']) {
    assert.throws(() => db.prepare('UPDATE dispatches SET state=?,submittedAt=NULL').run(state), /submitted.*immutable/i);
  }
  assert.throws(() => stage.run(id, 'fourth'), /ready/);
  assert.deepEqual(db.prepare('SELECT * FROM dispatches').get(), receipt);
});

test('consolidated guards retain every immutable message field and allow no-op updates', t => {
  const { db, message } = fixture(t), id = message();
  const before = db.prepare('SELECT * FROM messages WHERE id=?').get(id);
  const changes = { id: 999, sender: 'bob', target: 'carol', topic: 'new-topic', parts: '[{"text":"Changed"}]', key: 'different', ttlMs: 2000, replyRequired: 1, outcome: 'completed', reasoning: 'Different purpose', wake: 'action', contextId: 'new-context', replyTo: id };
  for (const [field, value] of Object.entries(changes)) {
    assert.throws(() => db.prepare(`UPDATE messages SET ${field}=? WHERE id=?`).run(value, id), /immutable/, field);
  }
  db.prepare('UPDATE messages SET reasoning=reasoning,wake=wake,contextId=contextId,replyTo=replyTo WHERE id=?').run(id);
  assert.deepEqual(db.prepare('SELECT * FROM messages WHERE id=?').get(id), before);
});

test('consolidated lease guards preserve ownership and purpose while renewal remains writable', t => {
  const { db } = fixture(t);
  const id = db.prepare("INSERT INTO leases(workspace,path,kind,owner,acquiredAt,refreshedAt,expiresAt,reasoning,pathKey) VALUES('/workspace','/workspace/file','file','alice',1000,1000,2000,'Protect edited file','/file')").run().lastInsertRowid;
  const before = db.prepare('SELECT * FROM leases WHERE id=?').get(id);
  const changes = { id: 999, workspace: '/other', path: '/workspace/other', kind: 'tree', owner: 'bob', acquiredAt: 1001, pathKey: '/other', reasoning: 'Different purpose' };
  for (const [field, value] of Object.entries(changes)) {
    assert.throws(() => db.prepare(`UPDATE leases SET ${field}=? WHERE id=?`).run(value, id), /immutable/, field);
  }
  assert.deepEqual(db.prepare('SELECT * FROM leases WHERE id=?').get(id), before);
  db.prepare('UPDATE leases SET refreshedAt=?,expiresAt=? WHERE id=?').run(2000, 3000, id);
  assert.equal(db.prepare('SELECT expiresAt FROM leases WHERE id=?').get(id)!.expiresAt, 3000);
});

test('document records alone enforce named immutable publications per workspace', t => {
  const { db } = fixture(t);
  assert.equal(db.prepare("SELECT count(*) AS n FROM sqlite_schema WHERE type='table' AND name='documents'").get()!.n, 0);
  const insert = db.prepare("INSERT INTO records(path,[from],type,timestamp,data,key) VALUES(?,?,'document',1000,'{}',?)");
  insert.run('/workspace', 'alice', 'evidence.md');
  const before = db.prepare("SELECT * FROM records WHERE type='document'").all();
  assert.throws(() => insert.run('/workspace', 'bob', 'evidence.md'), /append-only|UNIQUE/);
  assert.throws(() => insert.run('/workspace', 'alice', null), /CHECK/);
  assert.throws(() => db.prepare("INSERT OR REPLACE INTO records(path,[from],type,timestamp,data,key) VALUES('/workspace','bob','document',1000,'{}','evidence.md')").run(), /append-only/);
  assert.throws(() => db.exec("UPDATE records SET key='renamed.md' WHERE type='document'"), /append-only/);
  assert.deepEqual(db.prepare("SELECT * FROM records WHERE type='document'").all(), before);
  insert.run('/other', 'outside', 'evidence.md');
  db.exec("INSERT INTO records(path,[from],type,timestamp,data,key) VALUES('/workspace','bob','event',1000,'{}',NULL)");
  assert.deepEqual(db.prepare('PRAGMA foreign_key_check').all(), []);
});
