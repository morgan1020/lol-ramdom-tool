import test from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { setImmediate as flush } from 'node:timers/promises';
import { clientAccess, createLobbySource, registerLobbyIpc } from '../src/desktop/lobbyIpc.js';
import { ClientError } from '../src/desktop/lcu.js';

const account = '本機#TEST';
function team(other = '朋友#TEST') {
  return { ok: true, lobby: {
    localPlayerId: 'a', fetchedAt: '2026-01-01T01:00:00Z',
    players: [{ id: 'a', name: account }, { id: 'b', name: other }]
  } };
}

function setup(t, options = {}) {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const handlers = {};
  const events = [];
  const writes = [];
  const window = {
    isDestroyed: () => false,
    webContents: { send: (event, data) => events.push({ event, data }) }
  };
  const room = {
    client: { getState: () => ({ connection: 'disconnected', room: null }) },
    getAuthorizedResult: () => null, getSessionPlayerId: () => 'a', skipCurrentResult() {}, ...options.room
  };
  const source = {
    read: () => team(),
    poll: () => team(),
    reset() {},
    apply: (results, context) => { writes.push({ results, context }); return { ok: true }; },
    ...options.source
  };
  const service = registerLobbyIpc({
    ipcMain: { handle: (name, fn) => { handlers[name] = fn; } }, isSender: event => event === window,
    getWindow: () => window, getRoom: () => room, source
  });
  t.after(() => service.detach());
  return {
    service, events, writes, room, handlers,
    follow: value => handlers['lol:set-follow'](window, value),
    read: () => handlers['lol:read-lobby'](window),
    apply: (...args) => handlers['lol:apply-roles'](window, ...args),
    tick: async ms => { t.mock.timers.tick(ms); await flush(); }
  };
}

test('正式 App、開發根目錄與明確的 desktop-smoke 才能讀取真實 LCU，其餘入口預設隔離', async () => {
  const access = (isPackaged, ...args) => clientAccess({
    projectRoot: path.resolve('.'), isPackaged, argv: ['electron', ...args]
  });
  assert.deepEqual(access(true), { production: true, read: true, apply: true });
  assert.deepEqual(access(false, '.'), { production: true, read: true, apply: true });
  assert.deepEqual(access(false, 'scripts/desktop-smoke.js'), { production: false, read: true, apply: false });
  assert.equal(access(false, 'scripts/desktop-smoke.js', '--apply-roles').apply, true);
  assert.equal(access(true, '--no-lcu').read, false);
  assert.equal(access(false, '.', '--no-lcu').apply, false);
  for (const script of ['scripts/ui-smoke.js', 'scripts/sync-room-ui-smoke.js', 'scripts/sync-room-ui-app.js',
    'scripts/sync-room-demo-app.js', 'new.js']) {
    const policy = access(false, script, '--apply-roles');
    assert.deepEqual(policy, { production: false, read: false, apply: false });
    const source = createLobbySource(policy);
    assert.equal((await source.read()).ok, false);
    assert.equal((await source.poll()).ok, false);
    assert.equal((await source.apply([], {})).ok, false);
  }
  const synthetic = createLobbySource(access(true), { read: () => team() });
  assert.deepEqual(await synthetic.poll(), team());
  assert.equal((await synthetic.apply([], {})).ok, false);
});

test('訂閱前、未知來源和無效參數都不啟動跟隨，重複設定不新增計時器', async t => {
  let calls = 0;
  const ui = setup(t, { source: { poll: () => { calls++; return team(); } } });
  for (const handler of Object.values(ui.handlers)) assert.equal((await handler(null, true)).ok, false);
  assert.equal(ui.follow('true').ok, false);
  await ui.tick(30000);
  assert.equal(calls, 0);
  ui.follow(true);
  ui.follow(false);
  ui.follow(true);
  ui.follow(true);
  await ui.tick(1);
  assert.equal(calls, 1);
  assert.deepEqual(ui.events, [{ event: 'lol:lobby-changed', data: team() }]);
  ui.follow(false);
  await ui.tick(30000);
  assert.equal(calls, 1);
  assert.deepEqual(await ui.read(), team());
});

test('只推送新名單或狀態，暫離時退避，恢復同一隊也能通知', async t => {
  let calls = 0;
  let reply = team();
  const ui = setup(t, { source: { poll: () => { calls++; return reply; } } });
  ui.follow(true);
  await ui.tick(1);
  reply = team();
  reply.lobby.fetchedAt = '較晚';
  reply.lobby.players.reverse();
  await ui.tick(3000);
  assert.equal(ui.events.length, 1);
  reply = team('另一位#TEST');
  await ui.tick(3000);
  reply = { ok: false, message: '尚未開啟大廳' };
  await ui.tick(3000);
  await ui.tick(4000);
  await ui.tick(7999);
  assert.equal(calls, 5);
  reply = team('另一位#TEST');
  await ui.tick(1);
  assert.deepEqual(ui.events.map(event => event.data), [
    team(), team('另一位#TEST'), { ok: false, message: '尚未開啟大廳' }, team('另一位#TEST')
  ]);
});

test('切換手動再重新跟隨，不會廣播前一次已取消的慢速回覆', async t => {
  const pending = Promise.withResolvers();
  let firstSignal;
  const ui = setup(t, { source: { poll: signal => {
    if (firstSignal) return team('新隊友#TEST');
    firstSignal = signal;
    return pending.promise;
  } } });
  ui.follow(true);
  await ui.tick(1);
  ui.follow(false);
  assert.equal(firstSignal.aborted, true);
  ui.follow(true);
  await ui.tick(1);
  pending.resolve(team());
  await flush();
  assert.deepEqual(ui.events.map(event => event.data), [team('新隊友#TEST')]);
});

