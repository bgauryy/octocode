import {
  labelsOf,
  mergeLabels,
  requiredOperations,
  matchesHook,
} from './permissions.mjs';
import { validateFlow } from './schema.mjs';
import {
  total,
  union,
  cacheRead,
  commonPrefixTokens,
  price,
  artifactFor,
  compactPlan,
} from './context.mjs';

const copy = value => structuredClone(value);
function initialPrefix(agent) {
  const block = (kind, key, tokens) => ({
    kind,
    key,
    tokens,
    pinned: true,
    evidence: [],
    refs: [],
  });
  if (agent.prefixLayout === 'combined')
    return [
      block(
        'prefix',
        `prefix:${agent.prefixKey}:${agent.toolKey}:${agent.prefix}:${agent.tools}`,
        agent.prefix + agent.tools
      ),
    ];
  const system = block('system', `system:${agent.prefixKey}`, agent.prefix);
  const tools = block('tools', `tools:${agent.toolKey}`, agent.tools);
  return (
    agent.prefixLayout === 'toolsFirst' ? [tools, system] : [system, tools]
  ).filter(layer => layer.tokens > 0);
}
export class Simulator {
  /**
   * @param {any} flow
   * @param {Map<string, {input: number, cached?: number}>} [recordedInputs]
   */
  constructor(flow, recordedInputs = new Map()) {
    this.recordedInputs = new Map(recordedInputs);
    this.flow = validateFlow(flow);
    this.p = this.flow.policies;
    this.time = 0;
    this.nextReconnect = Infinity;
    this.sequence = 0;
    this.status = 'ready';
    this.tasks = new Map(
      this.flow.nodes.map(n => [
        n.id,
        {
          ...copy(n),
          status: 'pending',
          attempts: 0,
          readyAt: n.at,
          maintained: false,
          inputAdded: false,
          reason: '',
        },
      ])
    );
    this.agents = new Map(
      this.flow.agents.map(a => [
        a.id,
        {
          ...a,
          contextRevision: 0,
          blocks: initialPrefix(a),
        },
      ])
    );
    this.active = [];
    this.poolLeases = new Map();
    this.spans = [];
    this.events = [];
    this.findings = [];
    this.caches = [];
    this.rates = [];
    this.artifacts = new Map();
    this.memo = new Map();
    this.memory = new Map();
    this.contextSamples = [];
    this.contextSampling = this.agents.size > 32 ? 'changes' : 'full';
    this.lastContext = new Map();
    /** @type {Map<string, string[]>} */
    this.dependents = new Map([...this.tasks.keys()].map(id => [id, []]));
    for (const task of this.tasks.values())
      for (const dep of task.after) this.dependents.get(dep)?.push(task.id);
    this.taskOrder = this.orderTasks();
    this.taskRanks = new Map(this.taskOrder.map((id, rank) => [id, rank]));
    this.journal = new Map();
    this.deliveries = new Map();
    this.worldVersion = 0;
    this.verified = new Set();
    this.snapshot = null;
    this.authority = new Map(this.flow.agents.map(a => [a.id, [...a.grants]]));
    this.hookReceipts = new Set();
    this.metrics = {
      requests: 0,
      input: 0,
      cached: 0,
      output: 0,
      reasoning: 0,
      cost: 0,
      modelCost: 0,
      hookCost: 0,
      hookCalls: 0,
      memoryCost: 0,
      toolCost: 0,
      cacheWriteCost: 0,
      memoryReads: 0,
      memoryWrites: 0,
      memoryHits: 0,
      handoffTokens: 0,
      compactions: 0,
      tools: 0,
      memoHits: 0,
      retries: 0,
      actions: 0,
    };
    this.log(
      'boot',
      null,
      `${this.agents.size} agents; ${this.tasks.size} declared tasks. Model assumptions, not live LLM execution.`
    );
  }
  block(
    kind,
    tokens,
    evidence = [],
    refs = [],
    pinned = false,
    labels = { external: false, private: false }
  ) {
    return {
      key: `block-${++this.sequence}`,
      kind,
      labels,
      tokens,
      evidence: union(evidence),
      refs: union(refs),
      pinned,
    };
  }
  log(type, agent, message, data = {}) {
    this.events.push({
      index: this.events.length,
      time: this.time,
      type,
      agent,
      message,
      ...data,
    });
    const values = [];
    for (const a of this.agents.values()) {
      const previous = this.lastContext.get(a.id);
      if (
        this.contextSampling === 'changes' &&
        previous &&
        previous.blocks === a.blocks &&
        previous.revision === a.contextRevision
      )
        continue;
      values.push({
        id: a.id,
        tokens: total(a.blocks),
        window: a.window,
        reserve: a.reserve,
      });
      this.lastContext.set(a.id, {
        blocks: a.blocks,
        revision: a.contextRevision,
      });
    }
    if (values.length) this.contextSamples.push({ time: this.time, values });
  }
  orderTasks() {
    const order = [...this.tasks.values()];
    const scores = new Map();
    if (this.p.scheduler === 'criticalPath') {
      const remaining = new Map(
        order.map(t => [t.id, (this.dependents.get(t.id) ?? []).length])
      );
      const leaves = order.filter(t => !remaining.get(t.id));
      for (let i = 0; i < leaves.length; i++) {
        const task = leaves[i];
        const agent = this.agents.get(task.agent);
        const duration =
          task.type === 'llm'
            ? (agent.profile.requestLatency ?? this.p.requestLatency) +
              (1000 *
                (task.output +
                  (task.reasoningTokens ?? agent.reasoningTokens))) /
                (agent.profile.outputPerSecond ?? this.p.outputPerSecond)
            : task.duration;
        let tail = 0;
        for (const id of this.dependents.get(task.id) ?? [])
          tail = Math.max(tail, scores.get(id));
        scores.set(task.id, duration + tail);
        for (const dep of task.after) {
          remaining.set(dep, (remaining.get(dep) ?? 0) - 1);
          if (!remaining.get(dep)) leaves.push(this.tasks.get(dep));
        }
      }
    }
    return order
      .sort(
        (a, b) =>
          Number(b.type === 'user') - Number(a.type === 'user') ||
          b.priority - a.priority ||
          (scores.get(b.id) ?? 0) - (scores.get(a.id) ?? 0)
      )
      .map(t => t.id);
  }

