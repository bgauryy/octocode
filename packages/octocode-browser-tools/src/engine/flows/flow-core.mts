// Flow logic without a browser: definitions, parameter checks, placeholder expansion, the
// workspace store and secret scrubbing. Every expanded plan goes through the real plan validator.
import { isRecord } from '../session-store.mjs';
import {
  chmodSync,
  existsSync,
  linkSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  unlinkSync,
  writeFileSync,
} from 'node:fs';
import { join, relative, resolve, sep } from 'node:path';
import {
  validatePlan,
  validatePlanStructure,
} from '../cdp-checks/plan-validate.mjs';
import { errorMessage } from '../error-message.mjs';
import { builtinFlows } from './index.mjs';
import type {
  FlowDefinition,
  ParamDefinition,
  ParamType,
  ParamValue,
} from './flow-types.mjs';

type Json = Record<string, unknown>;
const NAME = /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/;
const PARAM = /^[A-Za-z][A-Za-z0-9_]*$/;
const PLACEHOLDER = /\{\{([A-Za-z][A-Za-z0-9_]*)\}\}/g;
const TYPES: ParamType[] = ['string', 'number', 'boolean'];
const SECRET_NAME = /pass(word)?|secret|token|api_?key|credential/i;
export const REDACTED = '[REDACTED]';
export const MAX_FLOW_REPEAT = 1000;
export const MAX_EXPANDED_STEPS = 5000;

export const flowsDir = (workspace: string) =>
  join(workspace, '.octocode', 'octocode-browser-tools', 'flows');

/** A flow name that is safe as a file name: the same pattern the schema enforces. */
export function assertFlowName(name: unknown): asserts name is string {
  if (typeof name !== 'string' || !NAME.test(name))
    throw new Error(
      'flow name: letters, digits, . _ -; at most 64 characters, starting with a letter or digit'
    );
}

/** Placeholder names inside string values; a placeholder in an object key is refused. */
export function placeholders(node: unknown, found = new Set<string>()) {
  if (typeof node === 'string') {
    const rest = node.replace(PLACEHOLDER, (_token, name: string) => {
      found.add(name);
      return '';
    });
    if (rest.includes('{{'))
      throw new Error(
        'Malformed placeholder; use {{paramName}} with letters, digits and underscores'
      );
  } else if (Array.isArray(node))
    for (const item of node) placeholders(item, found);
  else if (isRecord(node))
    for (const [key, value] of Object.entries(node)) {
      if (key.includes('{{'))
        throw new Error(
          `Placeholders are allowed only inside string values, not in the key "${key}"`
        );
      placeholders(value, found);
    }
  return found;
}

