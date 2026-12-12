import { getActiveDiscordDestination, getDiscordDestinationLabel } from './discordDestinations.js';

// Serialize outbound messages without blocking the next draw. Only the most
// recent round can be retried, and only to its original destination.
export function createDeliveryQueue({ send, change, warn }) {
  let latest = null;
  let queued = 0;
  let failed = false;
  let skipped;
  let tail = Promise.resolve();

  function submit(settings, results, round) {
    const destination = getActiveDiscordDestination(settings);
    if (!settings.enabled || !destination) return Promise.resolve(false);
    const item = { settings, results, round };
    latest = item;
    failed = false;
    skipped = null;
    const label = getDiscordDestinationLabel(destination);
    if (queued >= 5) {
      latest = null;
      skipped = { state: 'error', round, message: 'Discord 等待傳送的結果過多，請手動複製本輪結果。' };
      change(skipped);
      return Promise.resolve(false);
    }
    queued++;
    change({ state: 'sending', round, message: queued === 1 ? '正在傳送到 ' + label : '等待傳送到 ' + label });
    const job = tail.then(async () => {
      try {
        await send(settings, results, destination.id);
        if (latest === item) change({ state: 'sent', round, message: '已傳送，重抽會再送出' });
        return true;
      } catch (error) {
        if (latest === item) {
          failed = error.retryable !== false;
          change({ state: 'error', round, message: error.message || 'Discord 傳送失敗', retry: failed });
        } else {
          warn('先前一輪無法確認傳送結果，請查看 Discord 頻道。');
        }
        return false;
      } finally {
        queued--;
        // Re-enable settings when the backlog clears, keeping the visible
        // warning for the round that was never sent.
        if (!queued && skipped) change({ ...skipped });
      }
    });
    tail = job.catch(() => {});
    return job;
  }

  return {
    submit,
    get busy() { return queued !== 0; },
    reset() {
      if (queued) throw new Error('Discord 正在傳送，請稍後再變更目的地。');
      latest = null;
      skipped = null;
      change({ state: 'idle', message: '' });
    },
    retry(settings, round) {
      if (!failed || queued || !latest || latest.settings !== settings || latest.round !== round) return false;
      return submit(settings, latest.results, round);
    }
  };
}
