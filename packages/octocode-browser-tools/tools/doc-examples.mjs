import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { resolve, relative } from 'node:path';
import { pathToFileURL } from 'node:url';
import { spec, runCli } from '../dist/runtime.js';

const { defineCommand, parseCommandInput } =
  await import('@octocodeai/mcp-to-cli').catch(
    () => import('../../mcp-to-cli/dist/index.js')
  );
import { validatePlan } from '../dist/engine/cdp-checks/plan-validate.mjs';
import { rawCommands } from '../dist/engine/cli-catalog.mjs';
import { builtinFlows } from '../dist/engine/flows/index.mjs';
import { expandFlow, resolveParams } from '../dist/engine/flows/flow-core.mjs';

// Run after the package build. JSON fences route with chrome=<command>,
// native=<tool> or plan; config is syntax-only. Shell is tokenized, never
// executed. Raw/external/unclassified examples stay visible in the report.
const root = resolve(import.meta.dirname, '..');
// A documented request is what an agent sends: each tool's published MCP input (a text-query tool's row is
// its command, which native reads into the query its contract checks).
const presentationFile = resolve(
  root,
  '../octocode-config/contract/cli-presentation.json'
);
const native = (() => {
  if (!existsSync(presentationFile)) return null;
  const presentation = JSON.parse(readFileSync(presentationFile, 'utf8'));
  return new Map(
    (presentation.tools ?? []).map(tool => {
      const command = defineCommand({
        name: tool.name,
        description: tool.title ?? tool.name,
        inputSchema: (tool.selection ?? tool).mcp.inputSchema,
        run: () => {},
      });
      // The examples supply complete JSON, not CLI flags. Validate with the
      // command's JSON Schema engine without injecting flag defaults such as
      // responseChars, which is forbidden alongside a continuation cursor.
      return [tool.name, { ...command, flags: [] }];
    })
  );
})();

/** Extract source text and its location; no copied examples or evaluated shell. */
export function examplesIn(markdown, file = '<markdown>') {
  const examples = [];
  const lines = markdown.split('\n');
  let open;
  for (const [index, line] of lines.entries()) {
    const match = /^ {0,3}(`{3,}|~{3,})(.*)$/.exec(line);
    if (!open && match) {
      const [language, ...tags] = match[2].trim().split(/\s+/);
      open = { marker: match[1], language, tags, start: index };
    } else if (
      open &&
      match &&
      match[1][0] === open.marker[0] &&
      match[1].length >= open.marker.length &&
      !match[2].trim()
    ) {
      if (['json', 'sh', 'bash'].includes(open.language))
        examples.push({
          file,
          line: open.start + 2,
          language: open.language,
          tags: open.tags,
          body: lines.slice(open.start + 1, index).join('\n'),
        });
      open = undefined;
    }
  }
  if (open && ['json', 'sh', 'bash'].includes(open.language))
    throw Error(`${file}:${open.start + 1}: Unclosed example fence`);
  return examples;
}

export function readExamples(directory = root) {
  const files = readdirSync(directory, { withFileTypes: true })
    .filter(entry => entry.isFile() && entry.name.endsWith('.md'))
    .map(entry => resolve(directory, entry.name));
  for (const folder of ['docs', 'skills'])
    for (const path of readdirSync(resolve(directory, folder), {
      recursive: true,
    }))
      if (path.endsWith('.md')) files.push(resolve(directory, folder, path));
  return files
    .sort()
    .flatMap(file =>
      examplesIn(readFileSync(file, 'utf8'), relative(directory, file))
    );
}

/** JSON blocks may show several complete inputs, one after another. */
export function jsonValues(text) {
  try {
    return [JSON.parse(text)];
  } catch (error) {
    const lines = text.trim().split('\n');
    if (lines.length < 2) throw error;
    // Multi-line JSON remains one input; only complete JSON lines form a batch.
    return lines.map(line => JSON.parse(line));
  }
}

/** Shell words only: quotes, escapes and comments. Never expand or execute text. */
export function shellWords(line) {
  const words = [];
  let word = '',
    quote,
    started = false;
  for (let i = 0; i < line.length; i++) {
    const char = line[i];
    if (quote === "'") {
      if (char === quote) quote = undefined;
      else word += char;
      continue;
    }
    if (char === '\\' && quote !== "'") {
      const next = line[++i];
      if (next === undefined) throw Error('Unfinished shell escape');
      if (quote === '"' && !'"\\$`\n'.includes(next)) word += '\\';
      word += next;
      started = true;
      continue;
    }
    if (quote) {
      if (char === quote) quote = undefined;
      else word += char;
      continue;
    }
    if (char === '"' || char === "'") {
      quote = char;
      started = true;
    } else if (char === '#' && !started) break;
    else if (/\s/.test(char)) {
      if (started) words.push(word);
      word = '';
      started = false;
    } else {
      word += char;
      started = true;
    }
  }
  if (quote) throw Error('Unterminated shell quote');
  if (started) words.push(word);
  return words;
}

