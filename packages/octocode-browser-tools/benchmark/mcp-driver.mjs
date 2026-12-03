#!/usr/bin/env node
// Live stdio MCP JSON-RPC harness + exact token/byte/latency ledger for paired browser benchmarks.
// Supports both `@playwright/mcp` and `@octocodeai/octocode-browser-tools` (unified `--mcp`).
//
// Commands:
//   surface --arm <playwright|octocode>
//   proxy   --arm <playwright|octocode> --dir <sessionDir>
//   daemon  --arm <playwright|octocode> --dir <sessionDir> [--port <cdpPort>]
//   tools   --dir <sessionDir>
//   call    --dir <sessionDir> --tool <name> [--args '<json>' | --args-file <path>]
//   stop    --dir <sessionDir>
//   tally   --dir <sessionDir> [--prompt-chars <n>] [--answer-chars <n>]
import { spawn } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import {
  appendFileSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const BENCH_DIR = dirname(fileURLToPath(import.meta.url));
const PKG_ROOT = resolve(BENCH_DIR, '..');
const REPO_ROOT = resolve(PKG_ROOT, '../..');

function writeOut(line) {
  process.stdout.write(`${line}\n`);
}

function writeErr(line) {
  process.stderr.write(`${line}\n`);
}

function getArg(args, name, fallback = '') {
  const i = args.indexOf(name);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
}

function codePoints(str) {
  return Array.from(String(str ?? '')).length;
}

function estTokens(chars) {
  return Math.ceil(chars / 4);
}

function findCachedPlaywrightMcpCli() {
  if (
    process.env.PLAYWRIGHT_MCP_CLI &&
    existsSync(process.env.PLAYWRIGHT_MCP_CLI)
  ) {
    return process.env.PLAYWRIGHT_MCP_CLI;
  }
  const npxDir = join(homedir(), '.npm/_npx');
  if (!existsSync(npxDir)) return '';
  for (const entry of readdirSync(npxDir)) {
    const candidate = join(
      npxDir,
      entry,
      'node_modules/@playwright/mcp/cli.js'
    );
    if (existsSync(candidate)) return candidate;
  }
  return '';
}

function spawnSpecForArm(arm, sessionDir) {
  const outDir = join(sessionDir, 'artifacts');
  const octoHome = join(sessionDir, '.octocode-home');
  mkdirSync(outDir, { recursive: true, mode: 0o700 });
  mkdirSync(octoHome, { recursive: true, mode: 0o700 });
  if (arm === 'playwright') {
    const cachedCli = findCachedPlaywrightMcpCli();
    const tailArgs = ['--headless', '--isolated', '--output-dir', outDir];
    return cachedCli
      ? {
          command: process.execPath,
          args: [cachedCli, ...tailArgs],
          cwd: sessionDir,
          env: { ...process.env },
        }
      : {
          command: 'npx',
          args: ['-y', '@playwright/mcp@0.0.86', ...tailArgs],
          cwd: sessionDir,
          env: { ...process.env },
        };
  }
  return {
    command: process.execPath,
    args: [join(PKG_ROOT, 'bin/octocode-browser-tools.mjs'), '--mcp'],
    cwd: sessionDir,
    env: { ...process.env, OCTOCODE_HOME: octoHome },
  };
}

class StdioMcpClient {
  constructor(spec) {
    this.child = spawn(spec.command, spec.args, {
      cwd: spec.cwd,
      env: spec.env,
      stdio: ['pipe', 'pipe', 'pipe'],
    });
    this.nextId = 1;
    this.pending = new Map();
    this.buf = '';
    this.stderr = '';

    this.child.stdout.setEncoding('utf8');
    this.child.stdout.on('data', chunk => {
      this.buf += chunk;
      let nl;
      while ((nl = this.buf.indexOf('\n')) >= 0) {
        const line = this.buf.slice(0, nl).trim();
        this.buf = this.buf.slice(nl + 1);
        if (!line) continue;
        try {
          const msg = JSON.parse(line);
          if (msg.id !== undefined && this.pending.has(msg.id)) {
            const p = this.pending.get(msg.id);
            this.pending.delete(msg.id);
            if (msg.error) {
              p.reject(
                new Error(msg.error.message || JSON.stringify(msg.error))
              );
            } else {
              p.resolve(msg.result);
            }
          }
        } catch {
          // Ignore non-JSON diagnostic lines.
        }
      }
    });
    this.child.stderr.setEncoding('utf8');
    this.child.stderr.on('data', chunk => {
      this.stderr += chunk;
      if (this.stderr.length > 16384) {
        this.stderr = this.stderr.slice(-16384);
      }
    });
    this.child.on('exit', code => {
      for (const [, p] of this.pending) {
        p.reject(new Error(`MCP server exited (${code}): ${this.stderr}`));
      }
      this.pending.clear();
    });
  }

  request(method, params = {}, timeoutMs = 90000) {
    const id = this.nextId++;
    return new Promise((resolveReq, rejectReq) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        rejectReq(new Error(`MCP timeout (${timeoutMs}ms) on ${method}`));
      }, timeoutMs);
      this.pending.set(id, {
        resolve: val => {
          clearTimeout(timer);
          resolveReq(val);
        },
        reject: err => {
          clearTimeout(timer);
          rejectReq(err);
        },
      });
      this.child.stdin.write(
        `${JSON.stringify({ jsonrpc: '2.0', id, method, params })}\n`
      );
    });
  }

  notify(method, params = {}) {
    this.child.stdin.write(
      `${JSON.stringify({ jsonrpc: '2.0', method, params })}\n`
    );
  }

  async initialize() {
    const init = await this.request('initialize', {
      protocolVersion: '2025-03-26',
      capabilities: {},
      clientInfo: { name: 'octocode-bench', version: '1.0.0' },
    });
    this.notify('notifications/initialized', {});
    const listed = await this.request('tools/list', {});
    return {
      serverInfo: init?.serverInfo ?? {},
      instructions: String(init?.instructions ?? ''),
      tools: Array.isArray(listed?.tools) ? listed.tools : [],
    };
  }

  async close() {
    try {
      this.child.stdin.end();
      this.child.kill('SIGTERM');
    } catch {
      // Ignore.
    }
    await new Promise(r => {
      const t = setTimeout(() => {
        try {
          this.child.kill('SIGKILL');
        } catch {
          // Child already exited.
        }
        r();
      }, 1500);
      this.child.once('exit', () => {
        clearTimeout(t);
        r();
      });
    });
  }
}

