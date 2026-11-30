import type { FlowDefinition } from './flow-types.mjs';
const flow: FlowDefinition = {
  name: 'paginate-list',
  area: 'input',
  description:
    'Extract a list across pages. Clicks up to maxPages-1 times and stops cleanly on the final page (optional: "break") without re-extracting duplicate pages.',
  params: {
    url: { type: 'string', description: 'Page to open first (optional)' },
    itemSelector: {
      type: 'string',
      required: true,
      description: 'CSS selector of the list items',
    },
    nextName: {
      type: 'string',
      required: true,
      description: 'Accessible name of the next-page control',
    },
    nextRole: {
      type: 'string',
      default: 'link',
      description: 'Role of the next-page control: link or button',
    },
    maxPages: {
      type: 'number',
      default: 5,
      description: 'Pages to extract at most (at least 1)',
    },
    nextTimeoutMs: {
      type: 'number',
      default: 1500,
      min: 100,
      description:
        'Timeout in milliseconds when checking whether a next-page control is actionable',
    },
  },
  plan: {
    steps: [
      { op: 'goto', url: '{{url}}' },
      {
        op: 'extract',
        selector: '{{itemSelector}}',
        fields: ['text', 'href'],
      },
    ],
  },
  repeat: {
    param: 'maxPages',
    offset: -1,
    steps: [
      {
        op: 'act',
        action: 'click',
        role: '{{nextRole}}',
        name: '{{nextName}}',
        timeoutMs: '{{nextTimeoutMs}}',
        optional: 'break',
      },
      {
        op: 'extract',
        selector: '{{itemSelector}}',
        fields: ['text', 'href'],
      },
    ],
  },
  expects: [
    'One saved extract per visited page, at most maxPages (no duplicate final-page extracts)',
    'A failed optional: "break" click means the final page was reached and remaining repeats were skipped cleanly',
  ],
};
export default flow;
