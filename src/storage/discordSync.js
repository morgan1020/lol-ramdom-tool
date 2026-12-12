import { DEFAULT_DISCORD_SYNC, normalizeDiscordSettings, STORAGE_DISCORD_SYNC } from '../domain/discordSettings.js';
import { getDesktopData, hasDesktopData } from './desktopData.js';
export { DEFAULT_DISCORD_SYNC, STORAGE_DISCORD_SYNC } from '../domain/discordSettings.js';

function emptySettings() { return { ...DEFAULT_DISCORD_SYNC, destinations: [] }; }

function getDefaultStorage() {
  try { return typeof window === 'undefined' ? null : window.localStorage; }
  catch { return null; }
}

export function loadDiscordState(storage) {
  if (storage === undefined && hasDesktopData()) return { settings: getDesktopData().discord };
  let raw;
  try { raw = (storage ?? getDefaultStorage()).getItem(STORAGE_DISCORD_SYNC); }
  catch {
    return { settings: emptySettings(), issue: 'blocked', message: '無法讀取 Discord 設定。請允許瀏覽器使用本機儲存空間後重新整理。' };
  }
  if (raw == null) return { settings: emptySettings() };
  try { return { settings: normalizeDiscordSettings(JSON.parse(raw)) }; }
  catch {
    return { settings: emptySettings(), issue: 'invalid', message: '原有 Discord 設定格式異常，已停止傳送並保留原資料。' };
  }
}

export function loadDiscordSync(storage) {
  return loadDiscordState(storage).settings;
}

// A different tab may have disabled delivery, replaced a token or switched
// channels since this result was queued. A stale tab must do none of these.
export function checkDiscordSettings(expected, storage) {
  const { settings, issue, message } = loadDiscordState(storage);
  if (!issue && JSON.stringify(settings) === JSON.stringify(expected)) return;
  const error = new Error(message || 'Discord 設定已在其他分頁變更，請重新整理後再試。');
  error.retryable = false;
  throw error;
}

export function saveDiscordSync(settings, storage) {
  if (storage === undefined && hasDesktopData()) throw new Error('桌面版 Webhook 必須由主程序加密保存');
  if (storage === undefined) storage = getDefaultStorage();
  const normalized = normalizeDiscordSettings(settings);
  try { storage.setItem(STORAGE_DISCORD_SYNC, JSON.stringify(normalized)); }
  catch { throw new Error('瀏覽器無法儲存設定，請允許此網站使用本機儲存空間'); }
  return normalized;
}

export function clearDiscordSync(storage) {
  if (storage === undefined && hasDesktopData()) throw new Error('桌面版 Discord 設定必須由主程序管理');
  if (storage === undefined) storage = getDefaultStorage();
  try { storage.removeItem(STORAGE_DISCORD_SYNC); }
  catch { throw new Error('瀏覽器無法清除設定，請檢查本機儲存空間權限'); }
  return emptySettings();
}
