import React, { useEffect, useState } from 'react';
import { Button } from './Controls.jsx';
import { ModalFrame } from './ModalFrame.jsx';

export function CloseWindowDialog({ prefs }) {
  const [open, setOpen] = useState(false);
  const [remember, setRemember] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  useEffect(() => window.lolDesktop.subscribe?.('close-request', () => setOpen(true)), []);

  async function answer(action) {
    if (busy) return;
    setBusy(true);
    try {
      if (action !== 'cancel' && remember && !await prefs.changeClose(action)) return;
      const reply = await window.lolDesktop.answerClose(action);
      if (!reply?.ok) throw new Error(reply?.message);
      setOpen(false);
      setRemember(false);
      setError('');
    } catch {
      setError('無法完成操作，請再試一次。');
    } finally {
      setBusy(false);
    }
  }

  if (!open) return null;
  return <ModalFrame title="要將抽籤工具縮小到系統匣嗎？" className="confirm-dialog close-window-dialog"
    busy={busy} onClose={() => answer('cancel')} footer={<>
      <Button disabled={busy} onClick={() => answer('quit')}>完全結束</Button>
      <Button variant="primary" icon="tray" autoFocus disabled={busy} onClick={() => answer('tray')}>縮小到系統匣</Button>
    </>}>
    <p>背景執行時仍可接收好友的抽籤結果。</p>
    <label className="check-field">
      <input type="checkbox" checked={remember} disabled={busy} onChange={event => setRemember(event.target.checked)} />
      記住我的選擇
    </label>
    {error && <p role="alert" className="error-text">{error}</p>}
  </ModalFrame>;
}
