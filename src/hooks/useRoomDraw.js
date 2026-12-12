import { useRef, useState } from 'react';
import { changePreference } from '../domain/rosterView.js';
import { matchesRoom } from '../domain/roomFlow.js';
import { LobbyReadError } from './useLobby.js';

export function useRoomDraw({ view, sync, lobby, discord, history, application, prefs }) {
  const { room } = sync;
  const [reading, setReading] = useState(false);
  const [notice, setNotice] = useState('');
  const [error, setError] = useState('');
  const lock = useRef(false);
  const busy = reading || sync.busy || application.working || prefs.saving;
  const offline = room.members?.filter(player => !player.manual && !player.connected) ?? [];
  const changed = view.host && lobby.team && !matchesRoom(lobby.team, room);
  const canDraw = view.host && view.connected && room.lobbySynced && !offline.length && !changed &&
    Boolean(sync.consentContext) && !discord.pending;

  async function refresh(draw) {
    if (lock.current || busy || !view.host || !view.connected || (draw && !canDraw)) return;
    lock.current = true;
    setReading(true);
    setNotice('');
    setError('');
    try {
      const team = await lobby.read();
      if (team.own.name !== view.self.name) throw new Error('目前登入的帳號與主持人不同，請重新建立房間。');
      if (!matchesRoom(team, room)) {
        // A draw or a plain refresh can discover a new team, but cannot accept
        // it. Even the confirmation must still match the list on screen.
        if (room.lobbySynced && (draw || !changed || lobby.team.key !== team.key)) return;
        if (await sync.command({ type: 'sync-lobby', names: team.names })) {
          setNotice('大廳名單已更新，請確認隊員再抽籤。');
        }
        return;
      }
      if (!draw) { setNotice('大廳名單已是最新。'); return; }
      const state = await sync.command({ type: 'draw', revision: room.revision, consentContext: sync.consentContext });
      if (!state) return;
      const result = state.room?.result;
      // Only a confirmed host action is recorded and shared. Receiving a replay,
      // a state update, or a teammate's receipt must never trigger either.
      if (state.localSession !== sync.localSession || !result || result.archived ||
          result.id !== room.roomId + ':' + (room.resultVersion + 1)) {
        setNotice('房間已更新，無法確認這一輪，未記錄或自動分享。');
        return;
      }
      void history.record(result.results);
      void discord.syncDraw(result.results, result.id);
    } catch (failure) {
      if (!(failure instanceof LobbyReadError)) setError(failure.message || '無法讀取 LoL 隊伍。');
    } finally {
      lock.current = false;
      setReading(false);
    }
  }

  function designate(name, role) {
    if (busy || !view.host || !view.connected) return;
    const preferences = changePreference(room.preferences, name, role);
    return sync.command({
      type: 'draw-settings', preferences, revision: room.revision,
      drawMode: Object.keys(preferences).length ? 'custom' : 'random'
    });
  }

  async function toggleApply(enabled) {
    if (busy || !sync.localSession) return;
    const ok = await sync.command({ type: 'auto-apply', enabled, localSession: sync.localSession });
    if (ok) await prefs.changeApply(enabled);
  }

  return {
    busy, notice: changed ? '' : notice, error: error || (view.host ? lobby.error : ''),
    offline, changed, canDraw, refresh, designate, toggleApply
  };
}
