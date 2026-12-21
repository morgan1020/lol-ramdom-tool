import React, { useState } from 'react';
import { createPlayerLabels } from '../domain/playerNames.js';
import { positions } from '../domain/draw.js';
import { formatCopyText } from '../domain/copyFormat.js';
import { Button, Notice } from './Controls.jsx';
import { UiIcon } from './UiIcon.jsx';
import { RoleIcon } from './RoleIcon.jsx';
import { CardRolePicker } from './CardRolePicker.jsx';
import { CopyResultButton } from './CopyResultButton.jsx';
import { DrawDiscordControls } from './DiscordSyncPanel.jsx';

export function LaneFan() {
  return <div className="lane-fan" aria-hidden="true">
    {positions.map((role, index) => <span key={role} style={{ '--slot': index - 2 }}>
      <RoleIcon role={role} />
    </span>)}
  </div>;
}

function Lane({ role, secondary = false, fixed }) {
  return <span className={'table-role' + (secondary ? ' is-secondary' : '')}>
    {!secondary && <span className="role-emblem"><RoleIcon role={role} /></span>}
    {secondary && <><span className="secondary-label">副位</span><RoleIcon role={role} /></>}
    <span className="role-text">{role}</span>
    {fixed && <span className="assignment-marker" title="指定主位" role="img" aria-label="指定主位"><UiIcon name="lock" /></span>}
  </span>;
}

export function RoleResultCards({ players, result, preferences, localPlayerId, busy, designate, ownOnly, playerAction, playerStatus }) {
  const labels = createPlayerLabels(players.map(player => player.name));
  const byName = new Map(result?.results.map(item => [item.name, item]));
  const order = player => positions.indexOf(byName.get(player.name)?.main);
  const sorted = result ? [...players].sort((a, b) => order(a) - order(b)) : players;
  const announcement = result && sorted.map(({ name }) => {
    const { main, secondary } = byName.get(name);
    return labels[name] + '，' + main + (secondary ? '，副位' + secondary : '');
  }).join('。');
  return <>
    <div className="sr-only" role="status" aria-atomic="true">
      {result && <span key={result.id}>{announcement}</span>}
    </div>
    <div className="roster-card-grid" role="list" aria-label="隊伍分路" style={{ '--count': players.length }}>
      {sorted.map((player, index) => {
        const own = player.id != null && player.id === localPlayerId;
        const drawn = byName.get(player.name);
        const fixed = Object.hasOwn(preferences, player.name) ? preferences[player.name] : '';
        const status = playerStatus?.(player, own);
        const label = labels[player.name];
        return <article key={player.name} role="listitem" data-player-id={player.name}
          className={['roster-player-card', drawn && 'has-result', own && 'is-own-result'].filter(Boolean).join(' ')}>
          <div className="player-heading">
            <h2 className="player-label" title={player.name}>{label}</h2>
            {own && <span className="self-badge">你</span>}
            {playerAction?.(player, label, own)}
          </div>
          <div className="draw-card-result" key={result?.id ?? 'before'} style={{ '--delay': index * 55 + 'ms' }}>
            {drawn ? <>
              <Lane role={drawn.main} fixed={result.preferences?.[player.name] === drawn.main} />
              {drawn.secondary && <Lane role={drawn.secondary} secondary />}
            </> : fixed ? <Lane role={fixed} fixed /> :
              <span className="undrawn"><span className="role-emblem"><UiIcon name="die" /></span>
                <span>{designate ? '交給抽籤' : '等待抽籤'}</span>
              </span>}
          </div>
          {status && <div className="player-status">{status}</div>}
          {designate && (!ownOnly || player.id === localPlayerId) && <CardRolePicker player={player} players={players} labels={labels} preferences={preferences}
            disabled={busy} onChange={role => designate(player.name, role)} />}
        </article>;
      })}
    </div>
  </>;
}

export function RoleWorkspace({ title, summary, controls, busy, children, draw, drawDisabled, result, discord, manageDiscord, className }) {
  const [copyError, setCopyError] = useState(null);
  async function copy() {
    try {
      await navigator.clipboard.writeText(formatCopyText(result.results));
      setCopyError(null);
      return true;
    } catch {
      setCopyError(result.id);
      return false;
    }
  }
  return <section className={'draw-workspace ' + className} aria-busy={busy} aria-label="抽分路">
    <header className="workspace-heading">
      <div><h1>{title}</h1>{summary && <div className="workspace-summary">{summary}</div>}</div>
      {controls && <div className="workspace-controls">{controls}</div>}
    </header>
    {children}
    {result && copyError === result.id && <Notice id="copy-results" tone="error">無法複製，請允許剪貼簿存取或直接選取結果。</Notice>}
    {(draw || result) && <footer className="draw-actions">
      {draw && <DrawDiscordControls discordSync={discord} round={result?.id} disabled={busy} onManage={manageDiscord} />}
      <div className="action-group">
        {result && <CopyResultButton resetKey={result.id} onCopy={copy}>
          <span>複製結果</span>
        </CopyResultButton>}
        {draw && <Button variant="primary" className="primary-draw" icon="shuffle" disabled={busy || drawDisabled} onClick={draw}>
          {result ? '重新抽籤' : '開始抽籤'}
        </Button>}
      </div>
    </footer>}
  </section>;
}
