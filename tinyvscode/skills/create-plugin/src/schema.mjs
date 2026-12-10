// Canonical Zod v4 schemas for tinyeditor Manifest v1, Legacy api 2..4, plugin.sig, ViewNode, and Registry index.
import { z } from 'zod';

export const ID_REGEX = /^[a-z0-9][a-z0-9_-]{0,63}$/;
export const SEMVER_REGEX = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/;
export const EXT_REGEX = /^[a-z0-9][a-z0-9_-]*$/;

export const PermissionSchema = z.enum([
  'read:workspace',
  'write:editor',
  'diagnostics',
  'storage',
  'ui',
  'events',
  'net:http',
  'agent',
  'terminal',
]);

export const LegacyPermissionSchema = z.enum([
  'read:workspace',
  'write:selection',
  'storage',
  'terminal',
  'notify',
]);

export const PlacementSchema = z.enum(['side', 'right', 'bottom', 'rail']);
export const TriggerKindSchema = z.enum(['startup', 'language', 'file_glob', 'command', 'view', 'agent_tool']);
export const MenuPlaceSchema = z.enum([
  'file',
  'folder',
  'editor',
  'tab',
  'change',
  'search',
  'terminal',
  'status',
  'panel',
  'plugin_row',
]);
export const ResultModeSchema = z.enum(['tab', 'replace', 'copy', 'notice']);
export const KeyWhenSchema = z.enum(['editor', 'files', 'terminal', 'always']);
export const EventKindSchema = z.enum([
  'file:opened',
  'file:saved',
  'file:closed',
  'file:created',
  'file:renamed',
  'file:deleted',
  'editor:active-changed',
  'editor:selection-changed',
  'git:status-changed',
  'git:committed',
  'git:branch-switched',
  'action:invoked',
  'ui:notification',
  'ui:view-action',
  'ui:form-submitted',
  'agent:tool-called',
]);

export function checkHostPatternIssue(pattern) {
  if (pattern === '*://*/*') return null;
  const m = pattern.match(/^(https|http):\/\/([^/]+)(\/.*)$/);
  if (!m) {
    return `invalid host_permissions pattern "${pattern}" (expected https://<host>/<path>* or http://127.0.0.1:<port>/*)`;
  }
  const [, scheme, hostPort, pathPart] = m;
  const host = hostPort.replace(/:\d+$/, '');
  const isLoopback = host === '127.0.0.1' || host === 'localhost' || host === '[::1]';
  if (scheme === 'http' && !isLoopback) {
    return `plain http is restricted to loopback hosts in "${pattern}"`;
  }
  if (/^(?:169\.254\.|10\.|192\.168\.|172\.(?:1[6-9]|2\d|3[01])\.|100\.(?:6[4-9]|[7-9]\d|1[01]\d|12[0-7])\.)/.test(host)) {
    return `private or link-local IP "${host}" is blocked against SSRF`;
  }
  if (!pathPart.startsWith('/')) {
    return `path in "${pattern}" must start with /`;
  }
  return null;
}

export const HostPatternSchema = z.string().min(1).superRefine((val, ctx) => {
  const problem = checkHostPatternIssue(val);
  if (problem) ctx.addIssue({ code: 'custom', message: problem });
});

export const TriggerSchema = z.strictObject({
  kind: TriggerKindSchema,
  values: z.array(z.string().min(1)).optional(),
});

export const CommandSchema = z.strictObject({
  id: z.string().min(1),
  title: z.string().min(1),
});

export const KeybindingSchema = z.strictObject({
  command: z.string().min(1),
  key: z.string().min(1),
  when: KeyWhenSchema.default('always'),
});

export const ViewDeclSchema = z.strictObject({
  id: z.string().min(1),
  title: z.string().default(''),
  icon: z.string().min(1).optional(),
  placement: PlacementSchema.default('side'),
});

export const StatusClickSchema = z.discriminatedUnion('kind', [
  z.strictObject({ kind: z.literal('command'), command: z.string().min(1) }),
  z.strictObject({ kind: z.literal('toggle_view'), view: z.string().min(1) }),
  z.strictObject({ kind: z.literal('open_form'), form: z.string().min(1).optional() }),
  z.strictObject({ kind: z.literal('menu'), menu: z.string().min(1) }),
]);

export const StatusDeclSchema = z.strictObject({
  id: z.string().min(1),
  title: z.string().default(''),
  align: z.enum(['left', 'right']).default('right'),
  priority: z.number().int().min(-1000).max(1000).default(0),
  tooltip: z.string().optional(),
  click: StatusClickSchema.optional(),
});

