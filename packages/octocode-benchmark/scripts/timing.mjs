// Timestamp the host events from one researcher. No transcript text goes
// into the profile. Overlapping shell or MCP actions count once in wall time.

export function timing() {
  const open = new Map();
  const durationsMs = [];
  let beforeFirstMs = null,
    actionMs = 0,
    windowStart,
    turnEnd,
    reconnects = 0,
    rateLimits = 0;
  return {
    record({ type, item, message }, ms) {
      if (type === 'error') {
        reconnects++;
        if (/\b429\b|rate limit|too many requests/i.test(message)) rateLimits++;
      }
      if (type === 'turn.completed') turnEnd = ms;
      if (!['command_execution', 'mcp_tool_call'].includes(item?.type)) return;
      if (type === 'item.started') {
        if (open.has(item.id)) throw Error('Duplicate action start');
        if (!open.size) windowStart = ms;
        beforeFirstMs ??= ms;
        open.set(item.id, { start: ms, index: durationsMs.length });
        durationsMs.push(null);
      } else if (type === 'item.completed') {
        const entry = open.get(item.id);
        if (!entry) throw Error('Missing action start');
        durationsMs[entry.index] = ms - entry.start;
        open.delete(item.id);
        if (!open.size) actionMs += ms - windowStart;
      }
    },
    finish(wallMs) {
      if (open.size || turnEnd === undefined)
        throw Error('Incomplete timed turn');
      return {
        wallMs,
        beforeFirstMs,
        actionMs,
        postTurnMs: wallMs - turnEnd,
        durationsMs,
        reconnects,
        rateLimits,
      };
    },
  };
}
