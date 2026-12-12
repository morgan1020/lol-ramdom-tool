import test from 'node:test';
import https from 'node:https';
import assert from 'node:assert/strict';
import { applyCurrentPlayerRoles } from '../src/desktop/applyRoles.js';
import { preferenceEndpoint, requestClient } from '../src/desktop/lcu.js';

function fixture({ count = 2, first = 'TOP', second = 'JUNGLE', missingSecond = false, isCustom = false, mapId = 11, finalPhase = 'Lobby', changedTeam = false, wrongAccount = false, refuse = false, ignoreWrite = false } = {}) {
  const members = Array.from({ length: count }, (_, i) => ({
    summonerId: i + 1, puuid: `id-${i + 1}`, firstPositionPreference: i === 0 ? first : 'UNSELECTED', secondPositionPreference: i === 0 ? second : 'UNSELECTED'
  }));
  if (missingSecond) delete members[0].secondPositionPreference;
  const calls = [];
  const writes = [];
  let phases = 0;
  let lobbyReads = 0;
  const discover = async () => ({ port: 12345, password: 'synthetic' });
  const request = async (_connection, endpoint, options) => {
    calls.push(endpoint);
    if (endpoint === preferenceEndpoint) {
      writes.push(options);
      if (refuse) throw new Error('simulated rejection');
      if (!ignoreWrite) {
        members[0].firstPositionPreference = options.body.firstPreference;
        if (Object.hasOwn(options.body, 'secondPreference')) members[0].secondPositionPreference = options.body.secondPreference;
      }
      return null;
    }
    if (endpoint === '/lol-gameflow/v1/gameflow-phase') return ++phases >= 3 ? finalPhase : 'Lobby';
    if (endpoint === '/lol-lobby/v2/lobby') {
      lobbyReads++;
      return structuredClone({
        members: changedTeam && lobbyReads >= 3 ? members.slice(1) : members,
        localMember: members[0], gameConfig: { queueId: 420, isCustom, mapId }
      });
    }
    if (endpoint === '/lol-summoner/v1/current-summoner') return { puuid: wrongAccount ? 'other' : 'id-1', gameName: 'Player1', tagLine: 'TW' };
    const id = endpoint.split('/').at(-1);
    return { puuid: `id-${id}`, gameName: `Player${id}`, tagLine: 'TW' };
  };
  const roles = ['中路', '打野', '上路', '下路', '輔助'];
  const results = members.map((member, i) => ({ name: `Player${i + 1}#TW`, main: roles[i], secondary: count === 5 ? '' : roles[(i + 4) % roles.length] }));
  return { discover, request, writes, results, calls };
}

test('only local member preferences are written once, and success requires read-back verification', async () => {
  const mock = fixture();
  const result = await applyCurrentPlayerRoles(mock.results, mock);
  assert.deepEqual(mock.writes, [{ method: 'PUT', body: { firstPreference: 'MIDDLE', secondPreference: 'UTILITY' } }]);
  assert.equal(result.name, 'Player1#TW');
  assert.equal(result.firstPosition, 'MIDDLE');
  assert.equal(result.secondPosition, 'UTILITY');
  assert.equal(result.unchanged, false);
  assert.equal(mock.calls.at(-1), '/lol-lobby/v2/lobby');
});

test('account, team, phase, custom lobby and unsupported map changes block all writes', async () => {
  for (const options of [{ wrongAccount: true }, { changedTeam: true }, { finalPhase: 'Matchmaking' }, { isCustom: true }, { mapId: 12 }]) {
    const mock = fixture(options);
    await assert.rejects(applyCurrentPlayerRoles(mock.results, mock));
    assert.equal(mock.writes.length, 0, JSON.stringify(options));
  }
});

test('room application requires the current account to match the signed-in room participant', async () => {
  const mock = fixture();
  await assert.rejects(applyCurrentPlayerRoles(mock.results, { ...mock, expectedName: 'Player2#TW' }), /房間中的 Riot ID/);
  assert.equal(mock.writes.length, 0);
  await applyCurrentPlayerRoles(mock.results, { ...mock, expectedName: 'Player1#TW' });
  assert.equal(mock.writes.length, 1);
});

test('an invalidated room result cannot write preferences after lobby validation', async () => {
  const mock = fixture();
  await assert.rejects(applyCurrentPlayerRoles(mock.results, { ...mock, isCurrent: () => false }), /房間結果已更新/);
  assert.equal(mock.writes.length, 0);
});

test('完整 Riot ID 未變但登入玩家識別碼不同時禁止寫入', async () => {
  const mock = fixture();
  const account = { ...mock, expectedName: 'Player1#TW', expectedPlayerId: 'id-2' };
  await assert.rejects(applyCurrentPlayerRoles(mock.results, account), /登入帳號/);
  assert.equal(mock.writes.length, 0);
  await applyCurrentPlayerRoles(mock.results, { ...account, expectedPlayerId: 'id-1' });
  assert.equal(mock.writes.length, 1);
});

