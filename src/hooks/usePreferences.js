import { useEffect, useRef, useState } from 'react';
import { loadTheme, saveTheme } from '../storage/theme.js';
import { saveDesktopPreferences } from '../storage/desktopData.js';
import { notify } from '../notifications.js';

function savedFlag(name, fallback) {
  try { return (window.localStorage.getItem(name) ?? String(fallback)) === 'true'; }
  catch { return fallback; }
}

export function usePreferences(initialData) {
  const [theme, setTheme] = useState(() => {
    try { return loadTheme(undefined, window.matchMedia('(prefers-color-scheme: dark)').matches); }
    catch { return 'dark'; }
  });
  const [autoApply, setAutoApply] = useState(initialData?.preferences.autoApplyRoles === true);
  const [follow, setFollow] = useState(() => Boolean(initialData) && savedFlag('lolFollowLobby', true));
  const [autoJoin, setAutoJoin] = useState(() => Boolean(initialData) && savedFlag('lolAutoJoin', true));
  const [saving, setSaving] = useState(false);
  const lock = useRef(false);

  useEffect(() => { document.documentElement.dataset.theme = theme; }, [theme]);

  async function save(action) {
    if (lock.current) return false;
    lock.current = true;
    setSaving(true);
    try {
      await action();
      return true;
    } catch (error) {
      notify(error.message || '無法儲存偏好設定', { id: 'preferences', type: 'error' });
      return false;
    } finally {
      lock.current = false;
      setSaving(false);
    }
  }
  function flag(name, value, update) {
    update(value);
    try { window.localStorage.setItem(name, String(value)); }
    catch { notify('設定僅在本次開啟期間生效。', { type: 'warning', id: 'temporary-choice' }); }
  }
  return {
    theme, autoApply, follow, autoJoin, saving,
    toggleTheme: () => save(async () => {
      const next = theme === 'dark' ? 'light' : 'dark';
      await saveTheme(next);
      setTheme(next);
    }),
    changeApply: enabled => save(async () => {
      await saveDesktopPreferences({ autoApplyRoles: enabled });
      setAutoApply(enabled);
    }),
    changeFollow: enabled => flag('lolFollowLobby', enabled, setFollow),
    changeAutoJoin: enabled => flag('lolAutoJoin', enabled, setAutoJoin)
  };
}
