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
import { refuseCommand, refuseConnection, refusePlan } from './refusal.mjs';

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
  return {
    steps: [
      { op: command, ...(options ? { options: JSON.parse(options) } : {}) },
    ],
  };
}

async function main(argv: readonly string[]): Promise<number> {
  const [command, ...args] = argv;
  const refusedCommand = refuseCommand(command ?? '');
  if (refusedCommand) return fail(refusedCommand);
  const refusedConnection = refuseConnection(args);
  if (refusedConnection) return fail(refusedConnection);
  const session = firefoxSessionForArgs(args, process.cwd());
  if (!session)
    return fail(
      'No running Firefox on this port: call open with browser "firefox" first'
    );
  let plan: FfPlan | undefined;
  if (command !== 'targets') {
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
    const outputDir = createRunDir(octocodeOutputBase());
    process.stderr.write(`[FIREFOX] Output dir: ${outputDir}\n`);
    return await runPlan(
      {
        client,
        context,
        workspace: process.cwd(),
        port: session.port,
        outputDir,
        log: line => process.stdout.write(`${line}\n`),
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
