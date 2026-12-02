export const total = blocks => blocks.reduce((n, b) => n + b.tokens, 0);
export const union = items => [...new Set(items)];
export function commonPrefixTokens(left, right) {
  let tokens = 0;
  for (let i = 0; i < left.length && i < right.length; i++) {
    if (left[i].key !== right[i].key || left[i].tokens !== right[i].tokens)
      break;
    tokens += left[i].tokens;
  }
  return tokens;
}
export function cacheRead(entries, key, blocks, time, policy) {
  if (policy.cache === 'off') return 0;
  let best = 0;
  for (const entry of entries) {
    if (
      entry.key !== key ||
      time < (entry.availableAt ?? 0) ||
      time - entry.time >= policy.cacheTtl
    )
      continue;
    const tokens = commonPrefixTokens(blocks, entry.blocks);
    best = Math.max(best, tokens);
  }
  return best >= policy.cacheFloor ? best : 0;
}
export function price(input, hit, output, p, writes = 0) {
  return (
    ((input - hit) * p.inputPrice +
      writes * p.inputPrice * (p.cacheWriteMultiplier - 1) +
      hit * p.cachedPrice +
      output * p.outputPrice) /
    1000000
  );
}
export function artifactFor(task, p) {
  const size = task.tokens,
    saved = p.captureFailure
      ? 0
      : p.artifactCap === 0
        ? size
        : Math.min(size, p.artifactCap);
  const head = Math.floor(saved / 2),
    tail = saved - head;
  const facts = task.evidence.map((id, i) => ({
    id,
    position: Math.floor((size * (i + 1)) / (task.evidence.length + 1)),
  }));
  return {
    id: task.id,
    size,
    saved,
    status: p.captureFailure
      ? 'failed'
      : saved < size
        ? 'truncated'
        : 'complete',
    evidence: facts
      .filter(
        f =>
          !p.captureFailure &&
          f.position < size &&
          (saved === size || f.position < head || f.position >= size - tail)
      )
      .map(f => f.id),
    facts,
  };
}
export function compactPlan(blocks, p) {
  if (p.compact === 'off') return null;
  if (p.compact === 'mask') {
    const eligible = blocks.filter(b => b.kind === 'tool' && b.tokens > 80);
    return eligible.length
      ? {
          kind: 'mask',
          ids: eligible.map(b => b.key),
          saved: eligible.reduce((n, b) => n + b.tokens - 80, 0),
        }
      : null;
  }
  const cut = Math.max(0, blocks.length - p.keepTail);
  const old = blocks.slice(0, cut).filter(b => !b.pinned);
  const output = Math.max(120, Math.ceil(total(old) * p.summaryRatio));
  if (!old.length || output >= total(old)) return null;
  return {
    kind: 'summary',
    ids: old.map(b => b.key),
    input: total(old) + total(blocks.filter(b => b.pinned)),
    output,
    facts: union(old.flatMap(b => b.evidence)),
    refs: union(old.flatMap(b => b.refs)),
    saved: total(old) - output,
  };
}
