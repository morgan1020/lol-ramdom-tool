import React, { useLayoutEffect, useState } from 'react';
import { drawAssignments, positions } from '../domain/draw.js';
import { changePreference } from '../domain/rosterView.js';
import { Button, IconButton, Notice } from './Controls.jsx';
import { ConfirmDialog } from './ModalFrame.jsx';
import { RoleResultCards } from './RoleWorkspace.jsx';
import { ToggleSwitch } from './ToggleSwitch.jsx';
import { SelectMenu } from './SelectMenu.jsx';
import '../styles/preview.css';

// Dev-only fixture. No storage, LoL, clipboard or room service attached.
const players = ['安妮塔', '狐小七', '秋刀魚', '檸檬糖', '小麥茶'].map((name, id) => ({ name, id }));
const roles = Object.fromEntries(positions.map((role, index) => [players[index].name, role]));
const palette = [
  ['canvas', '背景'], ['surface', '卡片'], ['raised', '選取'], ['ink', '主要文字'],
  ['secondary', '說明'], ['accent', '本人'], ['danger', '失敗'], ['success', '成功']
];

export default function DesignSystem() {
  const [light, setLight] = useState(false);
  const [disabled, setDisabled] = useState(false);
  const [count, setCount] = useState(5);
  const [fixed, setFixed] = useState({ 秋刀魚: '中路' });
  const [dialog, setDialog] = useState(false);
  const [draw, setDraw] = useState({
    id: 0, preferences: fixed,
    results: players.map(({ name }) => ({ name, main: roles[name], secondary: '' }))
  });
  useLayoutEffect(() => {
    document.documentElement.dataset.theme = light ? 'light' : 'dark';
  }, [light]);
  const selected = players.slice(0, count);
  function resize(size) {
    setCount(size);
    setDraw(null);
    setFixed({});
  }
  function run() {
    setDraw({ id: (draw?.id ?? 0) + 1, results: drawAssignments(selected.map(p => p.name), fixed), preferences: fixed });
  }
  return <main className="app-shell preview">
    <header className="workspace-heading">
      <div>
        <h1>抽籤介面元件</h1>
        <p>開發預覽使用範例名單，操作只影響這個頁面。</p>
      </div>
      <div className="action-group">
        <IconButton label="切換深淺色模式" icon={light ? 'moon' : 'sun'} onClick={() => setLight(!light)} />
        <a href="/">回到抽籤</a>
      </div>
    </header>
    <section>
      <h2>分路與回報</h2>
      <div className="action-group">
        <SelectMenu value={count} label="玩家人數" onChange={resize}
          options={players.map((_, i) => ({ value: i + 1, label: (i + 1) + ' 人' }))} />
        <ToggleSwitch label="停用操作" caption="停用操作" enabled={disabled} onToggle={setDisabled} />
        <Button onClick={() => setDraw(null)} disabled={disabled}>顯示抽籤前</Button>
        <Button variant="primary" icon="shuffle" disabled={disabled} onClick={run}>{draw ? '重新抽籤' : '開始抽籤'}</Button>
      </div>
      <RoleResultCards players={selected} result={draw} preferences={fixed} busy={disabled} localPlayerId={count > 1 ? 1 : 0}
        designate={(name, role) => { setFixed(changePreference(fixed, name, role)); setDraw(null); }}
        playerStatus={(_, own) => draw && (own ? <span className="receipt applied">已套用</span> : '手動換路')} />
    </section>
    <section>
      <h2>顏色</h2>
      <ul className="preview-colors">
        {palette.map(([token, label]) => <li key={token}>
          <span style={{ background: 'var(--' + token + ')' }} />
          <strong>{label}</strong><code>--{token}</code>
        </li>)}
      </ul>
    </section>
    <section>
      <h2>通知與確認</h2>
      <Notice tone="warning" action={<Button onClick={() => setDialog(true)}>開啟確認視窗</Button>}>
        隊伍已變更，請確認名單。
      </Notice>
      <Notice tone="error">無法套用分路。抽籤結果已保留。</Notice>
    </section>
    {dialog && <ConfirmDialog title="重設這組範例？" confirm="重設" onCancel={() => setDialog(false)}
      onConfirm={() => { resize(5); setDialog(false); }}>清除範例中的抽籤結果與指定主位。</ConfirmDialog>}
  </main>;
}