test('手動與房間驗證共用完整查詢，不等待或沿用背景觀察，套用也能中止監看中的讀取', async t => {
  const signals = [];
  let reads = 0;
  const ui = setup(t, { source: {
    poll: signal => {
      signals.push(signal);
      return new Promise(resolve => signal.addEventListener('abort', () => resolve(team())));
    },
    read: () => { reads++; return team('最新#TEST'); }
  } });
  ui.follow(true);
  await ui.tick(1);
  const [explicit, trusted] = await Promise.all([ui.read(), ui.service.getLobby()]);
  assert.equal(reads, 1);
  assert.deepEqual(explicit, team('最新#TEST'));
  assert.deepEqual(trusted, explicit);
  assert.equal(signals[0].aborted, true);
  await ui.tick(3000);
  assert.equal((await ui.apply([], account, undefined, 'local-id')).ok, true);
  assert.equal(signals[1].aborted, true);
  assert.equal(ui.writes[0].context.expectedPlayerId, 'local-id');
  assert.deepEqual(ui.events, []);
});

test('手動重新讀取失敗後，即使大廳沒有變化也會推送恢復狀態', async t => {
  const ui = setup(t, { source: { read: () => ({ ok: false, message: '暫時無法讀取' }) } });
  ui.follow(true);
  await ui.tick(1);
  assert.equal((await ui.read()).ok, false);
  await ui.tick(3000);
  assert.deepEqual(ui.events.map(event => event.data), [team(), team()]);
});

test('不採用介面提供的房間結果或帳號識別，等待完整查詢期間撤銷授權也不能寫入', async t => {
  const pending = Promise.withResolvers();
  const ui = setup(t, { source: { read: () => pending.promise } });
  assert.equal((await ui.apply([], account, 'room:1')).ok, false);
  const result = { id: 'room:1', results: [{ name: account, main: '上路' }] };
  ui.room.getAuthorizedResult = () => result;
  const read = ui.read();
  const applying = ui.apply([], account, 'room:1');
  assert.equal((await ui.apply([], account, 'room:1')).ok, false);
  ui.room.getAuthorizedResult = () => null;
  pending.resolve(team());
  await read;
  assert.equal((await applying).ok, false);
  assert.deepEqual(ui.writes, []);
  ui.room.getAuthorizedResult = () => result;
  assert.equal((await ui.apply([], account, 'room:1', 'wrong')).ok, true);
  assert.deepEqual(ui.writes[0].results, result.results);
  assert.equal(ui.writes[0].context.expectedPlayerId, 'a');
  assert.equal(ui.writes[0].context.isCurrent(), true);
  ui.room.getSessionPlayerId = () => 'b';
  assert.equal(ui.writes[0].context.isCurrent(), false);
});

test('房間已綁定本機帳號時，換帳號即使顯示相同名稱也不能使用原房間的名單', async t => {
  const ui = setup(t, { room: {
    client: { getState: () => ({ connection: 'connected' }) },
    getSessionPlayerId: () => 'different-account'
  } });
  const response = await ui.read();
  assert.equal(response.ok, false);
  assert.match(response.message, /帳號已變更/);
  assert.equal((await ui.service.getLobby()).ok, true, '內部驗證仍需要讀取最新帳號');
});

test('房間套用權限在第一次處理完畢即失效，不能等待介面回報才撤銷', async t => {
  let current = { id: 'room:1', results: [{ name: account, main: '打野' }] };
  const ui = setup(t, { room: {
    getAuthorizedResult: () => current, skipCurrentResult: () => { current = null; }
  } });
  assert.equal((await ui.apply([], account, 'room:1')).ok, true);
  assert.equal((await ui.apply([], account, 'room:1')).ok, false);
  assert.equal(ui.writes.length, 1);
});

test('視窗關閉或重新載入後取消前一次讀取、套用及跟隨', async t => {
  const pending = Promise.withResolvers();
  const ui = setup(t, { source: { read: () => pending.promise } });
  ui.follow(true);
  const read = ui.read();
  const applying = ui.apply([], account, undefined, 'a');
  ui.service.detach();
  pending.resolve(team());
  assert.equal((await read).ok, false);
  assert.equal((await applying).ok, false);
  await ui.tick(30000);
  assert.deepEqual(ui.writes, []);
  assert.deepEqual(ui.events, []);
});

test('有房間或正在重連時不能略過房間授權，套用期間加入房間也要取消本機寫入', async t => {
  const ui = setup(t);
  assert.equal((await ui.apply([], account)).ok, false);
  assert.equal((await ui.apply([], account, undefined, 'a')).ok, true);
  const canWrite = ui.writes[0].context.isCurrent;
  assert.equal(canWrite(), true);
  for (const state of [
    { connection: 'connecting' }, { connection: 'connected' }, { connection: 'reconnecting' },
    { connection: 'disconnected', room: { closed: false } }
  ]) {
    ui.room.client.getState = () => state;
    assert.equal(canWrite(), false);
    assert.equal((await ui.apply([], account, undefined, 'a')).ok, false);
  }
  assert.equal(ui.writes.length, 1);
});

test('讀取或套用失敗不洩漏傳輸例外，僅轉送預先設計的使用者訊息', async t => {
  const nativeError = () => { throw new Error('sensitive native error'); };
  const ui = setup(t, { source: { read: nativeError, poll: () => { throw new ClientError('大廳已關閉'); }, apply: nativeError } });
  assert.doesNotMatch((await ui.read()).message, /sensitive/);
  assert.doesNotMatch((await ui.apply([], account, undefined, 'a')).message, /sensitive/);
  ui.follow(true);
  await ui.tick(1);
  assert.equal(ui.events[0].data.message, '大廳已關閉');
});
