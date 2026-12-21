import { createHash } from 'node:crypto';
import { validateRoomServiceUrl } from '../domain/roomInvitation.js';
import { groupKey } from './roomTrust.js';
import { createRoomResults } from './roomResults.js';

const activePhases = new Set([
  'Matchmaking', 'ReadyCheck', 'ChampSelect', 'GameStart', 'InProgress',
  'Reconnect', 'WaitingForStats', 'PreEndOfGame', 'EndOfGame'
]);

export function createBackground({ store, lobby, sync, send, notify }) {
  let team, timer, stopped = false, joining = false, following = false;
  let board, account, problem = '';
  const createResults = () => createRoomResults({ store, lobby, sync, send, notify, onChange: publish });
  let results = createResults();
  const accountKey = id => createHash('sha256').update('group-account/' + id).digest('hex');
  async function preparePreferences(patch) {
    if (patch?.groupAccount !== undefined) throw new Error('無法直接設定帳號');
    if (patch?.syncUrl && !patch.groupSync) throw new Error('請重新啟用好友同步');
    if (patch?.groupSync !== true) return patch;
    const url = validateRoomServiceUrl(patch.syncUrl);
    const current = await lobby.getLobby();
    if (!current.ok || !current.lobby.localPlayerId) throw new Error('請先進入 LoL 大廳，確認本機帳號後再啟用。');
    return { ...patch, syncUrl: url, groupAccount: accountKey(current.lobby.localPlayerId) };
  }
  const prefs = () => store.state?.preferences ?? {};
  const snapshot = () => ({ ...results.snapshot(), problem });
  function publish() { send('app:background', snapshot()); }

  async function observed(state) {
    if (stopped) return;
    if (state.connection === 'disconnected' && !joining) schedule(4000);
    if (state.groupMode && (!team || !following || !prefs().groupSync ||
        groupKey(team) !== sync.group || team.localPlayerId !== sync.getSessionPlayerId())) return;
    await results.observed(state);
  }

  function schedule(delay) {
    clearTimeout(timer);
    if (!stopped && following && prefs().groupSync && team) timer = setTimeout(reconcile, delay);
  }
  async function reconcile() {
    const current = team;
    const url = prefs().syncUrl || sync.configuredUrl;
    const group = groupKey(current);
    if (joining || stopped || !following || !prefs().groupSync || !current) return;
    joining = true;
    problem = '';
    try {
      if (sync.group && (sync.group !== group || current.localPlayerId !== sync.getSessionPlayerId() ||
          sync.state().connection === 'disconnected')) await sync.depart();
      if (team !== current || stopped || !following || !prefs().groupSync) return;
      if (!current.localPlayerId || prefs().groupAccount !== accountKey(current.localPlayerId)) {
        problem = '登入帳號不同，已暫停好友同步。請由設定停用後再重新授權。';
        return;
      }
      if (!url) { problem = '尚未設定新版同步服務，請在設定的好友同步頁填入服務網址。'; return; }
      if (!group) { problem = '無法核對大廳識別，已暫停自動同步。'; return; }
      const state = sync.state();
      if (sync.group && state.localIsHost && state.connection === 'connected') {
        const names = current.players.map(p => p.name);
        for (const m of [...state.room.members, ...(state.room.pendingMembers ?? [])]) {
          if (!m.manual && !names.includes(m.name) && m.id !== state.memberId) {
            await sync.client.command({ type: 'remove', memberId: m.id });
          }
        }
        if (!state.room.result && !Object.keys(state.room.preferences).length &&
          (!state.room.lobbySynced || names.length !== state.room.members.length || state.room.members.some(m => !names.includes(m.name)))) {
          await sync.client.command({ type: 'sync-lobby', names });
        }
      } else if (!state.room && !sync.joining && state.connection === 'disconnected' && current.players.length > 1) {
        await sync.groupConnect(url, current, prefs().autoApplyRoles);
        if (sync.group && (!following || !prefs().groupSync || groupKey(team) !== sync.group)) await sync.depart();
      }
    } catch {
      problem = '暫時無法同步，請確認隊伍名單與服務是否支援好友自動同步。';
      schedule(15000);
    } finally {
      joining = false;
      if (current !== team) schedule(250);
      publish();
    }
  }
  function changed(reply, phase) {
    team = reply.ok ? reply.lobby : null;
    if (team && account && account !== team.localPlayerId) {
      if (!sync.group && sync.getSessionPlayerId()) void sync.depart();
      board = undefined;
      results.stop();
      results = createResults();
      publish();
      send('app:account');
    }
    if (team) account = team.localPlayerId;
    if (!team) {
      clearTimeout(timer);
      if (sync.group && !stopped) {
        sync.skipCurrentResult();
        if (!activePhases.has(phase)) void sync.depart();
      }
      return;
    }
    if (sync.group && (groupKey(team) !== sync.group || account !== sync.getSessionPlayerId())) sync.skipCurrentResult();
    scheduleForTeam();
  }
  function scheduleForTeam() {
    const own = team?.players.find(p => p.id === team.localPlayerId);
    schedule(own?.isLeader ? 80 : 850);
  }

  function configure(enabled = following) {
    following = enabled;
    if ((!following || !prefs().groupSync) && (sync.group || joining)) void sync.depart();
    if (!prefs().groupSync) {
      sync.clearBlockedGroup();
      problem = '';
      publish();
    }
    if (!following) team = undefined;
    scheduleForTeam();
  }
  return {
    observed, changed, configure, snapshot, preparePreferences,
    drawn: result => results.drawn(result),
    save(value) { board = { ...board, ...value }; }, load: () => board,
    retry: () => results.retry(),
    retryDiscord: round => results.retryDiscord(round),
    stop() { stopped = true; clearTimeout(timer); results.stop(); }
  };
}
