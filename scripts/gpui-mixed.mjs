// Reuse the desktop compatibility scenarios with one or two real GPUI
// background workers. No production CLI, profile, LCU or webhook is involved.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import path from 'node:path';
import { createInterface } from 'node:readline';
import { setTimeout as wait } from 'node:timers/promises';
import { createSyncRoomServer } from '../server/syncRoomServer.js';
import { mixed } from './tauri-mixed.mjs';
import { applyDrawToStats } from '../src/domain/stats.js';

const exe = path.resolve(process.env.GPUI_TEST_EXE || '');
assert.match(path.basename(exe), /^lol_draw_gpui_preview-[a-f0-9]+\.exe$/);
const binary = await readFile(exe);
assert.ok(binary.includes('integration::mixed_peer') && binary.includes('GPUI_REPLY '), 'expected GPUI Rust test executable');
process.env.GPUI_TEST_EXE = exe;
const names = ['房主#TW1', '隊友#TW2', '小石#TW3', '小葉#TW4', '小草#TW5'];

function actor(url, group, lobby) {
  assert.match(url, /^ws:\/\/127\.0\.0\.1:\d+\/(sync|rooms)$/);
  lobby ??= {
    partyId: 'abcd1234-1234-4444-aaaa-111111111111', localPlayerId: group ? 'fixture-1' : 'fixture-0',
    mapId: 11, queueId: 420, isCustom: false, players: names.map((name, i) => ({
      name, id: 'fixture-' + i, isLeader: i === 0, firstPosition: 'FILL', secondPosition: 'UNSELECTED'
    }))
  };
  const child = spawn(exe, ['--ignored', '--exact', 'integration::mixed_peer', '--nocapture'], {
    env: { ...process.env, LOL_ROOM_SERVICE_URL: url }, windowsHide: true, stdio: ['pipe', 'pipe', 'inherit']
  });
  const pending = [];
  const fail = err => { for (const request of pending.splice(0)) request.reject(err); };
  child.once('error', fail);
  child.stdin.on('error', fail);
  const closed = new Promise(resolve => child.once('close', code => {
    fail(new Error('GPUI worker stopped: ' + code));
    resolve(code);
  }));
  createInterface({ input: child.stdout }).on('line', line => {
    if (line.startsWith('GPUI_REPLY ')) pending.shift().resolve(JSON.parse(line.slice(11)));
  });
  function raw(channel, ...args) {
    const request = Promise.withResolvers();
    pending.push(request);
    child.stdin.write(JSON.stringify({ channel, args }) + '\n');
    return request.promise;
  }
  async function call(method, payload) {
    const channel = { getState: 'sync-room:get-state', connect: 'sync-room:connect', command: 'sync-room:command',
      saveDataPreferences: 'data:save-preferences', initializeData: 'data:initialize' }[method] || method;
    const reply = await raw(channel, payload ?? {});
    assert.ok(reply.ok, method + ' ' + (reply.message ?? 'failed'));
    return reply.state ?? reply.value ?? reply;
  }
  async function until(predicate, label) {
    const deadline = Date.now() + 18000;
    do {
      const state = await call('getState');
      if (predicate(state)) return state;
      await wait(60);
    } while (Date.now() < deadline);
    throw new Error(label);
  }
  return {
    raw, call, until,
    ready: (async () => {
      await call('initializeData');
      await call('test:fixture', lobby);
      await call('lol:set-follow', true);
    })(),
    async lobby() { return (await call('lol:read-lobby')).lobby; },
    async interrupt() { assert.equal((await call('test:disconnect')).connection, 'reconnecting'); },
    async check(expected) {
      const events = await raw('test:events');
      const notices = events.filter(([key]) => key === 'test:notification').map(([, id]) => id);
      assert.equal(notices.length, expected);
      assert.equal(new Set(notices).size, expected);
      assert.equal(events.filter(([key]) => key === 'app:stats').length, 1);
      assert.equal((await raw('app:background')).delivery, null);
    },
    async close() {
      child.stdin.end();
      const timer = setTimeout(() => child.kill(), 5000);
      try { assert.equal(await closed, 0); } finally { clearTimeout(timer); }
    }
  };
}