export const MenuDeclSchema = z.strictObject({
  where: MenuPlaceSchema,
  command: z.string().min(1),
  target: z.string().min(1).optional(),
  extensions: z.array(z.string().min(1)).default([]),
  selection: z.boolean().default(false),
  result: ResultModeSchema.default('tab'),
});

export const OnDeclSchema = z.strictObject({
  event: EventKindSchema,
  extensions: z.array(z.string().min(1)).optional(),
  glob: z.string().min(1).optional(),
  commands: z.array(z.string().min(1)).optional(),
});

const BracketPairSchema = z.tuple([z.string(), z.string()]).refine(pair =>
  pair.every(c => [...c].length === 1 && !/[\s\p{Cc}]/u.test(c)) && pair[0] !== pair[1],
  'brackets require distinct non-whitespace characters');
export const AdapterDeclSchema = z.strictObject({
  name: z.string().trim().min(1),
  languages: z.array(z.string().regex(EXT_REGEX)).min(1),
  command: z.string().trim().min(1),
});

export const LanguageDeclSchema = z.strictObject({
  extensions: z.array(z.string().regex(EXT_REGEX, 'lowercase extension without dot')).min(1),
  line_comments: z.array(z.string().min(1)).default([]),
  block_comment: z.tuple([z.string().min(1), z.string().min(1)]).optional(),
  quotes: z.array(z.string().length(1)).default([]),
  short_single_quote: z.boolean().default(false),
  long_strings: z.array(z.tuple([z.string().min(1), z.string().min(1)])).default([]),
  keywords: z.array(z.string().min(1)).default([]),
  brackets: z.array(BracketPairSchema).default([['(', ')'], ['[', ']'], ['{', '}']])
    .refine(pairs => new Set(pairs.flat()).size === pairs.length * 2, 'duplicate bracket delimiters'),
});

export const SnippetExtSchema = z.union([
  z.literal('*'),
  z.string().regex(EXT_REGEX, 'lowercase extension without dot or "*"'),
]);

export const SnippetDeclSchema = z.strictObject({
  extensions: z.array(SnippetExtSchema).min(1),
  prefix: z.string().min(1).max(48).regex(/^\S+$/, 'prefix must contain no whitespace'),
  body: z.string().min(1).max(16384),
  description: z.string().trim().min(1).optional(),
});

export const ServerRuntimeSchema = z.enum([
  'none',
  'node',
  'python',
  'go',
  'java',
  'dotnet',
  'ruby',
  'php',
  'elixir',
  'swift',
  'dart',
  'haskell',
]);

export const ServerDeclSchema = z
  .object({
    name: z.string().min(1),
    languages: z.array(z.string().regex(EXT_REGEX, 'lowercase extension without dot')).min(1),
    command: z.string().min(1),
    runtime: ServerRuntimeSchema,
    install: z.array(z.object({ kind: z.string().min(1) }).catchall(z.unknown())).min(1),
  })
  .catchall(z.unknown());

export const AgentToolDeclSchema = z.strictObject({
  name: z.string().regex(/^[a-z][a-z0-9_]{0,47}$/, 'must match ^[a-z][a-z0-9_]{0,47}$'),
  description: z.string().min(1).max(512),
  read_only: z.boolean().default(true),
  input_schema: z.record(z.string(), z.unknown()),
});

export const AgentDeclSchema = z.strictObject({
  context: z.strictObject({ summary: z.string().min(1) }).optional(),
  tool: z.array(AgentToolDeclSchema).default([]),
});

