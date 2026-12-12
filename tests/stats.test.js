import test from 'node:test';
import assert from 'node:assert/strict';
import {
  applyDrawToStats, emptyStats, ensurePlayerStats, getPlayerDistribution,
  groupStatsByPlayerName, normalizeStats, sortPlayerNames
} from '../src/domain/stats.js';

test('主位 +1、副位 +0.5', () => {
  const drawResults = [
    { name: 'A', main: '上路', secondary: '打野' },
    { name: 'B', main: '中路', secondary: '' }
  ];

  const next = applyDrawToStats({}, drawResults);

  assert.equal(next.A['上路'], 1);
  assert.equal(next.A['打野'], 0.5);
  assert.equal(next.B['中路'], 1);
  assert.equal(next.B['下路'], 0);
});

test('normalizeStats 會補齊舊統計缺少的位置欄位', () => {
  const normalized = normalizeStats({
    A: { 上路: 2, 打野: 1 },
    B: { 中路: 3, 輔助: 0.5 }
  });

  assert.deepEqual(normalized.A, { ...emptyStats(), 上路: 2, 打野: 1 });
  assert.deepEqual(normalized.B, { ...emptyStats(), 中路: 3, 輔助: 0.5 });
});

test('sortPlayerNames 依總次數由高到低排序，次數相同依中文名稱排序', () => {
  const stats = normalizeStats({
    C: { 上路: 1 },
    A: { 上路: 2 },
    B: { 打野: 2 }
  });

  assert.deepEqual(sortPlayerNames(stats), ['A', 'B', 'C']);
});

test('主副位比例以點數為分母，保留一位小數且不改變資料', () => {
  const counts = Object.freeze({ 中路: 1, 下路: 0.5 });
  const { total, roles, leaders, insight } = getPlayerDistribution(counts);
  assert.equal(total, 1.5);
  assert.deepEqual(roles, [
    { role: '上路', points: 0, percent: 0 },
    { role: '打野', points: 0, percent: 0 },
    { role: '中路', points: 1, percent: 66.7 },
    { role: '下路', points: 0.5, percent: 33.3 },
    { role: '輔助', points: 0, percent: 0 }
  ]);
  assert.deepEqual(leaders, ['中路']);
  assert.equal(insight, '中路領先，占 66.7%');
});

test('沒有點數就沒有領先者，單一路線與平手各自說明', () => {
  for (const counts of [undefined, {}, emptyStats(), { 上路: NaN, 打野: -1, 中路: Infinity }]) {
    const { total, roles, leaders, insight } = getPlayerDistribution(counts);
    assert.equal(total, 0);
    assert.deepEqual(leaders, []);
    assert.ok(roles.every(row => row.points === 0 && row.percent === 0));
    assert.equal(insight, '尚無抽籤紀錄');
  }
  assert.equal(getPlayerDistribution({ 打野: 0.5 }).insight, '打野包辦全部點數');
  const tie = getPlayerDistribution({ 中路: 2, 打野: 2, 輔助: 0.5 });
  assert.deepEqual(tie.leaders, ['打野', '中路']);
  assert.equal(tie.insight, '打野、中路並列第一');
  const all = { 上路: 1, 打野: 1, 中路: 1, 下路: 1, 輔助: 1 };
  assert.equal(getPlayerDistribution(all).insight, '五路平手，各占 20%');
  assert.equal(getPlayerDistribution({ ...all, 下路: 2 }).insight, '五路都有分，下路領先');
  assert.deepEqual(getPlayerDistribution({ 打野: 1000, 中路: 1000.5 }).leaders, ['中路']);
});

test('先依顯示名稱合計再算比例，原始帳號及點數維持獨立', () => {
  const original = { '同名#TW1': { 打野: 1 }, '同名#TW2': { 中路: 0.5 }, '隊友#TW3': { 上路: 5 } };
  const before = structuredClone(original);
  const grouped = groupStatsByPlayerName(original);
  assert.deepEqual(sortPlayerNames(grouped), ['隊友', '同名']);
  assert.equal(getPlayerDistribution(grouped.同名).total, 1.5);
  assert.deepEqual(getPlayerDistribution(grouped.同名).leaders, ['打野']);
  assert.deepEqual(original, before);
});

test('繼承屬性不計分，特殊顯示名稱可合計，保留名稱無法寫入', () => {
  const stats = ensurePlayerStats({}, 'toString');
  const next = applyDrawToStats(stats, [
    { name: 'toString', main: '上路' },
    { name: 'hasOwnProperty', main: '打野' },
    { name: '__proto__#TW', main: '中路' }
  ]);
  assert.equal(stats.toString.上路, 0);
  assert.equal(next.toString.上路, 1);
  assert.equal(next.hasOwnProperty.打野, 1);
  const grouped = groupStatsByPlayerName(next);
  assert.equal(Object.getPrototypeOf(grouped), Object.prototype);
  assert.equal(Object.hasOwn(grouped, '__proto__'), true);
  assert.equal(grouped.__proto__.中路, 1);
  assert.equal(getPlayerDistribution(Object.create({ 上路: 10 })).total, 0);
  for (const name of ['__proto__', 'prototype', 'constructor']) {
    assert.throws(() => ensurePlayerStats({}, name), /無效玩家名稱/);
    assert.throws(() => applyDrawToStats({}, [{ name, main: '中路' }]), /無效玩家名稱/);
  }
  assert.throws(() => applyDrawToStats({}, [{ name: 'A', main: '__proto__' }]), /未知分路/);
  assert.equal(Object.hasOwn(Object.prototype, '中路'), false);
});
