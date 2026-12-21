import { useCallback, useEffect, useRef, useState } from 'react';
import { describeLobby } from '../domain/rosterView.js';

const offline = '暫時讀不到 LoL 大廳，請確認客戶端已開啟。';
export class LobbyReadError extends Error {}

export function useLobby(enabled) {
  const api = window.lolDesktop;
  const [state, setState] = useState({ team: null, error: '' });
  const generation = useRef(0);
  const accept = useCallback(reply => {
    if (!reply?.ok) throw new Error(reply?.message || offline);
    const team = describeLobby(reply.lobby);
    setState({ team, error: '' });
    return team;
  }, []);
  const fail = useCallback(error => {
    setState(previous => ({ ...previous, error: error.message || offline }));
  }, []);

  useEffect(() => {
    if (!enabled || !api?.onLobbyChange) {
      void api?.setLobbyFollow(false).catch(() => fail(new Error(offline)));
      return;
    }
    let subscribed = true;
    const unsubscribe = api.onLobbyChange(reply => {
      if (!subscribed) return;
      ++generation.current;
      try { accept(reply); } catch (error) { fail(error); }
    });
    void api.setLobbyFollow(true).then(reply => {
      if (reply?.latest && subscribed) {
        try { accept(reply.latest); } catch (error) { fail(error); }
      }
      if (!reply?.ok && subscribed) fail(new Error(reply?.message || offline));
    }).catch(() => { if (subscribed) fail(new Error(offline)); });
    return () => {
      subscribed = false;
      ++generation.current;
      unsubscribe();
      // The main process keeps following while the renderer is in the tray.
    };
  }, [api, enabled, accept, fail]);

  const read = useCallback(async () => {
    const request = ++generation.current;
    try {
      const reply = await api.readLobby();
      if (request !== generation.current) throw new Error('大廳已更新，請確認名單後再試。');
      return accept(reply);
    } catch (error) {
      if (request !== generation.current) throw error;
      fail(error);
      // The lobby hook owns this failure until the next successful poll.
      // Consumers must not keep an independent copy of the same message.
      throw new LobbyReadError(error.message || offline);
    }
  }, [api, accept, fail]);
  return { ...state, read };
}
