import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { createSyncRoomServer } from '../server/syncRoomServer.js';
import { discoverSyncRoom, SyncRoomClient } from '../src/desktop/syncRoomClient.js';
import { trustFixture, waitUntil } from './helpers/roomTrustFixture.js';
import { dropFirstHandshakeAck } from './helpers/dropFirstHandshakeAck.js';

async function setup(t) {
  const server = await createSyncRoomServer();
  t.after(() => server.close());
  const fixture = trustFixture(t, server.url);
  const users = await fixture.pair();
  return { url: server.url, ...fixture, ...users };
}

test('雙方明確信任後重新啟動，以裝置和完整隊伍自動加入及核准，手動席位不需安裝', async t => {
  const { launch, hostUser, guestUser, names } = await setup(t);
  const host = await launch(0, { user: hostUser });
  const guest = await launch(1, { user: guestUser });
  const roomId = await host.create();
  assert.deepEqual(await guest.auto(), { ok: true, match: { status: 'joined' } });
  await waitUntil(async () => (await guest.state()).room?.lobbySynced);
  const joining = await guest.state();
  assert.equal(joining.room.roomId, roomId);
  assert.equal(joining.room.members.find(member => member.name === names[2]).manual, true);
  assert.equal(guest.controls.getSessionPlayerId(), guest.lobby.localPlayerId);
  assert.deepEqual(joining.trustedMemberIds, [joining.room.hostId]);
  assert.deepEqual((await host.state()).trustedMemberIds, [joining.memberId]);
  const { room, consentContext } = await host.draw();
  const resultId = room.result.id;
  await waitUntil(async () => (await guest.state()).authorizedResultId === resultId);
  await guest.command({ type: 'report-apply', resultId, status: 'applied', memberId: room.hostId });
  await waitUntil(async () => (await host.state()).room.applyStatus?.[joining.memberId] === 'applied');
  assert.equal((await host.state()).consentContext, consentContext);
  assert.deepEqual(host.controls.getAuthorizedResult(resultId, names[0]), room.result);
  assert.equal(guest.controls.getAuthorizedResult(resultId, names[1]), null);
  const first = guest.client.socket;
  first.close();
  await waitUntil(() => guest.client.socket !== first && guest.client.getState().connection === 'connected');
  assert.equal((await guest.state()).room.result.archived, true);
  assert.equal((await guest.state()).authorizedResultId, undefined);
  assert.equal((await guest.state()).room.applyStatus, undefined);
  await guest.command({ type: 'leave' });
  assert.equal((await guest.auto()).match.status, 'paused');
  const relaunched = await launch(1, { user: guestUser });
  assert.equal((await relaunched.auto()).match.status, 'paused');
  assert.equal((await host.state()).room.members.find(member => member.name === names[1]).manual, true);
  assert.equal((await host.state()).trustedMemberIds.length, 0);
});

test('五人隊伍同時提出四份自動申請，逐一核准後五份回報不會互相覆蓋', async t => {
  const server = await createSyncRoomServer();
  t.after(() => server.close());
  const { launch } = trustFixture(t, server.url, ['主持#DEMO', '甲#DEMO', '乙#DEMO', '丙#DEMO', '丁#DEMO']);
  const host = await launch(0);
  const guests = await Promise.all([1, 2, 3, 4].map(index => launch(index)));
  const roomId = await host.create();
  const pending = await Promise.all(guests.map(guest => guest.connect({ action: 'join', roomId, remember: true })));
  for (const { memberId } of pending) await host.command({ type: 'approve', memberId, remember: true });
  for (const guest of guests) await waitUntil(async () => (await guest.state()).trustedPeers.length === 1);
  await host.command({ type: 'close' });
  for (const guest of guests) await waitUntil(async () => !(await guest.state()).room);
  await host.create();
  const replies = await Promise.all(guests.map(guest => guest.auto()));
  assert.ok(replies.every(reply => reply.match?.status === 'joined'));
  await waitUntil(async () => (await host.state()).trustedMemberIds.length === 4);
  const { room } = await host.draw();
  const apps = [host, ...guests];
  for (const app of apps) await waitUntil(async () => (await app.state()).authorizedResultId === room.result.id);
  await Promise.all(apps.map(app => app.command({ type: 'report-apply', resultId: room.result.id, status: 'applied' })));
  for (const app of apps) {
    await waitUntil(async () => (await app.state()).room.applyRevision === 5);
    const current = await app.state();
    assert.equal(current.room.revision, room.revision);
    assert.equal(Object.keys(current.room.applyStatus).length, 5);
    assert.ok(current.room.result.results.every(row => row.secondary === ''));
    if (app !== host) {
      const visible = app.client.getState().room.members.filter(member => member.deviceId).map(member => member.id);
      assert.deepEqual(visible.sort(), [current.memberId, room.hostId].sort());
    }
  }
});

