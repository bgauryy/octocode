// Offline audit of completed actions, including failed or ungraded attempts.
// No free text, URLs, caller-provided codes or host paths reach the CSV.
import contract from '../../octocode-config/contract/tool-contract.json' with { type: 'json' };

const tools = new Set(contract.tools.map(t => t.name));
const metadata = new Set([
  'warnings',
  'matchNotFound',
  'next',
  'related',
  'partialReasons',
  'isPartial',
  'terminalLimit',
  'coverage',
  'meta',
  'status',
]);
const flag = value => Number(Boolean(value));
const list = value => (Array.isArray(value) ? value : []);

// Count an error once per returned row, or once for a whole-call rejection.
// Read only the envelope, row and its data. Source text, patches and workflow
// job statuses can resemble diagnostics and must never become agent failures.
function inspectMcp(item, row) {
  if (item.server !== 'source' || !tools.has(item.tool)) throw Error();
  row.tool = item.tool;
  row.queries = item.arguments?.queries?.length ?? 1;
  if (!Number.isSafeInteger(row.queries) || row.queries < 0) throw Error();
  row.cursor = flag(
    item.arguments?.cursor || item.arguments?.queries?.some(q => q?.cursor)
  );
  const text = item.result?.content?.map(part => part.text).join('') ?? '';
  row.bytes = Buffer.byteLength(text);
  const codes = new Set();
  let reply;
  try {
    reply = JSON.parse(text);
  } catch {
    codes.add(text ? 'nonJson' : 'noResponse');
  }
  if (!reply || typeof reply !== 'object' || Array.isArray(reply)) {
    row.errors = 1;
    if (!codes.size) codes.add('invalidReply');
    reply = {};
  }

  function disclosures(node) {
    if (!node) return;
    row.warnings += list(node.warnings).length;
    const reasons = list(node.partialReasons);
    if (
      node.isPartial ||
      node.coverage?.state === 'partial' ||
      node.terminalLimit ||
      node.meta?.diagnostics?.partial ||
      reasons.length
    )
      row.partial = 1;
    for (const reason of reasons) {
      codes.add(
        Object.hasOwn(contract.partialReasons, reason) ? reason : 'otherPartial'
      );
    }
  }
  function inspect(result) {
    if (!result || typeof result !== 'object' || Array.isArray(result)) {
      row.errors++;
      codes.add('invalidReply');
      return;
    }
    const data = result.data;
    disclosures(result);
    disclosures(data);
    row.missedMatches += list(data?.matchNotFound).length;
    if (data?.next) row.followUps += Object.keys(data.next).length;
    const code = result.errorCode ?? data?.errorCode;
    const status = result.status ?? data?.status;
    if (status === 'error' || code || result.error || data?.error) {
      row.errors++;
      row.notFound += flag(
        code === 'notFound' ||
          data?.httpStatus === 404 ||
          result.httpStatus === 404
      );
      codes.add(Object.hasOwn(contract.errorCodes, code) ? code : 'otherError');
    } else if (status === 'empty') row.empty++;
    else if (status === 'outOfRange') row.outOfRange++;
    else if (
      data &&
      typeof data === 'object' &&
      Object.keys(data).some(key => !metadata.has(key))
    )
      row.hasData = true;
  }
  inspect(reply);
  disclosures(reply.shared);
  disclosures(reply.shared?.data);
  for (const result of list(reply.results)) inspect(result);
  if (item.status !== 'completed' || item.error || item.result?.isError) {
    if (!row.errors) {
      row.errors = 1;
      codes.add('hostError');
    }
  }
  // Only an envelope next means unfinished. A nested next.log is a choice.
  row.continuation = flag(reply.next);
  row.oversized = flag(reply.oversized);
  row.codes = [...codes].sort().join('|');
  return reply;
}

// Shell output combines stdout and stderr. Prefixes can be quoted source,
// and successful pipelines can hide an upstream failure. Count text signals
// separately from exit failures. Empty means successful whitespace-only output.
function inspectShell(item, row) {
  const command = item.command ?? '';
  const gh = /(?:^|[\s'"|;&(])gh\s/.test(command);
  const npm = /\bnpm\s+view\b/.test(command);
  row.tool = gh ? (npm ? 'gh+npm' : 'gh') : npm ? 'npm' : 'shell';
  const text = item.aggregated_output ?? '';
  row.bytes = Buffer.byteLength(text);
  row.errors = flag(item.status !== 'completed' || item.exit_code !== 0);
  row.exitCode = Number.isSafeInteger(item.exit_code) ? item.exit_code : null;
  row.empty = flag(!row.errors && !text.trim());
  row.cliErrorText = flag(
    /^(?:zsh:\d+: (?:no matches found|command not found|can't create temp file|operation not permitted)|gh: |invalid search query |invalid argument .* for .* flag|unknown (?:flag|JSON field): |jq: (?:error|parse error)|npm (?:ERR!|error) |fatal: |error: |HTTP [45]\d\d\b)/im.test(
      text
    )
  );
  row.notFound = flag(
    row.cliErrorText &&
      /^(?:gh: .*\b(?:not found|HTTP 404)\b|HTTP 404\b|npm (?:ERR!|error) .*\bE404\b)/im.test(
        text
      )
  );
  row.hasData =
    (gh || npm) &&
    !row.errors &&
    !row.empty &&
    (!row.cliErrorText || text.trim().includes('\n'));
  row.warnings = (text.match(/^(?:warning: |npm warn )/gim) ?? []).length;
}

export function diagnose(item, onReply) {
  const row = {
    hasData: false,
    queries: null,
    cursor: 0,
    errors: 0,
    notFound: 0,
    empty: 0,
    outOfRange: 0,
    warnings: 0,
    partial: 0,
    continuation: 0,
    oversized: 0,
    exitCode: null,
    cliErrorText: 0,
    missedMatches: 0,
    followUps: 0,
    codes: '',
  };
  if (item.type === 'command_execution') inspectShell(item, row);
  else if (item.type === 'mcp_tool_call') {
    const reply = inspectMcp(item, row);
    onReply?.(reply);
  } else throw Error();
  return row;
}
