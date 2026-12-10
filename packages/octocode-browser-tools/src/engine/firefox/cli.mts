// Engine entry for a Firefox port: node firefox/cli.mjs <command> [engine flags]; the plan arrives on stdin (--plan -).
// Everything Firefox cannot do fails here at once with one message; nothing is faked.
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { errorMessage } from '../error-message.mjs';
import { createRunDir } from '../cdp-runner-session.mjs';
import { octocodeOutputBase } from '../engine-io.mjs';
import { validatePlan } from '../cdp-checks/plan-validate.mjs';
import { connectBidi, type BidiClient } from './bidi.mjs';
import { runPlan, type FfPlan } from './plan.mjs';
import { firefoxSessionForArgs, type FirefoxSession } from './registry.mjs';
import {
  FIREFOX_NATIVE_FLOWS,
  FIREFOX_RECIPES,
  needsChrome,
  refuseCommand,
  refuseConnection,
  refusePlan,
} from './refusal.mjs';
import { devCheck, devCheckOptions } from './checks.mjs';
import { runNativeFlow } from './flows.mjs';
import { groupTab, parseGroupArgs, runGroup } from './group.mjs';
import { flowMain, parseFlowArgs } from '../flow-command.mjs';
import { expandFlow, getFlow, resolveParams } from '../flows/flow-core.mjs';

const fail = (message: string): number => {
  process.stderr.write(`[FIREFOX] ${message}\n`);
  return 1;
};
const valueOf = (args: readonly string[], flag: string) => {
  const at = args.indexOf(flag);
  return at >= 0 ? args[at + 1] : undefined;
};

type Tree = {
  contexts: { context: string; url: string; parent: string | null }[];
};

async function pickContext(
  client: BidiClient,
  args: readonly string[],
  session: FirefoxSession
) {
  const tree = (await client.send('browsingContext.getTree')) as Tree;
  const tabs = tree.contexts.filter(c => c.parent === null);
  const wanted = valueOf(args, '--target');
  const urlPart = valueOf(args, '--target-url');
  const group = valueOf(args, '--group');
  if (group) {
    const index = Number(valueOf(args, '--group-index') ?? 0);
    return groupTab(
      process.cwd(),
      session.port,
      group,
      index,
      new Set(tabs.map(c => c.context))
    );
  }
  if (wanted) {
    const tab = tabs.find(c => c.context === wanted);
    if (!tab)
      throw new Error(`No Firefox tab ${wanted}; tabs lists the open ones`);
    return tab.context;
  }
  if (urlPart) {
    const matches = tabs.filter(c => c.url.includes(urlPart));
    if (matches.length !== 1)
      throw new Error(
        `targetUrl ${JSON.stringify(urlPart)} matches ${matches.length} tabs; use target with an id from tabs`
      );
    return matches[0].context;
  }
  const activeFile = await import('../session-registry.mjs');
  const selected = activeFile.selectedTargetId(
    activeFile.stateDirFor(process.cwd()),
    session.port
  );
  const chosen = tabs.find(c => c.context === selected) ?? tabs[0];
  if (!chosen) throw new Error('Firefox has no open tab');
  return chosen.context;
}

async function listTabs(client: BidiClient, session: FirefoxSession) {
  const tree = (await client.send('browsingContext.getTree')) as Tree;
  const targets = [];
  for (const tab of tree.contexts.filter(c => c.parent === null)) {
    let title = '';
    try {
      const reply = (await client.send('script.evaluate', {
        expression: 'document.title',
        target: { context: tab.context },
        awaitPromise: false,
      })) as { result?: { value?: string } };
      title = reply.result?.value ?? '';
    } catch {
      // A tab that is loading or privileged lists without a title.
    }
    targets.push({ id: tab.context, type: 'page', title, url: tab.url });
  }
  process.stdout.write(
    `${JSON.stringify({
      capturedAt: new Date().toISOString(),
      port: session.port,
      browser: 'firefox',
      targets,
    })}\n`
  );
}

function readPlan(args: readonly string[], command: string): FfPlan {
  if (command === 'run') {
    const file = valueOf(args, '--plan');
    const json = valueOf(args, '--json');
    const text =
      json ??
      (file
        ? readFileSync(file === '-' ? 0 : resolve(file), 'utf8')
        : undefined);
    if (text === undefined)
      throw new Error('run needs --plan file|- or --json');
    return JSON.parse(text) as FfPlan;
  }
  const options = valueOf(args, '--options');
  const op = command === 'check' ? FIREFOX_RECIPES[args[0]] : command;
  return {
    steps: [{ op, ...(options ? { options: JSON.parse(options) } : {}) }],
  };
}

const DEV_CHECK_FLAGS = {
  values: ['--url', '--wait-until', '--idle-ms', '--timeout-ms'],
  booleans: ['--full-page', '--keep-tab', '--no-keep-tab', '--visible'],
};
const GROUP_FLAGS = {
  values: ['--name', '--urls', '--tab'],
  booleans: ['--private', '--no-private', '--background', '--new-window'],
};

