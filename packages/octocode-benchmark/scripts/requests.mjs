// Extract only counters, never retain Codex's private rollout or its prompts.

export function requestUsage(events, model) {
  if (model) {
    const turns = events.filter(e => e.type === 'turn_context');
    if (!turns.length || turns.some(e => e.payload.model !== model))
      throw Error(`Missing or inconsistent session model for ${model}`);
  }
  const rows = [];
  let input = 0,
    cached = 0,
    output = 0;
  for (const { type, payload } of events) {
    if (
      type === 'response_item' &&
      payload.type === 'message' &&
      payload.role !== 'assistant' &&
      payload.content?.some(c =>
        /^# AGENTS\.md instructions for |^<INSTRUCTIONS>|octocode-dev\/SKILL\.md/m.test(
          c.text
        )
      )
    ) {
      throw Error('Unexpected workspace instructions in isolated run');
    }
    if (type !== 'event_msg' || payload.type !== 'token_count' || !payload.info)
      continue;
    const { last_token_usage: last, total_token_usage: total } = payload.info;
    if (
      total.input_tokens === input &&
      total.cached_input_tokens === cached &&
      total.output_tokens === output
    )
      continue;
    const row = { input: last.input_tokens, cached: last.cached_input_tokens };
    row.output = last.output_tokens;
    if (
      !Object.values(row).every(n => Number.isSafeInteger(n) && n >= 0) ||
      row.cached > row.input
    )
      throw Error('Invalid request counters');
    input += row.input;
    cached += row.cached;
    output += row.output;
    if (
      input !== total.input_tokens ||
      cached !== total.cached_input_tokens ||
      output !== total.output_tokens
    )
      throw Error('Incomplete request history');
    rows.push(row);
  }
  if (!rows.length) throw Error('Missing request usage');
  return rows;
}

// Codex may list tools inside a JS call, before any public MCP action.
// Measure the whole visible response (which may also include other work).
// Missing responses remain unknown. Counts exclude hidden reasoning.
export function discoverySizes(events) {
  const sizes = new Map();
  for (const { type, payload } of events) {
    if (type !== 'response_item' || !payload.call_id) continue;
    if (
      payload.type === 'custom_tool_call' &&
      payload.name === 'exec' &&
      /\bALL_TOOLS\b/.test(payload.input)
    )
      sizes.set(payload.call_id, null);
    if (
      payload.type === 'custom_tool_call_output' &&
      sizes.has(payload.call_id)
    ) {
      const parts = Array.isArray(payload.output)
        ? payload.output.map(part => part?.text)
        : [payload.output];
      if (parts.every(part => typeof part === 'string'))
        sizes.set(payload.call_id, Array.from(parts.join('')).length);
    }
  }
  return [...sizes.values()];
}
