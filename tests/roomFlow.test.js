import test from 'node:test';
import assert from 'node:assert/strict';
import { trustedEndpoint, roomView, matchesRoom } from '../src/domain/roomFlow.js';
import { roomForMember, roomReplyForMember } from '../src/domain/roomVisibility.js';
import { createRoom, reduceRoom } from '../src/domain/syncRoom.js';

const team = { own: { name: '我#TW' }, names: ['我#TW', '隊友#TW'] };
const peer = { localName: '我#TW', name: '隊友#TW', canAutoJoin: true, serviceUrl: 'wss://example.invalid/rooms' };
test('已記住的同隊主持人僅限同帳號與唯一服務，無法判斷就交給手動加入', () => {
  assert.equal(trustedEndpoint(team, [peer]), peer.serviceUrl);
  for (const other of [{ localName: '我#JP' }, { name: '隊友#JP' }, { canAutoJoin: false }]) {
    assert.equal(trustedEndpoint(team, [{ ...peer, ...other }]), '');
  }
  assert.equal(trustedEndpoint(team, [peer, { ...peer, serviceUrl: 'wss://other.invalid/rooms' }]), '');
  assert.equal(trustedEndpoint(null, [peer]), '');
});

test('待核准、已封存和關房不能顯示有效抽籤結果', () => {
  const base = { memberId: 'me', connection: 'connected' };
  const room = { lobbySynced: true, hostId: 'me', members: [{ id: 'me', name: '我#TW', approved: true }, { id: 'b', name: '隊友#TW' }], result: { id: 'round' } };
  assert.equal(matchesRoom(team, room), true);
  assert.equal(matchesRoom({ ...team, names: ['我#TW', '同名#TW'] }, room), false);
  const view = roomView({ ...base, room });
  assert.equal(view.host, false);
  assert.equal(view.result.id, 'round');
  assert.equal(roomView({ ...base, room, localIsHost: true }).host, true);
  for (const patch of [{ pendingApproval: true }, { result: { archived: true } }, { closed: true }]) {
    assert.equal(roomView({ ...base, room: { ...room, ...patch } }).result, null);
  }
});

test('已封存的上一輪只供查看，換隊後不把已離隊的玩家發給新訪客', () => {
  const room = {
    roomId: 'TEST12', revision: 7, lobbySynced: true, hostId: 'host', resultReaders: ['host', 'friend'],
    members: [{ id: 'host', name: '主持人#TW', approved: true }, { id: 'friend', name: '好友#TW', approved: true }],
    result: { id: 'TEST12:1', archived: true, results: [{ name: '主持人#TW' }, { name: '好友#TW' }] }
  };
  const guest = roomView({ memberId: 'friend', room: roomForMember(room, 'friend') });
  assert.equal(guest.result, null);
  assert.equal(guest.archived.id, room.result.id);
  assert.equal(Object.hasOwn(roomForMember(room, 'friend'), 'resultReaders'), false);
  const changed = { ...room, members: [room.members[0], { id: 'new', name: '新朋友#TW', approved: true }] };
  assert.equal(roomForMember(changed, 'new').result, null);
  assert.equal(roomForMember(changed, 'host').result, room.result);
  assert.equal(roomForMember(changed, 'pending').result, undefined);
  assert.equal(changed.result.results.length, 2);
});

test('實際換隊、補入手動席位及重播回覆時，封存結果僅提供給當輪參與者', () => {
  let room = createRoom({ roomId: 'TABLE1', hostId: 'host', hostName: '房主#TW' });
  let seat = 0;
  const act = (type, fields = {}, actor = 'host') => {
    room = reduceRoom(room, actor, { type, revision: room.revision, ...fields },
      { createMemberId: () => 'seat' + ++seat });
  };
  const join = (memberId, name) => {
    act('join', { memberId, name }, memberId);
    act('approve', { memberId });
  };
  act('sync-lobby', { names: ['房主#TW', '隊友#TW', '離隊#TW'] });
  join('first', '隊友#TW');
  act('draw');
  const round = room.result;
  act('sync-lobby', { names: ['房主#TW', '隊友#TW', '新手#TW'] });
  join('second', '新手#TW');
  const replay = { ok: true, room: roomForMember(room, 'first') };
  assert.deepEqual(replay.room.result, { ...round, archived: true });
  assert.equal(roomForMember(room, 'second').result, null);
  assert.equal(Object.hasOwn(replay.room, 'resultReaders'), false);
  assert.deepEqual(roomReplyForMember(replay, room, 'first').room.result, replay.room.result);
  act('remove', { memberId: 'first' });
  assert.deepEqual(roomReplyForMember(replay, room, 'first').room,
    { roomId: room.roomId, revision: room.revision, pendingApproval: true });
  act('draw');
  assert.equal(roomForMember(room, 'second').result.id, 'TABLE1:2');
  assert.deepEqual(room.resultReaders, ['host', 'second']);
});
