// Self-contained SVGs. GitHub, npm and offline readers need no scripts or fonts.
import assert from 'node:assert/strict';

const colors = {
  v20: ['#12cbbf', '#67f6c4'],
  v19: ['#8778ff', '#c0a9ff'],
  gh: ['#ff9553', '#ffca63'],
  cached: ['#3488fe', '#70ceff'],
};
const label = {
  v20: 'Octocode v20',
  v19: 'Octocode v19',
  gh: 'GitHub CLI',
  cached: 'CLI + cache',
};
const mint = colors.v20[1],
  lilac = colors.v19[1],
  white = '#f6f8ff',
  muted = '#bdcbe2',
  line = '#31415e';
const escape = s =>
  String(s)
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;');
const text = (
  x,
  y,
  value,
  size = 24,
  fill = white,
  weight = 600,
  anchor = 'start'
) =>
  `<text x="${x}" y="${y}" font-size="${size}" fill="${fill}" font-weight="${weight}" text-anchor="${anchor}">${escape(value)}</text>`;
const end = (x, y, value, size = 24, fill = white, weight = 600) =>
  text(x, y, value, size, fill, weight, 'end');
const box = (x, y, w, h, fill, r = 0) =>
  `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="${r}" fill="${fill}"/>`;
const rule = y => box(36, y, 828, 1, line);
const number = n => n.toLocaleString('en-US');
const decimal = n =>
  n.toLocaleString('en-US', {
    minimumFractionDigits: 1,
    maximumFractionDigits: 1,
  });
const pct = (current, base) => ((1 - current / base) * 100).toFixed(1);

function change({ v20, gh }, metric) {
  const saved = +pct(v20, gh);
  return `${Math.abs(saved).toFixed(1)}% ${saved >= 0 ? 'less' : 'more'} ${metric}`;
}

function bar(x, y, width, height, value, max, arm) {
  assert(Number.isFinite(value) && value >= 0 && value <= max && max > 0);
  return (
    box(x, y, width, height, '#263755', height / 3) +
    box(
      x,
      y,
      +((width * value) / max).toFixed(2),
      height,
      `url(#${arm})`,
      height / 3
    )
  );
}

function figure(title, description, build, height, body) {
  const gradients = Object.entries(colors).map(
    ([id, [a, b]]) =>
      `<linearGradient id="${id}"><stop stop-color="${a}"/><stop offset="1" stop-color="${b}"/></linearGradient>`
  );
  return [
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 900 ${height}" width="900" height="${height}" role="img" font-family="Arial, Helvetica, sans-serif">`,
    `<title>${escape(title)}</title><desc>${escape(description)}</desc>`,
    '<defs>',
    ...gradients,
    '<linearGradient id="night" x2="1" y2="1"><stop stop-color="#112640"/><stop offset=".5" stop-color="#0c172e"/><stop offset="1" stop-color="#191638"/></linearGradient>',
    '</defs>',
    box(0, 0, 900, height, 'url(#night)', 24),
    ...[14, 24, 34].map((h, i) => box(37 + i * 13, 59 - h, 9, h, mint, 3)),
    text(90, 54, title, 30, white, 700),
    end(864, 52, build, 19, muted, 500),
    rule(82),
    ...body,
    '</svg>',
    '',
  ].join('\n');
}

function series(values, y, secondary, format = number) {
  const max = Math.max(...Object.values(values));
  return Object.entries(values).flatMap(([arm, value], i) => {
    const top = y + i * 59;
    return [
      text(36, top + 23, label[arm], 25, colors[arm][1], 700),
      bar(217, top + 3, 340, 23, value, max, arm),
      end(701, top + 23, format(value), 26),
      end(864, top + 23, secondary(arm), 24, muted),
    ];
  });
}

export function workflowTotals(calls) {
  const totals = { v20: 0, v19: 0 };
  for (const c of calls) {
    assert(
      Object.hasOwn(totals, c.arm) &&
        Number.isSafeInteger(+c.replyTokens) &&
        +c.replyTokens >= 0
    );
    totals[c.arm] += +c.replyTokens;
  }
  return totals;
}

export function comparisonFigure({ session, clock, build, calls, questions }) {
  const replies = workflowTotals(calls);
  const saved = +pct(replies.v20, replies.v19);
  const tasks = new Set(calls.map(c => c.workflow)).size;
  const quality = (arm, baseline) =>
    session(baseline + 'PanelQuality')[arm].toFixed(1) + ' / 10';
  const tokens = session('uncachedInput');
  const largest = questions.reduce((best, row) =>
    row.ghUncached - row.v20Uncached > best.ghUncached - best.v20Uncached
      ? row
      : best
  );
  const rest = {
    v20: tokens.v20 - largest.v20Uncached,
    gh: tokens.gh - largest.ghUncached,
  };
  return figure(
    'Octocode v20 benchmark',
    'The first chart counts tool reply tokens. The second counts all uncached input in separate research sessions. Bars start at zero. Two panels judged the same v20 answers.',
    build,
    900,
    [
      text(36, 160, Math.abs(saved).toFixed(1) + '%', 68, mint, 700),
      text(270, 133, (saved >= 0 ? 'fewer' : 'more') + ' reply tokens', 35),
      text(271, 165, `across ${tasks} workflows vs v19`, 25, muted, 500),
      end(701, 209, 'Tokens', 21, muted),
      end(864, 209, 'Calls', 21, muted),
      ...series(replies, 222, arm => calls.filter(c => c.arm === arm).length),
      rule(334),
      text(36, 385, `${questions.length} GitHub questions`, 33),
      end(
        864,
        383,
        change(tokens, 'uncached input') + ' vs GitHub CLI',
        22,
        mint
      ),
      text(36, 432, 'Uncached input', 22, muted),
      end(701, 432, 'Tokens', 21, muted),
      end(864, 432, 'Time', 21, muted),
      ...series(tokens, 448, arm => clock(session('sessionWallS')[arm])),
      box(20, 618, 860, 194, '#1c2945', 17),
      text(40, 661, 'Answer quality', 27),
      end(575, 661, 'Baseline', 22, muted),
      end(837, 661, 'Octocode v20', 22, mint),
      ...['v19', 'gh'].flatMap((arm, i) => {
        const y = 719 + i * 59;
        return [
          text(40, y, 'vs ' + label[arm], 25, colors[arm][1]),
          end(575, y, quality(arm, arm), 26),
          end(837, y, quality('v20', arm), 26, mint),
        ];
      }),
      text(
        36,
        849,
        `One session per setup. Excluding ${largest.question}, the largest token saving,`,
        22,
        muted,
        500
      ),
      text(
        36,
        878,
        `v20 used ${change(rest, 'uncached input')} than GitHub CLI.`,
        22,
        muted,
        500
      ),
    ]
  );
}

