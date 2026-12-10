// Flows Firefox runs itself over WebDriver BiDi (the Chrome versions drive CDP): extension install and
// uninstall, storage-state export and network-mock. Params come from the built-in flow definition, so
// validation, defaults and the acknowledge rule are the same as on Chrome.
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { errorMessage } from '../error-message.mjs';
import { getFlow, resolveParams } from '../flows/flow-core.mjs';
import type { BidiClient, BidiEvent } from './bidi.mjs';
import { EventLog } from './events.mjs';
import { FfPage } from './page.mjs';
import { readBrowserCookies, writeStorageState } from './storage.mjs';

export type FlowEnv = {
  client: BidiClient;
  context: string;
  outputDir: string;
  log: (line: string) => void;
};
type Values = Record<string, string | number | boolean>;

/** Writes `name` under saved/ of the run folder (owner-only) and announces it. */
function saved(env: FlowEnv, name: string, data: unknown, label: string) {
  const dir = join(env.outputDir, 'saved');
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  const file = join(dir, name);
  writeFileSync(file, `${JSON.stringify(data, null, 2)}\n`, { mode: 0o600 });
  env.log(`[ARTIFACT] ${label} ${file}`);
  return file;
}

async function extensionInstall(env: FlowEnv, values: Values) {
  const reply = (await env.client.send('webExtension.install', {
    extensionData: { type: 'path', path: String(values.path) },
  })) as { extension?: string };
  if (!reply.extension)
    throw new Error('Firefox installed the extension but returned no id');
  saved(env, 'extension.json', { extension: reply.extension }, 'EXTENSION');
  return { extension: reply.extension };
}

async function extensionUninstall(env: FlowEnv, values: Values) {
  await env.client.send('webExtension.uninstall', {
    extension: String(values.id),
  });
  return { extension: String(values.id), uninstalled: true };
}

async function saveStorageState(env: FlowEnv) {
  const cookies = await readBrowserCookies(env.client);
  const page = new FfPage(env.client, env.context, () => Date.now() + 10000);
  const origin = String(await page.evaluate('location.origin'));
  const entries = (await page.evaluate(
    'JSON.stringify(Object.entries(localStorage).map(([name, value]) => ({ name, value })))'
  )) as string;
  const dir = join(env.outputDir, 'saved');
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  const stateFile = join(dir, 'storage-state.json');
  writeStorageState(stateFile, cookies);
  env.log(`[ARTIFACT] STORAGE_STATE ${stateFile}`);
  const localFile = join(dir, 'local-storage-state.json');
  writeStorageState(
    localFile,
    [],
    origin === 'null'
      ? []
      : [{ origin, localStorage: JSON.parse(entries) as never }]
  );
  env.log(`[ARTIFACT] LOCAL_STORAGE_STATE ${localFile}`);
  return { cookies: cookies.length, origin };
}

/** Answers the first request matching `pattern` with a made-up reply, then removes the intercept. */
async function networkMock(env: FlowEnv, values: Values) {
  const { client, context } = env;
  const events = await EventLog.start(client, context, [
    'network.beforeRequestSent',
  ]);
  let intercept: string | undefined;
  try {
    const reply = (await client.send('network.addIntercept', {
      phases: ['beforeRequestSent'],
      urlPatterns: [{ type: 'string', pattern: String(values.pattern) }],
      contexts: [context],
    })) as { intercept: string };
    intercept = reply.intercept;
    const waitMs = Number(values.ms ?? 5000);
    const answered = new Promise<{ url: string; method: string }>(
      (resolve, reject) => {
        const timer = setTimeout(
          () =>
            reject(
              new Error(
                `No request matched ${values.pattern} within ${waitMs} ms`
              )
            ),
          waitMs
        );
        const off = client.on('network.beforeRequestSent', (e: BidiEvent) => {
          const p = e.params;
          if (p.isBlocked !== true || p.context !== context) return;
          off();
          const request = (p.request ?? {}) as Record<string, unknown>;
          client
            .send('network.provideResponse', {
              request: request.request,
              statusCode: Number(values.status ?? 200),
              headers: [],
              ...(values.body
                ? { body: { type: 'base64', value: String(values.body) } }
                : {}),
            })
            .then(() => {
              clearTimeout(timer);
              resolve({
                url: String(request.url),
                method:
                  typeof request.method === 'string' ? request.method : 'GET',
              });
            }, reject);
        });
      }
    );
    // A rejection before the trigger runs would otherwise be unhandled.
    answered.catch(() => undefined);
    if (values.trigger) {
      const page = new FfPage(client, context, () => Date.now() + 10000);
      await page.evaluate(
        `setTimeout(function () { ${String(values.trigger)} }, 0); true`
      );
    }
    const hit = await answered;
    saved(env, 'network-mock.json', hit, 'NETWORK_MOCK');
    return { mocked: hit.url, status: Number(values.status ?? 200) };
  } finally {
    await events.stop();
    if (intercept)
      await client
        .send('network.removeIntercept', { intercept }, 5000)
        .catch(() => undefined);
  }
}

/** Runs one native flow; returns the process exit code. */
export async function runNativeFlow(
  env: FlowEnv,
  workspace: string,
  name: string,
  params: unknown
): Promise<number> {
  const { def } = getFlow(workspace, name);
  const { values } = resolveParams(def, params);
  let result: Record<string, unknown>;
  let failure: string | undefined;
  try {
    if (name === 'extension-install')
      result = await extensionInstall(env, values);
    else if (name === 'extension-uninstall')
      result = await extensionUninstall(env, values);
    else if (name === 'save-storage-state')
      result = await saveStorageState(env);
    else if (name === 'network-mock') result = await networkMock(env, values);
    else throw new Error(`${name} has no Firefox implementation`);
  } catch (error) {
    failure = errorMessage(error);
    result = {};
  }
  const row = {
    flow: name,
    engine: 'firefox',
    ok: !failure,
    ...result,
    ...(failure ? { error: failure } : {}),
  };
  const file = join(env.outputDir, 'flow-result.json');
  writeFileSync(file, `${JSON.stringify(row, null, 2)}\n`, { mode: 0o600 });
  env.log(`[ARTIFACT] FLOW_RESULT ${file}`);
  env.log(`[FLOW] ${JSON.stringify({ flow: name, expects: def.expects })}`);
  if (failure) {
    env.log(`[FINDING] FLOW_FAILED ${name} ${failure}`);
    return 1;
  }
  env.log(`[METRIC] FLOW name=${name} ok=true`);
  return 0;
}
