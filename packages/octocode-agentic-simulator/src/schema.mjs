export const policies = {
  allowExternalContext: false,
  allowPrivateModel: false,
  offload: true,
  preview: 400,
  artifactCap: 12000,
  captureFailure: false,
  compact: 'mask',
  threshold: 0.85,
  summaryRatio: 0.2,
  retention: 0.5,
  keepTail: 2,
  cache: 'agent',
  resumeCache: 'cold',
  cacheFloor: 512,
  cacheTtl: 60000,
  warmBarrier: false,
  concurrency: 3,
  rpm: 60,
  tpm: 200000,
  budget: 1,
  budgetMode: 'reserve',
  inputPrice: 3,
  cachedPrice: 0.3,
  cacheWriteMultiplier: 1,
  cachedTpmWeight: 1,
  cacheAvailable: 'completion',
  cacheTtlOrigin: 'completion',
  toolConcurrency: 4,
  toolFee: 0,
  memoryReadFee: 0.0001,
  memoryWriteFee: 0.0002,
  memoryReadPrice: 0,
  memoryWritePrice: 0,
  memoryTtl: 300000,
  outputPrice: 15,
  outputPerSecond: 100,
  requestLatency: 200,
  retries: 2,
  backoff: 300,
  memoize: true,
  scheduler: 'fifo',
  priorityAgingMs: 0,
  dispatcher: 'firstAvailable',
  maxEvents: 5000,
  maxTime: 600000,
};
Object.freeze(policies);
export const nodeTypes = [
  'llm',
  'tool',
  'message',
  'verify',
  'checkpoint',
  'action',
  'ack',
  'wait',
  'user',
  'memory',
  'memoryRead',
  'memoryWrite',
  'load',
  'cache',
  'world',
];
const idPattern = /^[a-zA-Z][a-zA-Z0-9_-]{0,63}$/;
function demand(condition, message) {
  if (!condition) throw new Error(message);
}
function bounded(value, name, min, max, integer = false) {
  demand(
    Number.isFinite(value) &&
      value >= min &&
      value <= max &&
      (!integer || Number.isInteger(value)),
    `${name} must be ${integer ? 'an integer ' : ''}between ${min} and ${max}`
  );
}
function identifier(value, label) {
  demand(
    typeof value === 'string' && idPattern.test(value),
    `${label}: use an ASCII identifier (1–64 characters)`
  );
}
/** Validate the declarative wire format once, before allocating simulation state. No code is evaluated.
 * @param {any} input
 */
