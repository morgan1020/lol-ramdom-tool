import React, { useState, useRef } from 'react';
import { formatRoomInvitation, parseRoomInvitation, validateRoomServiceUrl } from '../domain/roomInvitation.js';
import { keepPreferences } from '../domain/rosterView.js';
import { ModalFrame } from './ModalFrame.jsx';
import { Button, Notice } from './Controls.jsx';
import { ToggleSwitch } from './ToggleSwitch.jsx';

export function RoomEntry({ sync, lobby, board, prefs, onClose }) {
  const [url, setUrl] = useState(sync.serviceUrl || sync.defaultServiceUrl || '');
  const [invitation, setInvitation] = useState('');
  const [message, setMessage] = useState('');
  const [expanded, setExpanded] = useState(false);
  const [reading, setReading] = useState(false);
  const locked = useRef(false);
  const busy = reading || sync.busy || prefs.saving;
  const connecting = sync.connection === 'connecting';
  let fields, parseError;
  if (invitation.trim()) {
    try {
      const input = invitation.trim();
      fields = /^[a-z0-9]{6,16}$/i.test(input)
        ? parseRoomInvitation(formatRoomInvitation({ roomId: input, url: url.trim() }))
        : parseRoomInvitation(input);
    } catch (error) { parseError = error.message; }
  }

  async function enter(method) {
    if (locked.current || busy) return;
    locked.current = true;
    setMessage('');
    setReading(true);
    try {
      if (method === 'code' && !fields) throw new Error(parseError || '請貼上邀請或房碼。');
      const endpoint = method === 'code' ? fields.url : validateRoomServiceUrl(url.trim());
      const team = await lobby.read();
      const options = { url: endpoint, name: team.own.name, autoApply: prefs.autoApply };
      if (method === 'create') {
        if (!await sync.connect({ ...options, action: 'create' })) return;
        const linked = await sync.command({ type: 'sync-lobby', names: team.names });
        if (linked && board.team?.key === team.key) {
          const preferences = keepPreferences(board.preferences, team.names);
          if (Object.keys(preferences).length) {
            await sync.command({ type: 'draw-settings', drawMode: 'custom', revision: linked.room.revision, preferences });
          }
        }
      } else if (method === 'find') {
        const reply = await window.lolDesktop.syncRoom.discover({ url: endpoint, names: team.names });
        if (!reply.ok || reply.match.status !== 'found') {
          setExpanded(true);
          throw new Error(reply.message || (reply.match.status === 'ambiguous'
            ? '目前隊伍有多個房間，請貼上主持人的邀請。'
            : '找不到目前隊伍的房間，請確認主持人已建立房間，或貼上邀請。'));
        }
        const { roomId, teamKey } = reply.match;
        await sync.connect({ ...options, action: 'join', roomId, teamKey });
      } else {
        await sync.connect({ ...options, action: 'join', roomId: fields.roomId });
      }
    } catch (error) {
      setMessage(error.message || '無法連線，請稍後再試。');
    } finally {
      locked.current = false;
      setReading(false);
    }
  }

  return <ModalFrame title="好友同步" className="sync-connect-dialog" onClose={onClose} busy={busy}>
    <p>讓同一個 LoL 大廳的朋友一起看結果。沒開 App 的隊友也會參加抽籤。</p>
    <Notice tone="error" id="join-error">{message || sync.error}</Notice>
    <div className="pair-actions">
      <Button icon="plus" variant="primary" disabled={busy || !url.trim()} onClick={() => enter('create')}>建立房間</Button>
      <Button icon="users" disabled={busy || !url.trim()} onClick={() => enter('find')}>加入目前隊伍</Button>
    </div>
    {busy && <div className="option-row" role="status">{connecting ? '連線中…' : '正在確認隊伍…'}
      {connecting && <Button onClick={() => sync.disconnect()}>取消連線</Button>}
    </div>}
    <details open={expanded} onToggle={event => setExpanded(event.currentTarget.open)}>
      <summary>使用邀請或房碼</summary>
      <form onSubmit={event => { event.preventDefault(); void enter('code'); }} className="stack-form">
        <label htmlFor="sync-invitation">邀請或房碼</label>
        <textarea id="sync-invitation" rows="3" value={invitation} maxLength={4096} disabled={busy}
          onChange={event => setInvitation(event.target.value)} placeholder="貼上完整邀請或輸入房碼" />
        {fields && <p>連線服務　{fields.url}</p>}
        <Button type="submit" disabled={busy || !invitation.trim()}>申請加入</Button>
      </form>
    </details>
    <ToggleSwitch enabled={prefs.autoApply} caption="自動套用我的分路" label="自動套用我的分路"
      onToggle={prefs.changeApply} disabled={busy} />
    <details className="sync-service-settings" open={!sync.defaultServiceUrl && !sync.serviceUrl}>
      <summary>進階同步設定</summary>
      <div className="stack-form">
        <label htmlFor="sync-server-url">同步服務位址</label>
        <input id="sync-server-url" placeholder="wss://…/rooms" value={url} maxLength={2048} disabled={busy}
          onChange={event => setUrl(event.target.value)} autoComplete="off" spellCheck={false} />
        <p>若未設定服務，可貼上完整邀請。只輸入房碼時，需與主持人使用同一服務。</p>
      </div>
    </details>
    <p className="fine-print">只連線至信任的服務。服務會暫存 Riot ID 與抽籤結果，加入後可選擇記住對方的裝置。</p>
  </ModalFrame>;
}