// Same signals as the Tauri smoke renderer. During "parked" the actor runs
// without any view and receives a fresh draw after the other peer reconnects.
async function participate({ url, lobby, group, roomId }) {
  const app = actor(url, group, lobby);
  const { call, until, raw } = app;
  const command = payload => call('command', payload);
  const stats = async () => (await call('initializeData')).data.stats;
  try {
    await app.ready;
    if (group) {
      await call('saveDataPreferences', { groupSync: true, autoApplyRoles: true, syncUrl: url });
      await until(s => s.localIsHost && s.room?.protocol === 2 && s.room.lobbySynced, 'group host');
      console.log('created');
      const pending = await until(s => s.room?.pendingMembers?.length === 1, 'group pending');
      const guest = pending.room.pendingMembers[0];
      assert.ok(guest.fingerprint && !guest.deviceId);
      await command({ type: 'approve', memberId: guest.id, remember: true });
      const host = await until(s => s.consentContext && s.room?.preferences?.[guest.name] === '打野', 'guest preferences');
      await command({ type: 'draw', revision: host.room.revision, consentContext: host.consentContext });
      const drawn = await until(s => s.room?.applyStatus?.[guest.id] === 'applied' &&
        s.room.applyStatus[s.memberId] === 'applied', 'initial reports');
      assert.deepEqual(await stats(), applyDrawToStats({}, drawn.room.result.results));
      await command({ type: 'transfer', memberId: guest.id, revision: drawn.room.revision });
      await until(s => s.room?.hostId === guest.id && !s.localIsHost, 'host transfer');
      await until(s => s.groupVerified && s.trustedMemberIds?.includes(guest.id), 'pair survives transfer');
    } else {
      const joined = await call('connect', { action: 'join', url, roomId, name: names[1], remember: true, autoApply: true });
      assert.ok(joined.room.pendingApproval && !joined.room.members && !joined.room.result);
      console.log('created');
    }
    const before = await until(s => s.consentContext && !s.localIsHost &&
      s.trustedMemberIds?.includes(s.room.hostId), 'trusted guest');
    const scores = await stats();
    await raw('test:events');
    console.log('ready');
    await until(s => s.room?.members?.some(m => m.id === s.room.hostId && !m.connected), 'host offline');
    await until(s => s.consentContext && s.room?.members?.some(m => m.id === s.room.hostId && m.connected), 'host back');
    console.log('parked');
    await wait(900);
    const after = await until(s => s.room?.result?.version === before.room.resultVersion + 1 &&
      s.room.applyStatus?.[s.memberId] === 'applied', 'background reports');
    assert.equal(after.room.roomId, before.room.roomId);
    const bg = await raw('app:background');
    assert.equal(bg.receipt.id, after.room.result.id);
    assert.equal(bg.receipt.reportFailed, false);
    await raw('app:resume');
    assert.deepEqual(await stats(), scores);
    const events = await raw('test:events');
    assert.deepEqual(events.filter(([k]) => k === 'test:notification'), [['test:notification', bg.receipt.id]]);
    assert.ok(!events.some(([k]) => k === 'app:stats'));
    console.log('ok');
  } finally { await app.close(); }
}

