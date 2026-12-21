import React, { useEffect, useState } from 'react';
import { ModalFrame, navigateTabs, ConfirmDialog } from './ModalFrame.jsx';
import { DiscordSyncPanel } from './DiscordSyncPanel.jsx';
import { DiscordSettingsPage } from './DiscordSettingsPage.jsx';
import { DiscordDestinationPicker } from './DiscordDestinationPicker.jsx';
import { DataSettingsPanel } from './DataSettingsPanel.jsx';
import { Button, Notice, OptionRow } from './Controls.jsx';
import { GroupSettings, useSyncService } from './GroupSettings.jsx';
import { SelectMenu } from './SelectMenu.jsx';
import { ToggleSwitch } from './ToggleSwitch.jsx';
import { notify } from '../notifications.js';

function DiscordProblem({ discord }) {
  const [confirm, setConfirm] = useState(false);
  const [error, setError] = useState('');
  async function reset() {
    try { await discord.clear(); }
    catch (failure) { setError(failure.message); }
  }
  return <>
    <Notice tone="warning" id="discord-settings-warning">{discord.message}</Notice>
    {discord.issue === 'invalid' &&
      <Button variant="quiet" className="danger-text" onClick={() => setConfirm(true)}>重設 Discord 設定</Button>}
    {confirm && <ConfirmDialog title="重設 Discord 設定？" confirm="確認重設" onConfirm={reset}
      busy={discord.pending} onCancel={() => setConfirm(false)} error={error}>
      清除此瀏覽器內無法讀取的 Webhook 資料。完成後需要重新設定頻道，歷史統計會保留。
    </ConfirmDialog>}
  </>;
}

function FriendSettings({ sync, prefs }) {
  const service = useSyncService(prefs, sync);
  const [forgetting, setForgetting] = useState(null);
  async function forget() {
    if (await sync.command({ type: 'forget', id: forgetting.id })) setForgetting(null);
  }
  return <section className="settings-section">
    <GroupSettings prefs={prefs} service={service} busy={sync.busy} />
    {!prefs.groupSync && <OptionRow title="自動加入好友房間" description="僅適用舊版房間。只會尋找已記住的同隊主持人。">
      <ToggleSwitch label="自動加入好友房間" enabled={prefs.autoJoin} onToggle={prefs.changeAutoJoin} />
    </OptionRow>}
    <h3>信任的裝置</h3>
    <p>第一次配對請先核對裝置指紋。隊長核准時勾選「記住裝置」，隊員選「記住隊長」，下次同隊就能自動配對。</p>
    <Notice tone="warning">{sync.trustError}</Notice>
    {sync.trustedPeers?.length ? <ul className="settings-list">
      {sync.trustedPeers.map(peer => <li key={peer.id}>
        <div>
          <strong>{peer.name}</strong>
          <p>{[peer.canAutoJoin && '自動加入', peer.canApprove && '自動核准'].filter(Boolean).join('、')}</p>
          <p>我的帳號　{peer.localName}</p>
          <p>{peer.serviceUrl}</p>
        </div>
        <Button disabled={sync.busy} onClick={() => setForgetting(peer)}>撤銷</Button>
      </li>)}
    </ul> : <p>{sync.trustAvailable ? '尚未記住任何裝置。' : '目前無法記住裝置，仍可手動加入。'}</p>}
    {forgetting && <ConfirmDialog title="撤銷裝置信任？" confirm="撤銷" onConfirm={forget} busy={sync.busy}
      onCancel={() => setForgetting(null)} error={sync.error}>
      將不再自動加入或核准 {forgetting.name}。若本次自動加入對方的房間，也會退出。
    </ConfirmDialog>}
  </section>;
}

export function SettingsDialog({ initialTab, onClose, prefs, sync, discord, history, initialData }) {
  const [tab, setTab] = useState(initialTab);
  const [appVersion, setAppVersion] = useState(null);
  const desktop = Boolean(initialData);
  const tabs = [['discord', 'Discord'], ...(desktop ? [['friends', '好友同步'], ['general', '一般']] : []), ['data', '資料與備份']];
  useEffect(() => { window.lolDesktop?.getVersion?.().then(setAppVersion).catch(() => {}); }, []);
  async function tray() {
    try {
      const reply = await window.lolDesktop.minimizeToTray();
      if (!reply?.ok) throw new Error(reply?.message);
      onClose();
    } catch { notify('無法縮至系統匣，視窗仍保持開啟。', { id: 'tray', type: 'error' }); }
  }
  return <ModalFrame title="設定" className="settings-dialog" onClose={onClose}
    footer={<>{appVersion && <span className="settings-app-version">版本 v{appVersion}</span>}
      <Button onClick={onClose}>完成</Button></>}>
    <nav className="settings-nav tabs" role="tablist" aria-label="設定分類" onKeyDown={navigateTabs}>
      {tabs.map(([value, label]) => <button key={value} type="button" role="tab" id={'settings-' + value}
        aria-controls="settings-panel" aria-selected={tab === value} tabIndex={tab === value ? 0 : -1}
        onClick={() => setTab(value)}>{label}</button>)}
    </nav>
    <div id="settings-panel" role="tabpanel" aria-labelledby={'settings-' + tab}>
      {tab === 'discord' && (discord.issue ? <DiscordProblem discord={discord} /> : <section className="settings-section">
        <OptionRow title="傳送頻道" description={desktop ? 'Webhook 會使用系統加密儲存。' : 'Webhook 保存在這個瀏覽器，請避免使用共用裝置。'}>
          <DiscordDestinationPicker settings={discord.settings} disabled={discord.pending || discord.sending} onSelect={discord.select} />
        </OptionRow>
        <DiscordSyncPanel label="抽籤後自動傳送" settings={discord.settings} status={discord.status} onToggle={discord.toggle} />
        <DiscordSettingsPage settings={discord.settings} status={discord.status} onConfigure={discord.configure}
          onRemove={discord.remove} onClear={discord.clear} />
      </section>)}
      {tab === 'friends' && <FriendSettings sync={sync} prefs={prefs} />}
      {tab === 'general' && <>
        <section className="settings-section">
          <OptionRow title="關閉視窗時" description="按下視窗右上角的 × 時要執行的動作。">
            <SelectMenu label="關閉視窗時" value={prefs.closeAction} disabled={prefs.saving}
              onChange={prefs.changeClose} options={[
                { value: 'ask', label: '每次詢問' },
                { value: 'tray', label: '縮小到系統匣' },
                { value: 'quit', label: '完全結束程式' }
              ]} />
          </OptionRow>
        </section>
        <OptionRow title="背景執行" description="縮至系統匣後繼續同步。可隨時點系統匣圖示還原。">
          <Button icon="tray" onClick={tray}>縮至系統匣</Button>
        </OptionRow>
      </>}
      {tab === 'data' && <>
        <Notice tone="warning">{history.warning}</Notice>
        <DataSettingsPanel stats={history.stats} isDesktop={desktop} info={initialData?.info} notice={initialData?.notice}
          onImport={history.importBackup} saving={history.pending} />
      </>}
    </div>
    <details className="project-legal"><summary>非官方專案聲明</summary>
      <p>LOL Random Tool is not endorsed by Riot Games and does not reflect the views or opinions of Riot Games or anyone officially involved in producing or managing Riot Games properties. Riot Games and all associated properties are trademarks or registered trademarks of Riot Games, Inc.</p>
    </details>
  </ModalFrame>;
}
