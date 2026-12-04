import { readFileSync } from 'node:fs';
import { simulateMailbox } from '../src/mailbox.mjs';

const path = process.argv[2];
if (path) {
  console.log(
    JSON.stringify(
      simulateMailbox(JSON.parse(readFileSync(path, 'utf8'))),
      null,
      2
    )
  );
} else {
  const rows = [];
  for (const workers of [8, 32, 128, 256]) {
    const jobs = Array.from({ length: 2048 }, (_, i) => ({
      id: String(i),
      worker: i % workers,
      at: Math.floor(i / 512) * 100,
      duration: i % 11 ? 10 : 250,
      ttl: 1000,
      ackDelay: i % 23 ? 0 : 50,
    }));
    const outages = [{ worker: 0, from: 5, until: 150 }];
    for (const wakeDelay of [0, 50, 200]) {
      const { events, ...summary } = simulateMailbox({
        workers,
        jobs,
        outages,
        wakeDelay,
      });
      rows.push({ workers, wakeDelay, ...summary, transitions: events.length });
    }
  }
  console.log(JSON.stringify(rows, null, 2));
}
