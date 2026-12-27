// Use real WebSocket clients and synthetic LCU fixtures on both sides.
// Node is only the test controller. Both desktop processes own their sessions.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { createInterface } from 'node:readline';
import { setTimeout as wait } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import electron from 'electron';
import { createSyncRoomServer } from '../server/syncRoomServer.js';
import { applyDrawToStats } from '../src/domain/stats.js';

const root = fileURLToPath(new URL('../', import.meta.url));
const profile = process.argv.includes('--debug') ? 'debug' : 'release';
const exe = process.env.TAURI_SMOKE_EXE || path.join(root, 'src-tauri', 'target', profile, 'lol-draw.exe');
const cloud = process.argv.includes('--cloud');
const names = ['房主#TW1', '隊友#TW2', '小石#TW3', '小葉#TW4', '小草#TW5'];

async function createServer(work) {
  if (!cloud) return createSyncRoomServer({ port: 0 });
  const { Miniflare, Log, LogLevel, convertV4MiniflareOptions } = await import('miniflare');
  const mf = new Miniflare(convertV4MiniflareOptions({
    name: 'tauri-mixed',
    modules: ['server/cloudflare/worker.js', 'src/domain/syncRoom.js', 'src/domain/draw.js',
      'src/domain/randomIndex.js', 'src/domain/roomDiscovery.js', 'src/domain/roomVisibility.js',
      'src/domain/roomIdentity.js'].map(file => ({ type: 'ESModule', path: path.join(root, file) })),
    modulesRoot: root, compatibilityDate: '2026-11-11', host: '127.0.0.1', port: 0,
    durableObjects: {
      SYNC_ROOMS: { className: 'SyncRoomDurableObject', useSQLite: true },
      TEAM_INDEX: { className: 'TeamIndexDurableObject', useSQLite: true }
    },
    resourcePersistencePath: path.join(work, 'runtime'),
    ratelimits: { ROOM_CONNECTION_LIMITER: { namespace_id: '2026111101', simple: { limit: 60, period: 60 } } },
    log: new Log(LogLevel.ERROR)
  }));
  try {
    const url = new URL(await mf.ready);
    return { url: url.origin.replace(/^http/u, 'ws') + '/rooms', close: () => mf.dispose() };
  } catch (error) { await mf.dispose(); throw error; }
}

function peer(url, group) {
  const env = { ...process.env, LOL_ROOM_SERVICE_URL: url, ROOM_SMOKE_RUN: Date.now() + '-' + process.pid,
    ROOM_SMOKE_ROLE: group ? 'guest' : 'host' };
  delete env.ELECTRON_RUN_AS_NODE;
  const child = spawn(electron, [path.join(root, 'scripts', 'tauri-peer.mjs'), '--no-lcu'], {
    cwd: root, env, stdio: ['ignore', 'inherit', 'inherit', 'ipc'], windowsHide: true
  });
  const ready = Promise.withResolvers();
  const pending = new Map([[0, ready]]);
  let id = 0;
  const fail = error => {
    for (const request of pending.values()) request.reject(error);
    pending.clear();
  };
  child.once('error', fail);
  const stopped = new Promise(resolve => child.once('close', (code, signal) => {
    fail(new Error('Electron participant closed: ' + (signal ?? code)));
    resolve();
  }));
  child.on('message', ({ id, error, value }) => {
    const request = pending.get(id);
    if (error) request?.reject(new Error(error));
    else request?.resolve(value);
    pending.delete(id);
  });
  function send(action, ...args) {
    const request = Promise.withResolvers();
    pending.set(++id, request);
    child.send({ action, id, args }, error => { if (error) fail(error); });
    return request.promise;
  }
  async function call(method, payload) {
    const reply = await send('run', String(async (_, method, payload) => {
      const api = window.lolDesktop;
      return method in api ? api[method](payload) : api.syncRoom[method](payload);
    }), method, payload);
    assert.ok(reply.ok, method + ' ' + (reply.message ?? 'failed'));
    return reply.state ?? reply.value;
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
    ready: ready.promise, call, send, until, pid: child.pid,
    async lobby() {
      return (await send('run', String(async () => window.lolDesktop.readLobby()))).lobby;
    },
    async interrupt() {
      // Observe loss independently of the controller's polling speed.
      await send('run', String(() => {
        window.sawReconnect = false;
        window.lolDesktop.syncRoom.onState(state => {
          if (state.connection === 'reconnecting') window.sawReconnect = true;
        });
      }));
      await send('disconnect');
      await send('run', String(async ({ wait }) => wait(() => window.sawReconnect, 'disconnect not observed')));
    },
    async check(expected) {
      const metrics = await send('metrics');
      assert.equal(metrics.writes.length, expected, 'reconnect duplicated an LCU write');
      assert.equal(metrics.sends.length, 0);
      assert.deepEqual(metrics.errors, []);
    },
    async close() {
      const timer = setTimeout(() => child.kill(), 5000);
      if (child.connected) child.send({ action: 'shutdown' }, () => {});
      await stopped;
      clearTimeout(timer);
    }
  };
}