export function validateDefinition(
  def: unknown,
  label = 'flow'
): asserts def is FlowDefinition {
  if (!isRecord(def)) throw new Error(`${label} must be an object`);
  assertFlowName(def.name);
  if (typeof def.description !== 'string' || !def.description)
    throw new Error(`${label} needs a description`);
  if (!isRecord(def.params)) throw new Error(`${label} needs params`);
  for (const [key, raw] of Object.entries(def.params)) {
    if (!PARAM.test(key)) throw new Error(`Invalid param name ${key}`);
    if (!isRecord(raw) || !TYPES.includes(raw.type as ParamType))
      throw new Error(`Param ${key} needs a type: ${TYPES.join(', ')}`);
    if (typeof raw.description !== 'string')
      throw new Error(`Param ${key} needs a description`);
    if (raw.default !== undefined && typeof raw.default !== raw.type)
      throw new Error(`Param ${key} default must be a ${String(raw.type)}`);
    if (raw.secret && raw.default !== undefined)
      throw new Error(`Secret param ${key} cannot have a default`);
    if (raw.secret && raw.type !== 'string')
      throw new Error(`Secret param ${key} must be a string`);
    if (raw.required && raw.default !== undefined)
      throw new Error(`Param ${key} cannot be required and have a default`);
    if (
      (raw.min !== undefined || raw.max !== undefined) &&
      (raw.type !== 'number' ||
        (raw.min !== undefined && typeof raw.min !== 'number') ||
        (raw.max !== undefined && typeof raw.max !== 'number') ||
        (raw.min !== undefined && raw.max !== undefined && raw.min > raw.max))
    )
      throw new Error(
        `Param ${key}: min and max are numbers on a number param`
      );
    if (
      raw.enum !== undefined &&
      (raw.type !== 'string' ||
        !Array.isArray(raw.enum) ||
        !raw.enum.length ||
        !raw.enum.every(item => typeof item === 'string'))
    )
      throw new Error(
        `Param ${key}: enum is a list of texts on a string param`
      );
    if (
      raw.pattern !== undefined &&
      (raw.type !== 'string' || typeof raw.pattern !== 'string')
    )
      throw new Error(
        `Param ${key}: pattern is a regular expression text on a string param`
      );
    if (raw.default !== undefined)
      checkValue(key, raw as ParamDefinition, raw.default);
  }
  if (def.sensitive) {
    const ack = (def.params as Record<string, Json>).acknowledge;
    if (!ack || ack.type !== 'boolean' || !ack.required)
      throw new Error(
        `${label} is sensitive: it needs a required boolean param acknowledge`
      );
  }
  if (def.ownTab !== undefined) {
    const tab =
      typeof def.ownTab === 'string'
        ? (def.params as Record<string, Json>)[def.ownTab]
        : undefined;
    if (!tab || tab.type !== 'string' || tab.required)
      throw new Error(
        `${label} ownTab names an optional string param holding the tab URL`
      );
  }
  if (!isRecord(def.plan)) throw new Error(`${label} needs a plan object`);
  if (
    !Array.isArray(def.expects) ||
    !def.expects.every(text => typeof text === 'string')
  )
    throw new Error(`${label} needs expects: a list of texts`);
  const names = placeholders(def.plan);
  const params = def.params as Record<string, ParamDefinition>;
  if (def.repeat !== undefined) {
    const repeat = def.repeat;
    if (
      !isRecord(repeat) ||
      !Array.isArray(repeat.steps) ||
      typeof repeat.param !== 'string' ||
      params[repeat.param]?.type !== 'number' ||
      (repeat.offset !== undefined && !Number.isSafeInteger(repeat.offset))
    )
      throw new Error(
        'repeat needs steps, a number param and an integer offset'
      );
    placeholders(repeat.steps, names);
  }
  for (const name of names)
    if (!Object.hasOwn(params, name))
      throw new Error(`Placeholder {{${name}}} has no param definition`);
  const typed = def as FlowDefinition;
  const deferred = (value: unknown) => {
    if (typeof value !== 'string' || placeholders(value).size === 0)
      return undefined;
    const only = whole.exec(value)?.[1];
    return only === undefined ? 'string' : params[only].type;
  };
  const baseSteps = typed.plan.steps;
  if (baseSteps !== undefined && !Array.isArray(baseSteps))
    validatePlanStructure(typed.plan, deferred);
  validatePlanStructure(
    {
      ...typed.plan,
      steps: [
        ...(Array.isArray(baseSteps) ? baseSteps : []),
        ...(typed.repeat?.steps ?? []),
      ],
    },
    deferred
  );
  // Only real defaults can establish readiness. Required/optional inputs are not fabricated witnesses.
  const defaults = Object.fromEntries(
    Object.entries(typed.params)
      .filter(([, param]) => param.default !== undefined)
      .map(([name, param]) => [name, param.default!])
  ) as Record<string, ParamValue>;
  if (typed.repeat) names.add(typed.repeat.param);
  if ([...names].every(name => Object.hasOwn(defaults, name)))
    validatePlan(expandFlow(typed, defaults).plan);
}

