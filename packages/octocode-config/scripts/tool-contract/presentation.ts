// CLI and MCP discovery content, rendered once here so the native binary
// serves `tools/list`, `initialize`, `schema` and `<tool> --help` without
// Node. Every schema view is a core Zod schema emitted once as JSON: `query`
// is the row MCP lists, and each `--select operation=X` that operation's row.
// An agent reads each row as its lean-protocols signature (`lean`), made here
// from that JSON; the JSON, in lean-protocols' form too, stays for programs
// (`schema --json`) and for MCP `tools/list`, which must be JSON Schema. Execution takes one canonical JSON envelope.
import {
  AGENT_TEXT,
  MCP_INSTRUCTION_PARTS,
} from '@octocodeai/octocode-core/mcp';
import {
  buildOutputPresentationSchemas,
  continuationMeanings,
  DIRECT_TOOL_DEFINITIONS,
  gatedViews,
  getPublicToolCatalog,
  operationRows,
  publishedInputSchema,
  publishedRowSchema,
  selectedRowSchemas,
  toolVariants,
} from '@octocodeai/octocode-core/schema';
import {
  renderSignature,
  signatureLegend,
  simplifyJsonSchema,
  type SignatureNotation,
} from '@octocodeai/octocode-lean-protocols';
import { toolPackage } from '../../src/contracts/tool-package.ts';
import { outputFields } from './output-view.ts';

type Json = Record<string, unknown>;

type Definition = (typeof DIRECT_TOOL_DEFINITIONS)[number];

/** Widest one-line help example; a longer one prints one field per line. */
const EXAMPLE_WIDTH = 100;

function exampleJson(example: Json): string {
  const line = JSON.stringify(example);
  if (line.length <= EXAMPLE_WIDTH) return line;
  const fields = Object.entries(example).map(
    ([key, value]) => `    ${JSON.stringify(key)}: ${JSON.stringify(value)}`
  );
  return `{\n${fields.join(',\n')}\n  }`;
}

/** How many rows one fresh call takes: the published envelope's `queries` bound. */
function queriesPerCall(definition: Definition): string {
  const { properties } = publishedInputSchema(definition);
  const queries =
    properties && typeof properties === 'object'
      ? (properties as Json).queries
      : undefined;
  const max =
    queries && typeof queries === 'object' && 'maxItems' in queries
      ? queries.maxItems
      : undefined;
  if (typeof max !== 'number')
    throw new Error(`${definition.name}: queries has no maxItems`);
  return max === 1 ? 'One query per call.' : `Up to ${max} queries per call.`;
}

const shellQuote = (text: string): string =>
  `'${text.replaceAll("'", `'\\''`)}'`;

/** What follows clap's help for `<tool> --help`: required fields and one runnable example (workspace-relative, from the variant's Zod `examples` meta). */
export function toolHelpSection(definition: Definition): string {
  const { name } = definition;
  const cli = toolPackage(name);
  const variants = toolVariants(definition);
  const lines: string[] = [];
  const jsonExamples = variants.flatMap(variant =>
    variant.example ? [variant.example] : []
  );
  lines.push('Examples:');
  for (const example of jsonExamples)
    lines.push(
      `  ${cli} ${name} ${shellQuote(exampleJson({ queries: [example] }))}`
    );
  lines.push('', AGENT_TEXT.helpInput, queriesPerCall(definition));
  const [only] = variants;
  if (only && variants.length === 1) {
    lines.push(
      '',
      `Required: ${only.requires.join(', ') || 'none; every field is optional.'}`
    );
  } else if (variants.length > 1) {
    // A tool whose forms are views and field sets (localFetch) takes no
    // operation: its rows are named by form, as `--view variants` names them.
    const byOperation = variants.every(
      variant => variant.operations.length > 0
    );
    lines.push(
      '',
      `Required fields, by ${byOperation ? 'operation' : 'form'}:`
    );
    // Each row names every operation it takes, so none is left unlisted.
    // Variants that differ only in their example (one per ecosystem) share
    // one row: the examples above show them. A form whose operations another
    // form also takes with strictly fewer required fields is a sub-form an
    // optional field selects (graphQuery deps with view): its row is labelled
    // "(with <field>)", so that field reads as required only when sent.
    const selectors = (variant: (typeof variants)[number]): string[] => {
      if (variant.operations.length === 0) return [];
      const covering = variants
        .filter(
          other =>
            other !== variant &&
            variant.operations.every(operation =>
              other.operations.includes(operation)
            ) &&
            other.requires.length < variant.requires.length &&
            other.requires.every(field => variant.requires.includes(field))
        )
        .sort((a, b) => b.requires.length - a.requires.length)[0];
      return covering
        ? variant.requires.filter(field => !covering.requires.includes(field))
        : [];
    };
    const forms = [
      ...new Map(
        variants.map(variant => {
          const selected = selectors(variant);
          const operations = variant.operations.join(', ') || variant.name;
          const label = selected.length
            ? `${operations} (with ${selected.join(', ')})`
            : operations;
          const requires = variant.requires.join(', ');
          return [`${label}\0${requires}`, { label, requires }] as const;
        })
      ).values(),
    ];
    const width = Math.max(...forms.map(form => form.label.length));
    for (const form of forms)
      lines.push(`  ${form.label.padEnd(width)}  ${form.requires}`.trimEnd());
    lines.push(
      '',
      `Each form's example: ${cli} schema ${name} --view variants`
    );
  }
  lines.push('', `Fields: ${cli} schema ${name}`);
  return lines.join('\n');
}

