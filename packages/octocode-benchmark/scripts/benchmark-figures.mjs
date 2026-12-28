// Standalone SVGs for GitHub, the CLI documentation bundle and offline readers.
import assert from 'node:assert/strict';

const ink = '#14243c',
  muted = '#485d74',
  paper = '#f2f6fa';
const color = {
  v20: '#008273',
  v19: '#6756bf',
  gh: '#bd5a12',
  cached: '#885028',
};
const label = {
  v20: 'Octocode v20',
  v19: 'Octocode v19',
  gh: 'GitHub CLI',
  cached: 'gh (cached)',
};
const arms = ['v20', 'v19', 'gh'];
const x = i => 252 + i * 260;
const barWidth = 218;
const escape = s =>
  String(s)
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;');
const text = (
  x,
  y,
  value,
  size = 21,
  fill = ink,
  weight = 400,
  anchor = 'start'
) =>
  `<text x="${x}" y="${y}" font-size="${size}" fill="${fill}" font-weight="${weight}" text-anchor="${anchor}">${escape(value)}</text>`;
const box = (x, y, w, h, fill, r = 0) =>
  `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="${r}" fill="${fill}"/>`;
function bar(left, top, value, max, arm, width = barWidth) {
  assert(Number.isFinite(value) && value >= 0 && value <= max && max > 0);
  return (
    box(left, top, width, 10, '#e2e9f0', 5) +
    box(left, top, +((width * value) / max).toFixed(2), 10, color[arm], 5)
  );
}

function figure(title, description, height, body) {
  return [
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1060 ${height}" width="1060" height="${height}" role="img" font-family="Arial, Helvetica, sans-serif">`,
    `<title>${escape(title)}</title><desc>${escape(description)}</desc>`,
    box(0, 0, 1060, height, paper, 20),
    box(0, 0, 1060, 94, ink, 20),
    box(0, 62, 1060, 32, ink),
    text(38, 59, title, 34, 'white', 700),
    text(1020, 56, 'DEC 2026', 17, '#89e1d1', 700, 'end'),
    ...body,
    '</svg>',
    '',
  ].join('\n');
}

function panel(y, title, detail, series, columns) {
  const content = [
    box(20, y, 1020, 112 + series.length * 67, 'white', 14),
    text(40, y + 42, title, 26, ink, 700),
    text(1018, y + 41, detail, 18, muted, 400, 'end'),
  ];
  series.forEach((arm, i) => {
    const row = y + 108 + i * 67;
    content.push(
      box(42, row + 8, 7, 35, color[arm], 3),
      text(62, row + 32, label[arm], 22, ink, 700)
    );
  });
  const pitch = (x(3) - x(0)) / columns.length;
  const gap = x(1) - x(0) - barWidth;
  columns.forEach(([heading, values, format, limit], i) => {
    const left = x(0) + i * pitch;
    const max = limit ?? Math.max(...series.map(arm => values[arm]));
    content.push(text(left, y + 85, heading, 19, muted, 700));
    series.forEach((arm, j) => {
      const row = y + 108 + j * 67;
      content.push(
        text(left, row + 21, format(values[arm]), 24, ink, 700),
        bar(left, row + 33, values[arm], max, arm, pitch - gap)
      );
    });
  });
  return content;
}

export function comparisonFigure({ session, timing, clock }) {
  const scores = session('ghPanelQuality');
  // v19 and gh were scored separately against the same v20 answers.
  const other = session('v19PanelQuality');
  assert.equal(
    scores.v20.toFixed(3),
    other.v20.toFixed(3),
    'Show the two v20 quality scores separately'
  );
  scores.v19 = other.v19;
  const ms = n =>
    n.toLocaleString('en-US', {
      minimumFractionDigits: 2,
      maximumFractionDigits: 2,
    }) + ' ms';
  return figure(
    'Octocode v20 vs v19 vs GitHub CLI',
    'The upper panel compares model sessions. The lower panel compares two GitHub reads with a separate cached CLI control. Each column starts at zero.',
    920,
    [
      ...panel(
        114,
        'GitHub research',
        '27 Dec   /   Packaged v20   /   30 questions per session',
        arms,
        [
          [
            'Uncached input tokens ↓',
            session('uncachedInput'),
            n => n.toLocaleString('en-US'),
          ],
          ['Session time ↓', session('sessionWallS'), clock],
          ['Answer quality ↑', scores, n => n.toFixed(3) + ' / 10', 10],
        ]
      ),
      ...panel(
        445,
        'Two GitHub reads',
        '28 Dec   /   Debug v20   /   Medians over 12 rounds',
        [...arms, 'cached'],
        [
          ['Elapsed time ↓', timing('wall'), ms],
          ['CPU time ↓', timing('cpu'), ms],
        ]
      ),
      text(
        40,
        861,
        'Each column starts at zero. Arrows show the preferred direction.',
        19,
        muted
      ),
      text(
        40,
        891,
        'Research includes model and network waits. Octocode read times include startup.',
        19,
        muted
      ),
    ]
  );
}

export function localFigure(tasks) {
  const metrics = [
    ['First call', 'first', 'wall', 'ms'],
    ['Repeat call', 'repeat', 'wall', 'ms'],
    ['Memory', 'first', 'footprint', 'MB'],
  ];
  const body = [
    box(20, 114, 1020, 682, 'white', 14),
    text(42, 156, 'Task', 20, muted, 700),
  ];
  metrics.forEach(([heading, phase, key, unit], i) => {
    body.push(text(x(i), 156, heading + ' · ' + unit, 20, muted, 700));
    const max = Math.max(
      ...tasks.flatMap(([, , , r]) => [r.v19[phase][key], r.v20[phase][key]])
    );
    tasks.forEach(([name, tool, task, r], j) => {
      const y = 178 + j * 153;
      if (i === 0)
        body.push(
          box(42, y, 975, 1, '#dce5ee'),
          text(42, y + 60, tool, 21, ink, 700),
          text(42, y + 89, name === 'Refs' ? 'TS references' : task, 18, muted)
        );
      ['v20', 'v19'].forEach((arm, k) => {
        const top = y + 19 + k * 60,
          v = r[arm][phase][key];
        body.push(
          text(x(i), top + 22, arm, 18, color[arm], 700),
          text(x(i) + barWidth, top + 22, v.toFixed(2), 22, ink, 700, 'end'),
          bar(x(i), top + 33, v, max, arm)
        );
      });
    });
  });
  body.push(
    text(
      40,
      834,
      '28 Dec   /   Debug v20   /   Medians over 12 rounds per task, excluding server startup.',
      19,
      muted
    ),
    text(
      40,
      866,
      'Lower is better. Each column starts at zero. Memory at first reply includes live child processes.',
      19,
      muted
    )
  );
  return figure(
    'Local tools   /   Octocode v20 vs v19',
    'First and repeat latency in milliseconds and memory at the first reply in MB. Each task uses the same scale within a column.',
    898,
    body
  );
}