/** A value inside the declared bounds or enum. */
function checkValue(name: string, param: ParamDefinition, value: unknown) {
  if (typeof value !== param.type)
    throw new Error(`Param ${name} must be a ${param.type}`);
  if (typeof value === 'number') {
    if (!Number.isFinite(value))
      throw new Error(`Param ${name} must be finite`);
    if (param.min !== undefined && value < param.min)
      throw new Error(`Param ${name} must be at least ${param.min}`);
    if (param.max !== undefined && value > param.max)
      throw new Error(`Param ${name} must be at most ${param.max}`);
  }
  if (typeof value === 'string' && param.enum && !param.enum.includes(value))
    throw new Error(`Param ${name} must be one of: ${param.enum.join(', ')}`);
  if (
    typeof value === 'string' &&
    param.pattern &&
    !new RegExp(param.pattern).test(value)
  )
    throw new Error(`Param ${name} must match ${param.pattern}`);
}

/** Illustrative type-shaped values for examples/tests; these are not a definition-validity oracle. */
export function sampleParams(def: FlowDefinition) {
  const values: Record<string, ParamValue> = {};
  for (const [name, param] of Object.entries(def.params))
    values[name] =
      param.default ??
      (param.type === 'number'
        ? Math.min(param.max ?? Infinity, Math.max(param.min ?? 2, 2))
        : param.type === 'boolean'
          ? true
          : param.enum
            ? param.enum[0]
            : /url|origin/i.test(name)
              ? 'https://example.com/'
              : 'sample');
  return values;
}

/** Given params checked against the definition: unknown, mistyped and (unless allowed) missing are refused. */
export function resolveParams(
  def: FlowDefinition,
  given: unknown,
  allowMissing = false
) {
  const input = given === undefined ? {} : given;
  if (!isRecord(input)) throw new Error('params must be an object');
  for (const key of Object.keys(input))
    if (!Object.hasOwn(def.params, key))
      throw new Error(
        `Unknown param ${key} for flow ${def.name}; known: ${Object.keys(def.params).join(', ') || 'none'}`
      );
  const values: Record<string, ParamValue> = {},
    missing: string[] = [];
  for (const [name, param] of Object.entries(def.params)) {
    const value = input[name];
    if (value !== undefined) {
      checkValue(name, param, value);
      values[name] = value as ParamValue;
    } else if (param.default !== undefined) values[name] = param.default;
    else if (param.required) missing.push(name);
  }
  if (missing.length && !allowMissing)
    throw new Error(`Missing required param(s): ${missing.join(', ')}`);
  if (def.sensitive && !allowMissing && values.acknowledge !== true)
    throw new Error(
      `Flow ${def.name} is sensitive: pass acknowledge: true to confirm`
    );
  return { values, missing };
}

const whole = /^\{\{([A-Za-z][A-Za-z0-9_]*)\}\}$/;
const substitute = (
  node: unknown,
  values: Record<string, ParamValue>,
  redact: Set<string>
): unknown => {
  if (typeof node === 'string') {
    // A value that is exactly one placeholder takes the param's own type.
    const only = whole.exec(node)?.[1];
    if (only !== undefined && !redact.has(only) && Object.hasOwn(values, only))
      return values[only];
    return node.replace(PLACEHOLDER, (all, name: string) =>
      redact.has(name)
        ? `[secret:${name}]`
        : Object.hasOwn(values, name)
          ? String(values[name])
          : all
    );
  }
  if (Array.isArray(node))
    return node.map(item => substitute(item, values, redact));
  if (isRecord(node))
    return Object.fromEntries(
      Object.entries(node).map(([key, value]) => [
        key,
        substitute(value, values, redact),
      ])
    );
  return node;
};

