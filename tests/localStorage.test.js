import test from 'node:test';
import assert from 'node:assert/strict';
import { clearStats, loadStats, loadStatsState, saveStats, STORAGE_STATS } from '../src/storage/localStats.js';
import { LEGACY_THEME_KEY, loadTheme, saveTheme, STORAGE_THEME } from '../src/storage/theme.js';

function createStorage(initial = {}) {
  const data = new Map(Object.entries(initial));
  return {
    getItem(key) {
      return data.has(key) ? data.get(key) : null;
    },
    setItem(key, value) {
      data.set(key, String(value));
    },
    removeItem(key) {
      data.delete(key);
    },
    dump() {
      return Object.fromEntries(data.entries());
    }
  };
}

test('loadStats 讀取 lolDrawStats 並補齊舊資料缺少的位置欄位', () => {
  const storage = createStorage({
    [STORAGE_STATS]: JSON.stringify({ A: { 上路: 1 } })
  });

  assert.deepEqual(loadStats(storage), {
    A: { 上路: 1, 打野: 0, 中路: 0, 下路: 0, 輔助: 0 }
  });
});

test('saveStats 寫回 lolDrawStats，clearStats 可清除同一個 key', () => {
  const storage = createStorage();

  saveStats({ A: { 上路: 1, 打野: 0, 中路: 0, 下路: 0, 輔助: 0 } }, storage);
  assert.match(storage.getItem(STORAGE_STATS), /"A"/);

  clearStats(storage);
  assert.equal(storage.getItem(STORAGE_STATS), null);
});

test('舊統計損壞時提供空畫面及警告，抽籤後儲存、清空與直接覆寫都不會破壞原資料', () => {
  for (const text of ['', 'bad JSON', 'null', '[]', '{"A":{"上路":-1}}', '{"A":{"中路":"1"}}', '{"A":{"其他":1}}']) {
    const storage = createStorage({ [STORAGE_STATS]: text });
    assert.throws(() => saveStats({}, storage), /保留原資料/);
    const { stats, warning } = loadStatsState(storage);
    assert.deepEqual(stats, {});
    assert.match(warning, /保留原資料/);
    assert.throws(() => saveStats({ A: { 上路: 1 } }, storage), /保留原資料/);
    assert.throws(() => clearStats(storage), /保留原資料/);
    assert.equal(storage.getItem(STORAGE_STATS), text);
  }
});

test('網站權限被封鎖時仍可取得初始狀態，恢復權限後先重新載入才允許寫入', t => {
  const previous = globalThis.window;
  const storage = createStorage({ [STORAGE_STATS]: '{"A":{"上路":1}}' });
  let blocked = true;
  globalThis.window = {
    get localStorage() {
      if (blocked) throw new Error('private information');
      return storage;
    }
  };
  t.after(() => {
    if (previous === undefined) delete globalThis.window;
    else globalThis.window = previous;
  });
  assert.deepEqual(loadStats(), {});
  const state = loadStatsState();
  assert.match(state.warning, /無法讀取瀏覽器統計/);
  assert.doesNotMatch(state.warning, /private/);
  blocked = false;
  assert.throws(() => saveStats({}), /重新整理/);
  assert.equal(loadStats().A.上路, 1);
  assert.equal(saveStats({ A: { 上路: 2 } }).A.上路, 2);
  assert.equal(loadStatsState().warning, '');
});

test('其他分頁已改變統計時，舊畫面不能蓋掉新進度', () => {
  const storage = createStorage();
  loadStats(storage);
  storage.setItem(STORAGE_STATS, '{"A":{"上路":2}}');
  assert.throws(() => saveStats({}, storage), /其他地方變更/);
  assert.throws(() => clearStats(storage), /其他地方變更/);
  assert.equal(loadStats(storage).A.上路, 2);
  saveStats({ A: { 上路: 3 } }, storage);
  assert.equal(loadStats(storage).A.上路, 3);
});

test('無法寫入或新資料無效都保留上次成功狀態，之後可重試', () => {
  const storage = createStorage();
  const initial = saveStats({ A: { 上路: 1 } }, storage);
  const write = storage.setItem;
  const remove = storage.removeItem;
  storage.setItem = storage.removeItem = () => { throw new Error('storage unavailable'); };
  assert.throws(() => saveStats({ A: { 上路: 2 } }, storage), /無法更新統計/);
  assert.throws(() => clearStats(storage), /無法更新統計/);
  storage.setItem = write;
  storage.removeItem = remove;
  assert.throws(() => saveStats({ A: { 上路: -1 } }, storage), /統計次數/);
  assert.deepEqual(JSON.parse(storage.getItem(STORAGE_STATS)), initial);
  assert.equal(saveStats({ A: { 上路: 3 } }, storage).A.上路, 3);
});

test('loadTheme 優先使用 lolTheme，並相容舊 lol-theme', () => {
  assert.equal(loadTheme(createStorage({ [STORAGE_THEME]: 'dark', [LEGACY_THEME_KEY]: 'light' }), false), 'dark');
  assert.equal(loadTheme(createStorage({ [LEGACY_THEME_KEY]: 'dark' }), false), 'dark');
  assert.equal(loadTheme(createStorage(), true), 'dark');
  assert.equal(loadTheme(createStorage(), false), 'light');
});

test('saveTheme 寫入 lolTheme 並移除舊 lol-theme', () => {
  const storage = createStorage({ [LEGACY_THEME_KEY]: 'dark' });

  saveTheme('light', storage);

  assert.equal(storage.getItem(STORAGE_THEME), 'light');
  assert.equal(storage.getItem(LEGACY_THEME_KEY), null);
});
