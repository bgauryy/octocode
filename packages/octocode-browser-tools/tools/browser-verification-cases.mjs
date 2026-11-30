// One inventory for release verification; a file may serve several user outcomes.
export const browserCases = [
  {
    id: 'navigation',
    outcome:
      'Wait for document readiness and delayed application state before continuing.',
    files: [
      'click-effect-real-chrome',
      'e2e-session-real-chrome',
      'webmcp-late-tools-real-chrome',
    ],
    limits:
      'Protocol tests separately cover unrelated loader events and never-loaded pages.',
  },
  {
    id: 'frames',
    outcome:
      'Resolve the intended frame and shadow content; never act on a sibling or parent control.',
    files: ['interaction-state-real-chrome', 'evidence-recipes-real-chrome'],
    limits:
      'Closed shadow roots and every process-isolation configuration are not enumerated.',
  },
  {
    id: 'workers',
    outcome:
      'Capture selected-page dedicated and nested worker evidence with parent/session provenance.',
    files: ['browser-capabilities-real-chrome'],
    limits:
      'Shared and service workers require explicit target selection when Chrome exposes no parent attachment relationship.',
  },
  {
    id: 'storage',
    outcome:
      'Inventory origin storage with default redaction and explicit value opt-in.',
    files: ['storage-dump-real-chrome', 'browser-capabilities-real-chrome'],
    limits:
      'Cross-site storage partitions and large inventories are separately checked with protocol fixtures.',
  },
  {
    id: 'downloads',
    outcome:
      'Save simultaneous downloads with equal suggested names as distinct exact byte artifacts.',
    files: ['browser-capabilities-real-chrome', 'evidence-recipes-real-chrome'],
    limits:
      'A browser refusal or missing download event fails this proof; it is not a successful skip.',
  },
  {
    id: 'network',
    outcome:
      'Record HTTP, WebSocket and SSE evidence, redaction, mocks and offline behavior.',
    files: [
      'network-events-real-chrome',
      'network-conditions-real-chrome',
      'har-cookies-real-chrome',
    ],
    limits:
      'Provider-evicted body errors and redirect identity also have deterministic protocol tests.',
  },
  {
    id: 'sources',
    outcome:
      'Save script bytes and source maps, map positions and constrain source output paths.',
    files: ['script-sources-real-chrome'],
    limits:
      'Unsupported or unavailable sources must remain explicit in the saved index.',
  },
  {
    id: 'input',
    outcome:
      'Fill, select, focus, press, handle dialogs and verify outcomes before retrying.',
    files: [
      'interaction-state-real-chrome',
      'plan-dialog-real-chrome',
      'e2e-session-real-chrome',
    ],
    limits:
      'Composition, touch and unusual HTML controls are not exhaustive browser coverage.',
  },
  {
    id: 'evidence',
    outcome:
      'Read the exact saved evidence and follow compact reply continuations.',
    files: ['reply-compact-real-chrome', 'plan-step-pointer-real-chrome'],
    limits:
      'Reply-size estimates do not establish tokenizer-level or equal-task comparative performance.',
  },
].map(row => ({
  ...row,
  files: row.files.map(name => `tests/unit/${name}.test.mjs`),
}));
