import React, { useState, useLayoutEffect } from 'react';
import championData from '../data/champions.json';
import positionData from '../data/champion-positions.json';
import { drawChampion } from '../domain/drawChampion.js';
import { CHAMPION_POOL_KEYS, CHAMPION_POSITION_LABELS, getChampionsForPosition } from '../domain/championPositions.js';
import { Button, Notice } from './Controls.jsx';
import { ModalFrame } from './ModalFrame.jsx';
import { RoleIcon } from './RoleIcon.jsx';
import { UiIcon } from './UiIcon.jsx';

function PoolPicker({ value, onChange }) {
  return <div className="champion-position-picker" role="group" aria-label="選擇英雄路線">
    {CHAMPION_POOL_KEYS.map(key => <button type="button" key={key} aria-pressed={value === key} onClick={() => onChange(key)}>
      {key === 'ALL' ? <UiIcon name="shuffle" /> : <RoleIcon role={CHAMPION_POSITION_LABELS[key]} />}
      {CHAMPION_POSITION_LABELS[key]}
    </button>)}
  </div>;
}

function Portrait({ champion }) {
  const [failed, setFailed] = useState(false);
  return <div className="champion-image-frame">
    {champion && !failed
      ? <img src={champion.imageUrl} alt={champion.name} onError={() => setFailed(true)} />
      : <UiIcon name="die" />}
  </div>;
}

export default function ChampionDrawPanel({ saved }) {
  const [position, setPosition] = useState(saved?.position ?? 'TOP');
  const [pick, setPick] = useState(saved?.pick ?? null);
  useLayoutEffect(() => {
    window.lolDesktop?.saveBoard?.({ hero: { position, pick } });
  }, [position, pick]);
  const result = pick?.champion;
  const [showPool, setShowPool] = useState(false);
  const [query, setQuery] = useState('');
  const label = CHAMPION_POSITION_LABELS[position];
  let pool = [];
  let error;
  try { pool = getChampionsForPosition(championData.champions, positionData, position); }
  catch (failure) { error = failure.message; }

  function choose(next) {
    if (next !== position) {
      setPosition(next);
      setPick(null);
      setQuery('');
    }
  }
  function draw() {
    const champion = drawChampion(pool);
    // A repeated hero is a new roll and may recover from an earlier image error.
    setPick(previous => ({ champion, round: (previous?.round ?? 0) + 1 }));
  }
  const picker = <PoolPicker value={position} onChange={choose} />;
  const matches = pool.filter(champion => (champion.name + champion.id).toLowerCase().includes(query.trim().toLowerCase()));
  return <section className="champion-flow">
    <header className="workspace-heading">
      <div><h1>抽英雄</h1><div className="workspace-summary">{label} · {pool.length} 位英雄</div></div>
      <Button icon="pool" onClick={() => setShowPool(true)}>英雄池一覽</Button>
    </header>
    {picker}
    <Notice tone="error">{error}</Notice>
    <article className="champion-result" aria-live="polite">
      <Portrait key={pick?.round ?? 'empty'} champion={result} />
      <div>
        <h2>{result?.name ?? '這場玩誰？'}</h2>
        <p>{result?.id ?? '從目前英雄池隨機選出一位英雄。'}</p>
      </div>
      <div className="champion-actions">
        <Button variant="primary" icon="shuffle" disabled={!pool.length} onClick={draw}>
          {result ? '重新抽一隻' : '開始抽英雄'}
        </Button>
      </div>
    </article>
    {showPool && <ModalFrame title="英雄池一覽" className="pool-dialog" onClose={() => { setShowPool(false); setQuery(''); }}>
      {picker}
      <input aria-label="搜尋英雄" type="search" placeholder="搜尋英雄名稱或代號" value={query} onChange={event => setQuery(event.target.value)} />
      <p>{label} · {matches.length} 位英雄</p>
      <ul className="champion-name-grid">{matches.map(champion => <li key={champion.id}>{champion.name}</li>)}</ul>
      {!matches.length && <p>找不到相符的英雄。</p>}
      <p className="fine-print">分路資料版本 {positionData.version}</p>
    </ModalFrame>}
  </section>;
}
