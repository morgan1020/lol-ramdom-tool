import { useRef, useState } from 'react';
import { changePreference } from '../domain/rosterView.js';
import { roundId } from '../domain/syncRoom.js';
import { matchesRoom } from '../domain/roomFlow.js';
import { LobbyReadError } from './useLobby.js';

export function useRoomDraw({ view, sync, lobby, discord, application, prefs }) {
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
      const same = matchesRoom(team, room);
      if (!same || !draw) {
        // A draw or a plain refresh can discover a new team, but cannot accept
        // it. Even the confirmation must still match the list on screen.
        if (!same && room.lobbySynced && (draw || !changed || lobby.team.key !== team.key)) return;
        // Only an explicit refresh renews discovery for an unchanged roster.
        // Ordinary draws and automatic lobby polling leave the index alone.
        if (await sync.command({ type: 'sync-lobby', names: team.names })) {
          setNotice(!same ? '大廳名單已更新，請確認隊員再抽籤。' : team.names.length > 1
            ? '名單未變，朋友可以重新搜尋目前隊伍。' : '大廳名單已是最新。');
        }
        return;
      }
      const state = await sync.command({ type: 'draw', revision: room.revision, consentContext: sync.consentContext });
      if (!state) return;
      const result = state.room?.result;
      // Only a confirmed host action is recorded and shared. Receiving a replay,
      // a state update, or a teammate's receipt must never trigger either.
      if (state.localSession !== sync.localSession || !result || result.archived ||
          result.id !== roundId(room, room.resultVersion + 1)) {
        setNotice('房間已更新，無法確認這一輪，未記錄或自動分享。');
        return;
      }
    } catch (failure) {
      if (!(failure instanceof LobbyReadError)) setError(failure.message || '無法讀取 LoL 隊伍。');
    } finally {
      lock.current = false;
      setReading(false);
    }
  }

  function designate(name, role) {
    if (busy || (!view.host && (!room.protocol || name !== view.self?.name)) || !view.connected) return;
    const preferences = changePreference(room.preferences, name, role);
    return sync.command({
      type: 'draw-settings', preferences, revision: room.revision,
      drawMode: Object.keys(preferences).length ? 'custom' : 'random'
    });
  }

  async function toggleApply(enabled) {
    if (busy || !sync.localSession) return;
    if (enabled && !await prefs.confirmApply()) return;
    const ok = await sync.command({ type: 'auto-apply', enabled, localSession: sync.localSession });
    if (ok) await prefs.changeApply(enabled, true);
  }

  return {
    busy, notice: changed ? '' : notice, error: error || (view.host ? lobby.error : ''),
    offline, changed, canDraw, refresh, designate, toggleApply
  };
}