function computeSurfaceStats(surface) {
  const instructionsJson = surface.instructions || '';
  const toolsJson = JSON.stringify(surface.tools);
  const instructionChars = codePoints(instructionsJson);
  const schemaChars = codePoints(toolsJson);
  const totalChars = instructionChars + schemaChars;
  return {
    serverInfo: surface.serverInfo,
    toolCount: surface.tools.length,
    toolNames: surface.tools.map(t => t.name),
    instructionChars,
    instructionBytes: Buffer.byteLength(instructionsJson, 'utf8'),
    instructionTokensEst: estTokens(instructionChars),
    schemaChars,
    schemaBytes: Buffer.byteLength(toolsJson, 'utf8'),
    schemaTokensEst: estTokens(schemaChars),
    surfaceChars: totalChars,
    surfaceBytes:
      Buffer.byteLength(instructionsJson, 'utf8') +
      Buffer.byteLength(toolsJson, 'utf8'),
    surfaceTokensEst: estTokens(totalChars),
  };
}

function renderResultText(result) {
  if (!result || typeof result !== 'object') return JSON.stringify(result);
  if (Array.isArray(result.content)) {
    return result.content
      .map(block => {
        if (block.type === 'text') return String(block.text ?? '');
        if (block.type === 'image') {
          const len = String(block.data ?? '').length;
          return `[image mimeType=${block.mimeType ?? 'image/png'} base64Chars=${len}]`;
        }
        return JSON.stringify(block);
      })
      .join('\n');
  }
  return JSON.stringify(result);
}

async function cmdSurface(args) {
  const arm = getArg(args, '--arm', 'octocode');
  const tmp = join(
    REPO_ROOT,
    '.octocode/tmp/chrome-bench-surface',
    randomUUID()
  );
  mkdirSync(tmp, { recursive: true, mode: 0o700 });
  const client = new StdioMcpClient(spawnSpecForArm(arm, tmp));
  try {
    const surface = await client.initialize();
    writeOut(JSON.stringify({ arm, ...computeSurfaceStats(surface) }, null, 2));
  } finally {
    await client.close();
    rmSync(tmp, { recursive: true, force: true });
  }
}