export function workflowFigure({ calls, build }) {
  const groups = Object.entries(Object.groupBy(calls, c => c.workflow))
    .map(([name, rows]) => [name, workflowTotals(rows)])
    .sort((a, b) => b[1].v19 - a[1].v19);
  const max = Math.max(...groups.flatMap(([, r]) => Object.values(r)));
  const bottom = 180 + groups.length * 62;
  return figure(
    'Reply tokens by workflow',
    'Each pair shows v20 above v19. All bars use the same scale. Change is relative to v19.',
    build,
    bottom + 64,
    [
      text(36, 132, 'Workflow', 22, muted),
      end(607, 132, 'v20', 23, mint),
      end(730, 132, 'v19', 23, lilac),
      end(864, 132, 'Change', 22, muted),
      ...groups.flatMap(([name, r], i) => {
        const y = 175 + i * 62;
        const diff = -Number(pct(r.v20, r.v19));
        return [
          text(36, y + 12, name, 23),
          bar(261, y - 13, 232, 13, r.v20, max, 'v20'),
          bar(261, y + 6, 232, 13, r.v19, max, 'v19'),
          end(607, y + 12, number(r.v20), 23, mint),
          end(730, y + 12, number(r.v19), 23, lilac),
          end(
            864,
            y + 12,
            (diff > 0 ? '+' : '') + diff.toFixed(1) + '%',
            23,
            diff > 0 ? colors.gh[1] : white
          ),
        ];
      }),
      rule(bottom - 9),
      text(
        36,
        bottom + 33,
        'Tool replies only. The two versions can return different evidence.',
        22,
        muted,
        500
      ),
    ]
  );
}

export function readFigure({ timing, build }) {
  return figure(
    'Two GitHub file reads',
    'Elapsed and CPU milliseconds. Each bar shows elapsed time, starting at zero. The cached CLI control uses a separate setup.',
    build,
    552,
    [
      text(36, 132, '12-round medians', 22, muted),
      end(701, 132, 'Elapsed ms', 22, muted),
      end(864, 132, 'CPU ms', 22, muted),
      ...series(
        timing('wall'),
        165,
        arm => decimal(timing('cpu')[arm]),
        decimal
      ),
      rule(391),
      text(
        36,
        437,
        change(timing('wall'), 'time') +
          '  ·  ' +
          change(timing('cpu'), 'CPU time') +
          ' vs GitHub CLI',
        26,
        mint
      ),
      text(
        36,
        493,
        'Octocode includes one startup per pair. The cached CLI run used',
        22,
        muted,
        500
      ),
      text(
        36,
        523,
        'a separate home, authentication setup and schedule.',
        22,
        muted,
        500
      ),
    ]
  );
}

export function localFigure(tasks, build) {
  const metrics = [
    ['First call · ms', 'first', 'wall'],
    ['Repeat · ms', 'repeat', 'wall'],
    ['First reply · MB', 'first', 'footprint'],
  ];
  const bottom = 165 + tasks.length * 135;
  return figure(
    'Local tools',
    'First and repeat elapsed time and first-reply memory. Each column uses one scale, beginning at zero. Lower is better.',
    build,
    bottom + 88,
    [
      text(36, 134, 'Task', 23, muted),
      ...metrics.flatMap(([heading, phase, key], i) => {
        const max = Math.max(
          ...tasks.flatMap(([, , , r]) => [
            r.v19[phase][key],
            r.v20[phase][key],
          ])
        );
        const left = 259 + i * 210;
        return [
          text(left, 134, heading, 22, muted),
          ...tasks.flatMap(([name, tool, task, r], j) => {
            const top = 155 + j * 135;
            return [
              ...(i === 0
                ? [
                    rule(top),
                    text(36, top + 56, tool, 24),
                    text(
                      36,
                      top + 90,
                      name === 'Refs' ? 'TS references' : task,
                      21,
                      muted,
                      500
                    ),
                  ]
                : []),
              ...['v20', 'v19'].flatMap((arm, k) => {
                const y = top + 38 + k * 57,
                  v = r[arm][phase][key];
                return [
                  text(left, y, arm, 21, colors[arm][1]),
                  end(left + 182, y, v.toFixed(1), 24),
                  bar(left, y + 10, 182, 12, v, max, arm),
                ];
              }),
            ];
          }),
        ];
      }),
      rule(bottom - 7),
      text(
        36,
        bottom + 29,
        '12 rounds per task. Timings exclude server startup.',
        22,
        muted,
        500
      ),
      text(
        36,
        bottom + 61,
        'Memory includes live child processes. Lower is better in each column.',
        22,
        muted,
        500
      ),
    ]
  );
}