async function pairing() {
  const server = await createSyncRoomServer({ port: 0 });
  const a = actor(server.url, false);
  const b = actor(server.url, true);
  const peers = [a, b];
  const enable = app => app.call('saveDataPreferences', {
    syncUrl: server.url, groupSync: true, autoApplyRoles: false
  });
  const stop = async () => {
    for (const app of peers) await app.call('lol:set-follow', false);
    for (const app of peers) await app.until(s => !s.groupMode, 'left group');
  };
  const start = async (host, guest, n) => {
    for (const app of peers) {
      const lobby = await app.lobby();
      lobby.partyId = 'abcd1234-1234-4444-aaaa-11111111111' + n;
      await app.call('test:fixture', lobby);
    }
    await host.call('lol:set-follow', true);
    await host.until(s => s.localIsHost && s.room?.lobbySynced, 'new leader ' + n);
    await guest.call('lol:set-follow', true);
  };
  const verify = async n => {
    for (const app of peers) {
      const state = await app.until(s => s.groupVerified && s.room?.members?.filter(m => m.connected && m.approved).length === 2 &&
        s.trustedPeers?.some(p => p.groupPair), 'mutual pairing ' + n);
      assert.equal(state.autoApply, false);
      assert.notEqual(state.confirmCaptain, true);
      assert.equal(state.trustedPeers.length, 1);
      assert.equal(state.trustedPeers[0].canAutoJoin, false);
      assert.equal(state.trustedPeers[0].canApprove, false);
    }
    console.log('paired', n);
  };
  try {
    await Promise.all(peers.map(p => p.ready));
    await enable(a);
    await a.until(s => s.localIsHost && s.room?.lobbySynced, 'first leader');
    await enable(b);
    const pending = await a.until(s => s.room?.pendingMembers?.length, 'first approval');
    assert.equal((await b.call('getState')).room.pendingApproval, true);
    const request = await b.call('getState');
    await b.call('command', { type: 'withdraw', localSession: request.localSession });
    await a.until(s => !s.room?.pendingMembers?.length, 'withdraw');
    for (const reason of ['withdrawn', 'declined']) {
      await b.until(s => !s.room, reason);
      assert.equal((await b.raw('lol:read-lobby', 'reapply')).ok, false);
      await b.call('lol:read-lobby', 'refresh');
      await wait(5200);
      assert.equal((await a.call('getState')).room.pendingMembers?.length ?? 0, 0);
      await b.call('lol:read-lobby', 'reapply');
      const next = await a.until(s => s.room?.pendingMembers?.length, 'reapply ' + reason);
      assert.equal(next.room.pendingMembers.length, 1);
      assert.equal(next.room.hostId, pending.room.hostId);
      await a.call('command', { type: reason === 'withdrawn' ? 'remove' : 'approve',
        memberId: next.room.pendingMembers[0].id });
    }
    console.log('withdraw, decline, cooldown and reapply ok');
    await verify(1);
    await stop();
    await start(a, b, 2);
    await verify(2);
    await stop();
    await start(b, a, 3);
    await verify(3);
    const peer = (await a.call('getState')).trustedPeers[0];
    await a.call('command', { type: 'forget', id: peer.id });
    await stop();
    await start(b, a, 4);
    await a.until(s => s.room?.members && s.trustError, 'revocation preserved on guest');
    const revoked = await a.call('getState');
    assert.equal(revoked.groupVerified, false);
    assert.equal(revoked.confirmCaptain, true);
    assert.equal(revoked.trustedPeers.length, 0);
    await stop();
    await start(a, b, 5);
    await a.until(s => s.room?.pendingMembers?.length, 'revocation requires approval');
    await wait(400);
    assert.equal((await b.call('getState')).room.pendingApproval, true);
    console.log('revocation ok');
  } finally {
    await Promise.allSettled(peers.map(app => app.close()));
    await server.close();
  }
}

if (process.argv.includes('--pairing')) {
  await pairing();
} else if (process.argv.includes('--participant')) {
  await participate(JSON.parse(process.env.TAURI_SMOKE_CONFIG));
} else {
  const participant = [process.execPath, import.meta.filename, '--participant'];
  const pairs = {
    gpui: { clientFactory: actor, participant, guestPairsOnApproval: true },
    tauri: { clientFactory: actor, guestPairsOnApproval: true },
    electron: { participant }
  };
  for (const [name, options] of Object.entries(pairs)) {
    if (process.argv.includes('--only') && !process.argv.includes(name)) continue;
    console.log('GPUI × ' + name);
    await mixed(options);
  }
}