/**
 * How a JSON view is written for an MCP host: lean-protocols' form, with the
 * limits and the refusal of unknown keys kept as keywords a client can check.
 */
export const LEAN_JSON_OPTIONS = {
  preserveStrict: true,
  foldBoundsIntoDescription: false,
} as const;

const leanJson = (schema: Json): Json =>
  simplifyJsonSchema(schema, LEAN_JSON_OPTIONS);

/** How a row reads as a signature: one field per line, and a strict mark where no other key is taken. */
export const SIGNATURE_OPTIONS = { multiline: true, showStrict: true } as const;

/** A row's lean-protocols form: its signature, and the legend of just the notations it uses. */
interface Lean {
  signature: string;
  legend: string;
}

/**
 * Every row's signature with the legend of just the notations it uses; the
 * notations of a row the several-tool output prints (`schema --view full`:
 * each tool's query or gated row) land in `used`, for the legend it states once.
 */
function leanOf(schema: Json, used?: Set<SignatureNotation>): Lean {
  const { declarations, body, notations } = renderSignature(
    schema,
    SIGNATURE_OPTIONS
  );
  for (const notation of notations) used?.add(notation);
  return {
    signature: [...declarations, body].join('\n'),
    legend: signatureLegend(notations),
  };
}

/** One `schema` view: a description beside one emitted row schema. */
const view = (
  definition: Definition,
  description: string,
  querySchema: Json,
  extra: Json = {}
): Json => ({
  name: definition.name,
  description,
  querySchema,
  ...extra,
});

/**
 * An MCP contract view core's text names: one operation's input row
 * (`{operation}` names each) or a tool's output fields. Native serves each
 * as a resource and prints each with `schema`.
 */
const CONTRACT_VIEW =
  /octocode:\/\/contract\/(?:input\/(\w+)\/(\{operation\}|\w+)|output\/(\w+))/g;
const ANY_RESOURCE = /octocode:\/\/\S*[^\s.,;)]/;

/**
 * `text` as a CLI reader gets it: each contract view named by the command
 * that prints it. A resource no command prints fails generation, so no CLI
 * text sends its reader to a read it cannot run.
 */
function forCli(text: string): string {
  const cli = text.replace(
    CONTRACT_VIEW,
    (_, input: string | undefined, operation: string, output: string) =>
      input
        ? `${toolPackage(input)} schema ${input} --select operation=${operation === '{operation}' ? '<operation>' : operation}`
        : `${toolPackage(output)} schema ${output} --view output`
  );
  const left = ANY_RESOURCE.exec(cli);
  if (left)
    throw new Error(`No CLI command prints ${left[0]}, named in: ${text}`);
  return cli;
}

/**
 * `description` as one operation's own view prints it (the MCP resource of
 * that operation, `schema --select`): without each sentence that names that
 * very view as a further read. The view is read on both channels, so a
 * resource left in it fails generation.
 */
function withoutSelfRead(
  description: string,
  name: string,
  selection: string
): string {
  const operation = /^operation=([^,]+)/.exec(selection)?.[1];
  const self = new RegExp(
    `octocode://contract/input/${name}/(?:\\{operation\\}${operation ? `|${operation}\\b` : ''})`
  );
  let text = description;
  for (let found = self.exec(text); found; found = self.exec(text)) {
    const before = text.slice(0, found.index);
    const sentence = Math.max(
      before.lastIndexOf('\n') + 1,
      before.includes('. ') ? before.lastIndexOf('. ') + 2 : 0
    );
    const after = text.slice(found.index + found[0].length);
    const rest = /^[^\n]*?(?:\.(?: |$)|(?=\n)|$)/.exec(after)![0];
    text = `${before.slice(0, sentence)}${after.slice(rest.length)}`.trimEnd();
  }
  const left = ANY_RESOURCE.exec(text);
  if (left)
    throw new Error(
      `${name} ${selection}: an operation view is read on both channels and names no resource: ${left[0]}`
    );
  return text;
}