test('踢人後雙邊都不會自動重進同房，改成手動申請仍可自行核准', async t => {
  const { launch, hostUser, guestUser, names, url } = await setup(t);
  const host = await launch(0, { user: hostUser });
  const guest = await launch(1, { user: guestUser });
  const roomId = await host.create();
  await guest.auto();
  await waitUntil(async () => (await guest.state()).room?.lobbySynced);
  const file = path.join(guestUser.directory, 'room-trust.bin');
  const before = await readFile(file);
  await host.command({ type: 'remove', memberId: (await guest.state()).memberId });
  await waitUntil(async () => !(await guest.state()).room);
  assert.equal((await guest.auto()).match.status, 'paused');
  await waitUntil(async () => !(await readFile(file)).equals(before));
  const again = await launch(1, { user: guestUser });
  assert.equal((await again.auto()).match.status, 'paused');
  const { teamKey } = await discoverSyncRoom(url, names);
  const first = await again.connect({ action: 'join', roomId, teamKey });
  await waitUntil(async () => (await host.state()).room.pendingMembers?.[0]?.id === first.memberId);
  assert.equal((await again.state()).room.pendingApproval, true);
  await host.command({ type: 'approve', memberId: first.memberId });
  await waitUntil(async () => (await again.state()).room?.lobbySynced);
});

test('相同名稱的新主持裝置、其他同步服務、帳號或名單變動皆不會自動連入', async t => {
  const { launch, guestUser, hostUser } = await setup(t);
  const guest = await launch(1, { user: guestUser });
  const replaced = await launch(0);
  await replaced.create();
  assert.equal((await guest.auto()).match.status, 'untrusted');
  assert.equal((await replaced.state()).room.pendingMembers, undefined);
  const host = await launch(0, { user: hostUser });
  await host.create();
  assert.equal((await guest.auto()).match.status, 'ambiguous');
  await replaced.command({ type: 'close' });
  const other = await createSyncRoomServer();
  t.after(() => other.close());
  assert.equal((await guest.auto({ url: other.url })).match.status, 'untrusted');
  guest.lobby.localPlayerId = guest.lobby.players[2].id;
  assert.equal((await guest.auto()).match.status, 'untrusted');
  guest.lobby.localPlayerId = guest.lobby.players[1].id;
  guest.lobby.players[0].id = 'recycled-account';
  assert.equal((await guest.auto()).match.status, 'untrusted');
  guest.lobby.players.pop();
  assert.equal((await guest.auto()).match.status, 'paused');
  assert.equal((await host.state()).room.pendingMembers, undefined);
});

test('同名未配對新裝置只能手動申請，撤銷後不會再自動核准', async t => {
  const { launch, guestUser, hostUser, names, url } = await setup(t);
  const host = await launch(0, { user: hostUser });
  const replacement = await launch(1);
  const roomId = await host.create();
  const { teamKey } = await discoverSyncRoom(url, names);
  const first = await replacement.connect({ action: 'join', roomId, teamKey });
  await waitUntil(async () => (await host.state()).room.pendingMembers?.[0]?.id === first.memberId);
  assert.equal((await host.state()).trustedMemberIds.length, 0);
  await host.command({ type: 'remove', memberId: first.memberId });
  await host.command({ type: 'forget', id: (await host.state()).trustedPeers[0].id });
  assert.equal((await host.state()).trustedPeers.length, 0);
  const guest = await launch(1, { user: guestUser });
  assert.equal((await guest.auto()).match.status, 'joined');
  const pending = await waitUntil(async () => (await host.state()).room.pendingMembers?.[0]);
  assert.equal((await guest.state()).room.pendingApproval, true);
  await host.command({ type: 'approve', memberId: pending.id });
  await waitUntil(async () => (await guest.state()).room?.lobbySynced);
  assert.equal((await host.state()).trustedMemberIds.length, 0);
  await host.command({ type: 'trust', memberId: pending.id });
  assert.deepEqual((await host.state()).trustedMemberIds, [pending.id]);
  await guest.command({ type: 'forget', id: (await guest.state()).trustedPeers[0].id });
  assert.equal((await guest.state()).room, null);
  const restarted = await launch(1, { user: guestUser });
  assert.equal((await restarted.auto()).match.status, 'untrusted');
});

