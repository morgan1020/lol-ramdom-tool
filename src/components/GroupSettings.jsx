import React, { useState } from 'react';
import { OptionRow } from './Controls.jsx';
import { ToggleSwitch } from './ToggleSwitch.jsx';

export function useSyncService(prefs, sync) {
  const [url, setUrl] = useState(prefs.syncUrl || sync.serviceUrl || sync.defaultServiceUrl || '');
  return { url, setUrl };
}

export function GroupSettings({ prefs, service, busy, onChanged }) {
  const { url, setUrl } = service;
  const [expanded, setExpanded] = useState(!url);
  const disabled = busy || prefs.saving;
  async function toggle(enabled) {
    if (await prefs.changeGroup(enabled, url.trim())) onChanged?.();
  }
  const hint = !prefs.follow ? '切回「跟隨 LoL 大廳」後才能自動同步。'
    : !url.trim() ? '請先填入和隊友相同的同步服務位址。'
    : '進入同一個 LoL 大廳就會自動組隊。首次配對請核對裝置指紋。';
  return <>
    <OptionRow title="好友自動同步" description={hint}>
      <ToggleSwitch label="好友自動同步" enabled={prefs.groupSync} onToggle={toggle}
        disabled={disabled || (!prefs.groupSync && (!url.trim() || !prefs.follow))} />
    </OptionRow>
    <details className="sync-service-settings" open={expanded} onToggle={event => setExpanded(event.currentTarget.open)}>
      <summary>進階同步設定</summary>
      <div className="stack-form">
        <label htmlFor="sync-server-url">同步服務位址</label>
        <input id="sync-server-url" placeholder="wss://…/rooms" value={url} maxLength={2048}
          disabled={disabled || prefs.groupSync} onChange={event => setUrl(event.target.value)}
          autoComplete="off" spellCheck={false} />
        <p>{prefs.groupSync ? '請先停用自動同步再更換服務。' : '只連線至信任的服務。啟用自動同步時會儲存位址。'}</p>
      </div>
    </details>
  </>;
}
