import { applyDrawToStats } from '../domain/stats.js';
import { createDeliveryQueue } from '../domain/discordDelivery.js';

function recentKeys() {
  const keys = new Set();
  return key => {
    if (keys.has(key)) return false;
    keys.add(key);
    if (keys.size > 256) keys.delete(keys.values().next().value);
    return true;
  };
}

// One instance per local account. Room results are independent of renderer lifetime.
export function createRoomResults({ store, lobby, sync, send, notify, onChange }) {
  let receipt, delivery, destination, warning;
  let stopped = false;
  const firstApplication = recentKeys();
  const firstRecord = recentKeys();
  const publish = () => { if (!stopped) onChange(); };
  const queue = createDeliveryQueue({
    send(_, results, id) {
      if (stopped) throw new Error('帳號已切換，取消等待中的傳送。');
      return store.sendDraw(results, id);
    },
    change(value) { delivery = value; publish(); },
    warn(message) { warning = message; publish(); }
  });

  // Only the originator's confirmed draw ACK reaches this path. Never infer
  // ownership from the current host after a transfer or a replay.
  function drawn(result) {
    if (!store.state || stopped || !firstRecord(result.id)) return;
    store.update(state => ({ ...state, stats: applyDrawToStats(state.stats, result.results) }))
      .then(data => send('app:stats', data.stats))
      .catch(() => { warning = '統計未儲存，請檢查資料檔。'; publish(); });
    try { destination = store.publicData().discord; }
    catch { warning = '資料檔不可用，未分享本輪結果。'; publish(); return; }
    void queue.submit(destination, result.results, result.id);
  }

  function isCurrent(item) {
    if (stopped || item !== receipt) return false;
    const state = sync.state();
    return state.localSession === item.localSession && state.room?.result?.id === item.id && !state.room.result.archived;
  }

  async function report(item) {
    if (!isCurrent(item)) return;
    try {
      await sync.client.command({ type: 'report-apply', resultId: item.id, status: item.status });
      item.reportFailed = false;
    } catch { item.reportFailed = true; }
    publish();
  }

  async function observed(state) {
    const { room, memberId, localSession, connection } = state;
    const result = room?.result;
    if (stopped || connection !== 'connected' || !localSession || !result || result.archived ||
        !state.consentContext || room.applyStatus?.[memberId] ||
        (state.autoApply && state.authorizedResultId !== result.id)) return;
    const self = room.members.find(m => m.id === memberId);
    const row = result.results.find(p => p.name === self?.name);
    const key = [localSession, room.createdAt, result.id].join('/');
    if (!row || !firstApplication(key)) return;
    const item = receipt = { id: result.id, localSession, working: true };
    publish();
    if (state.autoApply) {
      const reply = await lobby.applyRoles(result.results, self.name, result.id).catch(() => ({ ok: false }));
      item.status = reply.ok ? 'applied' : 'failed';
      if (!reply.ok) item.error = reply.message || '套用結果無法確認';
    } else item.status = 'manual';
    item.working = false;
    if (!isCurrent(item)) return;
    publish();
    const status = { applied: '已成功套用至 LoL 客戶端', manual: '未啟用自動套用，請手動設定', failed: '套用失敗，請查看 LoL 客戶端' };
    notify('你的分路為 ' + [row.main, row.secondary].filter(Boolean).join(' / ') + '\n' + status[item.status]);
    await report(item);
  }

  return {
    drawn, observed,
    snapshot: () => ({ receipt, delivery, warning }),
    retry: () => receipt?.reportFailed && report(receipt),
    retryDiscord: round => destination && queue.retry(destination, round),
    stop() { stopped = true; }
  };
}
