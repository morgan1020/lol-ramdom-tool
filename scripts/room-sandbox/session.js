import { setTimeout as delay } from 'node:timers/promises';
import { createSyncRoomServer } from '../../server/syncRoomServer.js';
import { startParticipant } from '../room-participant.js';
import { randomBytes } from 'node:crypto';
import { sandboxSeats, seats } from './seats.js';

const name = id => seats[id].split('#')[0];
const indexes = () => seats.map((_, id) => id);

export async function until(probe, message, limit = 14000) {
  const end = Date.now() + limit;
  do {
    if (await probe()) return;
    await delay(100);
  } while (Date.now() < end);
  throw new Error(message);
}

export class Sandbox {
  constructor(root, endpoint = null) {
    this.root = root;
    this.endpoint = endpoint;
    this.tag = endpoint ? randomBytes(6).toString('hex') : '';
    this.seats = sandboxSeats(this.tag);
    this.apps = new Map();
    this.failed = new Set();
    this.roster = indexes();
    this.offline = false;
  }

  async start() {
    if (!this.endpoint) this.server = await createSyncRoomServer();
    await this.connect(0);
    await this.connect(1);
    await this.connect(2);
  }

  stop() {
    this.stopping ??= (async () => {
      const apps = [...this.apps.values()];
      const host = this.apps.get(0);
      if (this.endpoint && host?.alive) {
        try {
          this.closed = await host.run(async () => {
            const api = window.lolDesktop.syncRoom;
            if (!(await api.getState()).state.room) return false;
            return (await api.command({ type: 'leave' })).ok;
          });
        } catch { this.closed = false; }
        if (!this.closed) console.warn('無法確認公網房間已關閉，請檢查服務清理狀態');
      }
      this.apps.clear();
      await Promise.allSettled(apps.map(client => client.stop()));
      await this.server?.close();
    })();
    return this.stopping;
  }

  async connect(id) {
    if (this.stopping) throw new Error('已關閉沙盒');
    if (this.apps.has(id) || !this.roster.includes(id)) throw new Error('請選擇大廳內尚未連線的玩家');
    const client = startParticipant('seat' + id, this.endpoint || this.server.url, {
      root: this.root, run: Date.now() + '-' + process.pid, roster: this.roster, tag: this.tag
    });
    this.apps.set(id, client);
    try {
      await client.ready;
      await client.run(async ({ $, wait, click }, host, auto) => {
        click('好友同步');
        const toggle = () => $('.sync-connect-dialog [aria-label="自動套用我的分路"]');
        await wait(() => toggle() && !toggle().disabled);
        if (toggle().getAttribute('aria-checked') !== String(auto)) toggle().click();
        await wait(() => !toggle().disabled && toggle().getAttribute('aria-checked') === String(auto));
        click(host ? '建立房間' : '加入目前隊伍');
        await wait(() => $('.sync-room-panel'), '無法進入房間，請先確認名單', 12000);
      }, id === 0, id < 2);
      const host = this.apps.get(0);
      if (id) {
        await host.run(async ({ button, click, wait }, label) => {
          await wait(() => button(label) && !button(label).disabled, '主持人未收到加入申請');
          click(label);
        }, '核准 ' + this.seats[id]);
      }
      await client.run(async ({ $, wait }, own) => {
        await wait(() => $('.sync-room-panel .is-own-result')?.dataset.playerId === own, '未通過房間核准');
      }, this.seats[id]);
      await until(async () => (await host.state()).room.members.filter(m => !m.manual && m.connected).length === this.apps.size,
        '未收到所有連線狀態');
    } catch (error) {
      this.apps.delete(id);
      await client.stop();
      throw error;
    }
  }

  async detach(id) {
    const client = this.apps.get(id);
    if (!id || !client) throw new Error('請選擇使用 App 的隊員');
    if (client.alive) await client.stop(true);
    this.apps.delete(id);
    this.failed.delete(id);
    const host = this.apps.get(0);
    if ((await host.state()).room?.members.some(m => m.name === this.seats[id] && !m.manual)) {
      await host.run(async ({ click, wait, button }, label) => {
        await wait(() => button(label) && !button(label).disabled);
        click(label);
        await wait(() => button('確認移出'));
        click('確認移出');
      }, '移除 ' + this.seats[id]);
    }
    await until(async () => (await host.state()).room.members.some(m => m.name === this.seats[id] && m.manual),
      '未切回手動換路');
  }

  async change(id, duringDraw) {
    if (!id || this.offline) throw new Error('主持人必須留在大廳且可讀取名單');
    const leaving = this.roster.includes(id);
    if (duringDraw && (!leaving || this.apps.has(id))) throw new Error('請選擇一位未開 App 的隊員');
    if (this.apps.has(id)) await this.detach(id);
    const next = indexes().filter(i => i === id ? !leaving : this.roster.includes(i));
    const host = this.apps.get(0);
    const before = (await host.state()).room.resultVersion;
    if (duringDraw) await host.send('draw-with-change', next);
    this.roster = next;
    await Promise.all([...this.apps.values()].map(client => client.fixture({ roster: next })));
    await host.run(async ({ $, wait }, draw) => {
      if (!draw) $('[aria-label="讀取 LoL 隊伍"]:enabled')?.click();
      await wait(() => $('[data-notice-id="room-changed"]') && $('.primary-draw:disabled'), '沒有出現隊伍變更提示');
    }, duringDraw);
    if ((await host.state()).room.resultVersion !== before) throw new Error('名單異動時不應產生新結果');
    return name(id) + (leaving ? ' 離開' : ' 加入') + '大廳，請確認新名單';
  }

