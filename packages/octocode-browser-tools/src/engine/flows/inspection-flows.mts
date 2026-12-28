// Inspection flows: read DOM, style, accessibility, performance, certificate and listener data through chained CDP results.
import type { FlowDefinition } from './flow-types.mjs';
import { FRAGMENT, ref } from './fragment.mjs';

const cssStyles: FlowDefinition = {
  name: 'css-styles',
  area: 'inspection',
  description: 'Computed and matched CSS of an element.',
  params: {
    selector: {
      type: 'string',
      required: true,
      description: 'CSS selector of the element',
    },
  },
  plan: {
    steps: [
      { op: 'cdp', method: 'DOM.enable' },
      { op: 'cdp', method: 'CSS.enable' },
      { op: 'cdp', method: 'DOM.getDocument', params: { depth: 0 } },
      {
        op: 'cdp',
        method: 'DOM.querySelector',
        params: { nodeId: ref(3, '/root/nodeId'), selector: '{{selector}}' },
      },
      {
        op: 'cdp',
        method: 'CSS.getComputedStyleForNode',
        params: { nodeId: ref(4, '/nodeId') },
        save: 'css-styles.json',
      },
      {
        op: 'cdp',
        method: 'CSS.getMatchedStylesForNode',
        params: { nodeId: ref(4, '/nodeId') },
        save: 'css-matched.json',
      },
    ],
  },
  expects: [
    'saved/css-styles.json lists computedStyle {name, value}; saved/css-matched.json holds the matched rules',
    'A selector that matches nothing gives nodeId 0 and the style steps fail',
    FRAGMENT,
  ],
};

const accessibilityTree: FlowDefinition = {
  name: 'accessibility-tree',
  area: 'inspection',
  description: 'The full accessibility tree of the page.',
  params: {},
  plan: {
    steps: [
      { op: 'cdp', method: 'Accessibility.enable' },
      {
        op: 'cdp',
        method: 'Accessibility.getFullAXTree',
        save: 'ax-tree.json',
      },
    ],
  },
  expects: [
    'saved/ax-tree.json lists every accessibility node with role and name',
    FRAGMENT,
  ],
};

const pageMetrics: FlowDefinition = {
  name: 'page-metrics',
  area: 'inspection',
  description:
    'Performance metrics and DOM object counters. Metrics cover JS heap, layout counts, timestamps.',
  params: {},
  plan: {
    steps: [
      { op: 'cdp', method: 'Performance.enable' },
      {
        op: 'cdp',
        method: 'Performance.getMetrics',
        save: 'metrics.json',
      },
      { op: 'cdp', method: 'Memory.getDOMCounters' },
    ],
  },
  expects: [
    'saved/metrics.json holds metrics [{name, value}] including JSHeapUsedSize; cdp-3.json holds documents, nodes and jsEventListeners',
    FRAGMENT,
  ],
};

const securityInfo: FlowDefinition = {
  name: 'security-info',
  area: 'inspection',
  description: 'TLS certificate details of an HTTPS origin.',
  params: {
    origin: {
      type: 'string',
      required: true,
      pattern: '^https://',
      description: 'HTTPS origin, e.g. https://example.com',
    },
  },
  plan: {
    steps: [
      { op: 'cdp', method: 'Network.enable' },
      {
        op: 'cdp',
        method: 'Network.getCertificate',
        params: { origin: '{{origin}}' },
        save: 'security.json',
      },
    ],
  },
  expects: [
    'saved/security.json lists the DER-encoded certificate chain as tableNames',
    FRAGMENT,
  ],
};

const eventListeners: FlowDefinition = {
  name: 'event-listeners',
  area: 'inspection',
  description:
    'Event listeners of an element. Each has type, handler source location, capture.',
  params: {
    selector: {
      type: 'string',
      required: true,
      description: 'CSS selector of the element',
    },
  },
  plan: {
    steps: [
      { op: 'cdp', method: 'DOM.getDocument', params: { depth: 0 } },
      {
        op: 'cdp',
        method: 'DOM.querySelector',
        params: { nodeId: ref(1, '/root/nodeId'), selector: '{{selector}}' },
      },
      {
        op: 'cdp',
        method: 'DOM.resolveNode',
        params: { nodeId: ref(2, '/nodeId') },
      },
      {
        op: 'cdp',
        method: 'DOMDebugger.getEventListeners',
        params: { objectId: ref(3, '/object/objectId') },
        save: 'event-listeners.json',
      },
    ],
  },
  expects: [
    'saved/event-listeners.json lists listeners [{type, useCapture, scriptId, lineNumber}]',
    FRAGMENT,
  ],
};

