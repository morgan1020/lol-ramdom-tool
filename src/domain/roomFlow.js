import { rosterKey } from './rosterView.js';

// Only look on a service already authorized for this exact local account.
// The main process revalidates both accounts and the signed device.
export function trustedEndpoint(team, peers) {
  if (!team || !peers?.length) return '';
  const urls = new Set(peers.filter(peer => peer.canAutoJoin && team.own.name === peer.localName &&
    team.names.includes(peer.name)).map(peer => peer.serviceUrl));
  return urls.size === 1 ? [...urls][0] : '';
}

export function roomView(sync) {
  const { room, memberId } = sync;
  const self = room?.members?.find(member => member.id === memberId);
  const pending = Boolean(room?.pendingApproval);
  const active = Boolean(room && !room.closed && (pending || self));
  const host = Boolean(active && sync.localIsHost && room.hostId === memberId);
  const connected = sync.connection === 'connected';
  const visible = active && !pending && self?.approved && room.lobbySynced ? room.result : null;
  const result = visible?.archived ? null : visible;
  const archived = visible?.archived ? visible : null;
  return { self, active, pending, host, connected, result, archived };
}

export function matchesRoom(team, room) {
  return Boolean(team && room.lobbySynced && rosterKey(team.names) === rosterKey(room.members.map(member => member.name)));
}