function validateNative(name, input) {
  if (!native) return;
  const command = native.get(name);
  if (!command) throw Error(`Unknown native tool ${name}`);
  parseCommandInput(command, input);
  // MCP tool inputSchema flattens top-level unions for provider compatibility;
  // enforce the wire envelope rule: either `{cursor}` alone or `{queries, …}`.
  if (!input || typeof input !== 'object' || Array.isArray(input))
    throw Error(`${name}: request must be a JSON object`);
  if ('cursor' in input) {
    if (Object.keys(input).length !== 1)
      throw Error(`${name}: a cursor request carries only cursor`);
  } else if (!Array.isArray(input.queries)) {
    throw Error(`${name}: request requires queries or cursor`);
  }
}

function validateChrome(name, input) {
  const command = spec.commands.find(row => row.name === name);
  if (!command) throw Error(`Unknown Chrome command ${name}`);
  const parsed = command.schema.parse(input);
  if (name === 'run') validatePlan(parsed.plan);
  if (name === 'flow' && ['show', 'run'].includes(parsed.action)) {
    const flow = builtinFlows.find(row => row.name === parsed.name);
    if (!flow) throw Error(`Documented flow is not built in: ${parsed.name}`);
    const { values, missing } = resolveParams(
      flow,
      parsed.params,
      parsed.action === 'show'
    );
    const { plan } = expandFlow(flow, values, { missing });
    if (!missing.length) validatePlan(plan);
  }
}

/** A skipped route is recorded, never mistaken for a validated input. */
export async function validateExample(example) {
  const { language, tags, body } = example;
  const tagged = tags.find(tag => /^(chrome|native)=/.test(tag));
  if (language === 'json') {
    if (tags.length > 1)
      throw Error('JSON example needs exactly one route tag');
    const inputs = jsonValues(body);
    if (tags.includes('plan')) {
      for (const input of inputs) validatePlan(input);
      return { checked: inputs.length, kind: 'plan' };
    }
    if (tagged) {
      const [family, name] = tagged.split('=');
      for (const input of inputs)
        (family === 'chrome' ? validateChrome : validateNative)(name, input);
      return { checked: inputs.length, kind: familyName(tagged) };
    }
    if (tags.some(tag => !['config'].includes(tag)))
      throw Error(`Unknown JSON example route: ${tags.join(' ')}`);
    return {
      checked: 0,
      reason: tags.includes('config')
        ? 'configuration JSON syntax only'
        : 'JSON input has no command route',
    };
  }

  if (tags.some(tag => !tag.startsWith('external=')))
    throw Error(`Unknown shell example route: ${tags.join(' ')}`);
  let checked = 0;
  const unchecked = [];
  const lines = body.replace(/\\\r?\n/g, ' ').split('\n');
  for (const [index, line] of lines.entries()) {
    let words = shellWords(line);
    if (!words.length) continue;
    if (tags.some(tag => tag.startsWith('external='))) {
      unchecked.push({ line: index, reason: tags.join(' ') });
      continue;
    }
    if (words[0] === 'npx') {
      words = words.slice(1);
      if (words[0] === '-y') words = words.slice(1);
    }
    const executable = words.shift();
    if (['octocode-mcp', '@octocodeai/octocode-mcp'].includes(executable)) {
      const [name, input, ...rest] = words;
      if (rest.length || !input)
        throw Error('Native examples need a tool and one JSON input');
      validateNative(name, JSON.parse(input));
      checked++;
    } else if (
      ['octocode-browser-tools', '@octocodeai/octocode-browser-tools'].includes(
        executable
      )
    ) {
      if (words[0] === '/raw') {
        if (!Object.hasOwn(rawCommands, words[1]))
          throw Error(`Unknown raw command ${words[1]}`);
        unchecked.push({
          line: index,
          reason:
            'raw argv: command exists, specialized flags need integration validation',
        });
        continue;
      }
      if (words[0] === '/cli') words = words.slice(1);
      let output = '';
      let validated = 0;
      const checkedSpec = {
        ...spec,
        commands: spec.commands.map(command => ({
          ...command,
          run: input => {
            validateChrome(command.name, input);
            validated++;
          },
        })),
      };
      const code = await runCli(checkedSpec, words, {
        stdout: text => {
          output += text;
        },
        stderr: text => {
          output += text;
        },
      });
      if (code) throw Error(output.trim());
      checked += validated;
      if (!validated)
        unchecked.push({
          line: index,
          reason: 'CLI help or discovery; no command input validated',
        });
    } else
      unchecked.push({
        line: index,
        reason: `shell syntax or external executable: ${executable}`,
      });
  }
  return { checked, kind: 'shell', unchecked };
}

const familyName = tagged => tagged.slice(0, tagged.indexOf('='));

export async function validateExamples(examples = readExamples()) {
  const report = {
    blocks: examples.length,
    checked: 0,
    unchecked: [],
    failures: [],
  };
  for (const example of examples) {
    const location = { file: example.file, line: example.line };
    try {
      const result = await validateExample(example);
      report.checked += result.checked;
      if (result.reason)
        report.unchecked.push({ ...location, reason: result.reason });
      for (const row of result.unchecked ?? [])
        report.unchecked.push({
          ...location,
          line: location.line + row.line,
          reason: row.reason,
        });
    } catch (error) {
      report.failures.push({ ...location, error: error.message });
    }
  }
  return report;
}

if (
  process.argv[1] &&
  import.meta.url === pathToFileURL(resolve(process.argv[1])).href
) {
  const report = await validateExamples();
  console.log(JSON.stringify(report, null, 2));
  process.exitCode = report.failures.length ? 1 : 0;
}
