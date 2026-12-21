import test from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { createSyncRoomServer } from '../server/syncRoomServer.js';
import { groupScenario } from './helpers/groupScenario.js';
import { watchClient } from '../src/desktop/lcuEvents.js';
import { createBackground } from '../src/desktop/background.js';
import { trustFixture, waitUntil } from './helpers/roomTrustFixture.js';

test('v2 本機群組、跨大廳隔離、指定與隊長轉移', async t => {
  const server = await createSyncRoomServer({ port: 0 });
  t.after(() => server.close());
  await groupScenario(t, server.url);
});

test('訂閱去重、斷線備援、退避重連與舊連線隔離', () => {
  const sockets = [];
  class Socket extends EventEmitter {
    constructor() { super(); sockets.push(this); }
    sent = [];
    send(value) { this.sent.push(JSON.parse(value)); }
    terminate() { this.closed = true; }
  }
  let count = 0, now = 0;
  const watcher = watchClient(() => count++, Socket, () => now);
  const client = { port: 1 };
  watcher.update(client);
  watcher.update(client);
  assert.equal(sockets.length, 1);
  const [ws] = sockets;
  ws.emit('open');
  assert.equal(ws.sent.length, 3);
  assert.ok(watcher.ready());
  ws.emit('message', JSON.stringify([8, ws.sent[1][1], { uri: '/lol-gameflow/v1/gameflow-phase' }]));
  assert.equal(count, 2);
  ws.emit('close');
  assert.equal(watcher.ready(), false);
  watcher.update(client);
  assert.equal(sockets.length, 1);
  now = 3000;
  watcher.update({ port: 2 });
  sockets[1].emit('open');
  ws.emit('close');
  assert.ok(watcher.ready());
  watcher.reset();
  assert.ok(sockets[1].closed);
});

test('無視窗重播結果只套用、回報、通知一次', async () => {
  const calls = [];
  const state = { localSession: 1, memberId: 'a', connection: 'connected', consentContext: 1, autoApply: true,
    authorizedResultId: 'x', room: { members: [{ id: 'a', name: 'a' }], result: { id: 'x', results: [{ name: 'a', main: '中路' }] } } };
  const bg = createBackground({ lobby: { applyRoles: async () => { calls.push('apply'); return { ok: true }; } },
    sync: { state: () => state, client: { command: async () => calls.push('report') } },
    notify: text => calls.push(text), send() {} });
  await Promise.all([bg.observed(state), bg.observed(state)]);
  await bg.observed(state);
  assert.equal(calls.length, 3);
  assert.match(calls[1], /已成功/);
});

test('隊長斷線 15 秒後接任，舊隊長不能以舊連線取回權限', async t => {
  const server = await createSyncRoomServer({ port: 0 });
  t.after(() => server.close());
  const { launch } = trustFixture(t, server.url);
  const a = await launch(0), b = await launch(1);
  for (const app of [a, b]) {
    app.lobby.partyId = 'bbbbbbbbbbbbbbbb';
    await app.controls.groupConnect(server.url, app.lobby, false);
  }
  const memberId = (await b.state()).memberId;
  await a.command({ type: 'approve', memberId });
  await waitUntil(async () => (await b.state()).room.members);
  a.client.socket.close();
  await waitUntil(async () => (await a.state()).connection === 'reconnecting');
  await waitUntil(async () => (await a.state()).connection === 'connected');
  assert.ok((await a.state()).localIsHost);
  a.client.disconnect();
  await new Promise(r => setTimeout(r, 14500));
  assert.notEqual((await b.state()).room.hostId, memberId);
  await waitUntil(async () => (await b.state()).room.hostId === memberId);
});

