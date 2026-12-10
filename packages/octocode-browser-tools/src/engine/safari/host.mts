// The Safari host: owns safaridriver and its one WebDriver session for the life of the port, so a tool call (a separate
// process) only needs the driver port and session id. Every exit path closes the session and stops the driver.
// Usage: host.mjs <config.json> --safari-port=<port> <stateDir>; the readiness file in the config tells the opener the outcome.
import { spawn, type ChildProcess } from 'node:child_process';
import { createServer } from 'node:net';
import { readFileSync, writeFileSync } from 'node:fs';
import { WebDriverSession } from './webdriver.mjs';

export type HostConfig = {
  driverPath: string;
  readyFile: string;
  /** Written as soon as the driver spawns, so the opener can stop it when startup fails. */
  pidFile: string;
};
export type HostReady =
  | {
      ok: true;
      driverPort: number;
      driverPid: number;
      sessionId: string;
      version?: string;
    }
  | { ok: false; error: string };

const START_TIMEOUT_MS = 30000;
const SESSION_TIMEOUT_MS = 60000;

let driver: ChildProcess | undefined;
let session: WebDriverSession | undefined;
let readyFile: string | undefined;
let stopping = false;

const messageOf = (error: unknown) =>
  error instanceof Error ? error.message : String(error);

function killDriver() {
  try {
    driver?.kill('SIGKILL');
  } catch {
    // Already gone.
  }
}

function fail(error: string): never {
  killDriver();
  if (readyFile) {
    try {
      writeFileSync(
        readyFile,
        JSON.stringify({ ok: false, error } satisfies HostReady)
      );
    } catch {
      // The opener notices the host exit instead.
    }
  }
  process.exit(1);
}

/** Orderly stop: close the WebDriver session (closes Safari's automation windows), then the driver. */
async function stop() {
  if (stopping) return;
  stopping = true;
  const hard = setTimeout(() => {
    killDriver();
    process.exit(0);
  }, 6000);
  hard.unref();
  await session?.deleteSession(3000).catch(() => undefined);
  try {
    driver?.kill('SIGTERM');
  } catch {
    // Already gone.
  }
  setTimeout(() => {
    killDriver();
    process.exit(0);
  }, 1500).unref();
}

function onSignal() {
  if (session) void stop();
  else {
    killDriver();
    process.exit(1);
  }
}

const freePort = () =>
  new Promise<number>((resolve, reject) => {
    const server = createServer();
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const address = server.address();
      const port = typeof address === 'object' && address ? address.port : 0;
      server.close(() => resolve(port));
    });
  });

async function main() {
  const config = JSON.parse(
    readFileSync(process.argv[2], 'utf8')
  ) as HostConfig;
  readyFile = config.readyFile;
  const driverPort = await freePort();
  const child = spawn(config.driverPath, ['-p', String(driverPort)], {
    stdio: ['ignore', 'ignore', 'pipe'],
  });
  driver = child;
  let stderrTail = '';
  child.stderr.on('data', (chunk: Buffer) => {
    stderrTail = (stderrTail + chunk.toString()).slice(-1000);
  });
  const exited = new Promise<never>((_, reject) => {
    child.once('error', error =>
      reject(new Error(`safaridriver did not launch: ${error.message}`))
    );
    child.once('exit', code =>
      reject(
        new Error(
          `safaridriver exited with code ${code}${stderrTail.trim() ? `: ${stderrTail.trim().slice(-300)}` : ''}`
        )
      )
    );
  });
  exited.catch(() => undefined);
  if (!child.pid) fail('safaridriver did not launch');
  writeFileSync(config.pidFile, String(child.pid));
  try {
    await Promise.race([
      WebDriverSession.waitReady(driverPort, START_TIMEOUT_MS),
      exited,
    ]);
    session = await Promise.race([
      WebDriverSession.create(driverPort, SESSION_TIMEOUT_MS),
      exited,
    ]);
  } catch (error) {
    fail(messageOf(error));
  }
  child.once('exit', () => process.exit(0));
  writeFileSync(
    config.readyFile,
    JSON.stringify({
      ok: true,
      driverPort,
      driverPid: child.pid,
      sessionId: session.sessionId,
      version: session.version,
    } satisfies HostReady)
  );
}

if (process.argv[2]) {
  // Registered before the driver spawns: no failure or signal leaves it running.
  process.on('SIGTERM', onSignal);
  process.on('SIGINT', onSignal);
  process.on('uncaughtException', error => fail(messageOf(error)));
  process.on('unhandledRejection', reason => fail(messageOf(reason)));
  await main().catch(error => fail(messageOf(error)));
}
