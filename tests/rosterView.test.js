import test from 'node:test';
import assert from 'node:assert/strict';
import { changePreference, checkLobby, describeLobby, keepPreferences, rosterKey } from '../src/domain/rosterView.js';

const players = Array.from({ length: 6 }, (_, i) => ({ id: 'p' + i, name: '同名#' + i, firstPosition: 'TOP' }));
const lobby = (team = players.slice(0, 2), localPlayerId = 'p0') => ({ players: team, localPlayerId });

test('大廳允許 1 至 5 人，需有完整 Riot ID、唯一帳號與本機玩家', () => {
  for (let n = 1; n <= 5; n++) {
    const team = players.slice(0, n);
    const view = describeLobby(lobby(team));
    assert.equal(view.names.length, n);
    assert.deepEqual(view.own, players[0]);
    assert.deepEqual(view.names, team.map(player => player.name));
  }
  for (const team of [[], players, [players[0], players[0]], [players[1]], [players[0], { ...players[1], id: 'p0' }],
    [{ id: 'p0', name: '不完整' }], [{ id: 'p0', name: '缺#' }]]) {
    assert.throws(() => describeLobby(lobby(team)));
  }
});

test('隊伍比對忽略順序與 LoL 偏好，帳號、成員或標籤異動要求重新確認', () => {
  const original = describeLobby(lobby());
  assert.equal(rosterKey(['A#1', 'B#2']), rosterKey(['B#2', 'A#1']));
  assert.notEqual(rosterKey(['A#1']), rosterKey(['A#2']));
  assert.doesNotThrow(() => checkLobby(original, describeLobby(lobby([players[1], { ...players[0], firstPosition: 'JUNGLE' }]))));
  for (const changed of [lobby(undefined, 'p1'), lobby([players[0]]), lobby([players[0], players[2]]),
    lobby([players[0], { ...players[1], id: 'other' }]), lobby([players[0], { ...players[1], name: '同名#OTHER' }])]) {
    assert.throws(() => checkLobby(original, describeLobby(changed)), /變更/);
  }
});

test('只留下完整名單中的指定主位，手動與大廳各自保存，原值不變', () => {
  const before = { '同名#0': '中路', '同名#1': '打野' };
  const kept = keepPreferences(before, ['同名#1']);
  assert.deepEqual(kept, { '同名#1': '打野' });
  assert.deepEqual(changePreference(kept, '同名#1', ''), {});
  assert.deepEqual(changePreference(kept, 'toString', '輔助'), { '同名#1': '打野', toString: '輔助' });
  assert.equal(before['同名#0'], '中路');
});