/** The dev-check options an argv carries: the command's flags, or the DEV_* options of check dev-check. */
function devCheckSource(command: string, args: readonly string[]) {
  if (command === 'check') {
    const text = valueOf(args, '--options');
    return text ? (JSON.parse(text) as Record<string, unknown>) : {};
  }
  return {
    url: valueOf(args, '--url'),
    waitUntil: valueOf(args, '--wait-until'),
    idleMs: valueOf(args, '--idle-ms'),
    timeoutMs: valueOf(args, '--timeout-ms'),
    fullPage: args.includes('--full-page'),
    keepTab: args.includes('--keep-tab'),
  };
}

async function main(argv: readonly string[]): Promise<number> {
  const [command, ...args] = argv;
  const refusedCommand = refuseCommand(command ?? '');
  if (refusedCommand) return fail(refusedCommand);
  const refusedConnection = refuseConnection(
    args,
    command === 'dev-check'
      ? DEV_CHECK_FLAGS
      : command === 'group'
        ? GROUP_FLAGS
        : {}
  );
  if (refusedConnection) return fail(refusedConnection);
  if (command === 'check' && !Object.hasOwn(FIREFOX_RECIPES, args[0] ?? ''))
    return fail(needsChrome(`check recipe ${args[0]}`));
  const session = firefoxSessionForArgs(args, process.cwd());
  if (!session)
    return fail(
      'No running Firefox on this port: call open with browser "firefox" first'
    );
  if (command === 'flow') {
    const [action, name] = args;
    if (action !== 'run') return flowMain([...args]);
    const parsed = parseFlowArgs([...args]);
    const native = (FIREFOX_NATIVE_FLOWS as readonly string[]).includes(name);
    // Every other flow runs as a plan: its steps are refused by name when they need Chrome.
    let flowPlan: FfPlan | undefined;
    if (!native) {
      const { def } = getFlow(process.cwd(), name);
      const { values, missing } = resolveParams(def, parsed.params);
      if (missing.length)
        return fail(`Flow ${name} needs params: ${missing.join(', ')}`);
      flowPlan = expandFlow(def, values).plan as unknown as FfPlan;
      const refused = refusePlan(flowPlan);
      if (refused) return fail(`flow ${name}: ${refused}`);
      validatePlan(flowPlan);
    }
    const client = await connectBidi(session.relayUrl);
    try {
      const context = await pickContext(client, args, session);
      const outputDir = createRunDir(octocodeOutputBase(), session.port);
      process.stderr.write(`[FIREFOX] Output dir: ${outputDir}\n`);
      const log = (line: string) => process.stdout.write(`${line}\n`);
      if (flowPlan)
        return await runPlan(
          {
            client,
            context,
            workspace: process.cwd(),
            port: session.port,
            outputDir,
            log,
            version: session.version,
          },
          flowPlan
        );
      return await runNativeFlow(
        { client, context, outputDir, log },
        process.cwd(),
        name,
        parsed.params
      );
    } finally {
      client.close();
    }
  }
  if (command === 'group') {
    const request = parseGroupArgs(args);
    const client = await connectBidi(session.relayUrl);
    try {
      const reply = await runGroup(
        client,
        process.cwd(),
        session.port,
        request
      );
      process.stdout.write(`${JSON.stringify(reply)}\n`);
      return 0;
    } finally {
      client.close();
    }
  }
  const isDevCheck =
    command === 'dev-check' || (command === 'check' && args[0] === 'dev-check');
  let plan: FfPlan | undefined;
  if (command !== 'targets' && !isDevCheck) {
    plan = readPlan(args, command);
    const refused = refusePlan(plan);
    if (refused) return fail(refused);
    validatePlan(plan);
  }
  const client = await connectBidi(session.relayUrl);
  try {
    if (command === 'targets') {
      await listTabs(client, session);
      return 0;
    }
    const context = await pickContext(client, args, session);
    const outputDir = createRunDir(octocodeOutputBase(), session.port);
    process.stderr.write(`[FIREFOX] Output dir: ${outputDir}\n`);
    const log = (line: string) => process.stdout.write(`${line}\n`);
    if (isDevCheck)
      return await devCheck(
        client,
        context,
        devCheckOptions(devCheckSource(command, args), command === 'dev-check'),
        outputDir,
        log,
        session.version
      );
    return await runPlan(
      {
        client,
        context,
        workspace: process.cwd(),
        port: session.port,
        outputDir,
        log,
        version: session.version,
      },
      plan as FfPlan
    );
  } finally {
    client.close();
  }
}

try {
  process.exitCode = await main(process.argv.slice(2));
} catch (error) {
  process.exitCode = fail(errorMessage(error));
}