  finding(code, message, task = null) {
    if (!this.findings.some(f => f.code === code && f.task === task))
      this.findings.push({ time: this.time, code, message, task });
  }
  get reserved() {
    return this.active.reduce((n, e) => n + (e.cost ?? 0), 0);
  }
  occupancy(id) {
    return total(this.agents.get(id).blocks);
  }
  busy(id) {
    return this.active.some(e => e.agent === id || e.to === id);
  }
  cacheKey(agent) {
    return JSON.stringify([
      agent.scope,
      agent.model,
      agent.effort,
      this.p.cache === 'shared' ? 'shared-model' : agent.id,
    ]);
  }
  append(id, block) {
    const agent = this.agents.get(id);
    agent.blocks.push(block);
    agent.contextRevision++;
  }
  refuse(task, code, reason) {
    task.status = 'blocked';
    task.reason = reason;
    this.finding(code, reason, task.id);
    this.log('blocked', task.agent, reason, { task: task.id });
    return false;
  }
  setPermission(id, operation, allowed) {
    if (
      !this.agents.has(id) ||
      !['localRead', 'externalRead', 'write', 'egress'].includes(operation) ||
      typeof allowed !== 'boolean'
    )
      throw new Error('Invalid permission update');
    const grants = new Set(this.authority.get(id));
    if (allowed) grants.add(operation);
    else grants.delete(operation);
    this.authority.set(id, [...grants]);
    this.agents.get(id).grants = [...grants];
    this.log(
      'permission-change',
      id,
      `${operation}: ${allowed ? 'allowed' : 'denied'}; current authority survives resume`
    );
  }
  runHooks(task, phase, blocks) {
    let result = blocks;
    for (const hook of this.flow.hooks.filter(h => h.phase === phase)) {
      const matching = result.filter(b => matchesHook(hook, b));
      if (!matching.length) continue;
      const receipt = JSON.stringify([
        task.id,
        task.attempts,
        phase,
        hook.id,
        result.map(b => b.key),
        this.agents.get(task.agent).contextRevision,
      ]);
      if (this.hookReceipts.has(receipt)) continue;
      if (hook.fee > 0 && !this.admitCost(task, hook.fee)) return null;
      this.hookReceipts.add(receipt);
      this.metrics.hookCalls++;
      this.metrics.hookCost += hook.fee;
      this.metrics.cost += hook.fee;
      if (this.metrics.cost > this.p.budget + 1e-12)
        this.finding(
          'budget-overshoot',
          'Hook cost crossed the postpaid threshold'
        );
      this.log(
        'hook',
        task.agent,
        `${hook.id}: ${phase} ${hook.decision} (${hook.mode}); $${hook.fee.toFixed(6)}`,
        {
          task: task.id,
          cost: hook.fee,
          hook: hook.id,
          phase,
          decision: hook.decision,
        }
      );
      if (hook.mode === 'observe') continue;
      if (
        hook.decision === 'deny' ||
        (hook.decision === 'error' && hook.failurePolicy === 'failClosed')
      ) {
        this.refuse(
          task,
          'hook-denied',
          `${hook.id} stopped ${phase}; completed effects are not undone`
        );
        return null;
      }
      if (hook.decision === 'redact')
        result = result.map(b =>
          matchesHook(hook, b)
            ? this.block(
                'redacted',
                Math.min(b.tokens, hook.replacementTokens),
                [],
                [],
                b.pinned
              )
            : b
        );
    }
    return result;
  }
  modelGate(task) {
    const agent = this.agents.get(task.agent);
    if (
      task.modelGateRevision !== agent.contextRevision ||
      task.modelGateAttempt !== task.attempts
    ) {
      const transformed = this.runHooks(task, 'beforeModel', agent.blocks);
      if (!transformed) return false;
      if (transformed !== agent.blocks) {
        agent.blocks = transformed;
        agent.contextRevision++;
      }
      task.modelGateRevision = agent.contextRevision;
      task.modelGateAttempt = task.attempts;
    }
    const labels = mergeLabels(agent.blocks);
    if (labels.external && !this.p.allowExternalContext)
      return this.refuse(
        task,
        'external-context-denied',
        'External-origin context is not permitted in this model request'
      );
    if (
      labels.private &&
      agent.modelBoundary === 'external' &&
      !this.p.allowPrivateModel
    )
      return this.refuse(
        task,
        'private-model-denied',
        'Private context cannot be sent to the external model boundary'
      );
    return true;
  }
  /** @param {{ input?: number, output?: number } | null} [plan] */
  quote(task, kind, plan = null) {
    const agent = this.agents.get(task.agent);
    const blocks = copy(agent.blocks);
    const recorded =
      kind === 'llm' ? this.recordedInputs.get(task.id) : undefined;
    const input =
      kind === 'summary'
        ? (plan?.input ?? 0)
        : (recorded?.input ?? total(blocks));
    const output = kind === 'summary' ? (plan?.output ?? 0) : task.output;
    const reasoning =
      kind === 'summary'
        ? agent.reasoningTokens
        : (task.reasoningTokens ?? agent.reasoningTokens);
    const pricing = { ...this.p, ...agent.profile };
    const reasoningPrice = agent.profile.reasoningPrice ?? pricing.outputPrice;
    const hit =
      kind === 'summary'
        ? 0
        : recorded
          ? (recorded.cached ?? 0)
          : cacheRead(
              this.caches,
              this.cacheKey(agent),
              blocks,
              this.time,
              this.p
            );
    const writes =
      kind === 'llm' &&
      !recorded &&
      this.p.cache !== 'off' &&
      input >= this.p.cacheFloor
        ? input - hit
        : 0;
    return {
      writes,
      reasoning,
      pricing,
      duration:
        pricing.requestLatency +
        ((output + reasoning) / pricing.outputPerSecond) * 1000,
      blocks,
      input,
      output,
      hit,
      cost:
        price(input, hit, output, pricing, writes) +
        (reasoning * reasoningPrice) / 1e6,
    };
  }
  admit(task, quote, kind) {
    const provider = this.active.filter(
      e => e.kind === 'llm' || e.kind === 'summary'
    );
    if (provider.length >= this.p.concurrency) {
      task.reason = 'Waiting for a provider slot';
      return false;
    }
    if (
      kind === 'llm' &&
      !this.recordedInputs.has(task.id) &&
      this.p.warmBarrier &&
      this.p.cache === 'shared' &&
      quote.hit === 0
    ) {
      const warmers = provider.filter(entry => {
        if (
          entry.kind !== 'llm' ||
          this.recordedInputs.has(entry.task) ||
          this.cacheKey(this.agents.get(entry.agent)) !==
            this.cacheKey(this.agents.get(task.agent))
        )
          return false;
        const prefix = commonPrefixTokens(entry.blocks, quote.blocks);
        const timing = this.cacheTiming(entry);
        return (
          prefix > 0 &&
          prefix >= this.p.cacheFloor &&
          timing.availableAt > this.time &&
          timing.availableAt < timing.time + this.p.cacheTtl
        );
      });
      if (warmers.length) {
        task.reason = 'Waiting for an eligible shared prefix';
        task.readyAt = Math.min(
          ...warmers.map(e => this.cacheTiming(e).availableAt)
        );
        return false;
      }
    }
    const tokens =
      quote.input -
      quote.hit * (1 - this.p.cachedTpmWeight) +
      (kind === 'summary'
        ? quote.output + quote.reasoning
        : this.agents.get(task.agent).reserve);
    if (tokens > this.p.tpm)
      return this.refuse(
        task,
        'request-rate-cap',
        `Request ${task.id} alone needs ${tokens} reserved tokens, above the TPM allowance`
      );
    this.rates = this.rates.filter(r => this.time - r.time < 60000);
    if (
      this.rates.length >= this.p.rpm ||
      this.rates.reduce((n, r) => n + r.tokens, 0) + tokens > this.p.tpm
    ) {
      task.readyAt = Math.min(...this.rates.map(r => r.time + 60000));
      task.reason = 'Waiting for rolling RPM/TPM allowance';
      return false;
    }
    if (!this.admitCost(task, quote.cost)) return false;
    this.rates.push({ time: this.time, tokens });
    return true;
  }
  admitCost(task, cost) {
    const projected = this.metrics.cost + this.reserved + cost;
    if (this.p.budgetMode === 'reserve' && projected > this.p.budget + 1e-12) {
      // Reservations settle into spend at the same price, so waiting cannot create budget.
      return this.refuse(
        task,
        'budget',
        `Request ${task.id} exceeds the remaining reserved budget`
      );
    }
    if (this.p.budgetMode === 'postpaid' && this.metrics.cost >= this.p.budget)
      return this.refuse(
        task,
        'budget',
        `Postpaid threshold reached before ${task.id}`
      );
    return true;
  }
  schedule(task, kind, duration, extra = {}) {
    task.status = 'running';
    delete task.eligibleSince;
    task.reason = '';
    this.active.push({
      task: task.id,
      agent: task.agent,
      to: task.type === 'message' && !task.buffered ? task.to : null,
      kind,
      start: this.time,
      end: this.time + Math.max(1, duration),
      ...extra,
    });
    if (
      kind === 'llm' &&
      !this.recordedInputs.has(task.id) &&
      this.p.cache !== 'off' &&
      this.p.cacheAvailable === 'firstToken'
    )
      this.warmCache(this.active.at(-1));
    this.log('start', task.agent, `${kind}: ${task.id}`, { task: task.id });
  }
  cacheTiming(entry) {
    return {
      availableAt:
        this.p.cacheAvailable === 'firstToken'
          ? entry.start + entry.pricing.requestLatency
          : entry.end,
      time: this.p.cacheTtlOrigin === 'start' ? entry.start : entry.end,
    };
  }
  warmCache(entry) {
    this.caches = this.caches.filter(c => this.time - c.time < this.p.cacheTtl);
    this.caches.push({
      key: this.cacheKey(this.agents.get(entry.agent)),
      ...this.cacheTiming(entry),
      blocks: entry.blocks,
      task: entry.task,
      start: entry.start,
    });
  }
  applyCompaction(agent, plan) {
    const ids = new Set(plan.ids);
    if (plan.kind === 'mask')
      agent.blocks = agent.blocks.map(b =>
        ids.has(b.key)
          ? this.block('handle', 80, [], b.refs, false, b.labels)
          : b
      );
    else {
      const kept = plan.facts.slice(
        0,
        Math.floor(plan.facts.length * this.p.retention)
      );
      const remaining = agent.blocks.filter(b => !ids.has(b.key));
      const index = remaining.findIndex(b => !b.pinned);
      remaining.splice(
        index < 0 ? remaining.length : index,
        0,
        this.block(
          'summary',
          plan.output,
          kept,
          plan.refs,
          false,
          mergeLabels(agent.blocks.filter(b => ids.has(b.key)))
        )
      );
      agent.blocks = remaining;
    }
    agent.contextRevision++;
    this.metrics.compactions++;
    this.log(
      'compact',
      agent.id,
      `${plan.kind}: reclaimed ${plan.saved} tokens; locators retained`
    );
  }
  prepare(task) {
    const agent = this.agents.get(task.agent);
    if (
      this.active.filter(e => e.kind === 'llm' || e.kind === 'summary')
        .length >= this.p.concurrency
    ) {
      task.reason = 'Waiting for a provider slot';
      return false;
    }
    if (!task.inputAdded && task.tokens > 0) {
      this.append(
        agent.id,
        this.block('input', task.tokens, [], [], false, labelsOf(task))
      );
      task.inputAdded = true;
    }
    if (!this.modelGate(task)) return false;
    if (
      !this.recordedInputs.has(task.id) &&
      (!task.maintained || task.maintainedRevision !== agent.contextRevision) &&
      this.occupancy(agent.id) + agent.reserve > agent.window * this.p.threshold
    ) {
      const plan = compactPlan(agent.blocks, this.p);
      if (plan?.kind === 'mask') {
        this.applyCompaction(agent, plan);
        task.maintained = true;
        task.maintainedRevision = agent.contextRevision;
      } else if (plan?.kind === 'summary') {
        if (plan.input + plan.output + agent.reasoningTokens > agent.window)
          return this.refuse(
            task,
            'summary-overflow',
            `The summary request for ${task.id} itself exceeds ${agent.id}'s window`
          );
        const quote = this.quote(task, 'summary', plan);
        if (!this.admit(task, quote, 'summary')) return false;
        task.maintained = true;
        task.maintainedRevision = agent.contextRevision;
        this.schedule(task, 'summary', quote.duration, { ...quote, plan });
        return true;
      } else {
        task.maintained = true;
        task.maintainedRevision = agent.contextRevision;
      }
    }
    const requestInput =
      this.recordedInputs.get(task.id)?.input ?? this.occupancy(agent.id);
    if (requestInput + agent.reserve > agent.window)
      return this.refuse(
        task,
        'context-overflow',
        `${agent.id}: input ${requestInput} + reserve ${agent.reserve} exceeds window ${agent.window}`
      );
    const quote = this.quote(task, 'llm');
    if (!this.admit(task, quote, 'llm')) return false;
    task.attempts++;
    this.schedule(task, 'llm', quote.duration, quote);
    return true;
  }
  memoKey(task) {
    return JSON.stringify([
      this.agents.get(task.agent).scope,
      task.memoKey ?? task.id,
      task.source,
      task.dataClass,
      task.version,
      this.worldVersion,
      task.tokens,
      task.evidence,
    ]);
  }
  poolAvailable(id) {
    const owner = this.tasks.get(this.poolLeases.get(id));
    if (!owner) return true;
    const terminal = status =>
      ['done', 'blocked', 'skipped', 'cancelled'].includes(status);
    if (
      terminal(this.tasks.get(owner.poolRelease).status) ||
      ['blocked', 'skipped', 'cancelled'].includes(owner.status)
    ) {
      this.poolLeases.delete(id);
      return true;
    }
    return false;
  }
  online(id) {
    let reconnect = this.time;
    const intervals = this.agents.get(id).offline;
    for (const interval of intervals)
      if (interval.from <= this.time && interval.until > reconnect)
        reconnect = interval.until;
    if (reconnect === this.time) return true;
    this.nextReconnect = Math.min(this.nextReconnect, reconnect);
    return false;
  }
  assignPool(task) {
    if (task.agentFrom) task.agent = this.tasks.get(task.agentFrom).agent;
    if (!task.agentPool || task.poolAssigned) return true;
    const available = task.agentPool.filter(
      id => !this.busy(id) && this.poolAvailable(id) && this.online(id)
    );
    if (this.p.dispatcher === 'leastContext')
      available.sort((a, b) => this.occupancy(a) - this.occupancy(b));
    if (!available.length) {
      task.reason = 'Waiting for an idle worker pool slot';
      return false;
    }
    task.agent = available[0];
    task.poolAssigned = true;
    this.poolLeases.set(task.agent, task.id);
    this.log(
      'pool-assignment',
      task.agent,
      `${task.id} assigned until ${task.poolRelease} terminates`,
      { task: task.id }
    );
    return true;
  }
  start(task) {
    if (this.active.some(entry => entry.kind === 'checkpoint')) return false;
    if (task.messageBlock) {
      if (this.busy(task.to) || !this.online(task.to)) return false;
      if (
        this.agents.get(task.agent).scope !== this.agents.get(task.to).scope &&
        !this.authority.get(task.agent).includes('egress')
      )
        return this.refuse(
          task,
          'permission-denied',
          'Cross-scope buffered handoff requires current egress authority'
        );
      this.deliverMessage(task, task.messageBlock);
      delete task.messageBlock;
      task.status = 'done';
      this.log('finish', task.agent, `message: ${task.id}`, { task: task.id });
      return true;
    }
    if (!this.assignPool(task)) return false;
    if (
      !['cache', 'world'].includes(task.type) &&
      (this.busy(task.agent) ||
        !this.online(task.agent) ||
        (task.type === 'message' &&
          !task.buffered &&
          (this.busy(task.to) || !this.online(task.to))))
    )
      return false;
    if (task.type === 'llm') return this.prepare(task);
    if (
      task.type === 'message' &&
      this.agents.get(task.agent).scope !== this.agents.get(task.to).scope &&
      !this.authority.get(task.agent).includes('egress')
    )
      return this.refuse(
        task,
        'permission-denied',
        'Cross-scope handoff requires an egress grant'
      );
    if (
      ['tool', 'action', 'memory', 'memoryRead', 'memoryWrite'].includes(
        task.type
      )
    ) {
      const operation = requiredOperations(task).find(
        op => !this.authority.get(task.agent).includes(op)
      );
      if (operation)
        return this.refuse(
          task,
          'permission-denied',
          `${task.agent} lacks ${operation}; hooks and approval cannot override this denial`
        );
      if (
        !this.runHooks(task, 'beforeTool', [
          { key: task.id, labels: labelsOf(task) },
        ])
      )
        return false;
    }
    if (task.type === 'checkpoint' && this.active.length) return false;
    if (task.type === 'action' && !task.approved) {
      task.reason = 'Approval required';
      return false;
    }
    if (
      task.type === 'tool' &&
      this.active.filter(e => e.kind === 'tool').length >=
        this.p.toolConcurrency
    ) {
      task.reason = 'Waiting for a tool slot';
      return false;
    }
    const memo =
      task.type === 'tool' && task.readOnly && this.p.memoize
        ? this.memo.get(this.memoKey(task))
        : null;
    const memoryOp = ['memory', 'memoryRead', 'memoryWrite'].includes(
      task.type
    );
    const record =
      task.type === 'memoryRead' ? this.memory.get(this.memoryKey(task)) : null;
    const readable =
      record &&
      record.revision === this.worldVersion &&
      this.time - record.time < this.p.memoryTtl;
    const memoryTokens =
      task.type === 'memoryRead'
        ? readable
          ? Math.min(task.tokens || record.tokens, record.tokens)
          : 0
        : task.tokens;
    const cost = memoryOp
      ? task.type === 'memoryWrite'
        ? this.p.memoryWriteFee + (memoryTokens * this.p.memoryWritePrice) / 1e6
        : this.p.memoryReadFee + (memoryTokens * this.p.memoryReadPrice) / 1e6
      : task.type === 'tool' && !memo
        ? this.p.toolFee
        : 0;
    if (cost > 0 && !this.admitCost(task, cost)) return false;
    task.attempts++;
    if (['memory', 'memoryRead'].includes(task.type))
      this.metrics.memoryReads++;
    if (task.type === 'memoryWrite') this.metrics.memoryWrites++;
    if (memo) this.metrics.memoHits++;
    if (task.type === 'tool' && !memo) this.metrics.tools++;
    this.schedule(task, task.type, memo ? 1 : task.duration, {
      memo,
      cost,
      memoryTokens,
      memoryRecord: readable ? copy(record) : null,
      revision: this.worldVersion,
    });
    return true;
  }
  charge(entry) {
    this.metrics.requests++;
    this.metrics.input += entry.input;
    this.metrics.cached += entry.hit;
    this.metrics.output += entry.output;
    this.metrics.reasoning += entry.reasoning;
    this.metrics.cost += entry.cost;
    this.metrics.modelCost += entry.cost;
    this.metrics.cacheWriteCost +=
      ((entry.writes ?? 0) *
        entry.pricing.inputPrice *
        (this.p.cacheWriteMultiplier - 1)) /
      1e6;
    if (this.metrics.cost > this.p.budget + 1e-12)
      this.finding(
        'budget-overshoot',
        `Outstanding requests exceeded the ${this.p.budget} cost threshold; actual ${this.metrics.cost.toFixed(6)}`
      );
    this.log(
      'usage',
      entry.agent,
      `${entry.task}: ${entry.hit ? 'warm' : 'cold'} · ${entry.input} input / ${entry.hit} cached / ${entry.output} visible / ${entry.reasoning} reasoning`,
      {
        input: entry.input,
        cached: entry.hit,
        output: entry.output,
        reasoning: entry.reasoning,
        model: this.agents.get(entry.agent).model,
        effort: this.agents.get(entry.agent).effort,
        cost: entry.cost,
        task: entry.task,
      }
    );
  }
  memoryKey(task) {
    return JSON.stringify([
      this.agents.get(task.agent).scope,
      task.memoryScope,
      task.memoryScope === 'agent' ? task.agent : null,
      task.memoryKey,
    ]);
  }
  chargeService(entry) {
    if (!entry.cost) return;
    const group = entry.kind === 'tool' ? 'toolCost' : 'memoryCost';
    this.metrics[group] += entry.cost;
    this.metrics.cost += entry.cost;
    if (this.metrics.cost > this.p.budget + 1e-12)
      this.finding(
        'budget-overshoot',
        'Outstanding service calls exceeded the postpaid threshold'
      );
    this.log(
      'service-cost',
      entry.agent,
      `${entry.kind}: $${entry.cost.toFixed(6)} operation cost`,
      { task: entry.task, cost: entry.cost, category: group }
    );
  }
  invalidateWorld() {
    this.worldVersion++;
    this.memo.clear();
    this.verified.clear();
    for (const artifact of this.artifacts.values()) artifact.evidence = [];
  }
  toolResult(task, memo, revision) {
    // The tool has already completed. A post-tool hook can suppress or redact
    // its output, but cannot roll back a mutation that has taken effect.
    const sourceChanged = revision !== this.worldVersion;
    if (!task.readOnly) {
      this.journal.set(task.id, { status: 'committed', executions: 1 });
      this.invalidateWorld();
    }
    const transformed = this.runHooks(task, 'afterTool', [
      this.block(
        'tool-result',
        task.tokens,
        task.evidence,
        [],
        false,
        labelsOf(task)
      ),
    ]);
    if (!transformed) return;
    const output = transformed[0];
    const effective = {
      ...task,
      tokens: output.tokens,
      evidence: output.evidence,
    };
    let artifact = memo && output.kind !== 'redacted' ? memo : null;
    if (!artifact) {
      artifact = artifactFor(effective, this.p);
      artifact.labels = output.labels;
      this.artifacts.set(task.id, artifact);
      if (task.readOnly && this.p.memoize)
        this.memo.set(this.memoKey(task), artifact);
    }
    if (sourceChanged) {
      artifact.evidence = [];
      this.memo.clear();
      this.finding(
        'stale-tool-result',
        `${task.id}: source changed while the tool was running`,
        task.id
      );
    }

    const shown = this.p.offload
      ? Math.min(this.p.preview, artifact.size)
      : artifact.size;
    const visible = artifact.facts
      .filter(f => f.position < shown)
      .map(f => f.id);
    this.append(
      task.agent,
      this.block(
        'tool',
        shown + (this.p.offload ? 40 : 0),
        visible,
        [artifact.id],
        false,
        artifact.labels
      )
    );
    if (artifact.status !== 'complete')
      this.finding(
        'incomplete-artifact',
        `${artifact.id}: ${artifact.status}, ${artifact.saved}/${artifact.size} abstract units saved`,
        task.id
      );
    this.log(
      'tool',
      task.agent,
      `${task.id}: ${artifact.size} source → ${shown} inline; capture ${artifact.status}${memo ? ' (memo hit)' : ''}`,
      { task: task.id, artifact: artifact.id }
    );
  }
  interruptionAt(entry) {
    let first = Infinity;
    for (const id of new Set([entry.agent, entry.to])) {
      if (id === null) continue;
      for (const interval of this.agents.get(id).offline)
        if (
          interval.interrupt &&
          interval.from > entry.start &&
          interval.from >= this.time &&
          interval.from < entry.end
        )
          first = Math.min(first, interval.from);
    }
    return first;
  }
  interrupt(entry) {
    this.caches = this.caches.filter(
      c =>
        c.task !== entry.task ||
        c.start !== entry.start ||
        c.availableAt <= this.time
    );
    const task = this.tasks.get(entry.task);
    if (entry.kind === 'llm' || entry.kind === 'summary') this.charge(entry);
    else this.chargeService(entry);
    this.spans.push({
      ...entry,
      end: this.time,
      status: 'interrupted',
      blocks: undefined,
      plan: undefined,
    });
    this.log(
      'agent-interrupted',
      task.agent,
      `${task.id}: an agent disconnected before completion`,
      { task: task.id }
    );
    if (task.type === 'action' || (task.type === 'tool' && !task.readOnly)) {
      this.recordUnknownMutation(task);
      return;
    }
    task.interruptions = (task.interruptions ?? 0) + 1;
    if (task.interruptions > this.p.retries) {
      this.refuse(
        task,
        'retry-exhausted',
        `${task.id}: interruption retry allowance exhausted`
      );
      return;
    }
    if (entry.kind === 'summary') task.maintained = false;
    task.status = 'pending';
    task.readyAt = this.time + this.p.backoff;
    this.metrics.retries++;
  }
  recordUnknownMutation(task) {
    this.journal.set(task.id, { status: 'unknown', executions: 1 });
    this.invalidateWorld();
    this.refuse(
      task,
      'unknown-outcome',
      `${task.id}: mutation may have executed; reconcile before retry`
    );
  }
  finish(entry) {
    const task = this.tasks.get(entry.task);
    const agent = this.agents.get(task.agent);
    const provider = entry.kind === 'llm' || entry.kind === 'summary';
    if (provider) this.charge(entry);
    else this.chargeService(entry);
    const failed = entry.kind !== 'summary' && task.attempts <= task.failures;
    this.spans.push({
      ...entry,
      status: failed ? 'retry' : 'done',
      blocks: undefined,
      plan: undefined,
    });
    if (failed) {
      if (
        task.failureMode === 'unknownOutcome' &&
        (task.type === 'action' || (task.type === 'tool' && !task.readOnly))
      ) {
        this.recordUnknownMutation(task);
        return;
      }
      this.append(task.agent, this.block('error', 100, [], [], true));
      if (task.attempts <= this.p.retries) {
        task.status = 'pending';
        task.readyAt = this.time + this.p.backoff * 2 ** (task.attempts - 1);
        this.metrics.retries++;
        this.log(
          'retry',
          task.agent,
          `${task.id}: retry ${task.attempts}, error kept in context`
        );
      } else
        this.refuse(
          task,
          'retry-exhausted',
          `${task.id}: retry allowance exhausted`
        );
      return;
    }
    if (entry.kind === 'summary') {
      this.applyCompaction(agent, entry.plan);
      const retained = Math.ceil(entry.reasoning * agent.reasoningRetention);
      if (retained)
        this.append(
          task.agent,
          this.block(
            'reasoning',
            retained,
            [],
            [],
            false,
            mergeLabels(entry.blocks)
          )
        );
      task.maintainedRevision = agent.contextRevision;
      task.status = 'pending';
      return;
    }
    task.status = 'done';
    switch (task.type) {
      case 'llm':
        this.append(
          task.agent,
          this.block(
            'assistant',
            task.output,
            [],
            [],
            false,
            mergeLabels(entry.blocks)
          )
        );
        if (entry.reasoning && agent.reasoningRetention)
          this.append(
            task.agent,
            this.block(
              'reasoning',
              Math.ceil(entry.reasoning * agent.reasoningRetention),
              [],
              [],
              false,
              mergeLabels(entry.blocks)
            )
          );
        if (
          !this.recordedInputs.has(task.id) &&
          this.p.cache !== 'off' &&
          this.p.cacheAvailable === 'completion'
        )
          this.warmCache(entry);
        break;
      case 'tool':
        this.toolResult(task, entry.memo, entry.revision);
        break;
      case 'message': {
        const from = this.runHooks(task, 'beforeHandoff', agent.blocks);
        if (!from) break;
        const facts = union(from.flatMap(b => b.evidence));
        const refs = union(from.flatMap(b => b.refs));
        const tokens =
          task.mode === 'full'
            ? total(from.filter(b => !b.pinned))
            : task.tokens;
        const retained =
          task.mode === 'summary'
            ? facts.slice(0, Math.floor(facts.length * this.p.retention))
            : task.mode === 'full'
              ? facts
              : [];
        const block = this.block(
          'message',
          tokens,
          retained,
          refs,
          false,
          mergeLabels(from)
        );
        if (task.buffered) {
          task.messageBlock = block;
          task.messageOrder = this.events.length;
          if (task.deliveryTtl !== undefined)
            task.messageExpiresAt = this.time + task.deliveryTtl;
          task.status = 'pending';
          this.log(
            'message-persisted',
            task.agent,
            `Queued ${task.id} for ${task.to}`,
            { task: task.id }
          );
          return;
        }
        this.deliverMessage(task, block);
        break;
      }
      case 'verify': {
        const refs = union(agent.blocks.flatMap(b => b.refs));
        const available = new Set(
          refs.flatMap(ref => this.artifacts.get(ref)?.evidence ?? [])
        );
        const required = union(task.requires);
        const missing = required.filter(id => !available.has(id));
        const found = required.filter(id => available.has(id));
        this.append(
          task.agent,
          this.block(
            'verification',
            task.reportTokens,
            found,
            refs,
            false,
            mergeLabels(refs.map(ref => this.artifacts.get(ref) ?? {}))
          )
        );
        for (const fact of found) this.verified.add(fact);
        if (missing.length)
          this.refuse(
            task,
            'unverified-evidence',
            `${task.id}: cannot recover ${missing.join(', ')}`
          );
        else
          this.log(
            'verified',
            task.agent,
            `${task.id}: ${found.length} primary facts checked`
          );
        break;
      }
      case 'checkpoint':
        this.checkpoint();
        break;
      case 'action':
        if (!this.journal.has(task.id)) {
          this.journal.set(task.id, { status: 'committed', executions: 1 });
          this.metrics.actions++;
        }
        this.log(
          'action',
          task.agent,
          `${task.id}: committed; idempotent replay key retained`
        );
        this.runHooks(task, 'afterTool', [
          {
            key: task.id,
            tokens: 0,
            evidence: [],
            refs: [],
            labels: labelsOf(task),
          },
        ]);
        break;
      case 'ack':
        if (task.receiptRecoveryDelay && !task.receiptCommitted) {
          task.receiptCommitted = true;
          task.status = 'pending';
          task.readyAt = this.time + task.receiptRecoveryDelay;
          this.log(
            'ack-receipt-lost',
            task.agent,
            `${task.id}: handling committed but receipt was lost`,
            { task: task.id }
          );
          return;
        }
        if (task.receiptCommitted)
          this.log(
            'ack-reconciled',
            task.agent,
            `${task.id}: recovered committed receipt`,
            { task: task.id }
          );
        for (const dep of task.after) {
          const record = this.journal.get(dep);
          if (record && record.status !== 'unknown')
            record.status = 'acknowledged';
        }
        for (const id of task.acknowledges ?? []) {
          const delivery = this.deliveries.get(id);
          if (delivery && !delivery.acknowledged) {
            delivery.acknowledged = true;
            delivery.status = delivery.replied
              ? 'acknowledged-and-replied'
              : 'acknowledged';
          }
        }
        break;
      case 'memoryWrite': {
        const existing = this.memory.get(this.memoryKey(task));
        const version = existing?.version ?? 0;
        if (
          task.expectedMemoryVersion !== undefined &&
          task.expectedMemoryVersion !== version
        ) {
          this.refuse(
            task,
            'memory-write-conflict',
            `${task.memoryKey}: expected version ${task.expectedMemoryVersion}, observed ${version}; re-read before writing`
          );
          break;
        }
        if (
          existing &&
          existing.owner !== task.agent &&
          task.expectedMemoryVersion === undefined
        )
          this.finding(
            'unguarded-memory-overwrite',
            `${task.memoryKey}: shared record overwritten without a version precondition`,
            task.id
          );
        this.memory.set(this.memoryKey(task), {
          key: task.memoryKey,
          visibility: task.memoryScope,
          owner: task.agent,
          version: version + 1,
          scope: agent.scope,
          labels: mergeLabels([...agent.blocks, { labels: labelsOf(task) }]),
          tokens: task.tokens,
          time: this.time,
          revision: entry.revision,
        });
        this.runHooks(task, 'afterTool', [
          {
            key: task.id,
            tokens: 0,
            evidence: [],
            refs: [],
            labels: mergeLabels([...agent.blocks, { labels: labelsOf(task) }]),
          },
        ]);
        this.log(
          'memory-write',
          task.agent,
          `${task.memoryKey}: ${task.tokens} units stored; recall remains a lead`
        );
        break;
      }
      case 'memoryRead': {
        const record = entry.memoryRecord;
        const valid =
          record &&
          record.revision === this.worldVersion &&
          this.time - record.time < this.p.memoryTtl;
        if (valid) this.metrics.memoryHits++;
        const result = this.runHooks(task, 'afterTool', [
          this.block(
            'memory',
            valid ? entry.memoryTokens : 0,
            [],
            [],
            false,
            valid ? record.labels : labelsOf(task)
          ),
        ]);
        if (valid && result) this.append(task.agent, result[0]);
        this.log(
          valid ? 'memory-hit' : 'memory-miss',
          task.agent,
          `${task.memoryKey}: ${valid ? `${entry.memoryTokens} tokens recalled` : 'missing, expired, or stale'}; lookup billed`
        );
        break;
      }
      case 'user':
      case 'load':
      case 'memory': {
        const block = this.block(
          task.type,
          task.tokens,
          [],
          [],
          task.type === 'user',
          labelsOf(task)
        );
        const result =
          task.type === 'memory'
            ? this.runHooks(task, 'afterTool', [block])
            : [block];
        if (result) this.append(task.agent, result[0]);
        this.log(
          task.type,
          task.agent,
          `${task.id}: ${result ? `appended ${result[0].tokens} tokens` : 'result denied'}${task.type === 'memory' ? '; recalled claims remain unverified' : ''}`
        );
        break;
      }
      case 'cache':
        if (task.operation === 'evict') this.expireCache();
        else {
          const layers = agent.blocks.filter(b =>
            task.operation === 'prefix'
              ? ['prefix', 'system', 'tools'].includes(b.kind)
              : b.kind === task.operation
          );
          for (const layer of layers)
            layer.key = `${layer.kind}-edit-${++this.sequence}`;
          if (layers.length) agent.contextRevision++;
          this.log(
            'prefix-edit',
            task.agent,
            'Prefix identity changed; old cache lineage cannot match'
          );
        }
        break;
      case 'world':
        this.invalidateWorld();
        this.log(
          'world-change',
          task.agent,
          'Source revision changed; memo and verified facts invalidated; old artifacts are stale'
        );
        break;
      case 'wait':
        break;
    }
    this.log('finish', task.agent, `${task.type}: ${task.id}`, {
      task: task.id,
    });
  }
  deliverMessage(task, block) {
    this.metrics.handoffTokens += block.tokens;
    this.append(task.to, block);
    if (task.requiresAck || task.replyRequired)
      this.deliveries.set(task.id, {
        message: task.id,
        from: task.agent,
        to: task.to,
        requiresAck: task.requiresAck,
        replyRequired: task.replyRequired,
        status: 'pending',
        acknowledged: false,
        replied: false,
        replyOutcome: null,
      });
    if (task.replyTo) {
      const delivery = this.deliveries.get(task.replyTo);
      if (delivery) {
        delivery.replied = true;
        delivery.status = delivery.acknowledged
          ? 'acknowledged-and-replied'
          : 'replied';
        delivery.replyOutcome = task.replyOutcome;
        delivery.replyMessage = task.id;
      }
    }
    this.log(
      'handoff',
      task.agent,
      `${task.agent} → ${task.to}: ${block.tokens} tokens, ${block.refs.length} locators, ${task.mode}`,
      { to: task.to, task: task.id }
    );
  }
  propagate() {
    const failed = [...this.tasks.values()].filter(t =>
      ['blocked', 'skipped', 'cancelled'].includes(t.status)
    );
    for (let index = 0; index < failed.length; index++)
      for (const id of this.dependents.get(failed[index].id) ?? []) {
        const task = this.tasks.get(id);
        if (task.status !== 'pending') continue;
        task.status = 'skipped';
        task.reason = 'Dependency did not complete';
        failed.push(task);
      }
    for (const id of this.poolLeases.keys()) this.poolAvailable(id);
  }
  orderedReadyTasks() {
    const ready = [];
    for (const id of this.taskOrder) {
      const task = this.tasks.get(id);
      if (
        task.status === 'pending' &&
        task.readyAt <= this.time &&
        task.after.every(dep => this.tasks.get(dep).status === 'done')
      ) {
        task.eligibleSince ??= this.time;
        ready.push(task);
      }
    }
    const aged = task =>
      this.p.priorityAgingMs > 0 &&
      this.time - task.eligibleSince >= this.p.priorityAgingMs;
    const affinity = new Map();
    if (this.p.scheduler === 'cacheAffinity') {
      for (const task of ready) {
        if (
          task.type !== 'llm' ||
          task.agentPool ||
          this.recordedInputs.has(task.id)
        )
          continue;
        const agent = this.agents.get(task.agent);
        affinity.set(
          task.id,
          cacheRead(
            this.caches,
            this.cacheKey(agent),
            agent.blocks,
            this.time,
            this.p
          )
        );
      }
    }
    ready.sort(
      (a, b) =>
        Number(b.type === 'user') - Number(a.type === 'user') ||
        Number(aged(b)) - Number(aged(a)) ||
        (aged(a) && aged(b) ? a.eligibleSince - b.eligibleSince : 0) ||
        b.priority - a.priority ||
        (affinity.get(b.id) ?? 0) - (affinity.get(a.id) ?? 0) ||
        (this.taskRanks.get(a.id) ?? this.taskOrder.length) -
          (this.taskRanks.get(b.id) ?? this.taskOrder.length)
    );
    return ready;
  }
  step() {
    if (this.status !== 'ready') return false;
    if (this.events.length >= this.p.maxEvents) {
      this.stop('event-limit');
      return false;
    }
    this.propagate();
    this.nextReconnect = Infinity;
    let started = false;
    const queuedMessages = [...this.tasks.values()]
      .filter(task => task.status === 'pending' && task.messageBlock)
      .sort((a, b) => a.messageOrder - b.messageOrder);
    let nextExpiry = Infinity;
    for (const task of queuedMessages) {
      if (
        task.messageExpiresAt !== undefined &&
        task.messageExpiresAt <= this.time
      ) {
        delete task.messageBlock;
        this.refuse(
          task,
          'message-expired',
          `${task.id}: recipient did not admit the message before expiry`
        );
      } else {
        started = this.start(task) || started;
        if (task.status === 'pending')
          nextExpiry = Math.min(nextExpiry, task.messageExpiresAt ?? Infinity);
      }
    }
    if (this.p.priorityAgingMs > 0 || this.p.scheduler === 'cacheAffinity') {
      for (const task of this.orderedReadyTasks())
        started = this.start(task) || started;
    } else {
      for (const id of this.taskOrder) {
        const task = this.tasks.get(id);
        if (
          task.status === 'pending' &&
          task.readyAt <= this.time &&
          task.after.every(dep => this.tasks.get(dep).status === 'done')
        )
          started = this.start(task) || started;
      }
    }
    if (this.active.length) {
      const future = [...this.tasks.values()]
        .filter(
          t =>
            t.status === 'pending' &&
            t.readyAt > this.time &&
            t.after.every(id => this.tasks.get(id).status === 'done')
        )
        .map(t => t.readyAt);
      const boundaries = this.active.map(entry =>
        Math.min(entry.end, this.interruptionAt(entry))
      );
      const next = Math.min(
        nextExpiry,
        this.nextReconnect,
        ...boundaries,
        ...future
      );
      if (next > this.p.maxTime) {
        this.stop('time-limit');
        return false;
      }
      this.time = next;
      const atBoundary = this.active.filter(
        (_, index) => boundaries[index] === next
      );
      this.active = this.active.filter(
        (_, index) => boundaries[index] !== next
      );
      for (const entry of atBoundary)
        if (entry.end === next) this.finish(entry);
        else this.interrupt(entry);
      return true;
    }
    this.propagate();
    const pending = [...this.tasks.values()].filter(
      t => t.status === 'pending'
    );
    const nextReady = Math.min(
      nextExpiry,
      this.nextReconnect,
      ...pending
        .filter(
          t =>
            t.readyAt > this.time &&
            t.after.every(id => this.tasks.get(id).status === 'done')
        )
        .map(t => t.readyAt)
    );
    if (Number.isFinite(nextReady) && nextReady <= this.p.maxTime) {
      this.time = nextReady;
      this.log('wait', null, 'Advanced to next scheduled admission boundary');
      return true;
    }
    if (nextReady > this.p.maxTime && Number.isFinite(nextReady)) {
      this.stop('time-limit');
      return false;
    }
    const tasksDone = [...this.tasks.values()].every(t => t.status === 'done');
    const unfinished = [...this.tasks.values()].some(t =>
      ['pending', 'running'].includes(t.status)
    );
    const missing = this.flow.nodes
      .flatMap(n => n.requires)
      .filter(id => !this.verified.has(id));
    if (tasksDone && missing.length)
      this.finding(
        'stale-verification',
        `Completed task checks no longer establish: ${union(missing).join(', ')}`
      );
    const deliveriesPending = [...this.deliveries.values()].some(
      delivery =>
        (delivery.requiresAck && !delivery.acknowledged) ||
        (delivery.replyRequired && !delivery.replied)
    );
    const allDone = tasksDone && !missing.length && !deliveriesPending;
    if (!unfinished && tasksDone && !missing.length && deliveriesPending) {
      this.settleFlow();
      return started;
    }
    this.status = allDone
      ? 'complete'
      : pending.some(t => t.type === 'action' && !t.approved)
        ? 'approval'
        : 'blocked';
    if (allDone)
      this.log(
        'settle',
        null,
        `Flow complete; ${this.verified.size} synthetic facts verified`
      );
    else
      this.log(
        'settle',
        null,
        `Flow ${this.status}; inspect blocked tasks and findings`
      );
    return started;
  }
  run() {
    while (this.status === 'ready') this.step();
    return this;
  }
  settleFlow() {
    const incomplete = [...this.deliveries.values()].filter(
      delivery =>
        (delivery.requiresAck && !delivery.acknowledged) ||
        (delivery.replyRequired && !delivery.replied)
    );
    if (incomplete.length) {
      for (const delivery of incomplete)
        this.finding(
          delivery.replyRequired && !delivery.replied
            ? 'unanswered-request'
            : 'unacknowledged-delivery',
          `${delivery.message}: required ${delivery.replyRequired && !delivery.replied ? 'reply' : 'acknowledgement'} from ${delivery.to} is missing`,
          delivery.message
        );
      this.status = 'blocked';
      this.log(
        'delivery-incomplete',
        null,
        `${incomplete.length} required message outcome(s) remain pending`
      );
      return;
    }
    this.status = 'complete';
    this.log(
      'complete',
      null,
      `Flow complete; ${this.verified.size} synthetic facts verified`
    );
  }
  checkpoint() {
    if (this.active.length) {
      this.log(
        'checkpoint-refused',
        null,
        'Wait for a quiescent boundary before checkpointing'
      );
      return false;
    }
    this.snapshot = copy({
      worldVersion: this.worldVersion,
      tasks: [...this.tasks],
      agents: [...this.agents],
      verified: [...this.verified],
      deliveries: [...this.deliveries],
      poolLeases: [...this.poolLeases],
    });
    this.log(
      'checkpoint',
      null,
      'Quiescent snapshot saved; spend, artifacts and action journal are separate'
    );
    return true;
  }
  crash() {
    if (
      this.status === 'crashed' ||
      this.status === 'complete' ||
      this.status === 'cancelled'
    )
      return;
    for (const entry of this.active) {
      if (entry.kind === 'llm' || entry.kind === 'summary') this.charge(entry);
      else this.chargeService(entry);
      this.spans.push({
        ...entry,
        end: this.time,
        status: 'crashed',
        blocks: undefined,
        plan: undefined,
      });
    }
    this.active = [];
    if (this.p.resumeCache === 'cold') this.caches = [];
    this.memo.clear();
    this.poolLeases.clear();
    this.hookReceipts.clear();
    for (const agent of this.agents.values()) agent.blocks = [];
    this.status = 'crashed';
    this.log(
      'crash',
      null,
      'Volatile contexts lost. Outstanding model calls conservatively billed at declared output.'
    );
  }
  resume() {
    if (this.status !== 'crashed') return false;
    if (!this.snapshot) {
      this.log('resume-refused', null, 'No checkpoint available');
      return false;
    }
    const snap = copy(this.snapshot);
    this.tasks = new Map(snap.tasks);
    this.deliveries = new Map(snap.deliveries);
    this.poolLeases = new Map(snap.poolLeases);
    this.agents = new Map(snap.agents);
    for (const agent of this.agents.values())
      agent.grants = [...this.authority.get(agent.id)];
    this.verified = new Set(
      snap.worldVersion === this.worldVersion ? snap.verified : []
    );
    if (snap.worldVersion !== this.worldVersion)
      this.log(
        'resume-drift',
        null,
        'Source revision changed since checkpoint; old verification is invalid'
      );
    for (const task of this.tasks.values()) {
      const record = this.journal.get(task.id);
      if (!record) continue;
      if (record.status === 'unknown') {
        this.refuse(
          task,
          'unknown-outcome',
          `${task.id}: prior mutation outcome is unknown; reconcile before retry`
        );
      } else if (task.type === 'action') {
        task.status = 'done';
      } else if (task.type === 'tool' && task.status === 'pending') {
        this.refuse(
          task,
          'mutation-replay-refused',
          `${task.id}: mutation committed after checkpoint; reconcile its output before retry`
        );
      }
    }
    this.status = 'ready';
    this.log(
      'resume',
      null,
      `State restored; committed actions reconciled; provider cache ${this.p.resumeCache}; billed cost retained`
    );
    return true;
  }
  stop(reason = 'cancelled') {
    for (const entry of this.active) {
      if (entry.kind === 'llm' || entry.kind === 'summary') this.charge(entry);
      else this.chargeService(entry);
      this.spans.push({
        ...entry,
        end: this.time,
        status: 'cancelled',
        blocks: undefined,
        plan: undefined,
      });
    }
    this.active = [];
    for (const task of this.tasks.values())
      if (['pending', 'running'].includes(task.status))
        task.status = 'cancelled';
    this.poolLeases.clear();
    this.status = reason === 'cancelled' ? 'cancelled' : 'blocked';
    if (reason !== 'cancelled')
      this.finding(reason, `Hard ${reason} stopped the flow`);
    this.log(
      'stop',
      null,
      `${reason}: pending work stopped; committed effects not rolled back`
    );
  }
  steer(id, tokens = 120) {
    if (this.status === 'crashed' || this.busy(id)) return false;
    if (
      !this.agents.has(id) ||
      !Number.isInteger(tokens) ||
      tokens < 0 ||
      tokens > 10000
    )
      throw new Error('Invalid steering');
    this.append(id, this.block('steering', tokens, [], [], true));
    this.log('steer', id, `${tokens} tokens appended at a safe boundary`);
    return true;
  }
  approve() {
    for (const task of this.tasks.values())
      if (task.type === 'action') task.approved = true;
    if (this.status === 'approval') this.status = 'ready';
  }
  expireCache() {
    this.caches = [];
    this.log(
      'cache-expired',
      null,
      'Injected cache eviction; context occupancy unchanged'
    );
  }
  export() {
    for (const id of this.poolLeases.keys()) this.poolAvailable(id);
    return copy({
      version: 1,
      flow: this.flow,
      time: this.time,
      status: this.status,
      metrics: this.metrics,
      findings: this.findings,
      agents: [...this.agents.values()],
      tasks: [...this.tasks.values()],
      events: this.events,
      spans: this.spans,
      artifacts: [...this.artifacts.values()],
      journal: [...this.journal],
      deliveries: [...this.deliveries.values()],
      memory: [...this.memory.values()],
      poolLeases: [...this.poolLeases],
      contextSampling: this.contextSampling,
      contextSamples: this.contextSamples,
      verified: [...this.verified],
    });
  }
}