test('沒有安裝工具的 LoL 隊長較晚加入，不會接管既有抽籤隊長', async t => {
  const server = await createSyncRoomServer({ port: 0 });
  t.after(() => server.close());
  const { launch } = trustFixture(t, server.url);
  const [first, leader] = await Promise.all([launch(1), launch(0)]);
  for (const app of [first, leader]) {
    app.lobby.partyId = '11111111-2222-3333-4444-555555555555';
    app.lobby.players[0].isLeader = true;
    await app.controls.groupConnect(server.url, app.lobby, false);
  }
  await waitUntil(async () => (await first.state()).room.pendingMembers?.length);
  await first.command({ type: 'approve', memberId: (await leader.state()).memberId });
  await waitUntil(async () => (await leader.state()).room.members);
  assert.equal((await leader.state()).room.hostId, (await first.state()).memberId);
  assert.equal((await first.state()).localIsHost, true);
});

test('只接受首次確認的隊長結果，單次計分與替代 Discord 傳送', async () => {
  const calls = [];
  const store = {
    state: {},
    publicData: () => ({ discord: { enabled: true, activeDestinationId: 'x', destinations: [{ id: 'x', label: 'test' }] } }),
    update: async () => { calls.push('stats'); return { stats: {} }; },
    sendDraw: async () => calls.push('send')
  };
  const bg = createBackground({ store, send() {} });
  const result = { id: 'group:100:1', results: [] };
  bg.drawn(result);
  bg.drawn(result);
  await new Promise(r => setImmediate(r));
  assert.deepEqual(calls, ['stats', 'send']);
});

test('無視窗時自動加入，換大廳離開，帳號切換不沿用授權', async t => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const team = { localPlayerId: 'a', partyId: 'abcdef1234567890', players: [
    { name: '甲#1', id: 'a', isLeader: true }, { name: '甲#2', id: 'b' }
  ] };
  const calls = [];
  const store = { state: { preferences: {} } };
  const { groupKey } = await import('../src/desktop/roomTrust.js');
  const sync = {
    state: () => ({ connection: sync.group ? 'connected' : 'disconnected' }),
    getSessionPlayerId: () => 'a', skipCurrentResult() {},
    async groupConnect(url, snapshot) { calls.push('connect'); sync.group = groupKey(snapshot); },
    async depart() { calls.push('leave'); sync.group = null; }
  };
  const bg = createBackground({ store, sync, send() {}, lobby: { getLobby: async () => ({ ok: true, lobby: team }) } });
  store.state.preferences = await bg.preparePreferences({ groupSync: true, syncUrl: 'ws://127.0.0.1:1234/sync' });
  const tick = async () => { t.mock.timers.tick(1100); await new Promise(r => setImmediate(r)); };
  bg.configure(true);
  bg.changed({ ok: true, lobby: team });
  await tick();
  assert.deepEqual(calls, ['connect']);
  for (const phase of ['Matchmaking', 'ChampSelect', 'InProgress', 'EndOfGame']) {
    bg.changed({ ok: false }, phase);
    await tick();
  }
  assert.deepEqual(calls, ['connect']);
  bg.changed({ ok: true, lobby: { ...team, partyId: 'bbbbbbbbbbbbbbbb' } });
  await tick();
  assert.deepEqual(calls, ['connect', 'leave', 'connect']);
  bg.changed({ ok: true, lobby: { ...team, localPlayerId: 'b' } });
  await tick();
  assert.deepEqual(calls, ['connect', 'leave', 'connect', 'leave']);
  assert.match(bg.snapshot().problem, /帳號不同/);
  bg.stop();
});

