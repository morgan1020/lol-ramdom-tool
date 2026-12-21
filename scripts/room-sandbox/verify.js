import assert from 'node:assert/strict';
import { writeFile } from 'node:fs/promises';
import path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { discoverSyncRoom } from '../../src/desktop/syncRoomClient.js';
import { until } from './session.js';

export async function verify(panel, current, output) {
  const lcu = { attempts: 0, puts: 0, verified: 0, unchanged: 0, rejected: 0, mismatch: 0, manual: 0 };
  const roles = { 上路: 'TOP', 打野: 'JUNGLE', 中路: 'MIDDLE', 下路: 'BOTTOM', 輔助: 'UTILITY' };
  const startedAt = new Date().toISOString();
  const cloud = Boolean(current().endpoint);
  async function verifyClosed(sandbox) {
    if (!cloud) return;
    assert.equal(sandbox.closed, true, '未收到關房確認');
    const names = sandbox.roster.map(id => sandbox.seats[id]);
    await until(async () => (await discoverSyncRoom(sandbox.endpoint, names)).status === 'missing',
      '關房後仍可搜尋到舊房間', 4000);
  }
  const wc = panel.webContents;
  const errors = [];
  wc.on('console-message', event => { if (event.level === 'error') errors.push(event.message); });
  const run = (fn, ...args) => wc.executeJavaScript('(' + fn + ')(...' + JSON.stringify(args) + ')');
  let frame;
  wc.on('paint', (_event, _dirty, image) => { frame = image; });
  const capture = async file => {
    wc.invalidate();
    await delay(250);
    assert.ok(frame && !frame.isEmpty());
    await writeFile(path.join(output, file + '.png'), frame.toPNG());
  };
  const steps = [];
  const click = async (action, id = 0) => {
    const previous = await run((key, seat) => {
      const button = [...document.querySelectorAll('button')].find(b => b.dataset.action === key &&
        (key === 'race' || Number(b.dataset.id || 0) === seat));
      if (!button?.getClientRects().length || button.disabled) throw new Error('無法操作 ' + key + ' ' + seat);
      const count = document.body.dataset.completed || '0';
      button.click();
      return count;
    }, action, id);
    await until(() => run(n => (document.body.dataset.completed || '0') !== n, previous), action + ' 未完成', 45000);
    const error = await run(() => document.body.dataset.error);
    assert.equal(error, '', action + ' ' + id + ' ' + error);
    steps.push(action + '-' + id);
    console.log('通過', action, id);
    return current().snapshot();
  };
  const rounds = [];
  async function draw(size, apps, staleSeat = -1) {
    const before = await current().snapshot();
    const { seats } = current();
    // Same-machine renderer clocks. Measure the actual button click and IPC
    // delivery rather than including the controller's polling interval.
    await Promise.all([...current().apps].map(([id, client]) =>
      client.run(({ $ }, host, version, count) => {
        const at = () => performance.timeOrigin + performance.now();
        const trace = window.drawTrace = {};
        if (host) $('.primary-draw').addEventListener('click', () => { trace.click = at(); }, { once: true, capture: true });
        window.stopDrawTrace = window.lolDesktop.syncRoom.onState(({ room }) => {
          if (room?.result?.version !== version || room.result.archived) return;
          trace.result ??= at();
          if (Object.keys(room.applyStatus ?? {}).length === count) trace.complete ??= at();
        });
      }, id === 0, before.round + 1, apps)));
    const state = await click('draw');
    assert.equal(state.round, before.round + 1);
    assert.equal(state.rows.filter(r => r.connected).length, apps);
    const { room } = await current().apps.get(0).state();
    assert.equal(room.result.results.length, size);
    assert.equal(new Set(room.result.results.map(row => row.main)).size, size);
    for (const row of room.result.results) {
      assert.equal(Boolean(row.secondary), size < 5);
      assert.notEqual(row.secondary, row.main);
    }
    for (const [id, client] of current().apps) {
      const status = !state.rows[id].auto ? 'manual' : state.rows[id].fail || id === staleSeat ? 'failed' : 'applied';
      assert.equal(state.rows[id].status, status);
      await until(async () => {
        const remote = (await client.state()).room;
        return remote.result?.id === room.result.id && Object.keys(remote.applyStatus ?? {}).length === apps;
      }, '回報未同步');
      const other = (await client.state()).room;
      assert.deepEqual(other.result, room.result);
      assert.deepEqual(other.applyStatus, room.applyStatus);
      const metrics = await client.metrics();
      assert.deepEqual(metrics.errors, []);
      assert.equal(metrics.sends.length + metrics.blockedRequests, 0);
      const attempts = metrics.writes.filter(w => w.resultId === room.result.id);
      assert.equal(attempts.length, Number(state.rows[id].auto));
      if (attempts.length) {
        const expected = room.result.results.find(r => r.name === seats[id]);
        const [attempt] = attempts;
        assert.equal(attempt.name, seats[id]);
        assert.equal(attempt.playerId, 'fixture-' + id);
        const log = metrics.diagnostics.findLast(row => row.event === 'apply');
        assert.equal(log.players, size);
        assert.equal(log.outcome, attempt.unchanged ? 'unchanged' : status);
        lcu.attempts++;
        if (attempt.unchanged) {
          assert.equal(attempt.puts.length, 0);
          lcu.unchanged++;
        } else {
          assert.deepEqual(attempt.puts, [{ firstPreference: roles[expected.main],
            secondPreference: size < 5 ? roles[expected.secondary] : 'UNSELECTED' }]);
          lcu.puts++;
        }
        if (id === staleSeat) {
          assert.equal(log.stage, 'verify');
          assert.ok(attempt.readBack);
          lcu.mismatch++;
        } else if (status === 'failed') {
          assert.equal(log.stage, 'write');
          assert.equal(log.http, 409);
          lcu.rejected++;
        } else {
          assert.equal(log.stage, 'verified');
          assert.ok(attempt.unchanged || attempt.readBack);
          lcu.verified++;
        }
      } else lcu.manual++;
      assert.ok(metrics.diagnostics.some(row => row.event === 'result' && row.players === size));
      assert.ok(!JSON.stringify(metrics.diagnostics).includes('fixture-'));
      await client.run(async ({ $, wait, cards }, count, own, receipt) => {
        await wait(() => cards().length === count && $('.is-own-result')?.dataset.playerId === own &&
          $('.is-own-result .receipt.' + receipt), '玩家畫面回報不同步');
      }, size, seats[id], status);
    }
    const traces = await Promise.all([...current().apps.values()].map(client => client.run(() => {
      window.stopDrawTrace();
      return window.drawTrace;
    })));
    const elapsed = key => Math.round(Math.max(...traces.map(t => t[key])) - traces[0].click);
    const resultMs = elapsed('result');
    const receiptsMs = elapsed('complete');
    assert.ok(resultMs >= 0 && receiptsMs >= resultMs && traces.length === apps);
    rounds.push({ round: state.round, size, apps, resultMs, receiptsMs, reports: state.rows.map(r => r.status) });
    return state;
  }

  await until(() => run(() => !!document.querySelector('#draw:enabled')), '沙盒初始化失敗');
  assert.deepEqual((await current().snapshot()).rows.map(r => r.auto), [true, true, false, false, false]);
  await draw(5, 3);
  await capture('panel');
  assert.equal((await click('view', 1)).rows[1].visible, true);
  assert.equal((await click('view', 1)).rows[1].visible, false);
  await click('fail', 1);
  await click('auto', 2);
  const failed = await draw(5, 3);
  assert.equal(failed.rows[1].status, 'failed');
  await capture('failure');
  await click('fail', 1);
  await click('auto', 2);
  const guest = current().apps.get(1);
  await guest.fixture({ ignoreWrite: true });
  await draw(5, 3, 1);
  await guest.fixture({ ignoreWrite: false });
  const writes = (await guest.metrics()).writes;
  assert.ok((await click('drop', 1)).archived);
  const rejoined = await guest.metrics();
  assert.deepEqual(rejoined.writes, writes);
  assert.ok(rejoined.diagnostics.some(row => row.event === 'connection' && row.outcome === 'reconnecting'));
  assert.equal(rejoined.diagnostics.findLast(row => row.event === 'connection').outcome, 'connected');
  const third = await draw(5, 3);
  await click('offline');
  const blocked = await click('draw');
  assert.equal(blocked.round, third.round);
  assert.deepEqual(blocked.rows, third.rows);
  await click('offline');
  const changed = await click('race');
  assert.ok(changed.changed);
  assert.equal(changed.round, third.round);
  assert.deepEqual(changed.rows.map(row => row.lane), third.rows.map(row => row.lane));
  assert.ok(await run(() => document.querySelector('#draw').disabled && !document.querySelector('#confirm').hidden));
  await capture('changed');
  assert.ok((await click('confirm')).archived);
  await draw(4, 3);
  panel.setSize(900, 660);
  await delay(300);
  assert.ok(await run(() => document.documentElement.scrollWidth <= innerWidth));
  await capture('compact');
  panel.setSize(1080, 792);
  await click('roster', 4);
  await click('confirm');
  await click('app', 3);
  await click('app', 4);
  for (const id of [2, 3, 4]) await click('auto', id);
  await draw(5, 5);
  await capture('five-apps');
  if (cloud) for (let i = 0; i < 4; i++) await draw(5, 5);
  assert.ok((await click('drop')).archived);
  await click('roster', 3);
  await click('confirm');
  await draw(4, 4);
  await click('app', 4);
  await draw(4, 3);
  await click('roster', 1);
  await click('confirm');
  await draw(3, 2);
  await click('roster', 4);
  await click('confirm');
  await draw(2, 2);
  await click('roster', 2);
  await click('confirm');
  await draw(1, 1);
  await click('roster', 2);
  await click('confirm');
  await click('app', 2);
  await draw(2, 2);
  const initial = current();
  const previousClients = [...initial.apps.values()];
  const reset = await click('reset');
  assert.equal(reset.round, 0);
  assert.equal(reset.rows.filter(r => r.connected).length, 3);
  assert.equal(reset.rows.filter(r => r.present).length, 5);
  assert.equal(reset.rows.some(r => r.lane || r.fail), false);
  assert.notEqual(current(), initial);
  assert.equal(initial.apps.size, 0);
  assert.ok(previousClients.every(client => !client.alive));
  await verifyClosed(initial);
  await draw(5, 3);
  await current().stop();
  await verifyClosed(current());
  assert.deepEqual(errors, []);
  const report = { startedAt, completedAt: new Date().toISOString(), cloud, verifiedCloudClosures: cloud ? 2 : 0,
    steps, rounds, lcu, reset: true, offlineBlocked: true,
    rosterChangedDuringRead: true, reconnectWithoutReplay: true, checkedSecondary: true, liveGame: false, discord: false };
  await writeFile(path.join(output, 'result.json'), JSON.stringify(report, null, 2));
  console.log('多人沙盒通過 ' + steps.length + ' 次操作，' + rounds.length + ' 輪同步抽籤');
}
