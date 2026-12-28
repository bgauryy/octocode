import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const answers = JSON.parse(
  readFileSync(new URL('answers.json', import.meta.url))
);
const cases = {
  simple: {
    deadline: 5,
    jobs: { O: [1, ''], G: [2, 'O'], I: [3, 'O'], R: [1, 'GI'] },
  },
  complex: {
    deadline: 16,
    jobs: {
      E: [4, '', 1],
      B: [3, '', 2],
      M: [2, ''],
      A: [2, 'BE'],
      R: [3, 'EM'],
      T: [3, 'BM', 1],
      C: [2, 'M'],
      D: [2, 'CR'],
      V: [2, 'AR', 2],
      S: [1, 'AT'],
      L: [1, 'DSV'],
    },
    lab: 'ART',
  },
};

for (const [name, { deadline, jobs, lab = '' }] of Object.entries(cases)) {
  const keys = Object.keys(jobs);
  // Enumerate feasible start orders, placing each job as early as its inputs
  // and previously chosen users of its worker and lab permit.
  let best = Infinity;
  let witness;
  const plan = {};
  const end = k => plan[k][1] + jobs[k][0];
  function visit(free, labFree, lastStart) {
    const finish = Math.max(...free);
    if (finish >= best) return;
    if (Object.keys(plan).length === keys.length) {
      best = finish;
      witness = { ...plan };
      return;
    }
    for (const k of keys) {
      const [duration, inputs, fixed] = jobs[k];
      if (plan[k] || ![...inputs].every(i => plan[i])) continue;
      for (const worker of fixed ? [fixed] : [1, 2]) {
        const start = Math.max(
          free[worker],
          lab.includes(k) ? labFree : 0,
          ...[...inputs].map(end)
        );
        if (start < lastStart) continue;
        plan[k] = [inputs, start, worker];
        visit(
          free.with(worker, start + duration),
          lab.includes(k) ? end(k) : labFree,
          start
        );
        delete plan[k];
      }
    }
  }
  visit([0, 0, 0], 0, 0);

  function score({ tasks = {}, finish, feasible } = {}) {
    const products =
      keys.every(k => Object.hasOwn(tasks, k)) &&
      Object.keys(tasks).length === keys.length;
    const inputs = products && keys.every(k => tasks[k]?.[0] === jobs[k][1]);
    const timed =
      products &&
      keys.every(k => Number.isInteger(tasks[k]?.[1]) && tasks[k][1] >= 0);
    const ends = k => tasks[k][1] + jobs[k][0];
    const order =
      timed &&
      keys.every(k => [...jobs[k][1]].every(i => ends(i) <= tasks[k][1]));
    const capacity =
      timed &&
      keys.every(k => {
        const [, start, worker] = tasks[k];
        return (
          [1, 2].includes(worker) &&
          (!jobs[k][2] || worker === jobs[k][2]) &&
          keys.every(
            i =>
              i === k ||
              ends(i) <= start ||
              ends(k) <= tasks[i][1] ||
              (tasks[i][2] !== worker && !(lab.includes(k) && lab.includes(i)))
          )
        );
      });
    const optimum =
      order &&
      capacity &&
      Math.max(...keys.map(ends)) === best &&
      finish === best &&
      feasible === best <= deadline;
    const checks = { products, inputs, order, capacity, optimum };
    return { ...checks, score: Object.values(checks).filter(Boolean).length };
  }
  const control = { tasks: witness, finish: best, feasible: best <= deadline };
  assert.equal(score(control).score, 5);
  const invalid = structuredClone(control);
  for (const task of Object.values(invalid.tasks)) task[1] = 0;
  assert.equal(score(invalid).order, false);
  assert.equal(score(invalid).capacity, false);
  console.log(name, 'minimum finish', best);
  console.table(
    Object.fromEntries(
      Object.entries(answers).map(([arm, reply]) => [arm, score(reply[name])])
    )
  );
}