const webVitalsA11y: FlowDefinition = {
  name: 'web-vitals-a11y',
  area: 'audits',
  description:
    'Web vitals (TTFB, load, LCP, CLS, runtime metrics) and quick accessibility findings (images without alt, unlabeled controls, unnamed buttons, title, lang) in one call. Audits the current page, or opens `url` first.',
  params: {
    url: {
      type: 'string',
      pattern: '^https?://',
      description:
        'http(s) page to open first (optional; the current page is audited when absent)',
    },
  },
  plan: {
    steps: [
      { op: 'goto', url: '{{url}}' },
      { op: 'cdp', method: 'Performance.enable' },
      {
        op: 'cdp',
        method: 'Performance.getMetrics',
        save: 'web-vitals-metrics.json',
      },
      {
        op: 'evaluate',
        expression: `(async () => {
  const nav = performance.getEntriesByType('navigation')[0];
  const once = (type) => new Promise((resolve) => {
    try {
      const seen = [];
      const observer = new PerformanceObserver((list) => seen.push(...list.getEntries()));
      observer.observe({ type, buffered: true });
      setTimeout(() => { observer.disconnect(); resolve(seen); }, 400);
    } catch (error) { resolve([]); }
  });
  const [lcp, shifts] = await Promise.all([once('largest-contentful-paint'), once('layout-shift')]);
  const last = lcp[lcp.length - 1];
  const named = (el) => (el.getAttribute('aria-label') || el.getAttribute('aria-labelledby') || el.getAttribute('title') || '').trim();
  const labelled = (el) => Boolean(named(el) || (el.labels && el.labels.length) || el.closest('label'));
  const describe = (el) => el.tagName.toLowerCase() + (el.id ? '#' + el.id : '') + (el.getAttribute('name') ? '[name=' + el.getAttribute('name') + ']' : '');
  const findings = [];
  for (const img of document.querySelectorAll('img:not([alt])')) findings.push({ code: 'IMG_MISSING_ALT', element: describe(img), src: img.getAttribute('src') });
  for (const input of document.querySelectorAll('input:not([type=hidden]):not([type=submit]):not([type=button]):not([type=reset]):not([type=image]), select, textarea'))
    if (!labelled(input)) findings.push({ code: 'CONTROL_UNLABELED', element: describe(input) });
  for (const button of document.querySelectorAll('button, [role=button]'))
    if (!(button.textContent || '').trim() && !named(button)) findings.push({ code: 'BUTTON_UNNAMED', element: describe(button) });
  if (!document.title.trim()) findings.push({ code: 'DOCUMENT_NO_TITLE' });
  if (!document.documentElement.getAttribute('lang')) findings.push({ code: 'DOCUMENT_NO_LANG' });
  return {
    url: location.href,
    title: document.title,
    lang: document.documentElement.getAttribute('lang'),
    vitals: {
      ttfbMs: nav ? nav.responseStart : null,
      domContentLoadedMs: nav ? nav.domContentLoadedEventEnd : null,
      loadMs: nav ? nav.loadEventEnd : null,
      lcpMs: last ? last.startTime : null,
      lcpElement: last && last.element ? describe(last.element) : null,
      cls: shifts.filter((entry) => !entry.hadRecentInput).reduce((sum, entry) => sum + entry.value, 0),
    },
    a11y: { count: findings.length, findings },
  };
})()`,
        save: 'web-vitals-a11y.json',
      },
    ],
  },
  expects: [
    'The evaluate step result holds vitals {ttfbMs, domContentLoadedMs, loadMs, lcpMs, cls} and a11y {count, findings [{code, element}]}; saved/web-vitals-a11y.json keeps it and saved/web-vitals-metrics.json the Performance.getMetrics rows',
    'Contrast is not checked: the protocol exposes no allowed contrast audit',
    FRAGMENT,
  ],
};

export const inspectionFlows: FlowDefinition[] = [
  cssStyles,
  accessibilityTree,
  pageMetrics,
  securityInfo,
  eventListeners,
  webVitalsA11y,
];
