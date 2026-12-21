import React, { useState } from 'react';
import { formatRoomInvitation } from '../domain/roomInvitation.js';
import { createPlayerLabels, rosterReviewNames } from '../domain/playerNames.js';
import { positions } from '../domain/draw.js';
import { useRoomDraw } from '../hooks/useRoomDraw.js';
import { LaneFan, RoleResultCards, RoleWorkspace } from './RoleWorkspace.jsx';
import { CopyResultButton } from './CopyResultButton.jsx';
import { ConfirmDialog } from './ModalFrame.jsx';
import { Button, IconButton, Notice } from './Controls.jsx';
import { ToggleSwitch } from './ToggleSwitch.jsx';
import { UiIcon } from './UiIcon.jsx';

const reports = { applied: '已套用', manual: '手動換路', failed: '套用失敗' };

function Approval({ member, sync, disabled }) {
  const [remember, setRemember] = useState(false);
  return <div className="friend-request">
    <strong>{member.name} 申請加入{member.fingerprint && ' · 請核對 ' + member.fingerprint}{!member.connected && '（已離線）'}</strong>
    {sync.pairableMemberIds?.includes(member.id) && <label className="check-field">
      <input type="checkbox" checked={remember} onChange={event => setRemember(event.target.checked)} disabled={disabled} />
      記住裝置，下次同隊自動核准
    </label>}
    <div className="action-group">
      <Button disabled={disabled} onClick={() => sync.command({ type: 'remove', memberId: member.id })}
        aria-label={'拒絕加入 ' + member.name}>拒絕</Button>
      <Button variant="primary" disabled={disabled || !member.connected} aria-label={'核准 ' + member.name}
        onClick={() => sync.command({ type: 'approve', memberId: member.id, remember })}>核准</Button>
    </div>
  </div>;
}

function PreviousDraw({ draw }) {
  const labels = createPlayerLabels(draw.results.map(item => item.name));
  const entries = [...draw.results].sort((a, b) => positions.indexOf(a.main) - positions.indexOf(b.main));
  return <details className="archived-draw">
    <summary>上一輪已失效，僅供查看</summary>
    <ul>{entries.map(item => <li key={item.name}>
      <strong>{labels[item.name]}</strong>　{[item.main, item.secondary].filter(Boolean).join('／')}
    </li>)}</ul>
  </details>;
}

function PlayerState({ member, own, view, sync, application }) {
  if (member.manual) return '手動換路';
  if (!view.connected || !member.connected) return 'App 離線';
  const status = (own && application.status) || sync.room.applyStatus?.[member.id];
  if (view.result && status) return <span className={'receipt ' + status}>{reports[status]}</span>;
  if (view.result && own && application.working) return '套用中…';
  if (view.result) return own ? '尚未確認套用' : '等待回報';
  if (member.id !== sync.room.hostId) return 'App 在線';
  return sync.groupMode ? '抽籤隊長在線' : '主持人在線';
}

