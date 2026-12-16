#!/usr/bin/env node
// Engine entry for a Safari port: node safari/cli.mjs <command> [engine flags]; the plan arrives on stdin (--plan -).
// Everything Safari cannot do fails here at once with one message; nothing is faked.
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { createRunDir } from '../cdp-runner-session.mjs';
import { validatePlan } from '../cdp-checks/plan-validate.mjs';
import { octocodeOutputBase } from '../engine-io.mjs';
import { errorMessage } from '../error-message.mjs';
import { selectedTargetId, stateDirFor } from '../session-registry.mjs';
import { runPlan, type SfPlan } from './plan.mjs';
import { refuseCommand, refuseConnection, refusePlan } from './refusal.mjs';
import { safariSessionForArgs, type SafariSession } from './registry.mjs';
import { WebDriverSession } from './webdriver.mjs';

const fail = (message: string): number => {
  process.stderr.write(`[SAFARI] ${message}\n`);
  return 1;
};
const valueOf = (args: readonly string[], flag: string) => {
  const at = args.indexOf(flag);
  return at >= 0 ? args[at + 1] : undefined;
};

type Tab = { id: string; type: 'page'; title: string; url: string };

/** Every window handle with its title and URL; the driver's current window is restored afterwards. */
async function listTabs(wd: WebDriverSession): Promise<Tab[]> {
  const handles = await wd.getWindowHandles();
  const current = await wd.getWindowHandle().catch(() => undefined);
  const tabs: Tab[] = [];
  try {
    for (const id of handles) {
      let title = '';
      let url = '';
      try {
        await wd.switchToWindow(id);
        url = await wd.getUrl();
        title = await wd.getTitle();
      } catch {
        // A window that is loading or closing lists without title or URL.
      }
      tabs.push({ id, type: 'page', title, url });
    }
  } finally {
    if (current && handles.includes(current))
      await wd.switchToWindow(current).catch(() => undefined);
  }
  return tabs;
}

async function pickContext(
  wd: WebDriverSession,
  args: readonly string[],
  session: SafariSession
) {
  const tabs = await listTabs(wd);
  const wanted = valueOf(args, '--target');
  const urlPart = valueOf(args, '--target-url');
  if (wanted) {
    const tab = tabs.find(c => c.id === wanted);
    if (!tab)
      throw new Error(`No Safari tab ${wanted}; tabs lists the open ones`);
    return tab.id;
  }
  if (urlPart) {
    const matches = tabs.filter(c => c.url.includes(urlPart));
    if (matches.length !== 1)
      throw new Error(
        `targetUrl ${JSON.stringify(urlPart)} matches ${matches.length} tabs; use target with an id from tabs`
      );
    return matches[0].id;
  }
  const selected = selectedTargetId(stateDirFor(process.cwd()), session.port);
  const chosen = tabs.find(c => c.id === selected) ?? tabs[0];
  if (!chosen) throw new Error('Safari has no open tab');
  return chosen.id;
}

function readPlan(args: readonly string[], command: string): SfPlan {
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
    return JSON.parse(text) as SfPlan;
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
  const session = safariSessionForArgs(args, process.cwd());
  if (!session)
    return fail(
      'No running Safari on this port: call open with browser "safari" first'
    );
  let plan: SfPlan | undefined;
  if (command !== 'targets') {
    plan = readPlan(args, command);
    const refused = refusePlan(plan);
    if (refused) return fail(refused);
    validatePlan(plan);
  }
  const wd = new WebDriverSession(
    session.driverPort,
    session.sessionId,
    session.version
  );
  if (command === 'targets') {
    const targets = await listTabs(wd);
    process.stdout.write(
      `${JSON.stringify({
        capturedAt: new Date().toISOString(),
        port: session.port,
        browser: 'safari',
        targets,
      })}\n`
    );
    return 0;
  }
  const context = await pickContext(wd, args, session);
  await wd.switchToWindow(context);
  const outputDir = createRunDir(octocodeOutputBase(), session.port);
  process.stderr.write(`[SAFARI] Output dir: ${outputDir}\n`);
  return runPlan(
    {
      wd,
      context,
      workspace: process.cwd(),
      port: session.port,
      outputDir,
      log: line => process.stdout.write(`${line}\n`),
    },
    plan as SfPlan
  );
}

try {
  process.exitCode = await main(process.argv.slice(2));
} catch (error) {
  process.exitCode = fail(errorMessage(error));
}
