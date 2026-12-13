import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { createDiagnostics } from '../src/desktop/diagnostics.js';
import { sandboxLobby } from '../scripts/room-sandbox/lcu.js';
import { createLobbySource } from '../src/desktop/lobbyIpc.js';

function folder(t) {
  const directory = mkdtempSync(path.join(tmpdir(), 'lol-diagnostics-'));
  t.after(() => rmSync(directory, { recursive: true, force: true }));
  return directory;
}

test('診斷檔只允許固定分類及有限數值，不寫入玩家、房間、網址或例外內容', t => {
  const dir = folder(t);
  const log = createDiagnostics(dir);
  const secret = 'test#TW1-secret';
  log(secret, 'ok');
  log('apply', secret);
  log('apply', 'failed', { message: secret, stage: secret, size: 50, status: secret, elapsed: Infinity, name: secret });
  log('apply', 'failed', { stage: 'write', size: 5, status: 409, elapsed: 2.7 });
  const lines = readFileSync(path.join(dir, 'diagnostics.jsonl'), 'utf8').trim().split('\n');
  assert.equal(lines.length, 2);
  assert.ok(!lines.join('').includes(secret));
  const rows = lines.map(line => JSON.parse(line));
  assert.deepEqual(Object.keys(rows[0]), ['at', 'event', 'outcome']);
  assert.deepEqual(rows[1], { at: rows[1].at, event: 'apply', outcome: 'failed', stage: 'write', players: 5, ms: 3, http: 409 });
});

test('診斷檔輪替僅保留兩份，寫入失敗不阻斷操作', t => {
  const dir = folder(t);
  const log = createDiagnostics(dir, { limit: 120 });
  for (let i = 1; i <= 5; i++) log('lobby', 'ok', { size: i });
  assert.equal(readdirSync(dir).length, 2);
  const file = path.join(dir, 'diagnostics.jsonl');
  assert.equal(JSON.parse(readFileSync(file)).players, 5);
  assert.equal(JSON.parse(readFileSync(path.join(dir, 'diagnostics.previous.jsonl'))).players, 4);
  assert.doesNotThrow(() => createDiagnostics(file)('apply', 'failed'));
});

test('沙盒經正式驗證，重複分路略過寫入，撤回授權或名單改變不寫入', async () => {
  const names = ['A#TW1', 'B#TW2'];
  const fixture = { roster: [0, 1] };
  const attempts = [];
  const source = createLobbySource({ read: false }, sandboxLobby({ names, own: 1, fixture, attempts }));
  const options = { expectedName: names[1], expectedPlayerId: 'fixture-1', roomResultId: 'r1' };
  const rows = [{ name: names[0], main: '上路', secondary: '打野' }, { name: names[1], main: '打野', secondary: '中路' }];
  assert.equal((await source.read()).lobby.localPlayerId, 'fixture-1');
  assert.equal((await source.apply(rows, options)).applied.unchanged, false);
  assert.equal((await source.apply(rows, options)).applied.unchanged, true);
  rows[1].main = '下路';
  await assert.rejects(source.apply(rows, { ...options, isCurrent: () => false }), /已更新/);
  await assert.rejects(source.apply(rows, { ...options, expectedPlayerId: 'fixture-0' }), /登入帳號/);
  fixture.roster = [1];
  await assert.rejects(source.apply(rows, options), /名單不同/);
  assert.deepEqual(attempts.flatMap(a => a.puts), [{ firstPreference: 'JUNGLE', secondPreference: 'MIDDLE' }]);
});
