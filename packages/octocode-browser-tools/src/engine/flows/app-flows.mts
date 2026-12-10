// App flows: unpacked Chrome extensions. Every method was checked against the live Chrome protocol.
// The browser-level Extensions domain works over the port connection when the browser was launched
// isolated by `open` (it adds --enable-unsafe-extension-debugging). Chrome 158 registers PWA.* only for a
// pipe connection: `open` also gives an isolated Chrome --remote-debugging-pipe, owned by a pipe host the
// pwa-* flows reach. The persistent flows (block-urls-persist, logpoint-*, screencast-*) run standard CDP
// methods with scope "browser", which the same host keeps alive between calls.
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

const manifestId: ParamDefinition = {
  type: 'string',
  required: true,
  description: 'Web app manifest id (the manifest `id` resolved to a URL)',
};
const LAST_FOR_PIPE =
  'Needs a browser opened by `open` (isolated profile, pipe host); an attached, remote or default browser refuses PWA methods';
const LAST_FOR_HOST =
  'Needs a browser opened by `open` (isolated profile): its pipe host holds the state between calls';

const pwaState: FlowDefinition = {
  name: 'pwa-state',
  area: 'apps',
  description:
    'Read the OS install state of a web app by manifest id (PWA.getOsAppState).',
  params: { manifestId },
  plan: {
    steps: [
      {
        op: 'cdp',
        method: 'PWA.getOsAppState',
        params: { manifestId: '{{manifestId}}' },
        save: 'pwa-state.json',
      },
    ],
  },
  expects: [
    'saved/pwa-state.json holds badgeCount and fileHandlers',
    LAST_FOR_PIPE,
  ],
};

const pwaInstall: FlowDefinition = {
  name: 'pwa-install',
  area: 'apps',
  sensitive: true,
  description:
    'Install a web app on the system by manifest id (PWA.install). Sensitive: needs acknowledge true.',
  params: {
    manifestId,
    installUrlOrBundleUrl: {
      type: 'string',
      description:
        'Optional install URL or bundle URL when it differs from the manifest id',
    },
    acknowledge: acknowledge('installing the web app is intended'),
  },
  plan: {
    steps: [
      {
        op: 'cdp',
        method: 'PWA.install',
        acknowledge: '{{acknowledge}}',
        params: {
          manifestId: '{{manifestId}}',
          installUrlOrBundleUrl: '{{installUrlOrBundleUrl}}',
        },
      },
    ],
  },
  expects: ['pwa-state shows the app', LAST_FOR_PIPE],
};

const pwaUninstall: FlowDefinition = {
  name: 'pwa-uninstall',
  area: 'apps',
  sensitive: true,
  description:
    'Uninstall a web app by manifest id (PWA.uninstall). Sensitive: needs acknowledge true.',
  params: {
    manifestId,
    acknowledge: acknowledge('uninstalling the web app is intended'),
  },
  plan: {
    steps: [
      {
        op: 'cdp',
        method: 'PWA.uninstall',
        acknowledge: '{{acknowledge}}',
        params: { manifestId: '{{manifestId}}' },
      },
    ],
  },
  expects: ['pwa-state no longer shows the app', LAST_FOR_PIPE],
};

const pwaLaunch: FlowDefinition = {
  name: 'pwa-launch',
  area: 'apps',
  sensitive: true,
  description:
    'Launch an installed web app by manifest id (PWA.launch). Sensitive: needs acknowledge true.',
  params: {
    manifestId,
    url: {
      type: 'string',
      description: 'Optional URL inside the app to open',
    },
    acknowledge: acknowledge('launching the web app is intended'),
  },
  plan: {
    steps: [
      {
        op: 'cdp',
        method: 'PWA.launch',
        acknowledge: '{{acknowledge}}',
        params: { manifestId: '{{manifestId}}', url: '{{url}}' },
        save: 'pwa-launch.json',
      },
    ],
  },
  expects: [
    'saved/pwa-launch.json holds the launched targetId; the app window is one more page, so later page commands pass connection.target (that id, or another from tabs)',
    LAST_FOR_PIPE,
  ],
};