function isolateOctocodeArgs(toolName, rawArgs, cdpPort) {
  if (!cdpPort) return rawArgs;
  const args = { ...(rawArgs ?? {}) };
  if (
    (toolName === 'open' ||
      toolName === 'tabs' ||
      toolName === 'cleanup' ||
      toolName === 'proxy') &&
    args.port === undefined
  ) {
    return { ...args, port: cdpPort };
  }
  if (
    (toolName === 'run' ||
      toolName === 'wait' ||
      toolName === 'flow' ||
      toolName === 'check' ||
      toolName === 'cdp' ||
      toolName === 'protocol' ||
      toolName === 'script') &&
    !(
      toolName === 'wait' &&
      args.ms !== undefined &&
      Object.keys(args).length === 1
    ) &&
    args.connection?.port === undefined
  ) {
    return {
      ...args,
      connection: { ...(args.connection ?? {}), port: cdpPort },
    };
  }
  return args;
}

async function cmdDaemon(args) {
  const arm = getArg(args, '--arm');
  const dir = resolve(getArg(args, '--dir'));
  const portArg = getArg(args, '--port');
  const cdpPort = arm === 'octocode' && portArg ? Number(portArg) : 0;
  if (!arm || !dir) {
    throw new Error('daemon requires --arm and --dir');
  }
  const reqDir = join(dir, 'requests');
  const resDir = join(dir, 'responses');
  mkdirSync(reqDir, { recursive: true, mode: 0o700 });
  mkdirSync(resDir, { recursive: true, mode: 0o700 });

  const client = new StdioMcpClient(spawnSpecForArm(arm, dir));
  const surface = await client.initialize();
  const stats = computeSurfaceStats(surface);
  writeFileSync(
    join(dir, 'surface.json'),
    JSON.stringify(
      {
        arm,
        ...stats,
        instructions: surface.instructions,
        tools: surface.tools,
      },
      null,
      2
    ),
    { mode: 0o600 }
  );
  writeFileSync(
    join(dir, 'daemon.json'),
    JSON.stringify({ pid: process.pid, arm, startedAt: Date.now() }),
    { mode: 0o600 }
  );
  const ledgerPath = join(dir, 'ledger.jsonl');
  if (!existsSync(ledgerPath)) writeFileSync(ledgerPath, '', { mode: 0o600 });

  let turn = 0;
  let busy = false;
  let stopping = false;

  const stopAll = async () => {
    if (stopping) return;
    stopping = true;
    await client.close();
    process.exit(0);
  };
  process.on('SIGTERM', () => void stopAll());
  process.on('SIGINT', () => void stopAll());

  const poll = async () => {
    if (busy || stopping) return;
    if (existsSync(join(dir, 'STOP'))) {
      await stopAll();
      return;
    }
    let files = [];
    try {
      files = readdirSync(reqDir)
        .filter(f => f.endsWith('.json'))
        .sort();
    } catch {
      return;
    }
    if (!files.length) return;
    busy = true;
    try {
      for (const f of files) {
        const reqPath = join(reqDir, f);
        let payload;
        try {
          payload = JSON.parse(readFileSync(reqPath, 'utf8'));
        } catch {
          rmSync(reqPath, { force: true });
          continue;
        }
        rmSync(reqPath, { force: true });
        turn++;
        const compactArgs = JSON.stringify(payload.arguments ?? {});
        const callEnvelope = JSON.stringify({
          name: payload.name,
          arguments: payload.arguments ?? {},
        });
        const t0 = Date.now();
        let rawResult;
        let isError = false;
        let renderedText = '';
        try {
          rawResult = await client.request('tools/call', {
            name: payload.name,
            arguments: isolateOctocodeArgs(
              payload.name,
              payload.arguments ?? {},
              cdpPort
            ),
          });
          isError = Boolean(rawResult?.isError);
          renderedText = renderResultText(rawResult);
        } catch (err) {
          isError = true;
          renderedText = `MCP_ERROR: ${err instanceof Error ? err.message : String(err)}`;
        }
        const elapsedMs = Date.now() - t0;
        const rawWireOut = rawResult ? JSON.stringify(rawResult) : renderedText;
        const row = {
          turn,
          id: payload.id,
          tool: payload.name,
          isError,
          elapsedMs,
          argChars: codePoints(compactArgs),
          argBytes: Buffer.byteLength(compactArgs, 'utf8'),
          callChars: codePoints(callEnvelope),
          resultTextChars: codePoints(renderedText),
          resultTextBytes: Buffer.byteLength(renderedText, 'utf8'),
          resultWireChars: codePoints(rawWireOut),
          resultWireBytes: Buffer.byteLength(rawWireOut, 'utf8'),
          timestamp: new Date().toISOString(),
        };
        appendFileSync(ledgerPath, `${JSON.stringify(row)}\n`);
        const tmpRes = join(resDir, `.tmp-${payload.id}.json`);
        const finalRes = join(resDir, `${payload.id}.json`);
        writeFileSync(
          tmpRes,
          JSON.stringify({
            id: payload.id,
            turn,
            isError,
            elapsedMs,
            text: renderedText,
          }),
          { mode: 0o600 }
        );
        renameSync(tmpRes, finalRes);
      }
    } finally {
      busy = false;
    }
  };

  setInterval(() => void poll(), 20);
  writeOut(
    JSON.stringify({
      status: 'DAEMON_READY',
      pid: process.pid,
      arm,
      dir,
      toolCount: stats.toolCount,
      surfaceTokensEst: stats.surfaceTokensEst,
    })
  );
}

