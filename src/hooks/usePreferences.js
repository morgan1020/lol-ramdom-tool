import { useEffect, useRef, useState } from 'react';
import { loadTheme, saveTheme } from '../storage/theme.js';
import { saveDesktopPreferences } from '../storage/desktopData.js';
import { validateRoomServiceUrl } from '../domain/roomInvitation.js';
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
  const [desktop, setDesktop] = useState(initialData?.preferences ?? {});
  const [prompt, setPrompt] = useState(null);
  const confirmApply = () => new Promise(resolve => setPrompt({ kind: 'apply', resolve }));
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
    theme, autoApply, follow, autoJoin, saving, confirmApply, prompt,
    answer(value) { setPrompt(null); prompt.resolve(value); },
    closeAction: desktop.closeAction || 'ask',
    groupSync: Boolean(desktop.groupSync), syncUrl: desktop.syncUrl || '',
    changeClose: closeAction => save(async () => setDesktop(await saveDesktopPreferences({ closeAction }))),
    changeGroup: async (groupSync, url) => {
      if (groupSync && !await new Promise(resolve => setPrompt({ kind: 'group', resolve }))) return false;
      return save(async () => {
        const patch = groupSync ? { syncUrl: validateRoomServiceUrl(url), groupSync } : { groupSync };
        setDesktop(await saveDesktopPreferences(patch));
        if (!groupSync) flag('lolAutoJoin', false, setAutoJoin);
      });
    },
    toggleTheme: () => save(async () => {
      const next = theme === 'dark' ? 'light' : 'dark';
      await saveTheme(next);
      setTheme(next);
    }),
    changeApply: async (enabled, confirmed = false) => {
      if (enabled && !confirmed && !await confirmApply()) return false;
      return save(async () => {
        await saveDesktopPreferences({ autoApplyRoles: enabled });
        setAutoApply(enabled);
      });
    },
    changeFollow: enabled => flag('lolFollowLobby', enabled, setFollow),
    changeAutoJoin: enabled => flag('lolAutoJoin', enabled, setAutoJoin)
  };
}