const blockUrlsPersist: FlowDefinition = {
  name: 'block-urls-persist',
  area: 'apps',
  sensitive: true,
  description:
    'Block requests whose URL matches a pattern (`*` wildcard) on the selected tab until the next call of this flow without a pattern. Survives later runs and reloads. Sensitive: needs acknowledge true.',
  params: {
    url: {
      type: 'string',
      description:
        'URL pattern to block; omit to clear the block list (Network.setBlockedURLs, held by the pipe host)',
    },
    acknowledge: acknowledge(
      'blocking requests for the selected tab is intended'
    ),
  },
  plan: {
    steps: [
      {
        op: 'cdp',
        method: 'Network.setBlockedURLs',
        scope: 'browser',
        acknowledge: '{{acknowledge}}',
        params: { urls: ['{{url}}'] },
        save: 'blocked.json',
      },
    ],
  },
  expects: ['saved/blocked.json holds the blocked count', LAST_FOR_HOST],
};

const logpointSet: FlowDefinition = {
  name: 'logpoint-set',
  area: 'apps',
  description:
    'Set a non-pausing logpoint: the expression is logged as [LOGPOINT] each time the line runs, across later runs and reloads. Source-mapped original files resolve to the generated line.',
  params: {
    urlRegex: {
      type: 'string',
      required: true,
      description: 'Regular expression of the script (or original source) URL',
    },
    lineNumber: {
      type: 'number',
      required: true,
      min: 0,
      description: '0-based line number',
    },
    expression: {
      type: 'string',
      required: true,
      description: 'JavaScript expression evaluated at the line',
    },
  },
  plan: {
    steps: [
      {
        op: 'cdp',
        method: 'Debugger.setBreakpointByUrl',
        scope: 'browser',
        params: {
          urlRegex: '{{urlRegex}}',
          lineNumber: '{{lineNumber}}',
          condition: "(console.info('[LOGPOINT]', {{expression}}), false)",
        },
        save: 'logpoint.json',
      },
    ],
  },
  expects: [
    'saved/logpoint.json holds breakpointId and logFile (one JSON line per [LOGPOINT] message)',
    LAST_FOR_HOST,
  ],
};

const logpointClear: FlowDefinition = {
  name: 'logpoint-clear',
  area: 'apps',
  description: 'Remove a logpoint set by logpoint-set.',
  params: {
    breakpointId: {
      type: 'string',
      required: true,
      description: 'breakpointId from logpoint-set',
    },
  },
  plan: {
    steps: [
      {
        op: 'cdp',
        method: 'Debugger.removeBreakpoint',
        scope: 'browser',
        params: { breakpointId: '{{breakpointId}}' },
      },
    ],
  },
  expects: ['The line no longer logs [LOGPOINT]', LAST_FOR_HOST],
};

const screencastStart: FlowDefinition = {
  name: 'screencast-start',
  area: 'apps',
  description:
    'Start recording the selected tab as frames (Page.startScreencast) that keep recording across later runs, up to maxFrames.',
  params: {
    maxFrames: {
      type: 'number',
      min: 1,
      max: 1000,
      default: 120,
      description: 'Frames kept; later frames are acknowledged and dropped',
    },
  },
  plan: {
    steps: [
      {
        op: 'cdp',
        method: 'Page.startScreencast',
        scope: 'browser',
        params: { format: 'jpeg', quality: 60, maxFrames: '{{maxFrames}}' },
        save: 'screencast.json',
      },
    ],
  },
  expects: ['saved/screencast.json holds the recording dir', LAST_FOR_HOST],
};

const screencastStop: FlowDefinition = {
  name: 'screencast-stop',
  area: 'apps',
  description:
    'Stop the recording of screencast-start and write manifest.json and a self-contained player.html next to the frames.',
  params: {},
  plan: {
    steps: [
      {
        op: 'cdp',
        method: 'Page.stopScreencast',
        scope: 'browser',
        save: 'screencast.json',
      },
    ],
  },
  expects: [
    'saved/screencast.json holds dir, manifestFile, playerHtml, frameCount, durationMs',
    LAST_FOR_HOST,
  ],
};

export const appFlows: FlowDefinition[] = [
  extensionInstall,
  extensionList,
  extensionReload,
  extensionUninstall,
  extensionAction,
  pwaState,
  pwaInstall,
  pwaUninstall,
  pwaLaunch,
  blockUrlsPersist,
  logpointSet,
  logpointClear,
  screencastStart,
  screencastStop,
];
