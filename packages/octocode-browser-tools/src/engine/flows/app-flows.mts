// App flows: unpacked Chrome extensions. Every method was checked against the live Chrome protocol.
// The browser-level Extensions domain works over the port connection when the browser was launched
// isolated by `open` (it adds --enable-unsafe-extension-debugging). PWA.* is not offered: Chrome 158
// registers that domain only for a pipe connection, so a port connection gets -32601.
import type { FlowDefinition, ParamDefinition } from './flow-types.mjs';

const acknowledge = (what: string): ParamDefinition => ({
  type: 'boolean',
  required: true,
  description: `Must be true: confirms ${what}`,
});
const extensionId = (what: string): ParamDefinition => ({
  type: 'string',
  required: true,
  description: `Extension id ${what}`,
});
const extensionPath: ParamDefinition = {
  type: 'string',
  required: true,
  description:
    'Absolute path of the unpacked extension directory (holds manifest.json)',
};

const LAST_FOR_BROWSER =
  'Needs a browser opened by `open` (isolated profile); an attached or default browser refuses Extensions methods';

const extensionInstall: FlowDefinition = {
  name: 'extension-install',
  area: 'apps',
  sensitive: true,
  description:
    'Load an unpacked extension into the browser profile. Sensitive: needs acknowledge true.',
  params: {
    path: extensionPath,
    acknowledge: acknowledge('loading extension code into the browser'),
  },
  plan: {
    steps: [
      {
        op: 'cdp',
        method: 'Extensions.loadUnpacked',
        scope: 'browser',
        acknowledge: '{{acknowledge}}',
        params: { path: '{{path}}' },
        save: 'extension.json',
      },
    ],
  },
  expects: [
    'saved/extension.json holds the new extension id; extension-list shows it',
    LAST_FOR_BROWSER,
  ],
};

const extensionList: FlowDefinition = {
  name: 'extension-list',
  area: 'apps',
  description:
    'List the unpacked extensions: id, name, version, path, enabled.',
  params: {},
  plan: {
    steps: [
      {
        op: 'cdp',
        method: 'Extensions.getExtensions',
        scope: 'browser',
        save: 'extensions.json',
      },
    ],
  },
  expects: ['saved/extensions.json holds extensions[]', LAST_FOR_BROWSER],
};

const extensionUninstall: FlowDefinition = {
  name: 'extension-uninstall',
  area: 'apps',
  sensitive: true,
  description:
    'Remove an unpacked extension from the profile. Sensitive: needs acknowledge true.',
  params: {
    id: extensionId('to remove'),
    acknowledge: acknowledge('removing the extension is intended'),
  },
  plan: {
    steps: [
      {
        op: 'cdp',
        method: 'Extensions.uninstall',
        scope: 'browser',
        acknowledge: '{{acknowledge}}',
        params: { id: '{{id}}' },
      },
    ],
  },
  expects: ['extension-list no longer shows the id', LAST_FOR_BROWSER],
};

const extensionReload: FlowDefinition = {
  name: 'extension-reload',
  area: 'apps',
  sensitive: true,
  description:
    'Reload an unpacked extension from disk in place: same id, storage kept. Sensitive: needs acknowledge true.',
  params: {
    path: extensionPath,
    acknowledge: acknowledge('reloading the extension from disk is intended'),
  },
  plan: {
    steps: [
      {
        op: 'cdp',
        method: 'Extensions.loadUnpacked',
        scope: 'browser',
        acknowledge: '{{acknowledge}}',
        params: { path: '{{path}}' },
        save: 'extension.json',
      },
    ],
  },
  expects: [
    'saved/extension.json holds the id (the same one for an already loaded path); extension-list shows the new manifest version',
    LAST_FOR_BROWSER,
  ],
};

const extensionAction: FlowDefinition = {
  name: 'extension-action',
  area: 'apps',
  sensitive: true,
  description:
    'Click the extension toolbar action on a given tab target. Sensitive: runs extension code, needs acknowledge true.',
  params: {
    id: extensionId('whose action to trigger'),
    tab: {
      type: 'string',
      required: true,
      description:
        'Tab target id: the targetInfos entry with embedderData.tabActive from cdp Target.getTargets {filter:[{type:"tab"}]} (the list order changes between calls and windowless tabs fail)',
    },
    acknowledge: acknowledge('running the extension action is intended'),
  },
  plan: {
    steps: [
      {
        op: 'cdp',
        method: 'Extensions.triggerAction',
        scope: 'browser',
        acknowledge: '{{acknowledge}}',
        params: {
          id: '{{id}}',
          targetId: '{{tab}}',
        },
      },
    ],
  },
  expects: [
    "The extension's action.onClicked listener (or popup) ran for that tab",
    LAST_FOR_BROWSER,
  ],
};

export const appFlows: FlowDefinition[] = [
  extensionInstall,
  extensionList,
  extensionReload,
  extensionUninstall,
  extensionAction,
];
