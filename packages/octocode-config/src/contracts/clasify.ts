// Only discovery changes here. Keep Core's Zod objects,
// admission rules, continuation meanings and output schemas intact.
import { workedExample } from '@octocodeai/octocode-core/authoring';
import * as core from '@octocodeai/octocode-core/schema';

const name = core.TOOL_NAMES.CLASIFY;
const needs = core.TOOL_NAMES.LOCAL_SEARCH;

const preview = {
  operation: 'evaluate',
  preview: true,
  maxRequests: 1,
};
const inline = {
  ...preview,
  each: true,
  content: ['if (status === 503) return retry(request);', 'log(status);'],
  questions: {
    retry: {
      type: 'noul',
      instructions: 'Retries a request after a 503 response.',
    },
  },
};
const example = workedExample(inline);
const search = {
  needs,
  text: `\nFor ${needs} sources include context with -C so the deciding branch is visible.`,
  otherwise: '\nFor supplied excerpts include the deciding branch and its surrounding lines.',
};

const description = `<when>Rank unread candidates when meaning changes the next read. Read short text lists and simple charts directly. For ambiguous image matches compare visible features. Verify counts and identity exactly.</when>${example}
Preview scope and requestsCeiling when shown. Get approval before sending evidence, questions, background and mainGoal to TypeSafe. Exclude secrets.
Use evaluate for evidence and models for model IDs. When listed, sections finds passages across files. Ask separate questions for support and counterexamples.${search.text}
noul estimates P(yes). ≥0.7 means yes, <0.3 means no, otherwise uncertain. Pair choice with a same-unit fit question. Check presence before box.
Verify the original text or image. On failure try the strongest unopened supported lead. Low scores cannot prove absence.`;
const discovery = { description, gatedClauses: [search] };

export const clasify: typeof core.clasify = { ...core.clasify, ...discovery };
export const TOOL_DEFINITIONS: typeof core.TOOL_DEFINITIONS = {
  ...core.TOOL_DEFINITIONS,
  [name]: clasify,
};
export const DIRECT_TOOL_DEFINITIONS: typeof core.DIRECT_TOOL_DEFINITIONS =
  core.DIRECT_TOOL_DEFINITIONS.map(tool =>
    tool.name === name ? { ...tool, ...discovery } : tool
  );

// Both command help and schema variants show executable examples. Keep the
// form chosen by Core and opt in to billing only after an explicit edit.
export const toolVariants: typeof core.toolVariants = tool => {
  const variants = core.toolVariants(tool);
  if (tool.name !== name) return variants;
  const file = {
    tool: core.TOOL_NAMES.LOCAL_FETCH_CONTENT,
    query: { path: 'README.md' },
  };
  const questions = {
    install: { type: 'noul', instructions: 'Gives an installation command.' },
  };
  return variants.map(variant => {
    const row = variant.example;
    if (!row) return variant;
    if (row.operation === 'models')
      return { ...variant, example: { ...row, preview: true } };
    if (row.content !== undefined) return { ...variant, example: inline };
    return {
      ...variant,
      example: {
        ...row,
        preview: true,
        maxRequests: 1,
        questions,
        ...(row.source !== undefined && { source: file }),
        ...(row.resources !== undefined && { resources: { readme: file } }),
      },
    };
  });
};

export const getPublicToolCatalog: typeof core.getPublicToolCatalog = () => {
  const catalog = core.getPublicToolCatalog();
  return {
    ...catalog,
    tools: catalog.tools.map(tool =>
      tool.name === name ? { ...tool, description } : tool
    ),
  };
};

// These field notes describe the scouting workflow. Only annotate fields the
// selected operation already exposes. Core owns every constraint and default.
const notes = {
  background:
    'Explain domain terms or helper behavior here. Only the evidence is scored.',
  preview:
    'Set true to check destinations and scope without contacting TypeSafe. Use view:"details" for captured text. Unresolved sources may lack a price.',
  maxRequests:
    'Cap requests per walk or per page for file sections when available. If the first round exceeds the cap, nothing is sent. A retry can stop after billed calls. Check usage before approving next.confirm.',
  content:
    'Supply evidence directly. A path or URL here stays literal. For separate excerpts pass an array with each:true.',
  resources:
    'Map each name to {tool, query} using a listed file reader. Use {url} only when URL reads are listed. A glob requires maxRequests and yields one result per file.',
  each: 'For arrays, true returns independent judgments keyed by zero-based index. Preserve source order for verification. Omit to judge the array together.',
  source:
    'Use {tool, query} with one listed reader. Use {url} for public HTTPS text only when the url field is listed. Files take text ranges or a whole file (PNG/JPEG always whole). Searches judge returned hits with their context, listings judge rows. Include the deciding lines.',
  predicates:
    'Ask the same yes/no questions of every part. Results use noul keys p1, p2, …',
  collapse: 'Group repeated log lines by kind. Give source a whole file.',
};

// Compact discovery flattens the question variants. The selected views
// already describe each variant beside its Zod fields.
const compactNotes = {
  ...notes,
  operation:
    'For evaluate, give exactly one listed evidence field (content, source or resources).',
  questions:
    'Name each question. Ask one observable fact. For noul give instructions or criteria {true,false} distinguishing the closest near miss. For choice give {label: meaning}, for score [lowest, …]. A box needs an image and no criteria (beta).',
};

type Json = Record<string, unknown>;

function annotate(row: Json, fieldsToDescribe: Record<string, string>) {
  const fields = row.properties as Record<string, Json>;
  for (const [key, text] of Object.entries(fieldsToDescribe)) {
    const field = fields[key];
    if (field) field.description = text;
  }
}

export const publishedInputSchema: typeof core.publishedInputSchema = (
  tool,
  without
) => {
  const input = core.publishedInputSchema(tool, without);
  if (tool.name !== name) return input;
  const result = structuredClone(input);
  const fields = result.properties as Record<string, Json>;
  fields.mainGoal!.description =
    'State the user’s question to guide the judgment. Live calls share it with TypeSafe.';
  annotate(fields.queries!.items as Json, compactNotes);
  return result;
};

export const publishedRowSchema: typeof core.publishedRowSchema = (
  tool,
  without
) => {
  const row = core.publishedRowSchema(tool, without);
  if (tool.name !== name) return row;
  const result = structuredClone(row);
  annotate(result, compactNotes);
  return result;
};

export const selectedRowSchemas: typeof core.selectedRowSchemas = tool => {
  const rows = core.selectedRowSchemas(tool);
  if (tool.name !== name) return rows;
  const result = structuredClone(rows);
  for (const row of Object.values(result)) annotate(row, notes);
  return result;
};