test('LCU 1～5 人與同名不同標籤，切換階段、用戶端重啟及事件合併', async t => {
  const { createLobbySource, registerLobbyIpc } = await import('../src/desktop/lobbyIpc.js');
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const sockets = [], received = [];
  class Socket extends EventEmitter {
    constructor() { super(); sockets.push(this); }
    send() {}
    terminate() {}
  }
  let count = 1, phase = 'Lobby', reads = 0, discoveries = 0;
  const source = createLobbySource({ read: true }, null, {
    Socket, discover: async () => ({ port: ++discoveries }),
    request: async (_, path) => {
      reads++;
      if (path.endsWith('gameflow-phase')) return phase;
      if (path.endsWith('/lobby')) {
        const members = Array.from({ length: count }, (_, i) => ({ summonerId: i+1, puuid: 'u'+i }));
        return { members, localMember: members[0], partyId: '1111111122222222' };
      }
      return { gameName: '同名', tagLine: 'TW' + path.split('/').at(-1) };
    }
  });
  const service = registerLobbyIpc({ ipcMain: { handle() {} }, getWindow: () => null, persistent: true,
    source, onLobby: (reply, phase) => received.push(reply.ok ? reply.lobby.players.length : phase) });
  t.after(() => service.detach());
  const tick = async ms => { t.mock.timers.tick(ms); await new Promise(r => setImmediate(r)); };
  const wake = () => sockets.at(-1).emit('message', JSON.stringify([8,'OnJsonApiEvent_lol-lobby_v2_lobby',{uri:'/lol-lobby/v2/lobby'}]));
  service.setFollow(true);
  await tick(0);
  sockets[0].emit('open');
  await tick(40);
  for (count of [2,3,4,5,3]) {
    const before = reads;
    wake(); wake(); wake();
    await tick(40);
    assert.equal(reads-before, count+4);
  }
  phase = 'InProgress';
  wake();
  await tick(40);
  const before = reads;
  await tick(30000);
  assert.equal(reads, before);
  phase = 'Lobby';
  sockets[0].emit('close');
  await tick(40);
  assert.equal(source.interval(), 3000);
  await tick(3000);
  assert.ok(reads > before);
  service.refresh();
  await tick(0);
  sockets.at(-1).emit('open');
  await tick(40);
  assert.equal(source.interval(), 30100);
  assert.equal(discoveries, 2);
  assert.deepEqual(received, [1,2,3,4,5,3,'InProgress',3,3]);
});

test('套用期間切換帳號或封存結果，舊回覆不觸發通知或回報', async () => {
  for (const mode of ['account', 'archived', 'session']) {
    const pending = Promise.withResolvers();
    const calls = [];
    const state = {
      localSession: 1, memberId: 'x', connection: 'connected', consentContext: 1, autoApply: true,
      authorizedResultId: 'round', room: {
        members: [{ id: 'x', name: '甲#TW1' }],
        result: { id: 'round', results: [{ name: '甲#TW1', main: '上路' }] }
      }
    };
    const bg = createBackground({
      lobby: { applyRoles: () => pending.promise },
      sync: { state: () => state, getSessionPlayerId() {}, client: { command: () => calls.push('report') } },
      notify: () => calls.push('notify'), send() {}
    });
    const switchTo = id => bg.changed({ ok: true, lobby: { localPlayerId: id, players: [{ id }] } });
    switchTo('a');
    const finished = bg.observed(state);
    assert.ok(bg.snapshot().receipt.working);
    if (mode === 'account') switchTo('b');
    if (mode === 'archived') state.room.result.archived = true;
    if (mode === 'session') state.localSession++;
    pending.resolve({ ok: true });
    await finished;
    assert.deepEqual(calls, []);
    if (mode === 'account') assert.equal(bg.snapshot().receipt, undefined);
    bg.stop();
  }
});

test('好友同步設定存檔成功才更新背景，一般偏好不重啟同步', async () => {
  const { registerDataIpc } = await import('../src/desktop/dataIpc.js');
  const handlers = new Map();
  const calls = [];
  registerDataIpc({
    ipcMain: { handle: (key, value) => handlers.set(key, value) }, isSender: () => true,
    store: { async savePreferences(patch) {
      if (patch.groupSync === true) throw new Error('模擬寫入失敗');
      calls.push('saved');
    } },
    onGroupChange: () => calls.push('configure')
  });
  const save = patch => handlers.get('data:save-preferences')(null, patch);
  assert.equal((await save({ groupSync: true })).ok, false);
  assert.deepEqual(calls, []);
  await save({ closeAction: 'tray' });
  await save({ groupSync: false });
  assert.deepEqual(calls, ['saved', 'saved', 'configure']);
});
