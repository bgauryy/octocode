// Permission and event-window flows: grant permissions, answer dialogs, add virtual authenticators, observe audits, animations, media and layers.
import type { FlowDefinition } from './flow-types.mjs';
import { FRAGMENT } from './fragment.mjs';

const ms = (what: string) => ({
  type: 'number' as const,
  default: 3000,
  min: 1,
  description: `How long to observe ${what}, in milliseconds`,
});
const WINDOW_NOTE =
  'Observe for ms after subscribing; observed events are saved in events-<id>.jsonl and an empty window succeeds. When composing these steps into another plan, carry observe.afterMs to that plan.';

const grantPermission: FlowDefinition = {
  name: 'grant-permission',
  area: 'permissions',
  sensitive: true,
  description:
    'Grant one permission to one origin. Sensitive: needs acknowledge true.',
  params: {
    permission: {
      type: 'string',
      required: true,
      enum: [
        'geolocation',
        'notifications',
        'clipboardReadWrite',
        'clipboardSanitizedWrite',
        'midi',
        'sensors',
      ],
      description:
        'Protocol permission name (clipboardReadWrite = clipboard read, clipboardSanitizedWrite = clipboard write)',
    },
    origin: {
      type: 'string',
      required: true,
      pattern: '^https?://',
      description: 'http(s) origin, e.g. https://example.com',
    },
    acknowledge: {
      type: 'boolean',
      required: true,
      description: 'Must be true: confirms the grant is intended',
    },
  },
  plan: {
    steps: [
      {
        op: 'cdp',
        method: 'Browser.grantPermissions',
        acknowledge: '{{acknowledge}}',
        params: { permissions: ['{{permission}}'], origin: '{{origin}}' },
      },
    ],
  },
  expects: [
    'navigator.permissions.query reports granted for that origin',
    FRAGMENT,
  ],
};

const handleDialog: FlowDefinition = {
  name: 'handle-dialog',
  area: 'input',
  description:
    'Accept or dismiss a JavaScript dialog. Covers alert, confirm, prompt and beforeunload. Optional `trigger` is JavaScript run after the listener exists that opens the dialog.',
  params: {
    accept: {
      type: 'boolean',
      default: true,
      description: 'true accepts the dialog, false dismisses it',
    },
    promptText: {
      type: 'string',
      description: 'Text entered into a prompt (optional)',
    },
    trigger: {
      type: 'string',
      description:
        'JavaScript that opens the dialog; run asynchronously so the call returns (optional)',
    },
    ms: {
      type: 'number',
      default: 5000,
      min: 1,
      description: 'How long to wait for the dialog, in milliseconds',
    },
  },
  plan: {
    steps: [
      { op: 'cdp', method: 'Page.enable' },
      { op: 'listen', id: 'dialog', event: 'Page.javascriptDialogOpening' },
      // The trigger is the caller's own script, so it runs as the evaluate op, not as acknowledged raw CDP.
      {
        op: 'evaluate',
        expression: 'setTimeout(function () { {{trigger}} }, 0)',
      },
      { op: 'waitEvent', listener: 'dialog', timeoutMs: '{{ms}}' },
      {
        op: 'cdp',
        method: 'Page.handleJavaScriptDialog',
        params: { accept: '{{accept}}', promptText: '{{promptText}}' },
      },
    ],
  },
  expects: [
    'The dialog is closed and the page script continues with the chosen answer; no dialog within ms fails the wait',
    FRAGMENT,
  ],
};

const auditsWindow: FlowDefinition = {
  name: 'audits-window',
  area: 'audits',
  description:
    'Collect DevTools Issues in a time window. Covers cookies, mixed content, CORS, deprecations.',
  params: { ms: ms('issues') },
  plan: {
    observe: { afterMs: '{{ms}}' },
    steps: [{ op: 'listen', id: 'issues', event: 'Audits.issueAdded' }],
  },
  expects: [WINDOW_NOTE, FRAGMENT],
};

const webauthn: FlowDefinition = {
  name: 'webauthn-authenticator',
  area: 'permissions',
  sensitive: true,
  description:
    'Attach a virtual WebAuthn authenticator. Pages can create and use them. Sensitive: needs acknowledge true.',
  params: {
    protocol: {
      type: 'string',
      default: 'ctap2',
      enum: ['u2f', 'ctap2'],
      description: 'Authenticator protocol',
    },
    transport: {
      type: 'string',
      default: 'internal',
      enum: ['usb', 'nfc', 'ble', 'cable', 'hybrid', 'smart-card', 'internal'],
      description: 'Authenticator transport',
    },
    acknowledge: {
      type: 'boolean',
      required: true,
      description: 'Must be true: confirms a virtual authenticator is intended',
    },
  },
  plan: {
    steps: [
      { op: 'cdp', method: 'WebAuthn.enable', acknowledge: '{{acknowledge}}' },
      {
        op: 'cdp',
        method: 'WebAuthn.addVirtualAuthenticator',
        acknowledge: '{{acknowledge}}',
        params: {
          options: { protocol: '{{protocol}}', transport: '{{transport}}' },
        },
      },
    ],
  },
  expects: [
    'cdp-2.json returns the authenticatorId; navigator.credentials works against it',
    FRAGMENT,
  ],
};