async function scenario(url, group, work, { clientFactory = peer, participant = [exe], guestPairsOnApproval = false } = {}) {
  const client = clientFactory(url, group);
  const command = cmd => client.call('command', cmd);
  let tauri;
  const run = async () => {
    await client.ready;
    const lobby = await client.lobby();
    assert.deepEqual(lobby.players.map(p => p.name), names);
    lobby.localPlayerId = group ? 'fixture-0' : 'fixture-1';
    let roomId;
    if (!group) {
      await client.call('connect', { action: 'create', name: names[0], url, autoApply: true });
      const host = await command({ type: 'sync-lobby', names });
      roomId = host.room.roomId;
    }
    const env = { ...process.env, LOL_ROOM_SERVICE_URL: url,
      TAURI_SMOKE_CONFIG: JSON.stringify({ lobby, url, roomId, group }) };
    tauri = spawn(participant[0], participant.slice(1), { cwd: work, env, windowsHide: true, stdio: ['ignore', 'pipe', 'inherit'] });
    const closed = new Promise(resolve => tauri.once('close', resolve));
    const phases = [];
    for await (const line of createInterface({ input: tauri.stdout })) {
      console.log(cloud ? 'cloud-local' : 'loopback', group ? 'group' : 'manual', line);
      phases.push(line);
      if (line === 'created') {
        if (group) {
          await client.call('saveDataPreferences', { groupSync: true, autoApplyRoles: true, syncUrl: url });
          const guest = await client.until(s => s.groupMode && s.room?.members && !s.localIsHost, 'group admission');
          let trusted;
          if (guestPairsOnApproval) {
            trusted = await client.until(s => s.groupVerified && s.trustedMemberIds?.includes(guest.room.hostId), 'automatic guest pairing');
            assert.ok(trusted.trustedPeers.some(p => p.groupPair));
          } else {
            assert.equal(guest.groupVerified, false);
            trusted = await command({ type: 'trust', memberId: guest.room.hostId });
          }
          assert.ok(trusted.groupVerified);
          await command({ type: 'draw-settings', drawMode: 'custom', preferences: { [names[1]]: '打野' },
            revision: trusted.room.revision });
        } else {
          const pending = await client.until(s => s.room?.pendingMembers?.length === 1, 'manual admission');
          await command({ type: 'approve', memberId: pending.room.pendingMembers[0].id, remember: true });
        }
      } else if (line === 'ready') {
        const host = await client.until(s => s.localIsHost && s.consentContext, 'captain transfer');
        if (group) {
          assert.equal(host.room.result.version, 1);
          assert.equal(host.room.result.results.find(row => row.name === names[1]).main, '打野');
          assert.deepEqual((await client.call('initializeData', {})).data.stats, {});
        }
        await client.interrupt();
        const resumed = await client.until(s => s.localIsHost && s.consentContext && s.connection === 'connected', 'resume');
        assert.equal(resumed.room.roomId, host.room.roomId);
        assert.equal(resumed.memberId, host.memberId);
      } else if (line === 'parked') {
        const host = await client.call('getState');
        await command({ type: 'draw', revision: host.room.revision, consentContext: host.consentContext });
        const expected = group ? 2 : 1;
        const drawn = await client.until(s => s.room?.result?.version === expected &&
          Object.values(s.room.applyStatus ?? {}).filter(v => v === 'applied').length === 2, 'background receipts');
        assert.deepEqual((await client.call('initializeData', {})).data.stats, applyDrawToStats({}, drawn.room.result.results));
        await client.check(expected);
      } else assert.equal(line, 'ok');
    }
    assert.equal(await closed, 0);
    assert.deepEqual(phases, ['created', 'ready', 'parked', 'ok']);
  };
  let timer;
  try {
    await Promise.race([run(), new Promise((_, reject) => {
      timer = setTimeout(() => reject(new Error('mixed desktop timeout')), 90000);
    })]);
  } finally {
    clearTimeout(timer);
    if (tauri && tauri.exitCode === null) tauri.kill();
    await client.close();
  }
}

export async function mixed(options = {}) {
  if (!options.participant) {
    const binary = await readFile(exe);
    assert.ok(binary.includes('TAURI_SMOKE_CONFIG') && binary.includes('smoke:expected'), 'expected --features smoke');
  }
  for (const group of [false, true]) {
    const work = await mkdtemp(path.join(os.tmpdir(), 'lol-draw-mixed-'));
    const server = await createServer(work);
    try {
      assert.match(server.url, /^ws:\/\/127\.0\.0\.1:\d+\/(sync|rooms)$/);
      await scenario(server.url, group, work, options);
    } finally {
      await server.close();
      await rm(work, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
    }
  }
}

if (import.meta.filename === process.argv[1]) await mixed();
