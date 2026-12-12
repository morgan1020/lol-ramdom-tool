import { validateStats } from '../domain/statsBackup.js';
import { getDesktopData, hasDesktopData, saveDesktopStats } from './desktopData.js';

export const STORAGE_STATS = 'lolDrawStats';

// 瀏覽器可能直接拒絕讀取 window.localStorage。用視窗識別該次載入，避免恢復權限後用空資料覆寫舊統計。
const snapshots = new WeakMap();
const source = storage => storage ?? globalThis.window ?? globalThis;

function readWebStats(storage) {
  try {
    const target = storage === undefined ? window.localStorage : storage;
    return { target, text: target.getItem(STORAGE_STATS) };
  } catch {
    throw new Error('無法讀取瀏覽器統計，請允許網站儲存資料後重新整理。');
  }
}

function parseWebStats(text) {
  if (text === null) return {};
  try { return validateStats(JSON.parse(text)); }
  catch { throw new Error('原有統計格式異常，已暫停寫入並保留原資料。'); }
}

export function loadStatsState(storage) {
  if (storage === undefined && hasDesktopData()) return { stats: getDesktopData().stats, warning: '' };
  try {
    const { text } = readWebStats(storage);
    const stats = parseWebStats(text);
    snapshots.set(source(storage), { text });
    return { stats, warning: '' };
  } catch (error) {
    snapshots.set(source(storage), { warning: error.message });
    return { stats: {}, warning: error.message };
  }
}

export function loadStats(storage) {
  return loadStatsState(storage).stats;
}

function writeWebStats(nextText, storage) {
  const previous = snapshots.get(source(storage));
  if (previous?.warning) throw new Error(previous.warning);
  const { target, text } = readWebStats(storage);
  if (!previous) parseWebStats(text);
  else if (previous.text !== text) {
    throw new Error('統計已在其他地方變更，請重新整理後再試。');
  }
  try {
    if (nextText === null) target.removeItem(STORAGE_STATS);
    else target.setItem(STORAGE_STATS, nextText);
  } catch {
    throw new Error('無法更新統計，請確認瀏覽器的儲存權限與可用空間。');
  }
  snapshots.set(source(storage), { text: nextText });
}

export function saveStats(stats, storage) {
  if (storage === undefined && hasDesktopData()) return saveDesktopStats(stats);
  const checked = validateStats(stats);
  writeWebStats(JSON.stringify(checked), storage);
  return checked;
}

export function clearStats(storage) {
  if (storage === undefined && hasDesktopData()) return saveDesktopStats({});
  writeWebStats(null, storage);
}
