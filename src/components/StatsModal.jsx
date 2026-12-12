import React, { useState } from 'react';
import { getPlayerDistribution } from '../domain/stats.js';
import { ModalFrame, ConfirmDialog } from './ModalFrame.jsx';
import { RoleIcon } from './RoleIcon.jsx';
import { Button, Notice } from './Controls.jsx';

const pointsFormat = new Intl.NumberFormat('zh-TW', { maximumFractionDigits: 1 });

export function StatsModal({ history, onClose }) {
  const { grouped, statNames, warning } = history;
  const [query, setQuery] = useState('');
  const [selected, setSelected] = useState(statNames[0]);
  const [confirm, setConfirm] = useState(false);
  const names = statNames.filter(name => name.toLowerCase().includes(query.trim().toLowerCase()));
  const name = names.includes(selected) ? selected : names[0];
  const { total, roles, insight, leaders } = getPlayerDistribution(name ? grouped[name] : {});
  async function clear() {
    try { await history.clear(); onClose(); }
    catch { setConfirm(false); }
  }

  return <ModalFrame className="stats-dialog" title="歷史統計" onClose={onClose}>
    <Notice id="history-warning" tone="warning">{warning}</Notice>
    {!statNames.length ? <p className="no-data">尚無統計紀錄。抽一次分路，就能看到每位玩家的分布。</p> : <>
      <div className="stats-layout">
        <div className="stats-names">
          <label className="sr-only" htmlFor="stats-filter">搜尋玩家</label>
          <input type="search" id="stats-filter" value={query} placeholder="搜尋玩家" onChange={e => setQuery(e.target.value)} />
          <div className="player-index" aria-label="歷史玩家">
            {names.map(item => <button key={item} type="button" onClick={() => setSelected(item)}
              aria-pressed={name === item} title={item}>{item}</button>)}
          </div>
        </div>
        {name ? <div className="distribution" aria-live="polite">
          <header><h3>{name}</h3><span>{pointsFormat.format(total)} 點</span></header>
          <p className="insight">{insight}</p>
          <ul>{roles.map(({ role, points, percent }) =>
            <li key={role} className={leaders.includes(role) ? 'leads' : ''}>
              <span><RoleIcon role={role} />{role}</span>
              <span className="share-track" aria-hidden="true"><span style={{ width: percent + '%' }} /></span>
              <span>{pointsFormat.format(points)} 點</span>
              <span>{total ? percent.toFixed(1) + '%' : '—'}</span>
            </li>)}</ul>
        </div> : <p>找不到相符的玩家。</p>}
      </div>
      <p className="fine-print">主位 1 點，副位 0.5 點。占比依個人累計點數計算。同名玩家合計，重抽也會計入。</p>
      <Button variant="quiet" className="danger-text" onClick={() => setConfirm(true)} disabled={history.pending}>清空紀錄</Button>
      {confirm && <ConfirmDialog title="清空歷史統計？" confirm="清空紀錄" onConfirm={clear}
        busy={history.pending} onCancel={() => setConfirm(false)}>
        此裝置的分路統計與歷史玩家名單將一併清空。需要保留時，請先到設定匯出備份。
      </ConfirmDialog>}
    </>}
  </ModalFrame>;
}
