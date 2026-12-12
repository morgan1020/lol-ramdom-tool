import React, { useRef, useState } from 'react';
import { Button, IconButton, Notice } from './Controls.jsx';
import { KnownPlayers } from './KnownPlayers.jsx';
import { ToggleSwitch } from './ToggleSwitch.jsx';
import { LaneFan, RoleResultCards, RoleWorkspace } from './RoleWorkspace.jsx';
import { rosterReviewNames } from '../domain/playerNames.js';

function AddPlayers({ board, knownNames }) {
  const [input, setInput] = useState('');
  const [showHistory, setShowHistory] = useState(() => !board.players.length && knownNames.length > 0);
  const field = useRef(null);
  const selected = board.players.map(player => player.name);
  const full = selected.length >= 5;
  function submit(event) {
    event.preventDefault();
    if (!board.add(input)) return;
    setInput('');
    field.current?.focus();
  }
  return <div className="manual-entry">
    <form onSubmit={submit} className="manual-add-form">
      <label htmlFor="player-name" className="sr-only">玩家名稱</label>
      <input ref={field} id="player-name" value={input} autoComplete="off" maxLength={200}
        placeholder={full ? '隊伍已滿' : '輸入玩家名稱'} disabled={board.busy || full}
        onChange={event => setInput(event.target.value)} />
      <Button type="submit" icon="plus" variant={selected.length ? 'secondary' : 'primary'}
        disabled={board.busy || full || !input.trim()}>加入</Button>
    </form>
    {knownNames.length > 0 && <details className="recent-players" open={showHistory}
      onToggle={event => setShowHistory(event.currentTarget.open)}>
      <summary>歷史玩家</summary>
      <KnownPlayers names={knownNames} selectedPlayers={selected} disabled={board.busy}
        onToggle={name => selected.includes(name) ? board.remove(name) : board.add(name)} />
    </details>}
  </div>;
}

export function RoleDraw({ desktop, board, lobby, history, prefs, discord, manageDiscord, openRoom, roomReady }) {
  const { players, preferences, result, busy, error, application, changed } = board;
  const { follow } = prefs;
  const empty = !players.length;
  const refresh = <Button icon="refresh" onClick={board.refresh} disabled={busy}>
    {board.working ? '讀取中…' : '讀取 LoL 隊伍'}
  </Button>;
  const controls = desktop && <>
    {follow && !empty && <ToggleSwitch label="自動套用我的分路" caption="自動套用我的分路"
      disabled={busy || changed} enabled={prefs.autoApply} onToggle={prefs.changeApply} />}
    <Button id="open-sync-room" icon="users" disabled={busy || !roomReady} onClick={openRoom}>好友同步</Button>
  </>;
  const summary = <>
    {desktop && !(empty && follow) && <button className="text-button" disabled={busy} onClick={() => board.chooseSource(!follow)}>
      {follow ? '改用手動名單' : '跟隨 LoL 大廳'}
    </button>}
    {!empty && <span>{players.length} / 5 人</span>}
    {follow && !empty && <IconButton icon="refresh" label="讀取 LoL 隊伍" onClick={board.refresh} disabled={busy || changed} />}
    {!empty && !result && <span>可指定主位，其餘隨機</span>}
  </>;
  return <RoleWorkspace title={result ? '本次分路' : follow ? 'LoL 大廳' : '隊伍名單'} className="solo-draw-workspace"
    summary={summary} controls={controls} result={result} busy={busy} draw={empty ? null : board.draw}
    drawDisabled={changed || discord.pending} discord={discord} manageDiscord={manageDiscord}>
    {!empty && follow && changed && <Notice tone="warning" id="lobby-changed"
      action={<Button onClick={board.refresh} disabled={busy}>確認新名單</Button>}>
      {board.team.own.id !== lobby.team.own.id ? '登入帳號已變更。' : '隊伍已變更。'}
      新名單為 {rosterReviewNames(board.team.names, lobby.team.names)}。目前仍顯示上一份名單。
    </Notice>}
    {error && <Notice tone="error" id="draw-error">{error}</Notice>}
    {(empty || (!follow && players.length < 5)) && <div className={empty ? 'first-draw' : 'edit-roster'}>
      {empty && <LaneFan />}
      <div className={empty ? 'first-task' : 'add-task'}>
        {empty && <h2>{follow ? '等待 LoL 隊伍' : '這場跟誰玩？'}</h2>}
        {empty && <p>{follow ? lobby.error || '正在讀取組隊大廳，也可以先手動加人。' :
          '加入 1～5 位玩家。未滿五人時，每人會多抽一個副位。'}</p>}
        {follow ? <div className="action-group">
          {refresh}<Button variant="primary" icon="plus" onClick={() => board.chooseSource(false)}>手動加人</Button>
        </div> : <AddPlayers board={board} knownNames={history.knownNames} />}
      </div>
    </div>}
    {!empty && <>
      <RoleResultCards players={players} result={result} preferences={preferences} busy={busy || changed}
        localPlayerId={board.team?.own.id} designate={board.designate}
        playerAction={!follow ? (player, label) => <IconButton icon="close" className="remove-player"
          label={'移除 ' + label} disabled={busy} onClick={() => board.remove(player.name)} /> : undefined}
        playerStatus={(_, own) => follow && result && (!own || !application ? '手動換路' : <span className={'receipt ' + application.state}>
          {{ manual: '手動換路', applied: '已套用', applying: '套用中…', failed: '套用失敗' }[application.state]}
        </span>)} />
      {application?.error && <Notice tone="error" id="apply-roles"
        action={board.retryApply && <Button disabled={busy} onClick={board.retryApply}>重新套用</Button>}>
        {application.error} 抽籤結果已保留。
      </Notice>}
    </>}
  </RoleWorkspace>;
}
