// The remembered-locator store (bounds, atomic file, no page content) and its selector choice.
import test from 'node:test';
import assert from 'node:assert/strict';
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { runInNewContext } from 'node:vm';
import {
  CACHE_LABEL_PATTERN,
  CHOOSE_SELECTOR_SOURCE,
  DESCRIBE_ELEMENT_FN,
  SHADOW_COMBINATOR,
  MAX_ENTRIES_PER_ORIGIN,
  MAX_ENTRIES_TOTAL,
  loadStore,
  readCacheEntry,
  writeCacheEntry,
} from '../../dist/engine/action-cache.mjs';

const withDir = async body => {
  const dir = mkdtempSync(join(tmpdir(), 'octo-action-cache-'));
  try {
    return await body(join(dir, 'browser', 'action-cache.json'), dir);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
};
const locator = (n = 1) => ({
  selector: `#b${n}`,
  role: 'button',
  name: `Go ${n}`,
  tag: 'button',
});
const at = n => new Date(Date.UTC(2026, 0, 1, 0, 0, n));

test('labels accept a short safe pattern only', () => {
  for (const ok of ['a', 'checkout-submit', 'A1._-x', 'a'.repeat(64)])
    assert.match(ok, CACHE_LABEL_PATTERN);
  for (const bad of ['', '-a', '.a', 'a b', 'a/b', 'a'.repeat(65), '../x'])
    assert.doesNotMatch(bad, CACHE_LABEL_PATTERN);
});

test('an entry is keyed by origin and label, and the file is private', () =>
  withDir((file, dir) => {
    writeCacheEntry(file, 'http://a.test', 'go', locator(1), at(1));
    writeCacheEntry(file, 'http://b.test', 'go', locator(2), at(2));
    assert.equal(readCacheEntry(file, 'http://a.test', 'go').selector, '#b1');
    assert.equal(readCacheEntry(file, 'http://b.test', 'go').selector, '#b2');
    assert.equal(readCacheEntry(file, 'http://a.test', 'other'), null);
    assert.equal(statSync(file).mode & 0o777, 0o600);
    assert.equal(statSync(join(dir, 'browser')).mode & 0o777, 0o700);
    const stored = JSON.parse(readFileSync(file, 'utf8'));
    assert.deepEqual(Object.keys(stored.origins['http://a.test'].go).sort(), [
      'name',
      'role',
      'selector',
      'tag',
      'updatedAt',
    ]);
  }));

test('a write leaves no temp file and never exposes a partial file', () =>
  withDir((file, dir) => {
    for (let i = 0; i < 20; i++)
      writeCacheEntry(file, 'http://a.test', `l${i}`, locator(i), at(i));
    assert.deepEqual(readdirSync(join(dir, 'browser')), ['action-cache.json']);
    assert.equal(
      Object.keys(loadStore(file).origins['http://a.test']).length,
      20
    );
  }));

test('the least recently updated entries go first past the per-origin cap', () =>
  withDir(file => {
    const caps = { perOrigin: 3, total: 100 };
    for (let i = 1; i <= 3; i++)
      writeCacheEntry(file, 'http://a.test', `l${i}`, locator(i), at(i), caps);
    writeCacheEntry(file, 'http://a.test', 'l1', locator(1), at(10), caps); // l1 used again
    writeCacheEntry(file, 'http://a.test', 'l4', locator(4), at(11), caps);
    const labels = Object.keys(loadStore(file).origins['http://a.test']).sort();
    assert.deepEqual(labels, ['l1', 'l3', 'l4']);
  }));

test('the total cap drops the oldest entries across origins', () =>
  withDir(file => {
    const caps = { perOrigin: 10, total: 4 };
    for (let i = 1; i <= 6; i++)
      writeCacheEntry(
        file,
        `http://o${i % 3}.test`,
        `l${i}`,
        locator(i),
        at(i),
        caps
      );
    const kept = Object.values(loadStore(file).origins).flatMap(o =>
      Object.keys(o)
    );
    assert.deepEqual(kept.sort(), ['l3', 'l4', 'l5', 'l6']);
    assert.ok(MAX_ENTRIES_PER_ORIGIN < MAX_ENTRIES_TOTAL);
  }));

test('malformed or foreign content reads as empty and is replaced on write', () =>
  withDir((file, dir) => {
    writeCacheEntry(file, 'http://a.test', 'go', locator(), at(1));
    writeFileSync(file, '{not json');
    assert.equal(readCacheEntry(file, 'http://a.test', 'go'), null);
    writeFileSync(
      file,
      JSON.stringify({
        origins: { 'http://a.test': { go: { selector: 5 }, 'bad label': {} } },
      })
    );
    assert.equal(readCacheEntry(file, 'http://a.test', 'go'), null);
    writeCacheEntry(file, 'http://a.test', 'go', locator(7), at(2));
    assert.equal(readCacheEntry(file, 'http://a.test', 'go').selector, '#b7');
    assert.equal(existsSync(dir), true);
  }));

test('an invalid label is refused before anything is written', () =>
  withDir(file => {
    assert.throws(() =>
      writeCacheEntry(file, 'http://a.test', '../x', locator(), at(1))
    );
    assert.equal(existsSync(file), false);
  }));

// A tiny element model; the selector chooser only needs attributes, siblings and a match counter.
const el = (localName, attrs = {}, children = []) => {
  const node = {
    localName,
    nodeType: 1,
    id: attrs.id ?? '',
    parentElement: null,
    children,
    getAttribute: name => attrs[name] ?? null,
  };
  for (const child of children) child.parentElement = node;
  return node;
};
const choose = eval(CHOOSE_SELECTOR_SOURCE); // eslint-disable-line no-eval
const walk = node => [node, ...node.children.flatMap(walk)];
// Counts only the selector forms the chooser emits, against the model.
const counter = root => selector => {
  const all = walk(root);
  const attr = /^(\w*)\[([\w-]+)="(.*)"\]$/.exec(selector);
  if (selector.startsWith('#') && !selector.includes(' '))
    return all.filter(n => n.id === selector.slice(1)).length;
  if (attr)
    return all.filter(
      n =>
        (!attr[1] || n.localName === attr[1]) &&
        n.getAttribute(attr[2]) === attr[3]
    ).length;
  const path = selector.split(' > ').map(part => {
    const m = /^(#?[\w-]+)(?::nth-of-type\((\d+)\))?$/.exec(part);
    return {
      id: m[1].startsWith('#') ? m[1].slice(1) : null,
      tag: m[1],
      nth: Number(m[2] || 0),
    };
  });
  const matches = node => {
    let cur = node;
    for (let i = path.length - 1; i >= 0; i--, cur = cur?.parentElement) {
      const p = path[i];
      if (!cur) return false;
      if (p.id !== null ? cur.id !== p.id : cur.localName !== p.tag)
        return false;
      if (p.nth) {
        const same = cur.parentElement.children.filter(
          c => c.localName === cur.localName
        );
        if (same.indexOf(cur) + 1 !== p.nth) return false;
      }
    }
    return true;
  };
  return all.filter(matches).length;
};
const pick = (root, target) => choose(target, counter(root), s => s);

test('selector choice prefers id, then test ids, name and aria-label', () => {
  const byId = el('button', { id: 'go' });
  const byTest = el('button', { 'data-testid': 'go' });
  const byName = el('input', { name: 'q' });
  const byAria = el('button', { 'aria-label': 'Close' });
  const root = el('html', {}, [el('body', {}, [byId, byTest, byName, byAria])]);
  assert.equal(pick(root, byId), '#go');
  assert.equal(pick(root, byTest), '[data-testid="go"]');
  assert.equal(pick(root, byName), '[name="q"]');
  assert.equal(pick(root, byAria), '[aria-label="Close"]');
});

test('a duplicated attribute is not used alone; a tag-qualified or structural form must be unique', () => {
  const a = el('button', { name: 'x' });
  const b = el('input', { name: 'x' });
  const c = el('button', {});
  const d = el('button', {});
  const root = el('html', {}, [el('body', {}, [a, b, c, d])]);
  assert.equal(pick(root, a), 'button[name="x"]');
  const sel = pick(root, d);
  assert.match(sel, /nth-of-type/);
  assert.equal(counter(root)(sel), 1);
});

test('a structural path anchors on the nearest unique ancestor id', () => {
  const target = el('button', {});
  const other = el('button', {});
  const form = el('form', { id: 'checkout' }, [
    el('div', {}, [target]),
    el('div', {}, [other]),
  ]);
  const root = el('html', {}, [
    el('body', {}, [form, el('div', {}, [el('button', {})])]),
  ]);
  const sel = pick(root, target);
  assert.ok(sel.startsWith('#checkout > '), sel);
  assert.equal(counter(root)(sel), 1);
});

test('an unreadable or corrupt store reads as empty and says so', () =>
  withDir((file, dir) => {
    const warnings = [];
    const warn = message => warnings.push(message);
    assert.equal(readCacheEntry(file, 'http://a.test', 'go', warn), null);
    assert.deepEqual(warnings, [], 'a missing file is not a warning');
    mkdirSync(file, { recursive: true }); // a directory where the file belongs: reading fails
    assert.equal(Object.keys(loadStore(file, warn).origins).length, 0);
    rmSync(file, { recursive: true });
    writeFileSync(file, '{not json');
    assert.equal(Object.keys(loadStore(file, warn).origins).length, 0);
    assert.equal(warnings.length, 2);
    assert.equal(existsSync(dir), true);
  }));

test('parallel writes use distinct temp files and leave none behind', async () =>
  withDir(async (file, dir) => {
    const tmpSub = join(dir, 'browser', 'tmp');
    mkdirSync(tmpSub, { recursive: true });
    await Promise.all(
      Array.from({ length: 12 }, (_, i) =>
        Promise.resolve().then(() =>
          writeCacheEntry(file, 'http://a.test', `k${i}`, locator(i), at(i))
        )
      )
    );
    assert.ok(readCacheEntry(file, 'http://a.test', 'k11'));
    assert.deepEqual(
      readdirSync(join(dir, 'browser')).filter(n => n.endsWith('.tmp')),
      []
    );
    assert.deepEqual(
      readdirSync(tmpSub).filter(n => n.endsWith('.tmp')),
      []
    );
  }));

test('a description of an element in nested open shadow roots chains one selector per root', () => {
  // A minimal DOM: each root answers querySelectorAll by a fixed table of counts.
  const makeRoot = counts => ({
    querySelectorAll: s => ({ length: counts[s] ?? 0 }),
  });
  const document = makeRoot({ 'x-outer': 1 });
  const outerRoot = makeRoot({ 'x-inner': 1 });
  const innerRoot = makeRoot({ button: 1 });
  function ShadowRoot() {}
  const asShadow = (root, host) =>
    Object.assign(Object.setPrototypeOf(root, ShadowRoot.prototype), { host });
  const outerHost = {
    nodeType: 1,
    localName: 'x-outer',
    id: '',
    getAttribute: () => null,
    getRootNode: () => document,
    parentElement: null,
  };
  const innerHost = {
    nodeType: 1,
    localName: 'x-inner',
    id: '',
    getAttribute: () => null,
    getRootNode: () => outerRoot,
    parentElement: null,
  };
  const button = {
    nodeType: 1,
    localName: 'button',
    id: '',
    getAttribute: () => null,
    getRootNode: () => innerRoot,
    parentElement: null,
    ownerDocument: { ...document, defaultView: { frameElement: null } },
  };
  asShadow(outerRoot, outerHost);
  asShadow(innerRoot, innerHost);
  outerHost.shadowRoot = outerRoot;
  innerHost.shadowRoot = innerRoot;
  button.ownerDocument = Object.assign(document, {
    defaultView: { frameElement: null },
  });
  const describe = runInNewContext(`(${DESCRIBE_ELEMENT_FN})`, {
    ShadowRoot,
    CSS: { escape: s => s },
  });
  const described = describe.call(button);
  assert.equal(
    described.selector,
    ['x-outer', 'x-inner', 'button'].join(SHADOW_COMBINATOR)
  );
  assert.equal(described.tag, 'button');
  // A closed root (the host does not expose it) leaves no selector.
  innerHost.shadowRoot = null;
  assert.equal(describe.call(button).selector, '');
});
