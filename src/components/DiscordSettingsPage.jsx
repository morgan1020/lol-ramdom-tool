import React, { useState } from 'react';
import { getDiscordDestinationLabel } from '../domain/discordDestinations.js';
import { Button, Notice } from './Controls.jsx';
import { ConfirmDialog } from './ModalFrame.jsx';

export function DiscordSettingsPage({ settings, status, onConfigure, onRemove, onClear }) {
  const [editingId, setEditingId] = useState('');
  const [label, setLabel] = useState('');
  const [webhookUrl, setWebhookUrl] = useState('');
  const [confirm, setConfirm] = useState(null);
  const [error, setError] = useState('');
  const [pending, setPending] = useState(false);
  const busy = status.state === 'sending' || pending;
  const reset = () => { setEditingId(''); setLabel(''); setWebhookUrl(''); };
  const run = async operation => {
    if (busy) return;
    setPending(true);
    setError('');
    try { await operation(); }
    catch (failure) { setError(failure.message || '無法儲存設定。'); }
    finally { setPending(false); }
  };
  function edit(destination) {
    setEditingId(destination.id);
    setLabel(destination.label);
    setWebhookUrl('');
    setError('');
    document.getElementById('discord-label')?.focus();
  }
  function save(event) {
    event.preventDefault();
    void run(async () => {
      const original = settings.destinations.find(destination => destination.id === editingId);
      await onConfigure({ label, webhookUrl: webhookUrl.trim() || original?.webhookUrl || '', previousId: editingId || undefined });
      reset();
    });
  }
  function remove() {
    void run(async () => {
      if (confirm.id) await onRemove(confirm.id);
      else await onClear();
      if (!confirm.id || editingId === confirm.id) reset();
      setConfirm(null);
    });
  }

  return <div className="discord-settings-content">
    <h3>{editingId ? '編輯 Webhook' : '新增 Webhook'}</h3>
    <form className="stack-form" onSubmit={save}>
      <label htmlFor="discord-label">自訂名稱</label>
      <input id="discord-label" type="text" required maxLength={80} value={label}
        onChange={event => setLabel(event.target.value)} placeholder="例如「週末五排」" disabled={busy} />
      <label htmlFor="discord-webhook">Webhook 網址{editingId ? '（留空保留原網址）' : ''}</label>
      <input id="discord-webhook" type="password" required={!editingId} autoComplete="off" spellCheck={false} maxLength={4096}
        value={webhookUrl} onChange={event => setWebhookUrl(event.target.value)} placeholder="貼上 Discord Webhook 網址" disabled={busy} />
      <Notice id="webhook-editor" tone="error">{!confirm && error}</Notice>
      <div className="action-group">
        <Button variant="primary" type="submit" disabled={busy || !label.trim()}>儲存設定</Button>
        {editingId && <Button disabled={busy} onClick={reset}>取消編輯</Button>}
        <a href="https://support.discord.com/hc/zh-tw/articles/228383668" target="_blank" rel="noreferrer">如何建立 Webhook</a>
      </div>
      <p className="fine-print">儲存時不會傳送訊息。開啟同步後，每次重抽也會傳送。</p>
    </form>
    {settings.destinations.length > 0 && <>
      <h3>已儲存的 Webhook</h3>
      <ul className="settings-list discord-destination-list">{settings.destinations.map(destination => {
        const name = getDiscordDestinationLabel(destination);
        return <li key={destination.id}>
          <div><strong>{name}</strong>{settings.activeDestinationId === destination.id && <p>目前選取</p>}</div>
          <div className="action-group">
            <Button disabled={busy} aria-label={'編輯 ' + name} onClick={() => edit(destination)}>編輯</Button>
            <Button variant="quiet" className="danger-text" disabled={busy} aria-label={'刪除 ' + name}
              onClick={() => setConfirm(destination)}>刪除</Button>
          </div>
        </li>;
      })}</ul>
      {settings.destinations.length > 1 && <Button variant="quiet" className="danger-text" disabled={busy}
        onClick={() => setConfirm({})}>清除全部設定</Button>}
    </>}
    {confirm && <ConfirmDialog title={confirm.id ? '刪除 Webhook？' : '清空 Webhook？'}
      confirm={confirm.id ? '確認刪除' : '確認清空'} busy={pending} onCancel={() => setConfirm(null)} onConfirm={remove} error={error}>
      將從此裝置刪除{confirm.id ? '「' + getDiscordDestinationLabel(confirm) + '」' : '全部 Webhook'}，不會更動 Discord 頻道。
    </ConfirmDialog>}
  </div>;
}