test('同一隊伍信任了兩個不同服務時，主程序不替使用者選擇', async t => {
  const { launch, guestUser } = await setup(t);
  const other = await createSyncRoomServer();
  t.after(() => other.close());
  const elsewhere = trustFixture(t, other.url);
  const otherHost = await elsewhere.launch(0);
  const guest = await elsewhere.launch(1, { user: guestUser });
  const roomId = await otherHost.create();
  const joined = await guest.connect({ action: 'join', roomId });
  await otherHost.command({ type: 'approve', memberId: joined.memberId });
  await waitUntil(async () => (await guest.state()).room?.lobbySynced);
  await guest.command({ type: 'trust', memberId: (await guest.state()).room.hostId });
  await guest.command({ type: 'leave' });
  const relaunched = await launch(1, { user: guestUser, discover: () => assert.fail('多個服務不可自動查詢') });
  assert.equal((await relaunched.state()).trustedPeers.length, 2);
  assert.equal((await relaunched.auto()).match.status, 'ambiguous');
  assert.equal((await relaunched.auto({ url: other.url })).match.status, 'ambiguous');
});

test('插入的隊伍摘要和本機大廳不符時，手動加入也不傳送裝置資訊', async t => {
  const { launch, guestUser, hostUser, names, url } = await setup(t);
  const host = await launch(0, { user: hostUser });
  const guest = await launch(1, { user: guestUser });
  const roomId = await host.create();
  const match = await discoverSyncRoom(url, names);
  guest.lobby.players.pop();
  const reply = await guest.invoke('connect', { action: 'join', url, roomId, teamKey: match.teamKey, name: names[1] });
  assert.equal(reply.ok, false);
  assert.match(reply.message, /隊伍已變更/);
  assert.equal((await host.state()).room.pendingMembers, undefined);
});

test('取消自動查詢能隔離舊回覆，也不會中止使用者的手動連線', async t => {
  const { launch, guestUser, hostUser } = await setup(t);
  const host = await launch(0, { user: hostUser });
  const roomId = await host.create();
  const gate = Promise.withResolvers();
  const started = Promise.withResolvers();
  const guest = await launch(1, { user: guestUser, discover: async (url, names) => {
    const result = await discoverSyncRoom(url, names);
    started.resolve();
    await gate.promise;
    return result;
  } });
  const pending = guest.auto();
  await started.promise;
  await guest.command({ type: 'cancel-discovery' });
  gate.resolve();
  assert.equal((await pending).match.status, 'paused');
  assert.equal((await guest.state()).room, null);
  const manual = guest.connect({ action: 'join', roomId });
  await guest.command({ type: 'cancel-discovery' });
  assert.equal((await manual).room.pendingApproval, true);
});

test('自動連線中取消握手，不會送出加入指令', async t => {
  const { launch, hostUser, guestUser } = await setup(t);
  const host = await launch(0, { user: hostUser });
  await host.create();
  const started = Promise.withResolvers();
  class OpeningSocket extends EventTarget {
    constructor() { super(); this.readyState = 0; started.resolve(); }
    close() { this.readyState = 3; this.dispatchEvent(new Event('close')); }
    send() { assert.fail('已取消的連線不應傳送任何訊息'); }
  }
  const guest = await launch(1, { user: guestUser, clientOptions: { WebSocketImpl: OpeningSocket } });
  const pending = guest.auto();
  await started.promise;
  await guest.command({ type: 'cancel-discovery' });
  assert.equal((await pending).match.status, 'paused');
  assert.equal((await guest.state()).connection, 'disconnected');
  assert.equal((await host.state()).room.pendingMembers, undefined);
});