function cmdTools(args) {
  const dir = resolve(getArg(args, '--dir'));
  const nameFilter = getArg(args, '--tool');
  const surface = JSON.parse(readFileSync(join(dir, 'surface.json'), 'utf8'));
  writeOut(`=== MCP Server: ${surface.arm} (${surface.toolCount} tools) ===`);
  if (!nameFilter && surface.instructions) {
    writeOut(`\n[Instructions]\n${surface.instructions}\n`);
  }
  writeOut('[Tools]');
  for (const t of surface.tools) {
    if (nameFilter && t.name !== nameFilter) continue;
    const props = t.inputSchema?.properties ?? {};
    const req = new Set(t.inputSchema?.required ?? []);
    const fields = Object.entries(props)
      .map(
        ([k, v]) =>
          `${k}${req.has(k) ? '' : '?'}:${v.type ?? (v.enum ? JSON.stringify(v.enum) : 'object')}`
      )
      .join(', ');
    writeOut(
      nameFilter
        ? `- ${t.name}: ${t.description ?? ''}\n  schema: ${JSON.stringify(t.inputSchema)}`
        : `- ${t.name}({${fields}}): ${t.description ?? ''}`
    );
  }
}

async function cmdCall(args) {
  const dir = resolve(getArg(args, '--dir'));
  const tool = getArg(args, '--tool');
  const rawArgs = getArg(args, '--args-file')
    ? readFileSync(resolve(getArg(args, '--args-file')), 'utf8')
    : getArg(args, '--args', '{}');
  if (!dir || !tool) {
    throw new Error('call requires --dir and --tool');
  }
  const parsedArgs = JSON.parse(rawArgs);
  const id = `${Date.now()}-${randomUUID().slice(0, 8)}`;
  const reqTmp = join(dir, 'requests', `.tmp-${id}.json`);
  const reqFinal = join(dir, 'requests', `${id}.json`);
  writeFileSync(
    reqTmp,
    JSON.stringify({ id, name: tool, arguments: parsedArgs }),
    { mode: 0o600 }
  );
  renameSync(reqTmp, reqFinal);

  const resFile = join(dir, 'responses', `${id}.json`);
  const deadline = Date.now() + 95000;
  while (Date.now() < deadline) {
    if (existsSync(resFile)) {
      const reply = JSON.parse(readFileSync(resFile, 'utf8'));
      rmSync(resFile, { force: true });
      process.stdout.write(`${reply.text}\n`);
      if (reply.isError) process.exitCode = 1;
      return;
    }
    await new Promise(r => setTimeout(r, 25));
  }
  throw new Error(`Timed out waiting for MCP response on tool ${tool}`);
}

async function cmdStop(args) {
  const dir = resolve(getArg(args, '--dir'));
  if (!existsSync(dir)) return;
  writeFileSync(join(dir, 'STOP'), '1', { mode: 0o600 });
  const daemonFile = join(dir, 'daemon.json');
  if (existsSync(daemonFile)) {
    const { pid } = JSON.parse(readFileSync(daemonFile, 'utf8'));
    const end = Date.now() + 2500;
    while (Date.now() < end) {
      try {
        process.kill(pid, 0);
        await new Promise(r => setTimeout(r, 50));
      } catch {
        break;
      }
    }
  }
  writeOut(JSON.stringify({ stopped: true, dir }));
}

