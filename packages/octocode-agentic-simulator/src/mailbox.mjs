/**
 * Run a bounded workload on isolated serial workers with independent arrivals.
 * Times are virtual milliseconds. A job ID identifies one logical effect.
 * @param {{workers: number, jobs: {id: string, worker: number, at: number, duration: number, ttl?: number, ackDelay?: number, cancelAt?: number}[], wakeDelay?: number, outages?: {worker: number, from: number, until: number}[]}} input
 */
export function simulateMailbox({
  workers,
  jobs,
  wakeDelay = 0,
  outages = [],
}) {
  const validTime = value => Number.isSafeInteger(value) && value >= 0;
  if (
    !Number.isSafeInteger(workers) ||
    workers < 1 ||
    workers > 2048 ||
    !Array.isArray(jobs) ||
    !Array.isArray(outages) ||
    jobs.length > 20000 ||
    !validTime(wakeDelay)
  )
    throw new Error('Invalid mailbox workload limits');
  const lanes = Array.from({ length: workers }, () => jobs.slice(0, 0));
  const validWorker = worker =>
    Number.isInteger(worker) && worker >= 0 && worker < workers;
  for (const outage of outages)
    if (
      !validWorker(outage.worker) ||
      !validTime(outage.from) ||
      !validTime(outage.until) ||
      outage.until <= outage.from
    )
      throw new Error('Invalid worker outage');
  const events = [];
  const emit = (at, kind, job) =>
    events.push({ at, kind, id: job.id, worker: job.worker });
  const seen = new Map();
  for (const job of [...jobs].sort((a, b) => a.at - b.at)) {
    if (
      typeof job.id !== 'string' ||
      !job.id ||
      !validWorker(job.worker) ||
      !validTime(job.at) ||
      !validTime(job.duration) ||
      !validTime(job.ttl ?? 0) ||
      !validTime(job.ackDelay ?? 0) ||
      !validTime(job.cancelAt ?? job.at) ||
      (job.cancelAt ?? job.at) < job.at
    )
      throw new Error('Invalid mailbox job');
    const previous = seen.get(job.id);
    if (previous) {
      if (
        previous.worker !== job.worker ||
        previous.duration !== job.duration ||
        previous.ttl !== job.ttl ||
        previous.ackDelay !== job.ackDelay ||
        previous.cancelAt !== job.cancelAt
      )
        throw new Error('Conflicting reuse of mailbox job ID');
      emit(job.at, 'duplicate', job);
      continue;
    }
    seen.set(job.id, job);
    lanes[job.worker].push(job);
    emit(job.at, 'persisted', job);
  }
  const queueAges = [];
  let cancelled = 0;
  for (const [worker, lane] of lanes.entries()) {
    const downtime = outages
      .filter(item => item.worker === worker)
      .sort((a, b) => a.from - b.from);
    let available = 0;
    for (const job of lane) {
      const expires = job.ttl === undefined ? Infinity : job.at + job.ttl;
      const cancelAt = job.cancelAt ?? Infinity;
      const stopAt = Math.min(expires, cancelAt);
      if (job.cancelAt !== undefined) emit(cancelAt, 'cancel-requested', job);
      let start = Math.max(available, job.at + wakeDelay);
      let interruptedAt = 0;
      for (const outage of downtime) {
        if (start >= stopAt) break;
        if (start >= outage.until) continue;
        if (start < outage.from && start + job.duration <= outage.from) break;
        if (start < outage.from) {
          emit(start, 'offered', job);
          emit(start, 'context-seen', job);
          interruptedAt = outage.from;
          available = outage.until;
          emit(interruptedAt, 'interrupted-before-effect', job);
        }
        start = outage.until;
      }
      if (start >= stopAt) {
        if (cancelAt <= expires) {
          cancelled++;
          emit(Math.max(cancelAt, interruptedAt), 'cancelled', job);
        } else emit(Math.max(expires, interruptedAt), 'expired', job);
        continue;
      }
      if (cancelAt < start + job.duration) {
        emit(start, 'offered', job);
        emit(start, 'context-seen', job);
        // The worker stops at its next operation boundary.
        available = start + job.duration;
        if (!validTime(available)) throw new Error('Mailbox clock overflow');
        cancelled++;
        emit(available, 'cancelled', job);
        continue;
      }
      available = start + job.duration;
      if (!validTime(available)) throw new Error('Mailbox clock overflow');
      queueAges.push(start - job.at);
      emit(start, 'offered', job);
      emit(start, 'context-seen', job);
      emit(available, 'effect-committed', job);
      const acknowledgedAt = available + (job.ackDelay ?? 0);
      if (!validTime(acknowledgedAt)) throw new Error('Mailbox clock overflow');
      if (job.ackDelay) emit(available, 'ack-lost', job);
      emit(acknowledgedAt, 'acknowledged', job);
      emit(acknowledgedAt, 'accepted', job);
    }
  }
  events.sort((a, b) => a.at - b.at);
  queueAges.sort((a, b) => a - b);
  return {
    events,
    uniqueJobs: seen.size,
    accepted: queueAges.length,
    expired: seen.size - queueAges.length - cancelled,
    cancelled,
    p95QueueAge: queueAges[Math.ceil(queueAges.length * 0.95) - 1] ?? null,
    drainedAt: events.at(-1)?.at ?? 0,
  };
}
