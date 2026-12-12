import { useCallback, useEffect, useRef, useState } from 'react';
import { trustedEndpoint } from '../domain/roomFlow.js';

export function useAutoJoin({ sync, prefs, lobby, paused }) {
  const api = window.lolDesktop?.syncRoom;
  const allowed = api && prefs.autoJoin && prefs.follow && sync.trustAvailable && !lobby.error &&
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
  const { self, connected, result } = view;
  const key = result && sync.localSession ? sync.localSession + '/' + result.id : null;
  const reported = self && sync.room?.applyStatus?.[self.id];
  const handled = useRef(null);
  const latest = useRef(null);
  latest.current = key;
  const [working, setWorking] = useState(false);
  const [receipt, setReceipt] = useState(null);

  // Retrying a receipt never writes to the game or repeats a draw.
  const report = useCallback(async (status, error) => {
    if (latest.current !== key) return;
    setReceipt({ key, status, error });
    let reply;
    try {
      reply = await window.lolDesktop.syncRoom.command({ type: 'report-apply', resultId: result.id, status });
    } catch { /* A failed IPC must also leave the retry available. */ }
    if (latest.current === key && !reply?.ok) setReceipt({ key, status, error, reportFailed: true });
  }, [key, result?.id]);

  useEffect(() => {
    if (!key || !connected || working || reported || key === handled.current) return;
    if (sync.autoApply && result.id !== sync.authorizedResultId) return;
    handled.current = key;
    const api = window.lolDesktop;
    if (!sync.autoApply) {
      void report('manual');
      return;
    }
    setWorking(true);
    void api.applyRoles(result.results, self.name, result.id).then(reply => {
      if (!reply.ok) throw new Error(reply.message);
      void report('applied');
    }).catch(error => { void report('failed', error.message || '套用失敗，請在 LoL 確認自己的分路。'); })
      .finally(() => setWorking(false));
  }, [key, result, connected, working, self?.name, sync.autoApply, sync.authorizedResultId, reported, report]);
  const local = key && receipt?.key === key ? receipt : null;
  return {
    working, ...local,
    retryStatus: local?.reportFailed && !reported ? () => report(local.status, local.error) : null
  };
}
