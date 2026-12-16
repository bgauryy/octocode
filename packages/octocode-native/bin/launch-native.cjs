'use strict';

const { spawn } = require('child_process');
const { constants: osConstants } = require('os');

const FORWARDED_SIGNALS = ['SIGINT', 'SIGTERM', 'SIGHUP'];

// Active signal-forwarding owners share process signal ownership so concurrent
// callers neither strip each other's handlers nor leak handlers on out-of-order exit.
const activeEntries = new Set();
let savedOriginal = null;

function reattachListeners(saved) {
  for (const [signal, listeners] of saved) {
    for (const raw of listeners) {
      if (typeof raw.listener === 'function')
        process.once(signal, raw.listener);
      else process.on(signal, raw);
    }
  }
}

/**
 * Make active `takeSignals` handlers the only listeners for SIGINT/SIGTERM/SIGHUP
 * until every returned `restore()` runs; `restore()` puts the previous listeners
 * back (preserving `.once` semantics) and is safe to call more than once.
 *
 * @param {(signal: NodeJS.Signals) => void} handler
 * @returns {() => void} restore
 */
function takeSignals(handler) {
  if (activeEntries.size === 0) {
    savedOriginal = FORWARDED_SIGNALS.map(signal => [
      signal,
      process.rawListeners(signal),
    ]);
    for (const signal of FORWARDED_SIGNALS) {
      process.removeAllListeners(signal);
    }
  }
  const entry = { handler };
  activeEntries.add(entry);
  for (const signal of FORWARDED_SIGNALS) {
    process.on(signal, handler);
  }
  let restored = false;
  return () => {
    if (restored) return;
    restored = true;
    activeEntries.delete(entry);
    for (const signal of FORWARDED_SIGNALS) {
      process.removeListener(signal, handler);
    }
    if (activeEntries.size === 0 && savedOriginal) {
      const toRestore = savedOriginal;
      savedOriginal = null;
      reattachListeners(toRestore);
    }
  };
}

/**
 * Run `command args` with inherited stdio and resolve its exit status: the
 * child's code, or 128+N on a signal death so OOM (SIGKILL→137) and crashes
 * (SIGSEGV→139) stay distinguishable from an ordinary error exit. Rejects when
 * the process cannot start.
 *
 * Async spawn (not spawnSync) so a signal sent only to this process (e.g.
 * SIGTERM from a supervisor, which does not hit the whole process group) is
 * forwarded to the child instead of queuing behind a blocking wait. While the
 * child runs, forwarding is the only handler for those signals, so a parent
 * handler cannot race the child's own interrupt handling.
 *
 * @param {string} command
 * @param {readonly string[]} args
 * @param {{ env?: NodeJS.ProcessEnv }} [options]
 * @returns {Promise<number>}
 */
function runForwardingSignals(command, args, options = {}) {
  const child = spawn(command, [...args], {
    stdio: 'inherit',
    env: options.env ?? process.env,
    windowsHide: true,
  });
  const restore = takeSignals(signal => {
    if (signal === 'SIGINT' && process.stdin.isTTY) return;
    if (child.exitCode === null && child.signalCode === null) {
      try {
        child.kill(signal);
      } catch {
        // Child may have already exited.
      }
    }
  });
  return new Promise((resolve, reject) => {
    child.once('error', error => {
      restore();
      reject(error);
    });
    child.once('close', (code, signal) => {
      restore();
      if (typeof code === 'number') {
        resolve(code);
        return;
      }
      const signalNumber = signal ? osConstants.signals[signal] : undefined;
      resolve(typeof signalNumber === 'number' ? 128 + signalNumber : 1);
    });
  });
}

module.exports = { runForwardingSignals, takeSignals };