/** Absent optional params drop the list items and object keys they stand alone in. */
function prune(
  def: FlowDefinition,
  node: unknown,
  values: Record<string, ParamValue>,
  missing: string[]
): unknown {
  const absent = (name: string) =>
    !Object.hasOwn(values, name) &&
    !def.params[name].required &&
    !missing.includes(name);
  const alone = (value: unknown) => {
    const name = typeof value === 'string' ? whole.exec(value)?.[1] : undefined;
    return name !== undefined && absent(name);
  };
  if (Array.isArray(node))
    return node
      .filter(item => {
        if (alone(item)) return false;
        if (!isRecord(item)) return true;
        const names = [...placeholders(item)];
        return !(names.length && names.every(absent));
      })
      .map(item => prune(def, item, values, missing));
  if (isRecord(node))
    return Object.fromEntries(
      Object.entries(node)
        .filter(([, value]) => !alone(value))
        .map(([key, value]) => [key, prune(def, value, values, missing)])
    );
  return node;
}

/** Params that stand alone as a value inside a step's params: absent, they drop only that key or list item. */
function standalone(node: unknown, found = new Set<string>()) {
  if (typeof node === 'string') {
    const name = whole.exec(node)?.[1];
    if (name) found.add(name);
  } else if (Array.isArray(node))
    for (const item of node) standalone(item, found);
  else if (isRecord(node))
    for (const value of Object.values(node)) standalone(value, found);
  return found;
}

/**
 * A step that names only absent optional params is dropped; a half-present step is an error,
 * unless the absent param stands alone as a value in the step's params (that key is dropped).
 */
function usable(
  def: FlowDefinition,
  steps: unknown[],
  values: Record<string, ParamValue>,
  missing: string[]
) {
  const kept: { step: unknown; original: number }[] = [];
  steps.forEach((step, index) => {
    const names = [...placeholders(step)];
    const absent = names.filter(
      name =>
        !Object.hasOwn(values, name) &&
        !def.params[name].required &&
        !missing.includes(name)
    );
    if (names.length && absent.length === names.length) return;
    const keys = standalone((step as Json | undefined)?.params);
    if (absent.some(name => !keys.has(name)))
      throw new Error(
        `Step ${index + 1} needs ${absent.filter(name => !keys.has(name)).join(', ')} together with ${names.filter(name => !absent.includes(name)).join(', ')}`
      );
    kept.push({ step, original: index + 1 });
  });
  return kept;
}

/** Rebase only values the executor resolves; a reference is a leaf, not arbitrary data to walk through. */
function rebaseReference(
  value: unknown,
  indices: Map<number, number>,
  originalCount: number
): unknown {
  if (!value || typeof value !== 'object') return value;
  const source = Reflect.get(value, '$step'),
    event = Reflect.get(value, '$event');
  if (source !== undefined || event !== undefined) {
    if (
      typeof source !== 'number' ||
      !Number.isSafeInteger(source) ||
      source < 1 ||
      source > originalCount
    )
      return value;
    const retained = indices.get(source);
    if (retained === undefined)
      throw new Error(
        `Result reference targets omitted step ${source}; provide that step's optional parameters or omit the dependent step`
      );
    return { ...value, $step: retained };
  }
  return Array.isArray(value)
    ? value.map(item => rebaseReference(item, indices, originalCount))
    : Object.fromEntries(
        Object.entries(value).map(([key, item]) => [
          key,
          rebaseReference(item, indices, originalCount),
        ])
      );
}

/** These are the executor's result-reference contexts; listen predicates and literal values stay data. */
function rebaseStep(
  step: unknown,
  indices: Map<number, number>,
  originalCount: number
) {
  if (!isRecord(step)) return step;
  const result = { ...step };
  if (step.session !== undefined)
    result.session = rebaseReference(step.session, indices, originalCount);
  if (step.op === 'cdp' && step.params !== undefined)
    result.params = rebaseReference(step.params, indices, originalCount);
  if (step.op === 'webmcp' && step.input !== undefined)
    result.input = rebaseReference(step.input, indices, originalCount);
  if (step.op === 'readStream' && step.handle !== undefined)
    result.handle = rebaseReference(step.handle, indices, originalCount);
  return result;
}

