import { createHash } from 'node:crypto';
import { hostTag } from '../domain/roomIdentity.js';
import { teamKey } from '../domain/roomDiscovery.js';
import { validateRoomServiceUrl } from '../domain/roomInvitation.js';
import { validateRiotId } from '../domain/syncRoom.js';
import { RoomTrustStore } from './roomTrustStore.js';

const digest = text => createHash('sha256').update(text).digest('hex');
export function groupKey(lobby) {
  // Routing hint only. Admission still needs signed devices and explicit pairing.
  if (typeof lobby?.partyId !== 'string' || !/^[a-z0-9_-]{16,128}$/i.test(lobby.partyId) || /^0*$/.test(lobby.partyId.replaceAll('-', ''))) return null;
  return digest(JSON.stringify(['group-v2', lobby.partyId, lobby.queueId, lobby.mapId, lobby.isCustom]));
}
const teamOf = players => teamKey(players.map(player => player.name), digest);
const roomKey = ({ serviceUrl, roomId }) => JSON.stringify([serviceUrl, roomId]);
const sameNames = (players, names) => Array.isArray(names) && players.length === names.length &&
  players.every(player => names.includes(player.name));
const samePlayer = (peer, player) => player?.id === peer.playerId && player.name === peer.name;
const sameDevice = (peer, member) => member?.deviceId === peer.deviceId && member.name === peer.name;

export class RoomTrustError extends Error {}