test('寫入前大廳回傳重複玩家，不能誤判成同一支隊伍', async () => {
  const mock = fixture();
  let count = 0;
  const request = async (...args) => {
    const response = await mock.request(...args);
    if (args[1] === '/lol-lobby/v2/lobby' && ++count === 3) response.members[1] = response.members[0];
    return response;
  };
  await assert.rejects(applyCurrentPlayerRoles(mock.results, { ...mock, request }), /隊伍或登入帳號已變更/);
  assert.equal(mock.writes.length, 0);
});

test('stale or manual names and invalid draw payloads cannot change the client', async () => {
  for (const payload of [[], null, [{ name: 'Other#TW', main: '上路', secondary: '中路' }], [{ name: 'Player1#TW', main: 'INVALID' }], [{ name: 'Player1#TW', main: '上路' }, { name: 'Player2#TW', main: '上路' }]]) {
    const mock = fixture();
    await assert.rejects(applyCurrentPlayerRoles(payload, mock));
    assert.equal(mock.writes.length, 0);
  }
});

test('五人滿隊只送主位，副位缺失、未選或撞位都可套用', async () => {
  for (const options of [{ missingSecond: true }, { second: 'UNSELECTED' }, { second: 'MIDDLE' }]) {
    const mock = fixture({ count: 5, ...options });
    const result = await applyCurrentPlayerRoles(mock.results, mock);
    assert.deepEqual(mock.writes, [{ method: 'PUT', body: { firstPreference: 'MIDDLE' } }]);
    assert.equal(Object.hasOwn(mock.writes[0].body, 'secondPreference'), false);
    assert.equal(result.secondPosition, options.second ?? 'UNSELECTED');
  }
  const matching = fixture({ count: 5, first: 'MIDDLE', missingSecond: true });
  assert.equal((await applyCurrentPlayerRoles(matching.results, matching)).unchanged, true);
  assert.deepEqual(matching.writes, []);
  const mismatch = fixture({ count: 5, ignoreWrite: true });
  await assert.rejects(applyCurrentPlayerRoles(mismatch.results, mismatch), /分路與預期不符/);
  assert.equal(mismatch.writes.length, 1);
});

test('一到四人套用主副位', async () => {
  for (const count of [1, 2, 3, 4]) {
    const mock = fixture({ count });
    await applyCurrentPlayerRoles(mock.results, mock);
    assert.deepEqual(mock.writes[0].body, { firstPreference: 'MIDDLE', secondPreference: 'UTILITY' });
  }
});

test('本機傳輸允許只含主位的請求', async t => {
  const intercepted = new Error('synthetic transport');
  t.mock.method(https, 'request', () => { throw intercepted; });
  await assert.rejects(requestClient({}, preferenceEndpoint, { method: 'PUT', body: { firstPreference: 'MIDDLE' } }),
    error => error === intercepted);
});

test('matching preferences perform verification without an unnecessary write', async () => {
  const mock = fixture({ first: 'MIDDLE', second: 'UTILITY' });
  const result = await applyCurrentPlayerRoles(mock.results, mock);
  assert.equal(result.unchanged, true);
  assert.equal(mock.writes.length, 0);
});

test('write rejection and read-back mismatch never retry or report success', async () => {
  for (const options of [{ refuse: true }, { ignoreWrite: true }]) {
    const mock = fixture(options);
    await assert.rejects(applyCurrentPlayerRoles(mock.results, mock));
    assert.equal(mock.writes.length, 1);
  }
});

test('native transport rejects arbitrary endpoints, methods and preference values before connecting', () => {
  const connection = { port: 12345, password: 'synthetic' };
  for (const [endpoint, options] of [
    ['/lol-lobby/v2/lobby', { method: 'DELETE' }],
    ['/lol-lobby/v2/lobby/members/another/position-preferences', { method: 'PUT', body: { firstPreference: 'TOP', secondPreference: 'MIDDLE' } }],
    [preferenceEndpoint, { method: 'PUT', body: { firstPreference: 'TOP', secondPreference: undefined } }],
    [preferenceEndpoint, { method: 'PUT', body: { firstPreference: 'TOP', extra: true } }],
    [preferenceEndpoint, { method: 'PUT', body: { firstPreference: 'unknown', secondPreference: 'TOP' } }],
    [preferenceEndpoint, { method: 'PUT', body: { firstPreference: 'TOP', secondPreference: 'MIDDLE', extra: true } }]
  ]) assert.throws(() => requestClient(connection, endpoint, options), /不支援/);
});