/**
 * The plan a flow runs for these params. `redact` shows secrets as [secret:name]; `missing`
 * required params stay as literal placeholders (for `show`).
 */
export function expandFlow(
  def: FlowDefinition,
  values: Record<string, ParamValue>,
  { redact = false, missing = [] as string[] } = {}
) {
  const secrets = new Set(
    redact
      ? Object.entries(def.params)
          .filter(([, param]) => param.secret)
          .map(([name]) => name)
      : []
  );
  const base = def.plan as { steps: unknown[] } & Json;
  // Reference numbers address the complete template after repeat expansion, before optional pruning.
  const original = [...(base.steps ?? [])];
  if (original.length > MAX_EXPANDED_STEPS) {
    throw new Error(`Flow exceeds maximum step count (${MAX_EXPANDED_STEPS})`);
  }
  if (def.repeat) {
    const count =
      Number(values[def.repeat.param] ?? 0) + (def.repeat.offset ?? 0);
    if (!Number.isSafeInteger(count) || count < 0)
      throw new Error(
        `Param ${def.repeat.param} must give a whole number of repeats of at least 0`
      );
    if (count > MAX_FLOW_REPEAT)
      throw new Error(
        `Param ${def.repeat.param} repeat count ${count} exceeds maximum (${MAX_FLOW_REPEAT})`
      );
    if (original.length + count * def.repeat.steps.length > MAX_EXPANDED_STEPS)
      throw new Error(
        `Expanded flow exceeds maximum step count (${MAX_EXPANDED_STEPS})`
      );
    for (let i = 0; i < count; i++) original.push(...def.repeat.steps);
  }
  const retained = usable(def, original, values, missing);
  const indices = new Map(
    retained.map((entry, index) => [entry.original, index + 1])
  );
  const steps = retained.map(entry => entry.step);
  const plan = substitute(
    prune(def, { ...base, steps }, values, missing),
    values,
    secrets
  ) as Json;
  plan.steps = (plan.steps as unknown[]).map(step =>
    rebaseStep(step, indices, original.length)
  );
  return { plan };
}

/** Text with every secret value (raw, JSON-escaped, URL-encoded) replaced. */
export function scrubText(text: string, secrets: string[]) {
  let out = text;
  for (const secret of secrets.filter(Boolean))
    for (const form of new Set([
      secret,
      JSON.stringify(secret).slice(1, -1),
      encodeURIComponent(secret),
    ]))
      out = out.split(form).join(REDACTED);
  return out;
}
export const secretValues = (
  def: FlowDefinition,
  values: Record<string, ParamValue>
) =>
  Object.entries(def.params)
    .filter(([, param]) => param.secret)
    .flatMap(([name]) =>
      values[name] === undefined ? [] : [String(values[name])]
    );

/** Validate the expanded plan; an error message never carries a secret. */
export function validateExpanded(plan: unknown, secrets: string[]) {
  try {
    return validatePlan(plan);
  } catch (error) {
    throw new Error(scrubText(errorMessage(error), secrets), { cause: error });
  }
}

/** The definition with secret defaults impossible and values never present: safe to print. */
export const describe = (
  def: FlowDefinition,
  source: 'built-in' | 'workspace'
) => ({
  name: def.name,
  description: def.description,
  source,
  ...(def.area ? { area: def.area } : {}),
  ...(def.sensitive ? { sensitive: true } : {}),
  params: def.params,
  expects: def.expects,
});

/** One complete discovery row; params and expects live in flow show, and the catalog names the built-in source default once. */
export const summarize = (
  def: FlowDefinition,
  source: 'built-in' | 'workspace'
) => ({
  name: def.name,
  description: def.description,
  ...(def.sensitive ? { sensitive: true } : {}),
  ...(source === 'workspace' ? { source } : {}),
});