export function createRoomTrust({ directory, encryption, getLobby, discover, getSession, getState, refresh, command }) {
  const store = directory && encryption && getLobby ? new RoomTrustStore(directory, encryption) : null;
  const paused = new Set();
  let changes = 0;
  let error = '';
  let approvals = Promise.resolve();

  async function currentLobby() {
    const reply = await getLobby();
    const players = reply?.ok && reply.lobby?.players;
    const self = Array.isArray(players) && players.find(player => player.id === reply.lobby.localPlayerId);
    if (!self || players.length > 5 || players.some(p => !p.id || typeof p.id !== 'string' || validateRiotId(p.name) !== p.name) ||
      new Set(players.map(p => p.id)).size !== players.length || new Set(players.map(p => p.name.toLowerCase())).size !== players.length) {
      throw new RoomTrustError('無法確認目前隊伍或登入帳號，請重新讀取大廳。');
    }
    return { players, self, snapshot: reply.lobby };
  }

  function isCurrent(session, lobby, members) {
    return session === getSession() && !session.leaving && session.identity.localId === lobby.self.id &&
      session.name === lobby.self.name && (!members || sameNames(lobby.players, members.map(entry => entry.name)));
  }

  function fields(session, room) {
    const peers = store?.peers(session?.identity) ?? [];
    const members = room?.members ?? [];
    const trusted = members.filter(member => peers.some(peer =>
      sameDevice(peer, member) && (session.action === 'create' ? peer.canApprove : member.id === room.hostId && peer.canAutoJoin)));
    const pairable = session?.deviceId && store?.available
      ? [...members, ...(room?.pendingMembers ?? [])].filter(member => member.deviceId &&
          member.id !== session.memberId && (session.action === 'create' || member.id === room.hostId))
      : [];
    return {
      trustAvailable: !!store?.available, trustedPeers: store?.list() ?? [],
      trustedMemberIds: trusted.map(member => member.id), pairableMemberIds: pairable.map(member => member.id),
      trustError: store?.error || error
    };
  }

  // Never expose long-lived public keys, local account IDs, or team digests
  // captured at join to the renderer. Trust commands use ephemeral member IDs.
  function visibleState(state) {
    const { room } = state;
    const info = fields(getSession(), room);
    if (!room?.members) return { ...state, ...info };
    const hideKeys = ({ deviceId, joinedTeam, ...entry }) => room.protocol && deviceId
      ? { ...entry, fingerprint: digest(deviceId).slice(0, 12) } : entry;
    return { ...state, ...info, room: { ...room, members: room.members.map(hideKeys),
      ...(room.pendingMembers ? { pendingMembers: room.pendingMembers.map(hideKeys) } : {}) } };
  }

  async function prepare(payload, automatic) {
    error = '';
    await store?.ready;
    if (!getLobby) return {};
    const serviceUrl = validateRoomServiceUrl(payload.url);
    const { self, players, snapshot } = await currentLobby();
    if (payload.group && payload.group !== groupKey(snapshot)) throw new RoomTrustError('同步大廳已變更');
    if (self.name !== payload.name) throw new RoomTrustError('登入帳號已變更，請重新確認。');
    if (payload.teamKey !== undefined && teamOf(players) !== payload.teamKey) throw new RoomTrustError('隊伍已變更，請重新找房。');
    const identity = { serviceUrl, localId: self.id, localName: self.name };
    if (!store?.available) {
      if (automatic) throw new RoomTrustError('無法使用裝置信任');
      if (payload.remember) error = '系統加密無法使用，這次只會手動加入。';
      return { identity };
    }
    if (automatic && !store.peers(identity).some(peer =>
      peer.id === automatic.id && peer.canAutoJoin && players.some(player => samePlayer(peer, player)))) {
      throw new RoomTrustError('隊伍或信任設定已變更，已暫停自動加入。');
    }
    try { return { identity, players, device: await store.device(identity) }; }
    catch (failure) {
      if (automatic) throw failure;
      return { identity };
    }
  }

  async function find(payload) {
    await store?.ready;
    if (!store?.available) return { status: 'paused' };
    const version = changes;
    const serviceUrl = validateRoomServiceUrl(payload.url);
    if (!store.list().some(peer => peer.canAutoJoin && peer.serviceUrl === serviceUrl)) return { status: 'untrusted' };
    const { players, self } = await currentLobby();
    if (!sameNames(players, payload.names)) return { status: 'paused' };
    const services = new Set(store.list().filter(peer => peer.canAutoJoin && peer.localName === self.name &&
      payload.names.includes(peer.name)).map(peer => peer.serviceUrl));
    if (services.size > 1) return { status: 'ambiguous' };
    const identity = { serviceUrl, localId: self.id, localName: self.name };
    const peers = store.peers(identity)
      .filter(peer => peer.canAutoJoin && players.some(player => samePlayer(peer, player)));
    if (!peers.length) return { status: 'untrusted' };
    const match = await discover(serviceUrl, players.map(player => player.name));
    if (match.status !== 'found') return { status: match.status };
    const key = digest(roomKey({ serviceUrl, roomId: match.roomId }));
    if (version !== changes || paused.has(key) || store.skipped(identity, key)) return { status: 'paused' };
    const peer = peers.find(peer => hostTag(match.roomId, peer.deviceId, digest) === match.hostTag);
    if (!peer) return { status: 'untrusted' };
    return { ...match, peer, name: self.name };
  }

  async function remember(session, memberId) {
    const version = changes;
    const asHost = session?.action === 'create';
    if (!session?.identity || !store?.available) throw new RoomTrustError('這次連線無法使用裝置信任。');
    const lobby = await currentLobby();
    const { room, connection } = getState();
    const member = room?.members?.find(entry => entry.id === memberId);
    const self = room?.members?.find(entry => entry.id === session.memberId);
    if ((session.group && groupKey(lobby.snapshot) !== session.group) || version !== changes || !isCurrent(session, lobby, room?.members) || connection !== 'connected' || !room?.lobbySynced ||
      !self?.approved || !self.connected || self.deviceId !== session.deviceId || self.name !== session.name ||
      !member?.approved || !member.connected || !member.deviceId || member === self ||
      (asHost ? self.id !== room.hostId : member.id !== room.hostId)) {
      throw new RoomTrustError('無法確認雙方裝置與隊伍，未記住這位隊友。');
    }
    const player = lobby.players.find(player => player.name === member.name);
    await store.remember(session.identity, member, player.id, asHost);
    error = '';
    refresh();
  }

  async function rememberApproved(session, memberId) {
    try { await remember(session, memberId); }
    catch {
      if (session !== getSession()) return;
      error = '已加入房間，但無法記住對方的裝置。請確認雙方皆使用新版 App 且在同一大廳。';
      refresh();
    }
  }

  async function approve(session, memberId, version) {
    if (version !== changes || session !== getSession()) return;
    const lobby = await currentLobby();
    const { room, connection } = getState();
    const target = room?.pendingMembers?.find(entry => entry.id === memberId);
    if (!target?.connected || session.blocked.has(target.deviceId) || version !== changes ||
      !isCurrent(session, lobby, room.members) || connection !== 'connected' ||
      session.memberId !== room.hostId || (session.group ? groupKey(lobby.snapshot) !== session.group : target.joinedTeam !== teamOf(lobby.players))) return;
    const peer = store.peers(session.identity).find(peer => peer.canApprove && sameDevice(peer, target));
    if (peer && lobby.players.some(player => samePlayer(peer, player))) {
      await command({ type: 'approve', memberId, revision: room.revision });
    }
  }

  function observe(session, state) {
    if (!store?.available || !session?.identity || session.leaving || state.connection !== 'connected' || !state.room?.lobbySynced) return;
    const { room } = state;
    if (session.action === 'join') {
      if (session.rememberHost && room.members.some(member => member.id === session.memberId && member.approved)) {
        session.rememberHost = false;
        void rememberApproved(session, room.hostId);
      }
      return;
    }
    const peers = store.peers(session.identity);
    for (const target of room.pendingMembers ?? []) {
      if (!target.connected || (!session.group && !target.joinedTeam) || session.checked.has(target.id) || session.blocked.has(target.deviceId) ||
        !peers.some(peer => peer.canApprove && sameDevice(peer, target))) continue;
      // Only one attempt per application. A failed check leaves the manual
      // approval controls in place without repeatedly polling the game.
      session.checked.add(target.id);
      const version = changes;
      approvals = approvals.then(() => approve(session, target.id, version)).catch(() => {});
    }
  }

  async function canResume() {
    const session = getSession();
    if (!session?.identity) return false;
    const lobby = await currentLobby();
    if ((session.group && groupKey(lobby.snapshot) !== session.group) || !isCurrent(session, lobby, getState().room?.members)) return false;
    return !session.automatic || store.peers(session.identity).some(peer => peer.id === session.automatic.id &&
      peer.canAutoJoin && lobby.players.some(player => samePlayer(peer, player)));
  }

  function pause(session, persist = false) {
    if (!session || session.group || session.action !== 'join') return;
    const key = digest(roomKey(session));
    paused.add(key);
    if (paused.size > 128) paused.delete(paused.values().next().value);
    if (persist && store?.available && session.identity) return store.skip(session.identity, key).catch(() => refresh());
  }

  async function forget(id) {
    if (!store?.available) throw new RoomTrustError('無法變更裝置信任。');
    changes += 1;
    try { await store.forget(id); }
    catch { throw new RoomTrustError(store.error || '找不到這部受信任的裝置。'); }
    finally { refresh(); }
  }

  function trustedHost(session, host) {
    return store?.peers(session.identity).some(peer => peer.canAutoJoin && sameDevice(peer, host) &&
      session.players.some(player => samePlayer(peer, player)));
  }
  return { trustedHost, ready: store?.ready, visibleState, prepare, find, remember, rememberApproved, observe, canResume, pause, forget };
}
