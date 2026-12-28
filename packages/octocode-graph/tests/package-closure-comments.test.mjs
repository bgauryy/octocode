// withoutComments must strip comments exactly as the character-by-character reader did, on every input shape.
import assert from 'node:assert/strict';
import test from 'node:test';
import { withoutComments } from '../src/runtime/package-closure.ts';

// The reference reader: one character at a time.
function reference(text) {
  let out = '';
  let quote = null;
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (quote) {
      out += c;
      if (c === '\\') out += text[++i] ?? '';
      else if (c === quote || (c === '\n' && quote !== '`')) quote = null;
    } else if (c === '/' && text[i + 1] === '/') {
      while (i < text.length && text[i] !== '\n') i++;
      out += '\n';
    } else if (c === '/' && text[i + 1] === '*') {
      const end = text.indexOf('*/', i + 2);
      i = end < 0 ? text.length : end + 1;
      out += ' ';
    } else {
      if (c === '"' || c === "'" || c === '`') quote = c;
      out += c;
    }
  }
  return out;
}

test('comments are dropped, strings keep their contents', () => {
  const src = "// require('a')\nrequire('b') /* require('c') */;\nconst s = '// not a comment';\n";
  const out = withoutComments(src);
  assert.ok(!out.includes("'a'") && !out.includes("'c'"));
  assert.ok(out.includes("require('b')") && out.includes("'// not a comment'"));
});

test('matches the reference reader on edge cases and random text', () => {
  const fixed = ['', '//', '/*', '/* x', 'a // b', 'a // b\nc', "'\\", "'a\\'//b'\n// c", '`a\n// b`//c', 'x/', '/**/y', '"\n//z'];
  const alphabet = ['/', '*', '\n', "'", '"', '`', '\\', 'a', ' '];
  let seed = 12345;
  const next = () => (seed = (seed * 1103515245 + 12345) & 0x7fffffff);
  const cases = [...fixed];
  for (let n = 0; n < 3000; n++) {
    let s = '';
    for (let k = next() % 24; k > 0; k--) s += alphabet[next() % alphabet.length];
    cases.push(s);
  }
  for (const text of cases) assert.equal(withoutComments(text), reference(text), JSON.stringify(text));
});
