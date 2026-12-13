import { ClientError, preferenceEndpoint, readLobby } from '../../src/desktop/lcu.js';
import { applyCurrentPlayerRoles } from '../../src/desktop/applyRoles.js';

// One isolated local member per Electron process. Never discover a real client.
export function sandboxLobby({ names, own, fixture, attempts, beforeRead }) {
  const preferences = { firstPositionPreference: 'FILL', secondPositionPreference: 'UNSELECTED' };
  const discover = async () => ({});
  function member(index) {
    return {
      summonerId: index + 1, puuid: 'fixture-' + index, isLeader: index === 0,
      ...(index === own ? preferences : {}),
      ...(index === own && (fixture.failApply || fixture.ignoreWrite) ? { firstPositionPreference: 'FILL' } : {})
    };
  }
  function summoner(index) {
    const [gameName, tagLine] = names[index].split('#');
    return { ...member(index), gameName, tagLine };
  }
  async function request(connection, endpoint, options = {}) {
    if (fixture.offline) throw new ClientError('模擬大廳離線');
    if (endpoint === preferenceEndpoint && options.method === 'PUT' && connection.attempt) {
      const { firstPreference, secondPreference } = options.body;
      connection.attempt.puts.push({ ...options.body });
      if (fixture.failApply) throw new ClientError('模擬客戶端拒絕套用分路', 409);
      if (!fixture.ignoreWrite) {
        preferences.firstPositionPreference = firstPreference;
        if (secondPreference) preferences.secondPositionPreference = secondPreference;
      }
      return null;
    }
    if (options.method && options.method !== 'GET') throw new Error('Unexpected sandbox write');
    if (endpoint === '/lol-gameflow/v1/gameflow-phase') return 'Lobby';
    if (endpoint === '/lol-lobby/v2/lobby') {
      if (connection.attempt?.puts.length) connection.attempt.readBack = true;
      return { members: fixture.roster.map(member), localMember: member(own),
        gameConfig: { queueId: 440, mapId: 11, isCustom: false } };
    }
    if (endpoint === '/lol-summoner/v1/current-summoner') return summoner(own);
    const match = /^\/lol-summoner\/v1\/summoners\/([1-5])$/.exec(endpoint);
    if (match) return summoner(Number(match[1]) - 1);
    throw new Error('Unexpected sandbox read');
  }
  return {
    async read() {
      await beforeRead?.();
      return { ok: true, lobby: await readLobby({ discover, request }) };
    },
    async apply(results, name, resultId, playerId, options) {
      const attempt = { resultId, name, playerId, puts: [], readBack: false };
      attempts.push(attempt);
      const applied = await applyCurrentPlayerRoles(results, {
        ...options, expectedName: name, expectedPlayerId: playerId, request, discover: async () => ({ attempt })
      });
      attempt.unchanged = applied.unchanged;
      return { ok: true, applied };
    }
  };
}
