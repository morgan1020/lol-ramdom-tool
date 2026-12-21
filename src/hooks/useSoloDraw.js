import { useLayoutEffect, useEffect, useRef, useState } from 'react';
import { drawAssignments } from '../domain/draw.js';
import { changePreference, checkLobby, keepPreferences } from '../domain/rosterView.js';
import { isValidPlayerName } from '../domain/statsBackup.js';
import { LobbyReadError } from './useLobby.js';

const emptyBoard = () => ({ players: [], preferences: {}, result: null });
const fromTeam = (team, preferences = {}) => ({
  ...emptyBoard(), team, players: team.players, preferences: keepPreferences(preferences, team.names)
});

export function useSoloDraw({ initialData, lobby = {}, prefs, history, discord, suspended = false }) {
  const api = window.lolDesktop;
  const saved = initialData?.board;
  const [manual, setManual] = useState(saved?.manual ?? emptyBoard);
  const [client, setClient] = useState(saved?.client ?? emptyBoard);
  const [working, setWorking] = useState(false);
  const [review, setReview] = useState(saved?.review ?? false);
  const [error, setError] = useState(saved?.error ?? '');
  const [applied, setApplied] = useState(saved?.applied?.state === 'applying'
    ? { ...saved.applied, state: 'failed', error: '請先確認 LoL 分路，不會自動重送。' } : saved?.applied ?? null);
  useLayoutEffect(() => {
    api?.saveBoard?.({ manual, client, applied, review, error });
  }, [manual, client, applied, review, error]);
  useEffect(() => api?.subscribe?.('account', () => {
    setClient(emptyBoard()); setApplied(null); setReview(false);
  }), [api]);
  const sequence = useRef(Date.now());
  const lock = useRef(false);
  const { follow, autoApply } = prefs;
  const board = follow ? client : manual;
  const setBoard = follow ? setClient : setManual;
  const { team, players, preferences, result } = board;
  const changed = Boolean(follow && team && lobby.team && team.key !== lobby.team.key);
  const busy = working || suspended || prefs.saving;

  useEffect(() => {
    if (suspended || !follow || !lobby.team || working || lobby.error) return;
    // Keep the previous draw visible until the host reviews the new team.
    if (team?.key === lobby.team.key && review) setReview(false);
    if (!team || (team.key !== lobby.team.key && !review && !result && !Object.keys(preferences).length)) {
      setClient(fromTeam(lobby.team));
      setError('');
    }
  }, [follow, suspended, lobby.team, lobby.error, team, preferences, result, working, review]);

  function chooseSource(next) {
    if (busy || lock.current || next === follow) return;
    if (!next && !manual.players.length && client.players.length) {
      setManual({ ...emptyBoard(), players: client.players.map(({ name }) => ({ name })), preferences: client.preferences });
    }
    prefs.changeFollow(next);
    setError('');
  }
  function add(rawName) {
    if (follow || busy || lock.current) return false;
    const name = rawName.trim();
    if (!isValidPlayerName(name)) { setError('請輸入有效的玩家名稱，最多 200 字。'); return false; }
    if (players.some(player => player.name === name)) { setError('這位玩家已在隊伍中。'); return false; }
    if (players.length >= 5) return false;
    setManual({ ...manual, players: [...players, { name }], result: null });
    setError('');
    void history.remember(name);
    return true;
  }
  function remove(name) {
    if (follow || busy || lock.current) return;
    const next = players.filter(player => player.name !== name);
    setManual({ players: next, preferences: keepPreferences(preferences, next.map(player => player.name)), result: null });
    setError('');
  }
  function designate(name, role) {
    if (busy || lock.current || changed) return;
    setBoard({ ...board, preferences: changePreference(preferences, name, role), result: null });
    setError('');
  }
  async function run(action) {
    if (busy || lock.current) return;
    lock.current = true;
    setWorking(true);
    setError('');
    try { await action(); }
    catch (failure) {
      if (!(failure instanceof LobbyReadError)) setError(failure.message || '操作失敗，請再試一次。');
    }
    finally { lock.current = false; setWorking(false); }
  }
  const refresh = () => run(async () => {
    const fresh = await lobby.read();
    if (!team || (changed && lobby.team.key === fresh.key)) {
      setClient(fromTeam(fresh, team?.own.id === fresh.own.id ? preferences : {}));
      setReview(false);
    }
  });
  async function verifyTeam() {
    const fresh = await lobby.read();
    try {
      checkLobby(team, fresh);
      return true;
    } catch {
      // The new snapshot already drives a single confirmation prompt.
      // Do not replace a preflight mismatch even on the very first draw.
      setReview(true);
      return false;
    }
  }
  async function apply(draw) {
    setApplied({ id: draw.id, state: 'applying' });
    try {
      const reply = await window.lolDesktop.applyRoles(draw.results, team.own.name, undefined, team.own.id);
      if (!reply.ok) throw new Error(reply.message);
      setApplied({ id: draw.id, state: 'applied' });
    } catch (failure) {
      setApplied({ id: draw.id, state: 'failed', error: failure.message || '套用分路失敗，請檢查 LoL。' });
    }
  }
  function draw() {
    if (!players.length || changed) return;
    return run(async () => {
      if (follow && !await verifyTeam()) return;
      const results = drawAssignments(players.map(player => player.name), preferences);
      const next = { id: 'local-' + ++sequence.current, results, preferences };
      setBoard({ ...board, result: next });
      void history.record(results);
      void discord.syncDraw(results, next.id);
      if (follow && autoApply) await apply(next);
      else if (follow) setApplied({ id: next.id, state: 'manual' });
    });
  }
  const application = applied && applied.id === result?.id ? applied : null;
  return {
    ...board, busy, working, error: error || (follow && team ? lobby.error : ''), changed, application,
    chooseSource, add, remove, designate, refresh, draw,
    retryApply: autoApply && follow && !changed && application?.state === 'failed'
      ? () => run(async () => { if (await verifyTeam()) await apply(result); })
      : null
  };
}