export const ManifestV1Schema = z
  .strictObject({
    manifest_version: z.literal(1),
    id: z.string().regex(ID_REGEX, 'id must match ^[a-z0-9][a-z0-9_-]{0,63}$'),
    name: z.string().trim().min(1),
    version: z.string().regex(SEMVER_REGEX, 'version must follow semver (e.g. 0.1.0)'),
    description: z.string().trim().min(1),
    author: z.string().trim().min(1).optional(),
    homepage: z.string().regex(/^https:\/\/\S+$/, 'homepage must be an https:// URL').optional(),
    icon: z.string().min(1).optional(),
    form: z.string().min(1).optional(),
    permissions: z.array(PermissionSchema).default([]),
    host_permissions: z.array(HostPatternSchema).default([]),
    trigger: z.array(TriggerSchema).default([]),
    command: z.array(CommandSchema).default([]),
    keybinding: z.array(KeybindingSchema).default([]),
    view: z.array(ViewDeclSchema).default([]),
    status: z.array(StatusDeclSchema).max(2, 'at most 2 [[status]] items are allowed per plugin').default([]),
    menu: z.array(MenuDeclSchema).default([]),
    on: z.array(OnDeclSchema).default([]),
    language: z.array(LanguageDeclSchema).default([]),
    snippet: z.array(SnippetDeclSchema).default([]),
    adapter: z.array(AdapterDeclSchema).default([]),
    server: z.array(ServerDeclSchema).default([]),
    agent: AgentDeclSchema.optional(),
  })
  .superRefine((m, ctx) => {
    const perms = new Set(m.permissions);
    if (perms.size !== m.permissions.length) {
      ctx.addIssue({ code: 'custom', path: ['permissions'], message: 'duplicate permission entry' });
    }
    if (perms.has('net:http') && m.host_permissions.length === 0) {
      ctx.addIssue({
        code: 'custom',
        path: ['host_permissions'],
        message: 'permission "net:http" requires non-empty host_permissions',
      });
    }
    if (!perms.has('net:http') && m.host_permissions.length > 0) {
      ctx.addIssue({
        code: 'custom',
        path: ['host_permissions'],
        message: 'host_permissions declared without "net:http" in permissions',
      });
    }
    const railCount = m.view.filter((v) => v.placement === 'rail').length;
    if (railCount > 1) {
      ctx.addIssue({
        code: 'custom',
        path: ['view'],
        message: 'at most 1 view may use placement = "rail" per plugin',
      });
    }
    const adapterNames = new Set();
    for (const adapter of m.adapter) {
      if (adapterNames.has(adapter.name)) {
        ctx.addIssue({ code: 'custom', path: ['adapter'], message: `duplicate adapter "${adapter.name}"` });
      }
      adapterNames.add(adapter.name);
    }
    const cmdIds = new Set();
    for (const c of m.command) {
      if (cmdIds.has(c.id)) {
        ctx.addIssue({ code: 'custom', path: ['command'], message: `duplicate command id "${c.id}"` });
      }
      cmdIds.add(c.id);
    }
    for (const kb of m.keybinding) {
      if (!cmdIds.has(kb.command)) {
        ctx.addIssue({
          code: 'custom',
          path: ['keybinding'],
          message: `[[keybinding]] references unknown command "${kb.command}"`,
        });
      }
    }
    for (const menu of m.menu) {
      if (!cmdIds.has(menu.command)) {
        ctx.addIssue({
          code: 'custom',
          path: ['menu'],
          message: `[[menu]] references unknown command "${menu.command}"`,
        });
      }
      if (menu.result === 'replace') {
        if (!perms.has('write:editor')) {
          ctx.addIssue({
            code: 'custom',
            path: ['menu'],
            message: '[[menu]] result = "replace" requires "write:editor" permission',
          });
        }
        if (menu.where !== 'editor') {
          ctx.addIssue({
            code: 'custom',
            path: ['menu'],
            message: '[[menu]] result = "replace" requires where = "editor"',
          });
        }
      }
    }
    if (m.on.length > 0 && !perms.has('events')) {
      ctx.addIssue({
        code: 'custom',
        path: ['on'],
        message: '[[on]] subscriptions require "events" in permissions',
      });
    }
    if (m.agent && (m.agent.context || m.agent.tool.length > 0) && !perms.has('agent')) {
      ctx.addIssue({
        code: 'custom',
        path: ['agent'],
        message: '[agent] / [[agent.tool]] declarations require "agent" in permissions',
      });
    }
    if (m.agent) {
      const toolNames = new Set();
      for (const tool of m.agent.tool) {
        if (toolNames.has(tool.name)) {
          ctx.addIssue({
            code: 'custom',
            path: ['agent', 'tool'],
            message: `duplicate [[agent.tool]] name "${tool.name}"`,
          });
        }
        toolNames.add(tool.name);
      }
    }
    const seenExts = new Set();
    for (const lang of m.language) {
      for (const ext of lang.extensions) {
        if (seenExts.has(ext)) {
          ctx.addIssue({
            code: 'custom',
            path: ['language'],
            message: `extension "${ext}" appears in more than one [[language]] entry`,
          });
        }
        seenExts.add(ext);
      }
    }
  });