function isUnsafeTool(toolName) {
  return (
    toolName === 'browser_run_code_unsafe' ||
    toolName === 'browser_run_code' ||
    toolName === 'script'
  );
}

async function cmdProxy(args) {
  const arm = getArg(args, '--arm');
  const dir = resolve(getArg(args, '--dir'));
  if (!arm || !dir) {
    throw new Error('proxy requires --arm and --dir');
  }
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  const ledgerPath = join(dir, 'ledger.jsonl');
  if (!existsSync(ledgerPath)) writeFileSync(ledgerPath, '', { mode: 0o600 });

  const spec = spawnSpecForArm(arm, dir);
  const child = spawn(spec.command, spec.args, {
    cwd: spec.cwd,
    env: spec.env,
    stdio: ['pipe', 'pipe', 'pipe'],
  });

  const pendingReqs = new Map();
  const surfaceState = {
    serverInfo: {},
    instructions: '',
    tools: [],
  };
  let turn = 0;
  let inBuf = '';
  let outBuf = '';

  const flushSurface = () => {
    const stats = computeSurfaceStats(surfaceState);
    writeFileSync(
      join(dir, 'surface.json'),
      JSON.stringify(
        {
          arm,
          ...stats,
          instructions: surfaceState.instructions,
          tools: surfaceState.tools,
        },
        null,
        2
      ),
      { mode: 0o600 }
    );
  };

  process.stdin.on('data', chunk => {
    child.stdin.write(chunk);
    inBuf += chunk.toString('utf8');
    let nl;
    while ((nl = inBuf.indexOf('\n')) >= 0) {
      const line = inBuf.slice(0, nl).trim();
      inBuf = inBuf.slice(nl + 1);
      if (!line) continue;
      try {
        const msg = JSON.parse(line);
        if (msg.id !== undefined && msg.method) {
          pendingReqs.set(msg.id, {
            method: msg.method,
            params: msg.params ?? {},
            t0: Date.now(),
          });
        }
      } catch {
        // Forward untouched even if non-JSON.
      }
    }
  });

  child.stdout.on('data', chunk => {
    process.stdout.write(chunk);
    outBuf += chunk.toString('utf8');
    let nl;
    while ((nl = outBuf.indexOf('\n')) >= 0) {
      const line = outBuf.slice(0, nl).trim();
      outBuf = outBuf.slice(nl + 1);
      if (!line) continue;
      try {
        const msg = JSON.parse(line);
        if (msg.id === undefined || !pendingReqs.has(msg.id)) continue;
        const req = pendingReqs.get(msg.id);
        pendingReqs.delete(msg.id);
        const elapsedMs = Date.now() - req.t0;
        if (req.method === 'initialize' && msg.result) {
          surfaceState.serverInfo = msg.result.serverInfo ?? {};
          surfaceState.instructions = String(msg.result.instructions ?? '');
          flushSurface();
        } else if (req.method === 'tools/list' && msg.result) {
          surfaceState.tools = Array.isArray(msg.result.tools)
            ? msg.result.tools
            : [];
          flushSurface();
        } else if (req.method === 'tools/call') {
          turn++;
          const toolName = String(req.params?.name ?? '');
          const toolArgs = req.params?.arguments ?? {};
          const compactArgs = JSON.stringify(toolArgs);
          const callEnvelope = JSON.stringify({
            name: toolName,
            arguments: toolArgs,
          });
          const isError = Boolean(msg.error || msg.result?.isError);
          const renderedText = msg.error
            ? `MCP_ERROR: ${msg.error.message || JSON.stringify(msg.error)}`
            : renderResultText(msg.result);
          const rawWireOut = msg.result
            ? JSON.stringify(msg.result)
            : renderedText;
          const row = {
            turn,
            id: String(msg.id),
            tool: toolName,
            isError,
            isUnsafe: isUnsafeTool(toolName),
            elapsedMs,
            argChars: codePoints(compactArgs),
            argBytes: Buffer.byteLength(compactArgs, 'utf8'),
            callChars: codePoints(callEnvelope),
            resultTextChars: codePoints(renderedText),
            resultTextBytes: Buffer.byteLength(renderedText, 'utf8'),
            resultWireChars: codePoints(rawWireOut),
            resultWireBytes: Buffer.byteLength(rawWireOut, 'utf8'),
            timestamp: new Date().toISOString(),
          };
          appendFileSync(ledgerPath, `${JSON.stringify(row)}\n`);
        }
      } catch {
        // Ignore non-JSON diagnostic lines.
      }
    }
  });

  child.stderr.on('data', chunk => {
    appendFileSync(join(dir, 'mcp-stderr.log'), chunk);
  });

  let closing = false;
  const shutdown = () => {
    if (closing) return;
    closing = true;
    try {
      child.stdin.end();
      child.kill('SIGTERM');
    } catch {
      // Ignore.
    }
    setTimeout(() => {
      try {
        child.kill('SIGKILL');
      } catch {
        // Child already exited.
      }
      process.exit(0);
    }, 1500).unref();
  };

  process.stdin.on('end', shutdown);
  process.on('SIGTERM', shutdown);
  process.on('SIGINT', shutdown);
  await new Promise(resolveExit => {
    child.on('exit', code => {
      process.exitCode = code ?? 0;
      resolveExit();
    });
  });
}

