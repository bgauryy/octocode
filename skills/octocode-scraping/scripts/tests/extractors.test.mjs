import { test } from 'node:test';
import assert from 'node:assert/strict';
import { extractLinksFromHtml, extractHeadings, extractTablesFromHtml, extractResourcesFromHtml } from '../lib/extractors.mjs';
import { htmlToText } from '../lib/text.mjs';
import { initCorpus, writePage } from '../lib/corpus.mjs';
import { withDir } from './helpers.mjs';

test('extractors keep every row, read whole attribute names, keep C#, and never fake a table selector', () => {
  const many = Array.from({ length: 1200 }, (_, i) => `<a href="/p${i}">p${i}</a>`).join('');
  assert.equal(extractLinksFromHtml(many, 'https://x.test/', 'p').length, 1200);
  const [link] = extractLinksFromHtml('<a data-href="/tracker" href="/docs">Docs</a>', 'https://x.test/', 'p');
  assert.equal(link.href, 'https://x.test/docs');
  assert.deepEqual(extractResourcesFromHtml('<script src=/s.js></script>', 'https://x.test/', 'p').map((r) => r.src), ['https://x.test/s.js']);
  assert.equal(extractHeadings('# Getting started with C#\n## Closing ##', 'p')[0].text, 'Getting started with C#');
  assert.equal(extractHeadings('## Closing ##', 'p')[0].text, 'Closing');
  const [plain, named] = extractTablesFromHtml('<table><tr><td>a</td></tr></table><table id="prices"><tr><td>b</td></tr></table>', 'p');
  assert.equal(plain.selector, null);
  assert.equal(plain.position, 1);
  assert.equal(named.selector, 'table#prices');
});

test('an HTML <pre> becomes a fenced code block with its language and indentation, so code-block rows exist', () => withDir(async (dir) => {
  const body = [
    '<h1>Readme</h1><p>Install:</p>',
    '<div class="highlight highlight-source-shell notranslate" dir="auto"><pre>npm install x</pre><div class="zeroclipboard-container"></div></div>',
    '<div class="snippet-clipboard-content"><pre class="notranslate"><code>if (a) {\n  b &lt; c;\n}\n</code></pre></div>',
    '<pre><code class="language-md">```js\nx\n```</code></pre>',
  ].join('');
  const text = htmlToText(body);
  assert.ok(text.includes('```shell\nnpm install x\n```'), text);
  assert.ok(text.includes('```\nif (a) {\n  b < c;\n}\n```'), text);
  assert.ok(text.includes('````md\n```js\nx\n```\n````'), 'a fence longer than any backtick run inside the code');
  const config = { outBase: dir, sessionId: 's', mode: 'html', provider: 'direct', maxRawBytes: 100000, maxTextBytes: 100000, chunkBytes: 50000 };
  const sessionDir = await initCorpus(config);
  const { elements } = await writePage({ sessionDir, config, response: { pageId: 'page-001', url: 'https://github.com/o/r', contentType: 'text/html', status: 200, body } });
  assert.deepEqual(elements.filter((row) => row.kind === 'code-block').map((row) => [row.language, row.textPreview]), [
    ['shell', 'npm install x'], [null, 'if (a) {\n  b < c;\n}'], ['md', '```js\nx\n```'],
  ]);
}));