  async reconnect(id, client) {
    const before = await client.state();
    await client.run(() => {
      window.dropTrace = [];
      window.stopTrace = window.lolDesktop.syncRoom.onState(state => window.dropTrace.push(state.connection));
    });
    try {
      await client.send('disconnect');
      await client.run(({ wait }) => wait(() => window.dropTrace.includes('reconnecting') &&
        window.dropTrace.at(-1) === 'connected', '連線未能恢復', 18000));
    } finally {
      await client.run(() => { window.stopTrace(); });
    }
    const after = await client.state();
    if (before.memberId !== after.memberId || before.room.roomId !== after.room.roomId) throw new Error('重連身分不符');
    return name(id) + ' 已斷線並以原身分重連';
  }

  async act(action, id) {
    if (!Number.isInteger(id) || !this.seats[id]) throw new Error('無效的玩家');
    const host = this.apps.get(0);
    const peer = this.apps.get(id);
    if (action === 'view' && peer) {
      await peer.send(await peer.send('visible') ? 'hide' : 'show');
      return;
    }
    if (action === 'offline') {
      await host.fixture({ offline: !this.offline });
      this.offline = !this.offline;
      await host.run(async ({ $, wait }, offline) => {
        const refresh = () => $('[aria-label="讀取 LoL 隊伍"]:enabled');
        await wait(refresh);
        refresh().click();
        await wait(() => refresh() &&
          Boolean($('[data-notice-id="room-error"]')?.textContent.includes('模擬大廳離線')) === offline);
      }, this.offline);
      return this.offline ? '主持人的模擬大廳讀取已中斷' : '主持人的模擬大廳已恢復';
    }
    if (action === 'confirm') {
      await host.run(async ({ $, click, wait }) => {
        const notice = () => $('[data-notice-id="room-changed"]');
        await wait(() => notice()?.querySelector('button:enabled'));
        click('更新隊伍', notice());
        await wait(() => !notice() && $('.primary-draw:enabled'), '隊伍未更新');
      });
      return '已確認 ' + this.roster.length + ' 人名單';
    }
    if (action === 'draw') {
      const version = (await host.state()).room.resultVersion;
      await host.run(async ({ $, wait }) => {
        await wait(() => $('.sync-room-panel .primary-draw:enabled'), '無法抽籤，請檢查主持人的畫面');
        $('.primary-draw').click();
      });
      if (this.offline) {
        await host.run(({ $, wait }) => wait(() => $('[data-notice-id="room-error"]')?.textContent.includes('模擬大廳離線')));
        if ((await host.state()).room.resultVersion !== version) throw new Error('離線時意外產生新結果');
        return '已阻擋抽籤，大廳離線期間未產生新結果';
      }
      await until(async () => {
        const { room } = await host.state();
        return room.resultVersion > version && !room.result?.archived &&
          room.members.every(m => m.manual || room.applyStatus?.[m.id]);
      }, '未收到完整回報，請檢查主持人畫面');
      return '第 ' + (version + 1) + ' 輪完成，已收到所有 App 回報';
    }
    if (action === 'roster' || action === 'race') return this.change(id, action === 'race');
    if (action === 'app' && id) {
      if (peer) await this.detach(id);
      else await this.connect(id);
      return name(id) + (peer ? ' 已關閉 App，改為手動換路' : ' 已開啟 App 並通過核准');
    }
    if (!peer) throw new Error('請先開啟這位玩家的 App');
    if (action === 'drop') return this.reconnect(id, peer);
    if (action === 'fail') {
      const failApply = !this.failed.has(id);
      await peer.fixture({ failApply });
      if (failApply) this.failed.add(id);
      else this.failed.delete(id);
      return name(id) + (failApply ? ' 接下來將模擬套用失敗' : ' 已恢復模擬套用');
    }
    if (action === 'auto') {
      const enabled = !(await peer.state()).autoApply;
      await peer.run(async ({ $, wait }, value) => {
        const toggle = () => $('.sync-room-panel [aria-label="自動套用我的分路"]');
        await wait(() => toggle() && !toggle().disabled);
        toggle().click();
        await wait(() => toggle().getAttribute('aria-checked') === String(value));
      }, enabled);
      return name(id) + (enabled ? ' 下輪自動換路' : ' 下輪手動換路');
    }
    throw new Error('不支援的操作');
  }

  async snapshot() {
    const host = this.apps.get(0);
    const { room } = await host.state();
    if (!room?.members) throw new Error('主持人已關房，請重設沙盒');
    const changed = await host.run(({ $ }) => Boolean($('[data-notice-id="room-changed"]')));
    const rows = await Promise.all(indexes().map(async id => {
      const client = this.apps.get(id);
      const state = client?.alive ? await client.state() : null;
      const player = room.members.find(m => m.name === this.seats[id]);
      const result = room.result?.results.find(r => r.name === this.seats[id]);
      return {
        id, name: name(id), present: this.roster.includes(id), active: Boolean(client),
        connected: Boolean(player?.connected && state?.connection === 'connected'),
        auto: Boolean(state?.autoApply), fail: this.failed.has(id),
        visible: client?.alive && await client.send('visible'),
        lane: result ? [result.main, result.secondary].filter(Boolean).join(' / ') : '',
        status: room.applyStatus?.[player?.id] || ''
      };
    }));
    return { rows, changed, offline: this.offline, round: room.resultVersion, archived: Boolean(room.result?.archived) };
  }
}
