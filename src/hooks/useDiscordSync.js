import { useRef, useState } from 'react';
import { notify } from '../notifications.js';
import { checkDiscordSettings, clearDiscordSync, loadDiscordState, saveDiscordSync } from '../storage/discordSync.js';
import { changeDesktopDiscord, desktopRequest, hasDesktopData } from '../storage/desktopData.js';
import { createDeliveryQueue } from '../domain/discordDelivery.js';
import {
  removeDiscordDestination, sendActiveDiscordDraw, selectDiscordDestination,
  setDiscordDelivery, upsertDiscordDestination
} from '../domain/discordDestinations.js';

export function useDiscordSync() {
  const [loaded, setLoaded] = useState(loadDiscordState);
  const { settings } = loaded;
  const [status, setStatus] = useState({ state: 'idle', message: '' });
  const [pending, setPending] = useState(false);
  const mutation = useRef(false);
  const current = useRef(settings);
  const [queue] = useState(() => createDeliveryQueue({
    change: setStatus,
    warn: message => notify(message, { id: 'prior-delivery', type: 'warning' }),
    send: (snapshot, results, id) => {
      if (hasDesktopData()) return desktopRequest('sendDataDiscord', results, id);
      checkDiscordSettings(snapshot);
      return sendActiveDiscordDraw(snapshot, results);
    }
  }));

  const mutate = async (action, payload, webAction) => {
    if (mutation.current || queue.busy) throw new Error('Discord 正在處理，請稍後再試。');
    mutation.current = true;
    setPending(true);
    try {
      let next;
      if (hasDesktopData()) {
        next = await changeDesktopDiscord(action, payload);
      } else {
        if (action === 'clear' && loaded.issue === 'invalid') {
          if (loadDiscordState().issue !== 'invalid') throw new Error('Discord 設定已變更，請重新整理後再試。');
        } else checkDiscordSettings(current.current);
        next = webAction();
      }
      current.current = next;
      queue.reset();
      setLoaded({ settings: next });
    } finally {
      mutation.current = false;
      setPending(false);
    }
  };
  const syncDraw = (results, round, snapshot = settings) => {
    if (mutation.current || snapshot !== current.current) {
      notify('Discord 設定已變更，請手動複製本輪結果。', { id: 'discord-skipped', type: 'warning' });
      return;
    }
    return queue.submit(snapshot, results, round);
  };
  return {
    ...loaded, status, pending, sending: queue.busy, syncDraw,
    retry: round => !mutation.current && queue.retry(current.current, round),
    configure: entry => mutate('configure', entry, () => saveDiscordSync(upsertDiscordDestination(current.current, entry))),
    select: id => mutate('select', id, () => saveDiscordSync(selectDiscordDestination(current.current, id))),
    setDelivery: id => mutate('set-delivery', id, () => saveDiscordSync(setDiscordDelivery(current.current, id))),
    remove: id => mutate('remove', id, () => saveDiscordSync(removeDiscordDestination(current.current, id))),
    toggle: () => mutate('toggle', null, () => saveDiscordSync({ ...current.current, enabled: !current.current.enabled })),
    clear: () => mutate('clear', null, clearDiscordSync)
  };
}