export function SyncRoomPanel(props) {
  const { view, sync, lobby, application, discord, manageDiscord } = props;
  const { self, connected, pending, host, result } = view;
  const { room } = sync;
  const { notice, error, busy, refresh, changed, canDraw, offline, designate, toggleApply } = useRoomDraw(props);
  const [confirm, setConfirm] = useState(null);
  const [copyError, setCopyError] = useState('');
  const online = room.members?.filter(p => !p.manual && p.connected).length;
  const labels = createPlayerLabels((room.members ?? []).map(player => player.name));
  const leaveLabel = sync.groupMode ? '停用同步' : host ? connected ? '關閉房間' : '中止連線' : '退出房間';
  const hostPlayer = room.members?.find(player => player.id === room.hostId);
  const rememberHost = !host && !pending && hostPlayer && sync.pairableMemberIds?.includes(room.hostId) &&
    !sync.trustedMemberIds?.includes(room.hostId);

  async function copyInvitation() {
    try {
      await navigator.clipboard.writeText(formatRoomInvitation({ url: sync.serviceUrl, roomId: room.roomId }));
      setCopyError('');
      return true;
    } catch {
      setCopyError('無法複製邀請，使用相同服務的朋友也能直接輸入房碼。');
      return false;
    }
  }

  function playerAction(player, label, own) {
    if (own || player.manual) return null;
    const trusted = sync.trustedMemberIds?.includes(player.id);
    const canTrust = sync.pairableMemberIds?.includes(player.id);
    if (!host && !trusted) return null;
    return <div className="player-tools">
      {canTrust && (trusted
        ? <span title="已記住裝置" aria-label="已記住裝置" role="img"><UiIcon name="shield" /></span>
        : <IconButton label={'記住裝置 ' + label} icon="shield" disabled={busy || !connected || !player.connected}
          onClick={() => setConfirm({ type: 'trust', player })} />)}
      {host && sync.groupMode && player.connected && <IconButton icon="transfer" disabled={busy || !connected}
        label={'轉交隊長給 ' + player.name}
        onClick={() => setConfirm({ type: 'transfer', player, revision: room.revision })} />}
      {host && <IconButton label={'移除 ' + player.name} icon="close" disabled={busy || !connected}
        onClick={() => setConfirm({ type: 'remove', player })} />}
    </div>;
  }

  async function confirmAction() {
    let ok;
    if (confirm.type === 'leave') {
      if (sync.groupMode) ok = await props.prefs.changeGroup(false);
      else ok = connected ? await sync.command({ type: 'leave' }) : await sync.disconnect();
    } else if (confirm.type === 'transfer') {
      ok = await sync.command({ type: 'transfer', memberId: confirm.player.id, revision: confirm.revision });
      if (!ok) setConfirm(null);
    } else {
      ok = await sync.command({ type: confirm.type, memberId: confirm.player.id });
    }
    if (ok) setConfirm(null);
  }

  function promptFor(action) {
    const leader = sync.groupMode ? '隊長' : '主持人';
    switch (action.type) {
      case 'transfer':
        return ['轉交抽籤隊長？', '確認轉交', '由 ' + action.player.name + ' 負責抽籤。LoL 大廳隊長不會改變。'];
      case 'trust':
        return ['記住這部裝置？', '記住裝置', '請先和 ' + action.player.name + ' 確認這次連線。之後同隊時會自動' +
          (host ? '核准對方的加入申請。' : '加入這位' + leader + '的房間。') + '可在設定中撤銷。'];
      case 'remove':
        return ['移出房間？', '確認移出', '將 ' + action.player.name + ' 移出同步房間。對方仍會留在 LoL 大廳。'];
      case 'leave':
        if (sync.groupMode) return ['停用好友同步？', '停用同步', '將離開群組，若你是隊長，將由其他在線成員接任。'];
        const detail = !host ? '離開後要重新加入，才會收到下一輪結果。'
          : connected ? '關閉後所有隊友都會離開房間。' : '目前無法通知其他隊友，僅中止本機連線。';
        return [leaveLabel + '？', leaveLabel, detail + '原本的名單與結果會保留。'];
    }
  }
  const prompt = confirm && promptFor(confirm);

  const summary = <>
    <span className="connection" role="status">{connected ? '房間已連線' : sync.connection === 'reconnecting' ? '重新連線中…' : '連線已中斷'}</span>
    {sync.groupMode ? <span>我的裝置 {sync.fingerprint} · {host ? '抽籤隊長' : '同步成員'}</span> : host ? <CopyResultButton className="sync-room-code" label={'複製邀請（房碼 ' + room.roomId + '）'}
      copiedLabel="已複製房間邀請" onCopy={copyInvitation} resetKey={room.roomId}>{room.roomId}</CopyResultButton>
      : <span className="sync-room-code">{room.roomId}</span>}
    {!pending && <span>隊伍 {room.members.length} 人 · App 在線 {connected ? online : '—'} 人</span>}
    {sync.groupMode && !pending && !host && !sync.groupVerified &&
      <span>請先核對隊長裝置 {hostPlayer?.fingerprint} 並記住隊長，才會自動套用。</span>}
    {rememberHost && <button className="text-button" type="button" disabled={busy || !connected || !hostPlayer.connected}
      onClick={() => setConfirm({ type: 'trust', player: hostPlayer })}>
      <UiIcon name="shield" />{sync.groupMode ? '記住隊長' : '記住主持人'}
    </button>}
    {host && <IconButton label="讀取 LoL 隊伍" icon="refresh" disabled={busy || !connected || Boolean(changed)}
      onClick={() => refresh(false)} />}
  </>;
  const controls = <>
    <ToggleSwitch label="自動套用我的分路" caption="自動套用我的分路"
      enabled={sync.autoApply} disabled={busy || !sync.localSession} onToggle={toggleApply} />
    <Button disabled={busy} onClick={() => setConfirm({ type: 'leave' })}>{leaveLabel}</Button>
  </>;

  return <RoleWorkspace title={pending ? (sync.groupMode ? '等待隊長核准加入' : '等待主持人核准加入') : result ? '本次分路' : '好友同步'}
    summary={summary} controls={controls} className="sync-room-panel" busy={busy}
    result={result} draw={host ? () => refresh(true) : null} drawDisabled={!canDraw}
    discord={discord} manageDiscord={manageDiscord}>
    <Notice tone="error" id="room-error">{error || sync.error || copyError || sync.trustError}</Notice>
    <Notice tone="info" id="room-info">{notice}</Notice>
    {pending && <div className="first-draw"><LaneFan /><p>核准後就能看到隊伍和下一輪分路。</p></div>}
    {host && room.pendingMembers?.map(member =>
      <Approval key={member.id} member={member} sync={sync} disabled={busy || !connected} />)}
    {host && changed && <Notice tone="warning" id="room-changed"
      action={<Button disabled={busy || !connected} onClick={() => refresh(false)}>更新隊伍</Button>}>
      大廳已變更。新名單為 {rosterReviewNames(room.members.map(member => member.name), lobby.team.names)}。
    </Notice>}
    {host && !changed && !room.lobbySynced && <Notice action={<Button onClick={() => refresh(false)} disabled={busy || !connected}>更新隊伍</Button>}>
      請先同步 LoL 大廳名單。
    </Notice>}
    {host && offline.length > 0 && connected && <Notice>等待 {offline.map(p => labels[p.name]).join('、')} 重新連線，可移出房間改為手動換路。</Notice>}
    {!pending && <RoleResultCards players={room.members} result={result} preferences={room.preferences}
      localPlayerId={self.id} busy={busy || !connected || !room.lobbySynced || changed}
      designate={host || room.protocol ? designate : null} ownOnly={!host} playerAction={playerAction}
      playerStatus={(member, own) => <PlayerState {...{ member, own, view, sync, application }} />} />}
    {application.error && <Notice id="apply-roles" tone="error">{application.error} 請在 LoL 手動確認。</Notice>}
    {application.retryStatus && <Notice id="receipt-failed" tone="warning"
      action={<Button disabled={!connected || busy} onClick={application.retryStatus}>重送狀態</Button>}>
      尚未同步這一輪的套用狀態。重送不會再更改 LoL 分路。
    </Notice>}
    {view.archived && <PreviousDraw draw={view.archived} />}
    {confirm && <ConfirmDialog title={prompt[0]} confirm={prompt[1]} onConfirm={confirmAction}
      variant={['trust', 'transfer'].includes(confirm.type) ? 'primary' : 'danger'}
      onCancel={() => setConfirm(null)} busy={busy} error={sync.error}>{prompt[2]}</ConfirmDialog>}
  </RoleWorkspace>;
}
