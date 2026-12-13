import React, { useLayoutEffect, useRef, useState } from 'react';
import { createStatsBackup, MAX_STATS_FILE_BYTES, parseStatsBackup, statsBackupFilename } from '../domain/statsBackup.js';
import { createPlayerLabels } from '../domain/playerNames.js';
import { desktopRequest } from '../storage/desktopData.js';
import { notify, dismissNotice } from '../notifications.js';
import { Button } from './Controls.jsx';
import { SelectMenu } from './SelectMenu.jsx';

function ImportPreview({ preview, stats, busy, submit, cancel }) {
  const [mode, setMode] = useState('merge');
  const heading = useRef(null);
  const names = Object.keys(preview.stats);
  const labels = createPlayerLabels(names);
  const existing = Object.keys(stats);
  const overlaps = names.filter(name => Object.hasOwn(stats, name)).length;
  const replace = mode === 'replace';
  const nextCount = names.length + (replace ? 0 : existing.length - overlaps);

  useLayoutEffect(() => { heading.current?.focus(); }, [preview]);

  return <section className="stats-import-preview">
    <h4 tabIndex={-1} ref={heading}>匯入預覽</h4>
    <p>檔案包含 {names.length} 位玩家，其中 {overlaps} 位已存在。</p>
    <p>{names.slice(0, 5).map(name => labels[name]).join('、')}{names.length > 5 ? '…' : ''}</p>
    <label htmlFor="stats-import-mode">匯入方式</label>
    <SelectMenu id="stats-import-mode" label="匯入方式" value={mode} disabled={busy} onChange={setMode}
      options={[
        { value: 'merge', label: '合併名單，同名紀錄以匯入檔為準' },
        { value: 'replace', label: '取代全部統計' }
      ]} />
    <p role="status" className={replace ? 'data-replace-warning' : ''}>
      {replace ? '現有統計會全部取代。' : '保留其他玩家，相同識別碼的點數以匯入檔為準。'}
      完成後共 {nextCount} 位玩家。
    </p>
    <div className="data-actions">
      <Button variant={replace ? 'danger' : 'primary'} disabled={busy} onClick={() => submit(mode)}>
        {busy ? '儲存中…' : replace ? '確認取代全部紀錄' : '確認合併匯入'}
      </Button>
      <Button disabled={busy} onClick={cancel}>取消</Button>
    </div>
  </section>;
}

export function DataSettingsPanel({ stats, isDesktop, info, notice, onImport, saving }) {
  const fileInput = useRef(null);
  const importButton = useRef(null);
  const [preview, setPreview] = useState(null);
  const [pending, setPending] = useState(false);
  const busy = pending || saving;
  const count = Object.keys(stats).length;

  async function action(operation) {
    setPending(true);
    dismissNotice('data-action');
    try { await operation(); }
    catch (error) { notify(error.message || '資料操作失敗', { id: 'data-action', type: 'error' }); }
    finally { setPending(false); }
  }
  async function exportStats() {
    if (isDesktop) {
      const result = await desktopRequest('exportDataStats');
      if (!result.canceled) notify('統計已匯出。');
      return;
    }
    const blob = new Blob([createStatsBackup(stats)], { type: 'application/json' });
    const link = document.createElement('a');
    const url = URL.createObjectURL(blob);
    link.href = url;
    link.download = statsBackupFilename();
    document.body.append(link);
    link.click();
    link.remove();
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
    notify('已交由瀏覽器下載統計檔。');
  }
  function selectFile(event) {
    const [file] = event.target.files;
    event.target.value = '';
    if (!file) return;
    void action(async () => {
      setPreview(null);
      if (file.size > MAX_STATS_FILE_BYTES) throw new Error('統計檔不可超過 5 MB');
      const text = await file.text();
      const incoming = parseStatsBackup(text);
      if (!Object.keys(incoming).length) throw new Error('這份備份沒有玩家紀錄，現有統計已保留。');
      setPreview({ text, stats: incoming });
    });
  }
  function closePreview() {
    setPreview(null);
    requestAnimationFrame(() => importButton.current?.focus({ preventScroll: true }));
  }
  function submit(mode) {
    void action(async () => {
      await onImport(preview.text, mode);
      closePreview();
      notify('統計已匯入並儲存。');
    });
  }

  return <section className="data-settings-panel">
    <h3>統計備份</h3>
    <p>目前有 {count} 位玩家。備份包含完整玩家識別碼和分路點數，不包含 Webhook、裝置信任與偏好設定。</p>
    {!isDesktop && <p>紀錄保存在目前的瀏覽器。換裝置前請先匯出備份。</p>}
    <div className="data-actions">
      <Button icon="download" disabled={busy || !count} onClick={() => action(exportStats)}>匯出統計</Button>
      <Button ref={importButton} disabled={busy} onClick={() => fileInput.current.click()}>匯入統計</Button>
      <input ref={fileInput} hidden type="file" disabled={busy} accept=".json,application/json"
        aria-label="選擇統計 JSON 檔" onChange={selectFile} />
    </div>
    {preview && <ImportPreview preview={preview} stats={stats} busy={busy} submit={submit} cancel={closePreview} />}
    {isDesktop && <div className="settings-info">
      <strong>AppData 專屬資料夾</strong>
      <p className="data-directory">{info?.directory}</p>
      <p>Webhook 與信任的裝置使用系統加密儲存。</p>
      <p>diagnostics.jsonl 只在本機記錄隊伍人數、同步與換路狀態及耗時，不含玩家名稱。</p>
      {info?.encryptionAvailable === false && <p role="alert">系統加密目前無法使用，無法新增 Webhook 或記住裝置。</p>}
      <button className="text-button" type="button" disabled={busy}
        onClick={() => action(() => desktopRequest('openDataFolder'))}>開啟資料夾</button>
    </div>}
    {notice && <p role="status">{notice}</p>}
  </section>;
}