export function validateFlow(input) {
  demand(
    input && typeof input === 'object' && !Array.isArray(input),
    'Expected a flow object'
  );
  demand(input.version === 1, 'Unsupported flow version; expected 1');
  demand(
    typeof input.name === 'string' && input.name.length <= 200,
    'Flow needs a name, at most 200 characters'
  );
  demand(
    Array.isArray(input.agents) &&
      input.agents.length > 0 &&
      input.agents.length <= 2048,
    'Use 1–2048 agents'
  );
  demand(
    Array.isArray(input.nodes) &&
      input.nodes.length > 0 &&
      input.nodes.length <= 20000,
    'Use 1–20000 tasks'
  );
  const p = { ...policies, ...input.policies };
  for (const key of Object.keys(p))
    demand(Object.hasOwn(policies, key), `Unknown policy: ${key}`);
  for (const key of [
    'offload',
    'captureFailure',
    'warmBarrier',
    'memoize',
    'allowExternalContext',
    'allowPrivateModel',
  ])
    demand(typeof p[key] === 'boolean', `${key} must be boolean`);
  for (const [key, min, max, int] of [
    ['cachedTpmWeight', 0, 1, 0],
    ['cacheWriteMultiplier', 1, 10, 0],
    ['toolConcurrency', 1, 2048, 1],
    ['toolFee', 0, 100, 0],
    ['memoryReadFee', 0, 100, 0],
    ['memoryWriteFee', 0, 100, 0],
    ['memoryReadPrice', 0, 10000, 0],
    ['memoryWritePrice', 0, 10000, 0],
    ['memoryTtl', 0, 3600000, 1],
    ['preview', 0, 1000000, 1],
    ['artifactCap', 0, 10000000, 1],
    ['threshold', 0.1, 1, 0],
    ['summaryRatio', 0.01, 0.9, 0],
    ['retention', 0, 1, 0],
    ['keepTail', 0, 20, 1],
    ['cacheFloor', 0, 1000000, 1],
    ['cacheTtl', 0, 3600000, 1],
    ['concurrency', 1, 2048, 1],
    ['rpm', 1, 100000, 1],
    ['tpm', 1, 100000000, 1],
    ['budget', 0, 100000, 0],
    ['inputPrice', 0, 10000, 0],
    ['cachedPrice', 0, 10000, 0],
    ['outputPrice', 0, 10000, 0],
    ['outputPerSecond', 1, 100000, 0],
    ['requestLatency', 0, 60000, 1],
    ['retries', 0, 10, 1],
    ['backoff', 1, 60000, 1],
    ['maxEvents', 1, 50000, 1],
    ['priorityAgingMs', 0, 3600000, 1],
    ['maxTime', 1, 3600000, 1],
  ])
    bounded(p[key], key, Number(min), Number(max), Boolean(int));
  demand(
    ['fifo', 'criticalPath', 'cacheAffinity'].includes(p.scheduler),
    'Invalid scheduler'
  );
  demand(
    ['firstAvailable', 'leastContext'].includes(p.dispatcher),
    'Invalid dispatcher'
  );
  demand(
    ['off', 'mask', 'summary'].includes(p.compact),
    'Invalid compact policy'
  );
  demand(['off', 'agent', 'shared'].includes(p.cache), 'Invalid cache scope');
  demand(
    ['cold', 'retain'].includes(p.resumeCache),
    'Invalid resume cache policy'
  );
  demand(['reserve', 'postpaid'].includes(p.budgetMode), 'Invalid budget mode');
  demand(
    ['completion', 'firstToken'].includes(p.cacheAvailable),
    'Invalid cache availability'
  );
  demand(
    ['completion', 'start'].includes(p.cacheTtlOrigin),
    'Invalid cache TTL origin'
  );
  const agents = input.agents.map(a => {
    identifier(a.id, 'Agent id');
    const value = {
      name: a.id,
      window: 16000,
      reserve: 1000,
      prefix: 1000,
      tools: 500,
      prefixKey: 'common',
      toolKey: 'common',
      prefixLayout: 'combined',
      scope: 'workspace',
      grants: ['localRead'],
      modelBoundary: 'external',
      model: 'abstract',
      effort: 'medium',
      reasoningTokens: 0,
      reasoningRetention: 0,
      profile: {},
      offline: [],
      ...a,
    };
    for (const field of ['window', 'reserve', 'prefix', 'tools'])
      bounded(
        value[field],
        `${a.id}.${field}`,
        field === 'window' ? 1000 : 0,
        2000000,
        true
      );
    demand(
      value.window > value.reserve && value.reserve > 0,
      `${a.id}: reserve must be positive and below window`
    );
    demand(
      typeof value.name === 'string' && value.name.length <= 100,
      'Agent name too long'
    );
    demand(
      typeof value.toolKey === 'string' && value.toolKey.length <= 100,
      'Invalid toolKey'
    );
    demand(
      ['combined', 'toolsFirst', 'systemFirst'].includes(value.prefixLayout),
      'Invalid prefixLayout'
    );
    demand(
      typeof value.prefixKey === 'string' && value.prefixKey.length <= 100,
      'Invalid prefixKey'
    );
    demand(
      typeof value.scope === 'string' &&
        value.scope.length > 0 &&
        value.scope.length <= 100,
      'Invalid agent scope'
    );
    demand(
      typeof value.model === 'string' &&
        value.model.length > 0 &&
        value.model.length <= 100,
      'Invalid model name'
    );
    demand(
      ['low', 'medium', 'high'].includes(value.effort),
      'Invalid effort label'
    );
    bounded(value.reasoningTokens, 'Reasoning tokens', 0, value.reserve, true);
    bounded(value.reasoningRetention, 'Reasoning retention', 0, 1);
    demand(
      value.profile &&
        typeof value.profile === 'object' &&
        !Array.isArray(value.profile),
      'Invalid model profile'
    );
    for (const [key, val] of Object.entries(value.profile)) {
      demand(
        [
          'inputPrice',
          'cachedPrice',
          'outputPrice',
          'reasoningPrice',
          'outputPerSecond',
          'requestLatency',
        ].includes(key),
        'Unknown profile field'
      );
      bounded(
        val,
        key,
        key === 'outputPerSecond' ? 1 : 0,
        key === 'requestLatency' ? 60000 : 100000
      );
    }
    demand(
      Array.isArray(value.grants) &&
        value.grants.every(g =>
          ['localRead', 'externalRead', 'write', 'egress'].includes(g)
        ),
      'Invalid agent grants'
    );
    demand(
      ['local', 'external'].includes(value.modelBoundary),
      'Invalid model boundary'
    );
    demand(
      Array.isArray(value.offline) && value.offline.length <= 100,
      `${a.id}: offline must be an array of up to 100 intervals`
    );
    for (const interval of value.offline) {
      demand(
        interval && typeof interval === 'object',
        'Invalid offline interval'
      );
      demand(
        interval.interrupt === undefined ||
          typeof interval.interrupt === 'boolean',
        'Offline interrupt must be a boolean'
      );
      bounded(interval.from, 'Offline start', 0, 3600000, true);
      bounded(interval.until, 'Offline end', interval.from + 1, 3600000, true);
    }
    return value;
  });
  const agentIds = new Set(agents.map(a => a.id));
  demand(agentIds.size === agents.length, 'Duplicate agent id');
  const agentsById = new Map(agents.map(a => [a.id, a]));
  const nodes = input.nodes.map(n => {
    identifier(n.id, 'Task id');
    demand(nodeTypes.includes(n.type), `${n.id}: unsupported type ${n.type}`);
    demand(agentIds.has(n.agent), `${n.id}: unknown agent`);
    const value = {
      after: [],
      at: 0,
      priority: 0,
      tokens: 0,
      output: 200,
      duration: 100,
      failures: 0,
      evidence: [],
      requires: [],
      mode: 'brief',
      readOnly: true,
      version: 1,
      approved: true,
      failureMode: 'beforeEffect',
      requiresAck: false,
      replyRequired: false,
      reportTokens: 0,
      source: 'internal',
      dataClass: 'public',
      operation: 'auto',
      memoryScope: 'shared',
      ...n,
    };
    demand(
      Array.isArray(value.after) &&
        value.after.every(d => typeof d === 'string'),
      `${n.id}: after must be IDs`
    );
    for (const field of [
      'at',
      'tokens',
      'output',
      'duration',
      'failures',
      'version',
    ])
      bounded(
        value[field],
        `${n.id}.${field}`,
        0,
        field === 'failures' ? 10 : 10000000,
        true
      );
    bounded(value.priority, `${n.id}.priority`, -1000, 1000, true);
    bounded(value.reportTokens, `${n.id}.reportTokens`, 0, 10000000, true);
    demand(
      n.type === 'verify' || value.reportTokens === 0,
      `${n.id}: reportTokens only applies to verify tasks`
    );
    for (const field of ['evidence', 'requires'])
      demand(
        Array.isArray(value[field]) &&
          value[field].length <= 20000 &&
          value[field].every(e => typeof e === 'string' && e.length <= 100),
        `${n.id}: invalid ${field}`
      );
    demand(
      typeof value.readOnly === 'boolean' &&
        typeof value.approved === 'boolean',
      `${n.id}: boolean flags required`
    );
    demand(
      ['internal', 'external'].includes(value.source),
      'Invalid data source'
    );
    demand(
      ['public', 'private'].includes(value.dataClass),
      'Invalid data class'
    );
    if (n.type !== 'cache')
      demand(
        ['auto', 'localRead', 'externalRead', 'write', 'egress'].includes(
          value.operation
        ),
        'Invalid operation'
      );
    demand(
      ['shared', 'agent'].includes(value.memoryScope),
      'Invalid memory scope'
    );
    if (value.expectedMemoryVersion !== undefined)
      bounded(
        value.expectedMemoryVersion,
        'Expected memory version',
        0,
        1000000,
        true
      );
    if (['memoryRead', 'memoryWrite'].includes(n.type))
      demand(
        typeof n.memoryKey === 'string' &&
          n.memoryKey.length > 0 &&
          n.memoryKey.length <= 200,
        'Memory operations require a memoryKey'
      );
    demand(
      ['beforeEffect', 'unknownOutcome'].includes(value.failureMode),
      'Invalid failureMode'
    );
    if (n.type === 'tool')
      demand(
        value.tokens > 0 || value.evidence.length === 0,
        'Empty tool output cannot declare primary evidence'
      );
    if (n.type === 'cache') {
      demand(
        ['evict', 'prefix', 'system', 'tools'].includes(n.operation),
        'Cache operation must be evict, prefix, system, or tools'
      );
      if (n.operation === 'system' || n.operation === 'tools')
        demand(
          agentsById.get(n.agent).prefixLayout !== 'combined',
          'Editing a single prefix layer requires a split layout'
        );
    }
    demand(
      n.buffered === undefined ||
        (n.type === 'message' && typeof n.buffered === 'boolean'),
      `${n.id}: buffered must be a message boolean`
    );
    if (n.deliveryTtl !== undefined) {
      demand(
        n.type === 'message' && n.buffered === true,
        `${n.id}: deliveryTtl requires a buffered message`
      );
      bounded(
        n.deliveryTtl,
        'Delivery TTL',
        0,
        Number.MAX_SAFE_INTEGER - 3600000,
        true
      );
    }
    if (n.type === 'message') {
      demand(agentIds.has(n.to), `${n.id}: unknown recipient`);
      demand(
        ['brief', 'full', 'summary'].includes(value.mode),
        'Invalid handoff mode'
      );
      demand(
        typeof value.requiresAck === 'boolean' &&
          typeof value.replyRequired === 'boolean',
        `${n.id}: requiresAck and replyRequired must be boolean`
      );
      if (n.replyTo !== undefined) {
        identifier(n.replyTo, `${n.id}.replyTo`);
        demand(
          typeof n.replyOutcome === 'string' &&
            ['completed', 'blocked', 'declined', 'cancelled'].includes(
              n.replyOutcome
            ),
          `${n.id}: replyTo requires a terminal replyOutcome`
        );
      } else
        demand(
          n.replyOutcome === undefined,
          `${n.id}: replyOutcome requires replyTo`
        );
    }
    if (n.receiptRecoveryDelay !== undefined) {
      demand(
        n.type === 'ack' &&
          Array.isArray(n.acknowledges) &&
          n.acknowledges.length > 0,
        'receiptRecoveryDelay requires a message acknowledgement'
      );
      bounded(
        n.receiptRecoveryDelay,
        'Receipt recovery delay',
        1,
        3600000,
        true
      );
    }
    if (n.type === 'ack')
      demand(
        n.acknowledges === undefined ||
          (Array.isArray(n.acknowledges) &&
            n.acknowledges.every(id => typeof id === 'string')),
        `${n.id}: acknowledges must be message IDs`
      );
    if (value.reasoningTokens !== undefined)
      bounded(value.reasoningTokens, 'Task reasoning tokens', 0, 2000000, true);
    if (n.agentPool !== undefined) {
      demand(
        n.type === 'llm' &&
          Array.isArray(n.agentPool) &&
          n.agentPool.length > 0 &&
          n.agentPool.length <= agents.length &&
          new Set(n.agentPool).size === n.agentPool.length &&
          n.agentPool.every(id => agentIds.has(id)) &&
          n.agentPool.includes(n.agent),
        'Invalid agent pool'
      );
      identifier(n.poolRelease, 'Pool release task');
    } else
      demand(n.poolRelease === undefined, 'poolRelease requires agentPool');
    if (n.agentFrom !== undefined) {
      demand(n.type === 'tool', 'Only tools can inherit pool assignment');
      identifier(n.agentFrom, 'Agent assignment source');
    }
    if (n.type === 'llm')
      for (const id of n.agentPool ?? [n.agent]) {
        const candidate = agentsById.get(id);
        demand(
          value.output + (value.reasoningTokens ?? candidate.reasoningTokens) <=
            candidate.reserve,
          `${n.id}: visible output + reasoning exceeds agent reserve for ${id}`
        );
      }
    if (n.memoKey !== undefined)
      demand(
        typeof n.memoKey === 'string' && n.memoKey.length <= 200,
        'Invalid memo key'
      );
    return value;
  });
  demand(
    input.hooks === undefined || Array.isArray(input.hooks),
    'hooks must be an array'
  );
  demand((input.hooks ?? []).length <= 20, 'Use at most 20 hooks');
  const hooks = (input.hooks ?? []).map(h => {
    identifier(h.id, 'Hook id');
    const hook = {
      source: 'any',
      dataClass: 'any',
      fee: 0,
      replacementTokens: 20,
      mode: 'blocking',
      failurePolicy: 'failClosed',
      ...h,
    };
    demand(
      ['beforeTool', 'afterTool', 'beforeModel', 'beforeHandoff'].includes(
        hook.phase
      ),
      'Invalid hook phase'
    );
    demand(
      ['allow', 'deny', 'redact', 'error'].includes(hook.decision),
      'Invalid hook decision'
    );
    demand(
      ['any', 'external', 'internal'].includes(hook.source) &&
        ['any', 'private', 'public'].includes(hook.dataClass),
      'Invalid hook match'
    );
    demand(['blocking', 'observe'].includes(hook.mode), 'Invalid hook mode');
    demand(
      ['failOpen', 'failClosed'].includes(hook.failurePolicy),
      'Invalid hook failure policy'
    );
    demand(
      !(hook.decision === 'redact' && hook.phase === 'beforeTool'),
      'beforeTool cannot redact a result that does not exist'
    );
    bounded(hook.fee, 'Hook fee', 0, 100);
    bounded(hook.replacementTokens, 'Hook replacement tokens', 0, 10000, true);
    return hook;
  });
  demand(
    new Set(hooks.map(h => h.id)).size === hooks.length,
    'Duplicate hook id'
  );
  const byId = new Map(nodes.map(n => [n.id, n]));
  demand(byId.size === nodes.length, 'Duplicate task id');
  for (const node of nodes) {
    if (node.agentPool) {
      const release = byId.get(node.poolRelease);
      demand(
        release?.type === 'tool' &&
          release.agentFrom === node.id &&
          release.after.includes(node.id),
        `${node.id}: poolRelease must name its directly dependent tool with agentFrom`
      );
    }
    if (node.agentFrom) {
      const source = byId.get(node.agentFrom);
      demand(
        source?.agentPool &&
          source.poolRelease === node.id &&
          node.after.includes(source.id),
        `${node.id}: agentFrom must name its directly preceding pool model`
      );
    }
  }
  for (const node of nodes) {
    if (node.type === 'ack') {
      for (const id of node.acknowledges ?? []) {
        const message = byId.get(id);
        demand(
          message?.type === 'message' && message.requiresAck,
          `${node.id}: ${id} must be a message that requires acknowledgement`
        );
        demand(
          message.to === node.agent && node.after.includes(id),
          `${node.id}: acknowledgement must come from recipient ${message.to} after ${id}`
        );
      }
    }
    if (node.type === 'message' && node.replyTo !== undefined) {
      const request = byId.get(node.replyTo);
      demand(
        request?.type === 'message' && request.replyRequired,
        `${node.id}: replyTo must name a message that requires a reply`
      );
      demand(
        node.agent === request.to && node.to === request.agent,
        `${node.id}: reply must travel from the request recipient to its sender`
      );
      demand(
        node.after.includes(request.id),
        `${node.id}: reply must depend on ${request.id}`
      );
    }
  }
  const remaining = new Map(nodes.map(n => [n.id, n.after.length]));
  const dependents = new Map(nodes.map(n => [n.id, []]));
  for (const node of nodes)
    for (const dep of node.after) {
      demand(byId.has(dep), `${node.id}: missing dependency ${dep}`);
      dependents.get(dep).push(node.id);
    }
  const ready = nodes.filter(n => !n.after.length).map(n => n.id);
  for (let index = 0; index < ready.length; index++)
    for (const id of dependents.get(ready[index])) {
      remaining.set(id, remaining.get(id) - 1);
      if (remaining.get(id) === 0) ready.push(id);
    }
  demand(
    ready.length === nodes.length,
    'Cycle in task graph; expand bounded loops into tasks'
  );
  return {
    version: 1,
    name: input.name,
    description:
      typeof input.description === 'string'
        ? input.description.slice(0, 2000)
        : '',
    agents,
    nodes,
    hooks,
    policies: p,
  };
}
