import test from 'node:test';
import assert from 'node:assert/strict';
import { createStatsBackup, importStats, isValidPlayerName, parseStatsBackup, validateStats, statsBackupFilename } from '../src/domain/statsBackup.js';

test('statistics backups round-trip full Riot IDs and half counts, with no application settings', () => {
  assert.equal(statsBackupFilename(new Date('2026-10-24T20:00:00Z')), 'lol-stats-2026-10-25.json');
  const stats = validateStats({ '同名#TW1': { 上路: 1, 輔助: 0.5 }, '同名#TW2': { 中路: 2 } });
  const text = createStatsBackup(stats);
  assert.deepEqual(parseStatsBackup(text), stats);
  assert.deepEqual(parseStatsBackup(JSON.stringify(stats)), stats);
  assert.doesNotMatch(text, /webhook|discord|autoApply|theme/i);
});

test('merge replaces matching players without adding counts; re-importing is idempotent', () => {
  const current = { 'A#TW': { 上路: 5 }, 'B#TW': { 中路: 3 } };
  const incoming = { 'A#TW': { 上路: 2 }, 'A#OTHER': { 輔助: 0.5 } };
  const merged = importStats(current, incoming);
  assert.equal(merged['A#TW'].上路, 2);
  assert.equal(merged['B#TW'].中路, 3);
  assert.ok(merged['A#OTHER']);
  assert.deepEqual(importStats(merged, incoming), merged);
  assert.deepEqual(Object.keys(importStats(current, incoming, 'replace')), ['A#TW', 'A#OTHER']);
});

test('malformed, oversized, unsupported, negative, and prototype-related backups reject', () => {
  for (const text of ['invalid json', '[]', 'null', JSON.stringify({ format: 'other', version: 1, stats: {} }), JSON.stringify({ A: { 上路: -1 } }), JSON.stringify({ A: { 上路: 0.1 } }), JSON.stringify({ A: { 上路: '1' } }), '{"__proto__":{"上路":1}}', JSON.stringify({ A: { webhookUrl: 'synthetic' } }), ' '.repeat(5 * 1024 * 1024 + 1)]) {
    assert.throws(() => parseStatsBackup(text));
  }
  assert.throws(() => importStats({}, {}, 'add'));
});

test('手動輸入與備份使用相同的名稱限制，200 字元仍可匯入', () => {
  for (const name of ['玩家#TW1', '玩 家', '甲'.repeat(200), 'toString', 'hasOwnProperty', '__proto__#TW']) {
    assert.equal(isValidPlayerName(name), true);
    const stats = parseStatsBackup(createStatsBackup({ [name]: { 輔助: 0.5 } }));
    assert.equal(stats[name].輔助, 0.5);
  }
  for (const name of ['', ' ', ' A', 'A ', '甲'.repeat(201), '__proto__', 'constructor', 'prototype', '甲\n乙', 'A\u007fB']) {
    assert.equal(isValidPlayerName(name), false);
    assert.throws(() => validateStats({ [name]: {} }), /無效玩家名稱/);
  }
  for (const bad of [null, undefined, 0, [], {}]) assert.equal(isValidPlayerName(bad), false);
});

test('舊版玩家可名為 format，缺少欄位補 0，明確的 null 拒絕且不採計繼承屬性', () => {
  const legacy = parseStatsBackup('{"format":{"上路":1},"stats":{"中路":0.5}}');
  assert.equal(legacy.format.上路, 1);
  assert.equal(legacy.stats.中路, 0.5);
  assert.equal(legacy.format.下路, 0);
  assert.equal(validateStats({ A: Object.create({ 打野: 9 }) }).A.打野, 0);
  assert.throws(() => parseStatsBackup('{"A":{"下路":null}}'), /統計次數/);
});
