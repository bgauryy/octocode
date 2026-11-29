// Renders the settings table inside docs/CONFIGURATION.md.
import { type FlatField, flattenFields, ownDefault } from './model.ts';
import type { Contract } from './schema.ts';
import { readTools, releasedTools } from './tool-presets.ts';

function markdownDefault(field: FlatField): string {
  if (field.displayDefault) return `\`${field.displayDefault}\``;
  const value = ownDefault(field);
  if (value === null) return 'unset';
  return `\`${typeof value === 'string' ? value : JSON.stringify(value)}\``;
}

/** Whether a workspace file may set this field: `yes`, `no`, or the one value that narrows it. */
function workspacePolicy(field: FlatField): string {
  if (field.env?.dotenv !== 'home' && field.env?.dotenv !== 'never')
    return 'yes';
  return field.env.workspaceNarrowsTo === undefined
    ? 'no'
    : `only \`${field.env.workspaceNarrowsTo}\``;
}

/** A setting's type as a reader thinks of it: a secret is a key, whatever holds it. */
function readerType(field: FlatField): string {
  if (field.credential) return 'key';
  if (field.type === 'stringArray') return 'list';
  if (field.type === 'enum') return (field.values ?? []).join(' \\| ');
  return field.type;
}

const code = (text: string): string => `\`${text}\``;
/** A setting's variable. */
const variable = (env: NonNullable<FlatField['env']>): string => code(env.name);
const yesNo = (value: unknown): string => (value ? 'yes' : 'no');
/** Text as one table cell: backslashes escaped first, so a `\|` in the text cannot end the cell. */
const cell = (text: string): string =>
  text.replace(/\\/g, '\\\\').replace(/\|/g, '\\|');
const withLink = (text: string, url?: string): string =>
  url ? `${text}; [get a key](${url})` : text;

const SETTINGS_START =
  '<!-- settings-table:start (generated from the config contract; do not edit) -->';
const SETTINGS_END = '<!-- settings-table:end -->';

const PRESETS_START =
  '<!-- tool-presets-table:start (generated from the config and tool contracts; do not edit) -->';
const PRESETS_END = '<!-- tool-presets-table:end -->';

const DEFAULT_PRESET_TOOLS =
  'The external section, plus each section its own setting turns on ([table above](#tool-availability-cli-and-mcp))';

/** The preset table: the default row's range runs from the external section to every released tool. */
function renderPresetsTable(contract: Contract): string {
  const released = releasedTools(readTools());
  const external = released.filter(tool => tool.section === 'external').length;
  const rows = Object.entries(contract.toolPresets).map(([name, preset]) => {
    const everyTool = preset.tools.length === released.length;
    const tools = everyTool
      ? 'Every released tool'
      : preset.tools.map(code).join(', ');
    return `| ${code(name)} | ${tools} | ${preset.tools.length} |`;
  });
  return [
    '| Preset | MCP tools | Count |',
    '|---|---|---:|',
    `| ${code('default')} | ${DEFAULT_PRESET_TOOLS} | ${external}–${released.length} |`,
    ...rows,
  ].join('\n');
}

/** `text` with the region between `start` and `end` replaced by `body`. */
function replaceRegion(
  text: string,
  start: string,
  end: string,
  body: string,
  label: string
): string {
  const from = text.indexOf(start);
  const to = text.indexOf(end);
  if (from < 0 || to < from)
    throw new Error(`docs/CONFIGURATION.md lost its ${label} markers.`);
  return `${text.slice(0, from)}${start}\n${body}\n${text.slice(to)}`;
}

/** `page` with its generated settings and preset tables replaced by the contract's current ones. */
export function renderConfigurationPage(
  contract: Contract,
  page: string
): string {
  const withPresets = replaceRegion(
    page,
    PRESETS_START,
    PRESETS_END,
    renderPresetsTable(contract),
    'tool-presets-table'
  );
  return renderSettingsTable(contract, withPresets);
}

function renderSettingsTable(contract: Contract, page: string): string {
  const start = page.indexOf(SETTINGS_START);
  const end = page.indexOf(SETTINGS_END);
  if (start < 0 || end < start)
    throw new Error('docs/CONFIGURATION.md lost its settings-table markers.');
  const settingRows = flattenFields(contract).map(
    field =>
      `| ${code(field.path)} | ${field.env ? variable(field.env) : '—'} | ${readerType(field)} | ${withLink(markdownDefault(field), field.docsUrl)} | ${yesNo(field.credential)} | ${workspacePolicy(field)} | ${cell([field.description, field.notes].filter(Boolean).join(' '))} |`
  );
  const environmentRows = Object.entries(contract.environment)
    .filter(([, entry]) => entry.type)
    .map(
      ([name, entry]) =>
        `| — | ${code(name)} | ${entry.type} | ${withLink(code(entry.displayDefault ?? 'unset'), entry.docsUrl)} | ${yesNo(entry.credential)} | ${entry.dotenv === 'home' || entry.dotenv === 'never' ? 'no' : 'yes'} | ${cell(entry.description ?? '')} |`
    );
  const table = [
    '| `.octocoderc` setting | Environment variable | Type | Default | Sensitive | Workspace may set | What it does |',
    '|---|---|---|---|---|---|---|',
    ...settingRows,
    ...environmentRows,
  ].join('\n');
  return `${page.slice(0, start)}${SETTINGS_START}\n\n${table}\n\n${page.slice(end)}`;
}
