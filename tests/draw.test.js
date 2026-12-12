import test from 'node:test';
import assert from 'node:assert/strict';
import { drawAssignments, positions } from '../src/domain/draw.js';
import { randomIndex } from '../src/domain/randomIndex.js';

function createRouteKey(main, secondary) {
  return [main, secondary].sort((a, b) => a.localeCompare(b, 'zh-Hant')).join('|');
}

test('1~5 人可成功抽籤且主位不重複', () => {
  for (let n = 1; n <= 5; n += 1) {
    const players = Array.from({ length: n }, (_, i) => `玩家${i + 1}`);
    const result = drawAssignments(players);

    assert.equal(result.length, n);
    assert.equal(new Set(result.map((r) => r.main)).size, n);
  }
});

test('少於 5 人時副位不等於主位且位置覆蓋數達到人數加一', () => {
  for (let n = 1; n <= 4; n += 1) {
    const players = Array.from({ length: n }, (_, i) => `玩家${i + 1}`);
    const result = drawAssignments(players);

    for (const row of result) {
      assert.notEqual(row.secondary, '');
      assert.notEqual(row.main, row.secondary);
    }

    const coveredPositions = new Set(result.flatMap((row) => [row.main, row.secondary]));
    assert.ok(coveredPositions.size >= result.length + 1);
  }
});

test('少於 5 人時任意兩位玩家的主副位無序組合不得重複', () => {
  for (let n = 2; n <= 4; n += 1) {
    const players = Array.from({ length: n }, (_, i) => `玩家${i + 1}`);
    const result = drawAssignments(players);
    const routeKeys = result.map((row) => createRouteKey(row.main, row.secondary));

    assert.equal(new Set(routeKeys).size, routeKeys.length);
  }
});

// 把每張票依各次抽取的選項數拆成索引，走完所有分支，避免抽樣測試偶發失敗。
function checkAllDraws(players, preferences, total) {
  const seen = new Set();
  for (let ticket = 0; ticket < total; ticket++) {
    let value = ticket;
    let denominator = 1;
    const result = drawAssignments(players, preferences, size => {
      const index = value % size;
      value = Math.floor(value / size);
      denominator *= size;
      return index;
    });

    assert.equal(denominator, total);
    assert.deepEqual(result.map(row => row.name), players);
    assert.equal(new Set(result.map(row => row.main)).size, players.length);
    for (const { name, main, secondary } of result) {
      assert.ok(positions.includes(main));
      if (preferences[name]) assert.equal(main, preferences[name]);
      if (players.length === 5) assert.equal(secondary, '');
      else assert.ok(positions.includes(secondary) && main !== secondary);
    }
    if (players.length < 5) {
      const routes = result.map(row => [row.main, row.secondary].sort().join('|'));
      assert.equal(new Set(routes).size, players.length);
      const covered = new Set(result.flatMap(row => [row.main, row.secondary]));
      assert.ok(covered.size >= players.length + 1);
    }
    seen.add(JSON.stringify(result));
  }
  assert.equal(seen.size, total);
}

test('1～5 人所有合法結果各對應一張等機率的票', () => {
  const totals = [5 * 4, 20 * 15, 60 * 50, 120 * 133, 120];
  totals.forEach((total, index) => checkAllDraws(['A', 'B', 'C', 'D', 'E'].slice(0, index + 1), {}, total));
});

test('指定主位仍保留所有合法的等機率結果，包含五人中一人固定、四人隨機', () => {
  checkAllDraws(['A', 'B', 'C', 'D', 'E'], { C: '中路' }, 24);
  checkAllDraws(['D', 'B', 'A', 'C'], { B: '上路', C: '輔助' }, 6 * 133);
});

test('雙人每人都有 3/15 機會抽到隊友主位，與名單順序無關', () => {
  const preferences = { A: '上路', B: '中路' };
  for (const players of [['A', 'B'], ['B', 'A']]) {
    const hits = { A: 0, B: 0 };
    for (let index = 0; index < 15; index++) {
      const [first, second] = drawAssignments(players, preferences, size => {
        assert.equal(size, 15);
        return index;
      });
      if (first.secondary === second.main) hits[first.name]++;
      if (second.secondary === first.main) hits[second.name]++;
    }
    assert.deepEqual(hits, { A: 3, B: 3 });
  }
});

test('5 人時不產生副位，沿用既有行為', () => {
  const result = drawAssignments(['A', 'B', 'C', 'D', 'E']);

  assert.equal(result.length, 5);
  for (const row of result) {
    assert.equal(row.secondary, '');
  }
});

test('0 人會拋錯', () => {
  assert.throws(() => drawAssignments([]), /請先加入玩家/);
});

test('超過 5 人會拋錯', () => {
  assert.throws(() => drawAssignments(['A', 'B', 'C', 'D', 'E', 'F']), /上限 5 人/);
});

test('可指定玩家偏好主位且其他玩家主位仍不重複', () => {
  const result = drawAssignments(['A', 'B', 'C'], { B: '中路' });
  const byName = Object.fromEntries(result.map((row) => [row.name, row]));

  assert.equal(byName.B.main, '中路');
  assert.equal(new Set(result.map((row) => row.main)).size, result.length);
});

test('重複指定相同偏好主位會拋錯', () => {
  assert.throws(
    () => drawAssignments(['A', 'B'], { A: '上路', B: '上路' }),
    /指定位置重複：上路/
  );
});

test('特殊名稱只採用明確指定的主位，且不修改傳入的名單與偏好', () => {
  const names = Object.freeze(['__proto__', 'constructor', 'toString', '同名#TW1', '同名#TW2']);
  const prefs = Object.freeze({ ['__proto__']: '上路', '同名#TW1': '輔助' });
  const rows = drawAssignments(names, prefs);
  assert.deepEqual(rows.map(row => row.name), names);
  assert.equal(rows[0].main, '上路');
  assert.equal(rows[3].main, '輔助');
  assert.equal(new Set(rows.map(row => row.main)).size, 5);
});

test('拒絕不合法的名單與主位，忽略不在隊伍中的舊偏好', () => {
  for (const input of [null, 'A', ['A', {}]]) {
    assert.throws(() => drawAssignments(input), /名單格式錯誤/);
  }
  assert.throws(() => drawAssignments(['  A ', 'A']), /重複玩家/);
  assert.throws(() => drawAssignments(['  ']), /請先加入玩家/);
  assert.throws(() => drawAssignments(['A'], { A: '未知分路' }), /位置不存在/);
  for (const prefs of [null, [], { A: {} }]) {
    assert.throws(() => drawAssignments(['A'], prefs), /指定位置格式錯誤/);
  }
  assert.equal(drawAssignments([' A '], { A: '上路', B: '上路' })[0].main, '上路');
});

test('亂數捨棄無法平均分配的尾段，接受臨界值且不耗用多餘亂數', t => {
  const range = 2 ** 32;
  const values = [range - 1, range - 2, range - 1, 0];
  t.mock.method(globalThis.crypto, 'getRandomValues', sample => {
    assert.ok(values.length);
    sample[0] = values.shift();
    return sample;
  });
  assert.equal(randomIndex(1), 0);
  assert.equal(randomIndex(5), 4);
  assert.equal(randomIndex(range), range - 1);
  assert.equal(randomIndex(133), 0);
  assert.equal(values.length, 0);
  for (const size of [0, -1, 1.2, NaN, range + 1]) {
    assert.throws(() => randomIndex(size), RangeError);
  }
});
