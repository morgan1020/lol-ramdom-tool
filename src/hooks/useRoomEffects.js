import { useEffect, useState } from 'react';
import { trustedEndpoint } from '../domain/roomFlow.js';

export function useAutoJoin({ sync, prefs, lobby, paused }) {
  const api = window.lolDesktop?.syncRoom;
  const allowed = !prefs.groupSync && api && prefs.autoJoin && prefs.follow && sync.trustAvailable && !lobby.error &&
    !paused && !sync.initializing;
  const url = allowed && trustedEndpoint(lobby.team, sync.trustedPeers);
  const searching = url && sync.connection === 'disconnected' && !sync.room && !sync.busy;
  const teamKey = lobby.team?.key;
  const names = JSON.stringify(lobby.team?.names);
  useEffect(() => {
    if (!searching) return;
    let stopped = false;
    async function find() {
      try {
        await api.discover({ url, names: JSON.parse(names), autoJoin: true, autoApply: prefs.autoApply });
      } catch { /* Manual join remains available. Never guess a service or host. */ }
      if (!stopped) timer = setTimeout(find, 15000);
    }
    let timer = setTimeout(find, 800);
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [api, url, searching, teamKey, names, prefs.autoApply]);

  // Do not cancel when discovery itself moves to the handshake stage.
  useEffect(() => {
    if (!url) return;
    return () => { void api.command({ type: 'cancel-discovery' }).catch(() => {}); };
  }, [api, url, teamKey, prefs.autoApply]);
}

export function useRoomApplication(sync, view) {
  const api = window.lolDesktop;
  const [background, update] = useState({});
  useEffect(() => {
    // A live event can arrive before the initial IPC snapshot resolves.
    let acceptSnapshot = true;
    const unsubscribe = api.subscribe('background', value => {
      acceptSnapshot = false;
      update(value);
    });
    void api.background().then(value => {
      if (acceptSnapshot) update(value);
    }).catch(() => {
      if (acceptSnapshot) update({ problem: '無法讀取背景同步狀態。' });
    });
    return () => { acceptSnapshot = false; unsubscribe(); };
  }, [api]);

  const { self, result } = view;
  const { receipt } = background;
  const current = receipt && receipt.id === result?.id && receipt.localSession === sync.localSession ? receipt : {};
  const reported = self && sync.room?.applyStatus?.[self.id];
  return {
    ...current, background,
    retryStatus: current.reportFailed && !reported ? () => api.background('retry') : null
  };
}