function cmdTally(args) {
  const dir = resolve(getArg(args, '--dir'));
  const promptChars = Number(getArg(args, '--prompt-chars', '500'));
  const answerChars = Number(getArg(args, '--answer-chars', '400'));
  const surface = JSON.parse(readFileSync(join(dir, 'surface.json'), 'utf8'));
  const lines = readFileSync(join(dir, 'ledger.jsonl'), 'utf8')
    .split('\n')
    .map(l => l.trim())
    .filter(Boolean)
    .map(l => JSON.parse(l));

  const surfaceChars = surface.surfaceChars;
  const calls = lines.length;
  const failedCalls = lines.filter(l => l.isError).length;
  const unsafeCalls = lines.filter(
    l => l.isUnsafe || isUnsafeTool(l.tool)
  ).length;
  const totalArgChars = lines.reduce((s, l) => s + l.callChars, 0);
  const totalResultChars = lines.reduce((s, l) => s + l.resultTextChars, 0);
  const totalPayloadChars = totalArgChars + totalResultChars;
  const totalExecMs = lines.reduce((s, l) => s + l.elapsedMs, 0);

  // Standard multi-turn MCP agent context model:
  // Model turn k in 1..(calls + 1) reads: surfaceChars + promptChars + prior (callChars + resultTextChars).
  let historyChars = 0;
  let cumulativeInputChars = 0;
  for (const l of lines) {
    cumulativeInputChars += surfaceChars + promptChars + historyChars;
    historyChars += l.callChars + l.resultTextChars;
  }
  // Final synthesis turn after the last tool result:
  cumulativeInputChars += surfaceChars + promptChars + historyChars;
  const cumulativeOutputChars = totalArgChars + answerChars;

  writeOut(
    JSON.stringify(
      {
        arm: surface.arm,
        toolCount: surface.toolCount,
        surfaceChars,
        surfaceTokensEst: estTokens(surfaceChars),
        calls,
        failedCalls,
        unsafeCalls,
        toolSequence: lines.map(l => ({
          turn: l.turn,
          tool: l.tool,
          isError: l.isError,
          isUnsafe: Boolean(l.isUnsafe || isUnsafeTool(l.tool)),
          elapsedMs: l.elapsedMs,
          callChars: l.callChars,
          resultChars: l.resultTextChars,
        })),
        toolArgChars: totalArgChars,
        toolResultChars: totalResultChars,
        toolPayloadChars: totalPayloadChars,
        toolPayloadTokensEst: estTokens(totalPayloadChars),
        cumulativeInputChars,
        cumulativeInputTokensEst: estTokens(cumulativeInputChars),
        cumulativeOutputChars,
        cumulativeOutputTokensEst: estTokens(cumulativeOutputChars),
        totalModelTokensEst:
          estTokens(cumulativeInputChars) + estTokens(cumulativeOutputChars),
        toolExecMs: totalExecMs,
      },
      null,
      2
    )
  );
}

const [sub, ...rest] = process.argv.slice(2);
if (sub === 'surface') await cmdSurface(rest);
else if (sub === 'proxy') await cmdProxy(rest);
else if (sub === 'daemon') await cmdDaemon(rest);
else if (sub === 'tools') cmdTools(rest);
else if (sub === 'call') await cmdCall(rest);
else if (sub === 'stop') await cmdStop(rest);
else if (sub === 'tally') cmdTally(rest);
else {
  writeErr(
    'Usage: mcp-driver.mjs <surface|proxy|daemon|tools|call|stop|tally> [options]'
  );
  process.exit(2);
}
