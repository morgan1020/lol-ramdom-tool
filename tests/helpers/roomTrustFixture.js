import assert from 'node:assert/strict';
import { createCipheriv, createDecipheriv, randomBytes } from 'node:crypto';
import { mkdir, mkdtemp, rmdir, unlink } from 'node:fs/promises';
import path from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { registerSyncRoomIpc } from '../../src/desktop/syncRoomIpc.js';
import { SyncRoomClient } from '../../src/desktop/syncRoomClient.js';

// Isolated stand-in for Electron's system encryption. The actual system
// encryption path belongs to the separately sandboxed desktop smoke test.
function encryptionFixture() {
  const key = randomBytes(32);
  return {
    isEncryptionAvailable: () => true,
    encryptString(text) {
      const iv = randomBytes(12);
      const cipher = createCipheriv('aes-256-gcm', key, iv);
      const ciphertext = Buffer.concat([cipher.update(text, 'utf8'), cipher.final()]);
      return Buffer.concat([iv, cipher.getAuthTag(), ciphertext]);
    },
    decryptString(bytes) {
      const decipher = createDecipheriv('aes-256-gcm', key, bytes.subarray(0, 12));
      decipher.setAuthTag(bytes.subarray(12, 28));
      return Buffer.concat([decipher.update(bytes.subarray(28)), decipher.final()]).toString('utf8');
    }
  };
}

export async function waitUntil(check, message = '等待裝置信任或同步狀態逾時') {
  const end = Date.now() + 5000;
  while (Date.now() < end) {
    const value = await check();
    if (value) return value;
    await sleep(10);
  }
  assert.fail(message);
}

export function trustFixture(t, url, names = ['主持#DEMO', '隊員#DEMO', '手動#DEMO']) {
  const players = names.map((name, index) => ({ name, id: 'local-account-' + index }));

  async function profile() {
    const parent = path.resolve('release/room-trust-test');
    await mkdir(parent, { recursive: true });
    const directory = await mkdtemp(path.join(parent, 'session-'));
    t.after(async () => {
      await unlink(path.join(directory, 'room-trust.bin')).catch(error => { if (error.code !== 'ENOENT') throw error; });
      await rmdir(directory);
    });
    return { directory, encryption: encryptionFixture() };
  }

  async function launch(index, options = {}) {
    const user = options.user ?? await profile();
    const handlers = new Map();
    const published = [];
    const lobby = { players: structuredClone(players), localPlayerId: players[index].id };
    const controls = registerSyncRoomIpc({
      ...user,
      ipcMain: { handle: (channel, handler) => handlers.set(channel, handler) },
      isSender: () => true,
      getWindow: () => ({ isDestroyed: () => false, webContents: { send: (_, value) => published.push(value) } }),
      getLobby: options.getLobby ?? (async () => ({ ok: true, lobby })),
      discover: options.discover,
      createClient: props => new SyncRoomClient({ ...props, requestTimeoutMs: 3000, reconnectDelayMs: 20,
        maxReconnectAttempts: 2, ...options.clientOptions })
    });
    const { client } = controls;
    t.after(() => client.destroy());
    const invoke = (name, payload) => handlers.get('sync-room:' + name)(null, payload);
    const state = async () => (await invoke('get-state')).state;
    const request = async (method, payload) => {
      const reply = await invoke(method, payload);
      assert.equal(reply.ok, true, reply.message);
      return reply.state;
    };
    const command = payload => request('command', payload);
    const connect = args => request('connect', { url, name: names[index], ...args });
    const create = async () => {
      await connect({ action: 'create', autoApply: true });
      return (await command({ type: 'sync-lobby', names })).room.roomId;
    };
    const auto = (extra = {}) => invoke('discover', { url, names, autoJoin: true, autoApply: true, ...extra });
    const draw = async () => {
      const before = await state();
      return command({ type: 'draw', revision: before.room.revision, consentContext: before.consentContext });
    };
    return { user, controls, client, lobby, invoke, state, command, connect, create, auto, draw, published };
  }

  async function pair() {
    const host = await launch(0);
    const guest = await launch(1);
    const roomId = await host.create();
    const first = await guest.connect({ action: 'join', roomId, remember: true });
    assert.deepEqual(Object.keys(first.room).sort(), ['pendingApproval', 'revision', 'roomId']);
    assert.deepEqual(first.trustedPeers, []);
    assert.equal(first.autoApply, false);
    await host.command({ type: 'approve', memberId: first.memberId, remember: true });
    await waitUntil(async () => (await guest.state()).trustedPeers.length === 1);
    assert.equal((await guest.state()).trustedPeers[0].canAutoJoin, true);
    assert.equal((await guest.state()).trustedPeers[0].canApprove, false);
    assert.equal((await host.state()).trustedPeers[0]?.canAutoJoin, false);
    assert.equal((await host.state()).trustedPeers[0]?.canApprove, true);
    assert.deepEqual((await host.state()).trustedMemberIds, [first.memberId]);
    assert.deepEqual((await guest.state()).trustedMemberIds, [(await host.state()).memberId]);
    for (const app of [host, guest]) {
      assert.doesNotMatch(JSON.stringify(app.published), /deviceId|joinedTeam|local-account-|privateKey|hostTag|signature/);
    }
    await host.command({ type: 'close' });
    await waitUntil(async () => !(await guest.state()).room);
    host.client.destroy();
    guest.client.destroy();
    return { hostUser: host.user, guestUser: guest.user };
  }

  return { players, names, profile, launch, pair };
}