export const LegacyManifestSchema = z
  .strictObject({
    name: z.string().trim().min(1),
    api: z.union([z.literal(2), z.literal(3), z.literal(4)]),
    permissions: z.array(LegacyPermissionSchema).default([]),
    command: z.array(CommandSchema).default([]),
    view: z
      .array(
        z.object({
          id: z.string().min(1),
          title: z.string().default(''),
          placement: z.enum(['side', 'right', 'bottom']).optional(),
        }),
      )
      .default([]),
    status: z
      .array(
        z.object({
          id: z.string().min(1),
          title: z.string().default(''),
        }),
      )
      .default([]),
    on: z.array(z.object({ event: z.enum(['status-changed', 'notification']) })).default([]),
    menu: z
      .array(
        z.strictObject({
          where: z.enum(['file', 'folder', 'editor', 'tab', 'change', 'search', 'terminal']),
          command: z.string().min(1),
          extensions: z.array(z.string()).default([]),
          selection: z.boolean().default(false),
          result: ResultModeSchema.optional(),
        }),
      )
      .default([]),
    language: z.array(LanguageDeclSchema).default([]),
    server: z.array(ServerDeclSchema).default([]),
  })
  .superRefine((m, ctx) => {
    if (m.menu.length > 0 && m.api < 3) {
      ctx.addIssue({ code: 'custom', path: ['menu'], message: '[[menu]] requires api >= 3' });
    }
    if ((m.language.length > 0 || m.server.length > 0) && m.api < 4) {
      ctx.addIssue({ code: 'custom', path: ['api'], message: '[[language]] and [[server]] require api = 4' });
    }
  });

export const PluginSigSchema = z.strictObject({
  sig_version: z.literal(1),
  key_id: z.string().min(1),
  public_key: z.string().min(1),
  package_sha256: z.string().regex(/^[0-9a-f]{64}$/, 'must be 64-char lowercase hex SHA-256'),
  signature: z.string().min(1),
});

export const ViewNodeSchema = z.discriminatedUnion('kind', [
  z.strictObject({ kind: z.literal('heading'), text: z.string() }),
  z.strictObject({ kind: z.literal('markdown'), text: z.string() }),
  z.strictObject({
    kind: z.literal('row'),
    label: z.string(),
    detail: z.string().default(''),
    badge: z.string().optional(),
    action: z
      .union([
        z.strictObject({ command: z.string().min(1) }),
        z.strictObject({ open: z.string().min(1), line: z.number().int().min(1).optional() }),
      ])
      .optional(),
  }),
  z.strictObject({
    kind: z.literal('button'),
    id: z.string().min(1),
    label: z.string().min(1),
    primary: z.boolean().default(false),
  }),
  z.strictObject({
    kind: z.literal('toggle'),
    id: z.string().min(1),
    label: z.string().min(1),
    value: z.boolean(),
  }),
  z.strictObject({
    kind: z.literal('input'),
    id: z.string().min(1),
    placeholder: z.string().default(''),
    value: z.string().default(''),
  }),
  z.strictObject({
    kind: z.literal('select'),
    id: z.string().min(1),
    options: z.array(z.string()).min(1),
    value: z.string(),
  }),
  z.strictObject({
    kind: z.literal('badge'),
    label: z.string(),
    tone: z.enum(['neutral', 'info', 'ok', 'warn', 'error']).default('neutral'),
  }),
  z.strictObject({
    kind: z.literal('code'),
    language: z.string().default(''),
    text: z.string(),
  }),
]);

export const RegistryEntrySchema = z.strictObject({
  id: z.string().regex(ID_REGEX),
  name: z.string().min(1),
  version: z.string().regex(SEMVER_REGEX),
  description: z.string().min(1),
  homepage: z.string().regex(/^https:\/\/\S+$/).optional(),
  download_url: z.string().regex(/^https:\/\/\S+$/),
  archive_sha256: z.string().regex(/^[0-9a-f]{64}$/),
  package_sha256: z.string().regex(/^[0-9a-f]{64}$/),
  public_key: z.string().min(1),
  permissions: z.array(PermissionSchema).default([]),
  host_permissions: z.array(HostPatternSchema).default([]),
});

export const RegistryIndexSchema = z.strictObject({
  registry_version: z.literal(1),
  plugin: z.array(RegistryEntrySchema).default([]),
});

export function formatZodIssues(issues) {
  return issues.map((issue) => {
    const loc = issue.path && issue.path.length ? `${issue.path.join('.')}: ` : '';
    return `${loc}${issue.message}`;
  });
}

export function manifestJsonSchema() {
  return z.toJSONSchema(ManifestV1Schema, { target: 'draft-2020-12' });
}