export type LoadedFlow = {
  def: FlowDefinition;
  source: 'built-in' | 'workspace';
};
export function loadFlows(workspace: string) {
  const flows: LoadedFlow[] = builtinFlows.map(def => ({
    def,
    source: 'built-in' as const,
  }));
  const invalid: { file: string; reason: string }[] = [];
  const dir = flowsDir(workspace);
  const files = existsSync(dir)
    ? readdirSync(dir)
        .filter(file => file.endsWith('.json'))
        .sort()
    : [];
  for (const file of files) {
    const name = file.slice(0, -'.json'.length);
    try {
      if (builtinFlows.some(def => def.name === name))
        throw new Error('name collides with a built-in flow');
      const def: unknown = JSON.parse(readFileSync(join(dir, file), 'utf8'));
      validateDefinition(def, file);
      if (def.name !== name) throw new Error('name does not match the file');
      flows.push({ def, source: 'workspace' });
    } catch (error) {
      invalid.push({ file, reason: errorMessage(error) });
    }
  }
  return { flows, invalid };
}

export function getFlow(workspace: string, name: string): LoadedFlow {
  assertFlowName(name);
  const builtin = builtinFlows.find(def => def.name === name);
  if (builtin) return { def: builtin, source: 'built-in' };
  const file = join(flowsDir(workspace), `${name}.json`);
  if (!existsSync(file))
    throw new Error(
      `Unknown flow ${name}; use flow list to see built-in and saved flows`
    );
  const def: unknown = JSON.parse(readFileSync(file, 'utf8'));
  validateDefinition(def, `${name}.json`);
  if (def.name !== name) throw new Error(`${name}.json names another flow`);
  return { def, source: 'workspace' };
}

const ENVELOPE_KEYS = [
  'description',
  'sensitive',
  'ownTab',
  'expects',
  'params',
  'plan',
];
const SPEC_KEYS = [
  'kind',
  'required',
  'default',
  'secret',
  'description',
  'min',
  'max',
  'enum',
  'pattern',
];

/** A playbook envelope wraps the plan: `{ params?, description?, ..., plan: { steps } }`. */
const isEnvelope = (value: Json) =>
  isRecord(value.plan) && value.steps === undefined;

/** One declared `ParamSpec` as a param definition; every malformed field fails here, before anything is written. */
function paramFromSpec(name: string, spec: unknown): ParamDefinition {
  if (!PARAM.test(name)) throw new Error(`Invalid param name ${name}`);
  if (!isRecord(spec)) throw new Error(`Param ${name} must be an object`);
  for (const key of Object.keys(spec))
    if (!SPEC_KEYS.includes(key))
      throw new Error(
        `Param ${name}: unknown field ${key}; use ${SPEC_KEYS.join(', ')}`
      );
  if (!TYPES.includes(spec.kind as ParamType))
    throw new Error(`Param ${name} needs kind: ${TYPES.join(', ')}`);
  if (spec.description !== undefined && typeof spec.description !== 'string')
    throw new Error(`Param ${name}: description is a text`);
  if (spec.required !== undefined && typeof spec.required !== 'boolean')
    throw new Error(`Param ${name}: required is true or false`);
  if (spec.secret !== undefined && typeof spec.secret !== 'boolean')
    throw new Error(`Param ${name}: secret is true or false`);
  if (typeof spec.pattern === 'string')
    try {
      const compiled = new RegExp(spec.pattern);
      void compiled;
    } catch {
      throw new Error(
        `Param ${name}: pattern is not a valid regular expression`
      );
    }
  const { kind, required, ...rest } = spec;
  const def = {
    ...rest,
    type: kind as ParamType,
    description:
      typeof spec.description === 'string' && spec.description
        ? spec.description
        : `Value for {{${name}}}`,
    ...((required ?? spec.default === undefined) ? { required: true } : {}),
  } as ParamDefinition;
  if (
    spec.secret === undefined &&
    SECRET_NAME.test(name) &&
    def.type === 'string'
  )
    def.secret = true;
  return def;
}