/** A tool's MCP listing and CLI schema views share the exact public input contract. */
function rendered(definition: Definition, used: Set<SignatureNotation>) {
  const { name } = definition;
  // An MCP host lists core's text as written; a tool no MCP host lists (the
  // graph package's CLI commands) is read only on the CLI.
  const listed = toolPackage(name) === 'octocode-mcp';
  const cliDescription = forCli(definition.description);
  const mcpDescription = listed ? definition.description : cliDescription;
  const inputSchema = leanJson(publishedInputSchema(definition));
  const row = leanJson(publishedRowSchema(definition));
  // The input and row a host serves while the tools named by its keys
  // (sorted, joined with ",") are unlisted: no gated operation they run.
  const gated = Object.fromEntries(
    Object.entries(gatedViews(definition)).map(([key, gatedView]) => [
      key,
      {
        inputSchema: leanJson(gatedView.inputSchema),
        querySchema: leanJson(gatedView.querySchema),
      },
    ])
  );
  const gatedViewsOf = Object.keys(gated).length ? { gatedViews: gated } : {};
  const selections = selectedRowSchemas(definition);
  return {
    // What an agent reads for each row below: the query row, each gated
    // row by its key, and each selection by its key.
    lean: {
      query: leanOf(row, used),
      ...(Object.keys(gated).length && {
        gated: Object.fromEntries(
          Object.entries(gated).map(([key, gatedView]) => [
            key,
            leanOf(gatedView.querySchema, used),
          ])
        ),
      }),
      selections: Object.fromEntries(
        Object.entries(selections).map(([selected, schema]) => [
          selected,
          leanOf(schema),
        ])
      ),
    },
    views: {
      query: view(definition, cliDescription, row, {
        inputSchema,
        ...gatedViewsOf,
      }),
      variants: {
        name,
        description: cliDescription,
        variants: toolVariants(definition),
      },
    },
    selections: Object.fromEntries(
      Object.entries(selections).map(([selected, schema]) => [
        selected,
        view(
          definition,
          withoutSelfRead(definition.description, name, selected),
          schema
        ),
      ])
    ),
    mcp: {
      title: definition.title,
      description: mcpDescription,
      // Clauses a host drops from the description when it does not list the tool each names.
      ...(definition.gatedClauses && { gatedClauses: definition.gatedClauses }),
      ...(definition.annotations && { annotations: definition.annotations }),
      inputSchema,
      // Operations a host drops when it does not list the tool each names.
      ...(definition.gatedOperations && {
        gatedOperations: definition.gatedOperations,
      }),
      ...gatedViewsOf,
    },
  };
}

/**
 * `fields`, the tool's output reference, with the meaning of each `next`
 * channel the tool can emit as `next.<channel>`, right after `next` itself:
 * the field an answer holds is one lookup away.
 */
function withNextChannels(
  name: string,
  fields: Record<string, string>
): Record<string, string> {
  const channels = Object.entries(continuationMeanings(name)).map(
    ([channel, meaning]) => [`next.${channel}`, meaning] as const
  );
  const out: Record<string, string> = {};
  for (const [path, text] of Object.entries(fields)) {
    out[path] = text;
    if (path === 'next')
      for (const [key, meaning] of channels) out[key] = meaning;
  }
  for (const [key, meaning] of channels) out[key] ??= meaning;
  return out;
}

/** The `cli-presentation.json` the native binary embeds beside the enforcement contract. */
export function buildCliPresentation(): Json {
  const catalog = getPublicToolCatalog();
  // The enforcement IR carries no prose; each presentation schema brings its own $defs.
  const outputSchemas = buildOutputPresentationSchemas();
  const used = new Set<SignatureNotation>();
  const tools = DIRECT_TOOL_DEFINITIONS.map(definition => {
    const { name } = definition;
    const outputSchema = outputSchemas[name];
    return {
      name,
      title: definition.title,
      variantNames: Object.keys(operationRows(definition)),
      help: toolHelpSection(definition),
      // `schema <tool> --view output`: one copy, whichever row form is served.
      output: outputSchema
        ? withNextChannels(name, outputFields(outputSchema, {}))
        : {},
      ...rendered(definition, used),
    };
  });
  return {
    fingerprint: catalog.fingerprint,
    // MCP `initialize` and the CLI catalog serve these parts, composed for the enabled tools:
    // head, the routes whose `needs` are all enabled, body, then the enabled tools' blocks.
    instructions: MCP_INSTRUCTION_PARTS,
    // Core's other agent text: the CLI catalog's notes and the MCP resource descriptions.
    agentText: {
      cliNotes: AGENT_TEXT.cliNotes,
      resources: AGENT_TEXT.resources,
    },
    // The legend an output of several tools' signatures states once: every
    // notation its rows (query and gated) use.
    signatureLegend: signatureLegend(used),
    tools,
  };
}
