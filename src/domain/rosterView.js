import { validatePlayers } from './draw.js';

export function rosterKey(names) {
  return JSON.stringify([...names].sort());
}

// Display names alone cannot distinguish an account switch or a Riot ID change.
export function describeLobby(lobby) {
  const players = lobby?.players;
  const names = validatePlayers(players?.map(player => player?.name));
  const own = players.find(player => player.id === lobby.localPlayerId);
  if (!own || names.length !== players.length || new Set(players.map(player => player.id)).size !== players.length ||
    players.some(({ id, name }) => !id || !/^[^#]+#[^#]+$/u.test(name) || name.trim() !== name)) {
    throw new Error('無法確認登入帳號或完整 Riot ID，請重新讀取隊伍。');
  }
  const identity = players.map(({ id, name }) => JSON.stringify([id, name])).sort();
  const key = JSON.stringify([own.id, identity, lobby.partyId, lobby.queueId, lobby.mapId, lobby.isCustom]);
  return { key, names, players, own, fetchedAt: lobby.fetchedAt };
}

export function keepPreferences(preferences, names) {
  const members = new Set(names);
  return Object.fromEntries(Object.entries(preferences).filter(([name]) => members.has(name)));
}

export function changePreference(preferences, name, role) {
  const next = { ...preferences, [name]: role };
  if (!role) delete next[name];
  return next;
}

export function checkLobby(previous, latest) {
  if (!previous || previous.key !== latest?.key) throw new Error('LoL 隊伍或帳號已變更，請確認新名單再抽籤。');
}