/**
 * A flow made from a plan or a playbook envelope. A plain plan turns each {{placeholder}} into a
 * required string param; an envelope declares typed params, merged with any placeholder it leaves undeclared.
 */
export function flowFromPlan(name: string, input: unknown): FlowDefinition {
  if (!isRecord(input)) throw new Error('Plan must be an object');
  const envelope = isEnvelope(input);
  if (envelope)
    for (const key of Object.keys(input))
      if (!ENVELOPE_KEYS.includes(key))
        throw new Error(
          `Playbook: unknown field ${key}; use ${ENVELOPE_KEYS.join(', ')}`
        );
  const plan = envelope ? (input.plan as Json) : input;
  const declared = envelope ? (input.params ?? {}) : {};
  if (!isRecord(declared)) throw new Error('Playbook params must be an object');
  const params: Record<string, ParamDefinition> = {};
  for (const [key, spec] of Object.entries(declared))
    params[key] = paramFromSpec(key, spec);
  for (const param of [...placeholders(plan)].sort())
    params[param] ??= {
      type: 'string',
      required: true,
      ...(SECRET_NAME.test(param) ? { secret: true } : {}),
      description: `Value for {{${param}}}`,
    };
  if (envelope) {
    if (
      input.description !== undefined &&
      (typeof input.description !== 'string' || !input.description)
    )
      throw new Error('Playbook description is a non-empty text');
    if (input.sensitive !== undefined && typeof input.sensitive !== 'boolean')
      throw new Error('Playbook sensitive is true or false');
    if (
      input.expects !== undefined &&
      (!Array.isArray(input.expects) ||
        !input.expects.every(text => typeof text === 'string'))
    )
      throw new Error('Playbook expects is a list of texts');
    if (
      input.ownTab !== undefined &&
      typeof input.ownTab !== 'boolean' &&
      typeof input.ownTab !== 'string'
    )
      throw new Error('Playbook ownTab is true or the name of a url param');
  }
  const ownTab =
    envelope && input.ownTab !== undefined && input.ownTab !== false
      ? input.ownTab === true
        ? 'url'
        : (input.ownTab as string)
      : undefined;
  const def: FlowDefinition = {
    name,
    description:
      envelope && typeof input.description === 'string'
        ? input.description
        : `Saved plan ${name}`,
    ...(envelope && input.sensitive ? { sensitive: true } : {}),
    params,
    plan,
    ...(ownTab ? { ownTab } : {}),
    expects: envelope && Array.isArray(input.expects) ? input.expects : [],
  };
  validateDefinition(def);
  return def;
}

/** Writes <workspace>/.octocode/octocode-browser-tools/flows/<name>.json (0600) without ever overwriting. */
export function saveFlow(workspace: string, name: string, plan: unknown) {
  assertFlowName(name);
  if (builtinFlows.some(def => def.name === name))
    throw new Error(`${name} is a built-in flow; choose another name`);
  const def = flowFromPlan(name, plan);
  const dir = flowsDir(workspace);
  const target = resolve(dir, `${name}.json`);
  if (
    relative(resolve(dir), target).startsWith('..') ||
    !target.startsWith(resolve(dir) + sep)
  )
    throw new Error('flow name escapes the flows folder');
  mkdirSync(dir, { recursive: true });
  const temp = join(dir, `.${name}.${process.pid}.tmp`);
  writeFileSync(temp, `${JSON.stringify(def, null, 2)}\n`, {
    mode: 0o600,
    flag: 'wx',
  });
  try {
    chmodSync(temp, 0o600);
    linkSync(temp, target);
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === 'EEXIST')
      throw new Error(
        `Flow ${name} already exists in ${relative(workspace, target)}; delete that file manually to replace it`,
        { cause: error }
      );
    throw error;
  } finally {
    unlinkSync(temp);
  }
  return { def, file: relative(workspace, target) };
}