const animationTimeline: FlowDefinition = {
  name: 'animation-timeline',
  area: 'audits',
  description:
    'Record animation events during a time window. Covers started, updated, canceled.',
  params: { ms: ms('animations') },
  plan: {
    observe: { afterMs: '{{ms}}' },
    steps: [
      { op: 'listen', id: 'started', event: 'Animation.animationStarted' },
      { op: 'listen', id: 'updated', event: 'Animation.animationUpdated' },
      { op: 'listen', id: 'canceled', event: 'Animation.animationCanceled' },
    ],
  },
  expects: [WINDOW_NOTE, FRAGMENT],
};

const mediaEvents: FlowDefinition = {
  name: 'media-events',
  area: 'audits',
  description: 'Record media player events in a time window.',
  params: { ms: ms('media players') },
  plan: {
    observe: { afterMs: '{{ms}}' },
    steps: [
      { op: 'listen', id: 'events', event: 'Media.playerEventsAdded' },
      {
        op: 'listen',
        id: 'properties',
        event: 'Media.playerPropertiesChanged',
      },
    ],
  },
  expects: [WINDOW_NOTE, FRAGMENT],
};

const layerTree: FlowDefinition = {
  name: 'layer-tree',
  area: 'inspection',
  description: 'The compositing layer tree after a forced frame.',
  params: {
    ms: {
      type: 'number',
      default: 3000,
      min: 1,
      description: 'How long to wait for the layer tree event, in milliseconds',
    },
  },
  plan: {
    steps: [
      { op: 'cdp', method: 'DOM.enable' },
      { op: 'listen', id: 'layers', event: 'LayerTree.layerTreeDidChange' },
      { op: 'cdp', method: 'LayerTree.enable' },
      // A headless page paints no frame by itself, so no layer event comes until one is forced.
      {
        op: 'cdp',
        method: 'Page.captureScreenshot',
        params: { format: 'jpeg', quality: 10 },
      },
      { op: 'waitEvent', listener: 'layers', timeoutMs: '{{ms}}' },
    ],
  },
  expects: [
    'events-layers.jsonl holds the layers (id, bounds, drawsContent) of the page',
    FRAGMENT,
  ],
};

const bfcacheAudit: FlowDefinition = {
  name: 'bfcache-audit',
  area: 'audits',
  description:
    'Navigate away and back to capture Back/Forward Cache restoration blockers (Page.backForwardCacheNotUsed).',
  params: {
    awayUrl: {
      type: 'string',
      default: 'about:blank',
      pattern: '^(https?://|about:blank$)',
      description:
        'Temporary URL to navigate to before returning via history back',
    },
    ms: {
      type: 'number',
      default: 1500,
      min: 1,
      description:
        'How long to observe Page.backForwardCacheNotUsed after history back, in milliseconds',
    },
  },
  plan: {
    observe: { afterMs: '{{ms}}' },
    steps: [
      { op: 'cdp', method: 'Page.enable' },
      { op: 'listen', id: 'navigated', event: 'Page.frameNavigated' },
      { op: 'listen', id: 'bfcache', event: 'Page.backForwardCacheNotUsed' },
      { op: 'goto', url: '{{awayUrl}}' },
      { op: 'history', direction: 'back' },
      {
        op: 'evaluate',
        save: 'bfcache-navigation',
        expression:
          "(() => { const n = performance.getEntriesByType('navigation')[0]; return { url: location.href, navigationType: n ? n.type : null, notRestoredReasons: n && 'notRestoredReasons' in n ? n.notRestoredReasons : null }; })()",
      },
    ],
  },
  expects: [
    'events-navigated.jsonl records Page.frameNavigated type ("BackForwardCacheRestore" on hit, "Navigation" on miss), events-bfcache.jsonl records Page.backForwardCacheNotUsed notRestoredExplanations when blocked, and saved/bfcache-navigation.json records navigationType and notRestoredReasons',
    FRAGMENT,
  ],
};

export const windowFlows: FlowDefinition[] = [
  grantPermission,
  handleDialog,
  auditsWindow,
  bfcacheAudit,
  webauthn,
  animationTimeline,
  mediaEvents,
  layerTree,
];
