// Real DOM actions must verify the chosen option and must not click a hover-created overlay.
import test from 'node:test';
import assert from 'node:assert/strict';
import { skip, withSite } from './tool-depth-fixture.mjs';

const pageUrl = html => `data:text/html,${encodeURIComponent(html)}`;
const act = (selector, action, value) => ({
  op: 'act',
  selector,
  action,
  ...(value === undefined ? {} : { value }),
});

test(
  'native focus and scroll act on the selected inline frame while the parent input stays unchanged',
  { skip, timeout: 90000 },
  async () => {
    const inside =
      '<style>body{height:2000px}input{margin-top:1500px}</style><input id=field value=child>';
    const html = `<input id=field value=parent><iframe id=child srcdoc="${inside.replaceAll('"', '&quot;')}"></iframe>`;
    await withSite(async ({ connection, ok }) => {
      const reply = await ok('run', {
        connection,
        plan: {
          steps: [
            { op: 'goto', url: pageUrl(html) },
            {
              op: 'act',
              frame: { selector: '#child' },
              selector: '#field',
              action: 'fill',
              value: 'changed',
            },
            {
              op: 'extract',
              frame: { selector: '#child' },
              selector: '#field',
              fields: ['value'],
            },
            { op: 'extract', selector: '#field', fields: ['value'] },
          ],
        },
      });
      const child = reply.flow.steps.find(step => step.index === 3);
      const parent = reply.flow.steps.find(step => step.index === 4);
      assert.equal(child?.data.rows[0].value.value, 'changed');
      assert.equal(parent?.data.rows[0].value.value, 'parent');
    });
  }
);

test(
  'a focus trap prevents native keyboard input to the wrong control',
  { skip, timeout: 90000 },
  async () => {
    await withSite(async ({ connection, call, ok }) => {
      const reply = await call('run', {
        connection,
        plan: {
          steps: [
            {
              op: 'goto',
              url: pageUrl(
                '<input id=wanted onfocus="other.focus()"><input id=other><output id=keys>untouched</output><script>document.addEventListener("keydown",()=>keys.textContent="received")</script>'
              ),
            },
            { op: 'act', selector: '#wanted', action: 'press', key: 'Enter' },
          ],
        },
      });
      assert.ok(reply.refused || reply.ok === false, JSON.stringify(reply));
      const observed = await ok('run', {
        connection,
        plan: {
          steps: [{ op: 'extract', selector: '#keys', fields: ['text'] }],
        },
      });
      assert.equal(observed.flow.steps[0].data.rows[0].value.text, 'untouched');
    });
  }
);

test(
  'select accepts an option value even when its visible label differs',
  { skip },
  async () => {
    await withSite(async ({ connection, call }) => {
      const reply = await call('run', {
        connection,
        plan: {
          steps: [
            {
              op: 'goto',
              url: pageUrl(
                '<select id=country><option value="">Choose</option><option value=GB>United Kingdom</option></select>'
              ),
            },
            act('#country', 'select', 'GB'),
            { op: 'extract', selector: '#country', fields: ['value'] },
          ],
        },
      });
      assert.equal(reply.ok, true, JSON.stringify(reply));
      assert.equal(reply.flow.steps.at(-1).data.rows[0].value.value, 'GB');
    });
  }
);

test(
  'fill sets picker inputs (date, time, color, range) and fires change',
  { skip },
  async () => {
    const values = {
      date: '2000-01-31',
      time: '13:45',
      'datetime-local': '2000-01-31T13:45',
      month: '2000-01',
      week: '2000-W05',
      color: '#336699',
      range: '70',
    };
    const inputs = Object.keys(values)
      .map(type => `<input id=f-${type} type=${type}>`)
      .join('');
    await withSite(async ({ connection, call, ok }) => {
      const reply = await call('run', {
        connection,
        plan: {
          steps: [
            {
              op: 'goto',
              url: pageUrl(
                `${inputs}<script>window.changes=0;document.addEventListener('change',()=>window.changes++)</script>`
              ),
            },
            ...Object.entries(values).map(([type, value]) =>
              act(`#f-${type}`, 'fill', value)
            ),
          ],
        },
      });
      assert.equal(reply.ok, true, JSON.stringify(reply));
      const observed = await ok('run', {
        connection,
        plan: {
          steps: [
            {
              op: 'evaluate',
              expression:
                '({changes: window.changes, values: Object.fromEntries([...document.querySelectorAll("input")].map(el => [el.type, el.value]))})',
            },
          ],
        },
      });
      assert.deepEqual(observed.flow.steps[0].data.result, {
        changes: Object.keys(values).length,
        values,
      });
    });
  }
);

test(
  'fill reports a malformed picker value instead of claiming success',
  { skip },
  async () => {
    await withSite(async ({ connection, call }) => {
      const reply = await call('run', {
        connection,
        plan: {
          steps: [
            { op: 'goto', url: pageUrl('<input id=day type=date>') },
            act('#day', 'fill', '31/01/2000'),
          ],
        },
      });
      assert.match(reply.refused ?? JSON.stringify(reply), /VERIFY_MISMATCH/);
    });
  }
);

test(
  'select rejects a changed selection whose label only contains the requested label',
  { skip },
  async () => {
    await withSite(async ({ connection, call }) => {
      const reply = await call('run', {
        connection,
        plan: {
          steps: [
            {
              op: 'goto',
              url: pageUrl(
                '<select id=state onchange="this.selectedIndex=2"><option>Choose</option><option>Active</option><option>Inactive</option></select>'
              ),
            },
            act('#state', 'select', 'Active'),
          ],
        },
      });
      assert.match(reply.refused ?? JSON.stringify(reply), /VERIFY_MISMATCH/);
    });
  }
);

test(
  'a hover-created overlay receives no click and the action fails before dispatch',
  { skip },
  async () => {
    await withSite(async ({ connection, call }) => {
      const reply = await call('run', {
        connection,
        plan: {
          waitMs: 1500,
          steps: [
            {
              op: 'goto',
              url: pageUrl(
                '<button id=go style="position:absolute;left:30px;top:30px;width:120px;height:40px" onmouseenter="cover.hidden=false" onclick="out.textContent=\'target\'">Go</button><div id=cover hidden style="position:fixed;inset:0;background:white" onclick="out.textContent=\'overlay\'"></div><output id=out>untouched</output>'
              ),
            },
            act('#go', 'click'),
          ],
        },
      });
      const observed = await call('run', {
        connection,
        plan: {
          steps: [{ op: 'extract', selector: '#out', fields: ['text'] }],
        },
      });
      assert.equal(observed.flow.steps[0].data.rows[0].value.text, 'untouched');
      assert.ok(reply.refused || reply.ok === false, JSON.stringify(reply));
    });
  }
);