test('切換本機帳號後拒絕恢復原來的信任工作階段', async t => {
  const { launch, hostUser, guestUser } = await setup(t);
  const host = await launch(0, { user: hostUser });
  const guest = await launch(1, { user: guestUser });
  await host.create();
  await guest.auto();
  await waitUntil(async () => (await guest.state()).room?.lobbySynced);
  guest.lobby.localPlayerId = guest.lobby.players[0].id;
  guest.client.socket.close();
  await waitUntil(async () => (await guest.state()).connection === 'disconnected');
  assert.equal((await guest.state()).authorizedResultId, undefined);
  assert.equal((await host.state()).room.members[1].connected, false);
});

test('儲存資料不含明文名稱、帳號、裝置識別，損壞保留原檔並退回手動連線', async t => {
  const { launch, guestUser, hostUser, names } = await setup(t);
  const file = path.join(guestUser.directory, 'room-trust.bin');
  const original = await readFile(file);
  for (const word of ['local-account-', 'deviceId', 'privateKey', ...names]) assert.equal(original.includes(word), false);
  await writeFile(file, 'corrupted');
  const guest = await launch(1, { user: guestUser });
  const host = await launch(0, { user: hostUser });
  const roomId = await host.create();
  assert.equal((await guest.state()).trustAvailable, false);
  assert.match((await guest.state()).trustError, /保留原檔/);
  assert.equal((await guest.auto()).match.status, 'paused');
  const first = await guest.connect({ action: 'join', roomId });
  assert.equal(first.room.pendingApproval, true);
  assert.equal(await readFile(file, 'utf8'), 'corrupted');
  assert.equal(guest.controls.getSessionPlayerId(), guest.lobby.localPlayerId);
});

test('已簽署的工作階段不能只憑重連憑證取代', async t => {
  const { launch, hostUser, url } = await setup(t);
  const host = await launch(0, { user: hostUser });
  await host.create();
  const unsigned = new SyncRoomClient();
  t.after(() => unsigned.destroy());
  unsigned.url = url;
  await assert.rejects(unsigned.open({ type: 'resume', token: host.client.token }), /裝置已變更/);
  assert.equal((await host.state()).connection, 'connected');
});

test('簽署建房回覆遺失時保留原席位，新 socket 使用新的裝置驗證簽章', async t => {
  const server = await createSyncRoomServer({ maxRooms: 1 });
  t.after(() => server.close());
  const { launch } = trustFixture(t, server.url);
  const { observed, WebSocketImpl } = dropFirstHandshakeAck();
  const host = await launch(0, { clientOptions: { WebSocketImpl } });
  const roomId = await host.create();
  const attempts = observed.requests.filter(request => request.type === 'create');
  assert.equal(attempts.length, 2);
  assert.equal(observed.ack.room.roomId, roomId);
  assert.equal(observed.ack.memberId, (await host.state()).memberId);
  assert.equal(attempts[0].handshakeToken, attempts[1].handshakeToken);
  assert.equal(attempts[0].device.key, attempts[1].device.key);
  assert.notEqual(attempts[0].device.signature, attempts[1].device.signature);
});

test('複製公鑰、過期簽名或變更簽署內容皆無法通過另一次握手', async t => {
  const { launch, hostUser, url, names } = await setup(t);
  const host = await launch(0, { user: hostUser });
  await host.create();
  const device = host.client.device;
  const outsider = new SyncRoomClient();
  t.after(() => outsider.destroy());
  const altered = { sign: (challenge, handshake) => device.sign(challenge, { ...handshake, name: names[1] }) };
  const stale = { sign: (_, handshake) => device.sign('f'.repeat(64), handshake) };
  const copied = { sign: () => ({ key: device.key, signature: '0'.repeat(128) }) };
  for (const invalid of [altered, stale, copied]) {
    await assert.rejects(outsider.connect({ url, action: 'create', name: names[0], device: invalid }), /裝置驗證失敗/);
  }
});
