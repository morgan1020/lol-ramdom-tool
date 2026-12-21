import { execFile } from 'node:child_process';
import https from 'node:https';
import path from 'node:path';
import { promisify } from 'node:util';

const execFileAsync = promisify(execFile);

export class ClientError extends Error {
  constructor(message, status) {
    super(message);
    this.status = status;
  }
}
class ConnectionError extends ClientError {}

export function parseConnection(commandLine) {
  const port = Number(commandLine.match(/--app-port=(\d+)/)?.[1]);
  const password = commandLine.match(/--remoting-auth-token=([^\s"']+)/)?.[1];
  if (!Number.isInteger(port) || port < 1 || port > 65535 || !password) {
    throw new ClientError('無法讀取客戶端連線資訊，請確認 LoL 客戶端已登入');
  }
  return { port, password };
}

export async function discoverConnection({ signal } = {}) {
  if (process.platform !== 'win32') throw new ClientError('目前僅支援 Windows 的 LoL 客戶端');
  // Avoid starting PowerShell while the game client is absent. If tasklist
  // itself is unavailable, fall through to the original discovery path.
  const system = path.join(process.env.SystemRoot || 'C:\\Windows', 'System32');
  try {
    const { stdout } = await execFileAsync(path.join(system, 'tasklist.exe'),
      ['/FI', 'IMAGENAME eq LeagueClientUx.exe', '/FO', 'CSV', '/NH'],
      { windowsHide: true, timeout: 3000, maxBuffer: 128 * 1024, signal });
    if (!/LeagueClientUx\.exe/i.test(stdout)) throw new ClientError('找不到可連線的 LoL 客戶端，請先開啟並登入');
  } catch (error) {
    if (signal?.aborted || error instanceof ClientError) throw error;
  }
  // Credentials stay in the main process; never persist or log this output.
  const script = "$p = Get-CimInstance Win32_Process -Filter \"Name = 'LeagueClientUx.exe'\" | Where-Object { $_.CommandLine } | Select-Object -First 1; if ($p) { [Console]::Out.Write($p.CommandLine) }";
  try {
    const { stdout } = await execFileAsync(path.join(process.env.SystemRoot || 'C:\\Windows', 'System32/WindowsPowerShell/v1.0/powershell.exe'), [
      '-NoProfile', '-NonInteractive', '-EncodedCommand', Buffer.from(script, 'utf16le').toString('base64')
    ], { windowsHide: true, timeout: 8000, maxBuffer: 128 * 1024, signal });
    if (!stdout.trim()) throw new ClientError('找不到可連線的 LoL 客戶端，請先開啟並登入；若客戶端以系統管理員執行，請確認兩者權限一致');
    return parseConnection(stdout);
  } catch (error) {
    if (error instanceof ClientError) throw error;
    throw new ClientError('無法讀取 LoL 客戶端，請確認客戶端已開啟且兩者權限一致');
  }
}

export const preferenceEndpoint = '/lol-lobby/v2/lobby/members/localMember/position-preferences';
const clientPositions = ['TOP', 'JUNGLE', 'MIDDLE', 'BOTTOM', 'UTILITY', 'FILL', 'UNSELECTED'];

export function requestClient(connection, endpoint, { method = 'GET', body, signal } = {}) {
  // Only fixed loopback endpoints. The sole write targets the logged-in local member.
  const readable = method === 'GET' && body === undefined && /^\/lol-(?:gameflow\/v1\/gameflow-phase|lobby\/v2\/lobby|summoner\/v1\/(?:current-summoner|summoners\/\d+))$/.test(endpoint);
  const writable = method === 'PUT' && endpoint === preferenceEndpoint && body &&
    Object.hasOwn(body, 'firstPreference') && clientPositions.includes(body.firstPreference) &&
    Object.keys(body).every(key => key === 'firstPreference' || (key === 'secondPreference' && clientPositions.includes(body[key])));
  if (!readable && !writable) {
    throw new ClientError('不支援的客戶端查詢');
  }
  const payload = writable ? JSON.stringify(body) : undefined;
  const uncertainWrite = '套用結果無法確認，請查看客戶端；不會自動重送';
  return new Promise((resolve, reject) => {
    const request = https.request({
      hostname: '127.0.0.1', port: connection.port, path: endpoint, method,
      headers: payload ? { 'Content-Type': 'application/json', 'Content-Length': Buffer.byteLength(payload) } : {},
      auth: `riot:${connection.password}`,
      // LCU uses a self-signed certificate. This exception is confined to this loopback request.
      rejectUnauthorized: false, agent: false, signal
    }, (response) => {
      let body = '';
      response.setEncoding('utf8');
      response.on('data', (chunk) => {
        body += chunk;
        if (body.length > 1024 * 1024) request.destroy(new Error('Response too large'));
      });
      response.on('error', () => reject(new ConnectionError(writable ? uncertainWrite : '讀取客戶端中斷，請重新讀取隊伍')));
      response.on('end', () => {
        if (writable && (response.statusCode < 200 || response.statusCode >= 300)) return reject(new ClientError('客戶端拒絕套用分路，請確認模式支援排隊偏好且尚未開始排隊', response.statusCode));
        if (writable && !body.trim()) return resolve(null);
        if (!writable && response.statusCode === 404) return reject(new ClientError('目前沒有可讀取的組隊大廳，請先建立隊伍', response.statusCode));
        if (!writable && response.statusCode !== 200) return reject(new ConnectionError('客戶端拒絕查詢，請重新讀取隊伍', response.statusCode));
        try { resolve(JSON.parse(body)); }
        catch { reject(new ClientError(writable ? uncertainWrite : '客戶端回傳格式異常，請重新讀取隊伍')); }
      });
    });
    const timer = setTimeout(() => request.destroy(new Error('Timeout')), 4000);
    request.on('close', () => clearTimeout(timer));
    request.on('error', () => reject(new ConnectionError(writable ? uncertainWrite : '無法連線至 LoL 客戶端，請確認客戶端仍在執行')));
    request.end(payload);
  });
}

function humanMembers(lobby) {
  if (!Array.isArray(lobby?.members) || lobby.members.some(member => !member || typeof member !== 'object')) {
    throw new ClientError('客戶端隊伍格式異常，暫時無法匯入');
  }
  return lobby.members.filter((member) => !member.isBot && !member.isSpectator);
}

function fingerprint(lobby) {
  const members = humanMembers(lobby).map(member => [
    String(member.summonerId), member.puuid, member.firstPositionPreference, member.secondPositionPreference, Boolean(member.isLeader)
  ]).sort((a, b) => a[0].localeCompare(b[0]));
  return JSON.stringify([
    lobby.partyId, lobby.localMember?.puuid, lobby.localMember?.summonerId,
    lobby.gameConfig?.queueId, lobby.gameConfig?.mapId, Boolean(lobby.gameConfig?.isCustom), members
  ]);
}

async function loadLobby(read, knownFingerprint) {
  const phase = await read('/lol-gameflow/v1/gameflow-phase');
  if (phase !== 'Lobby') {
    const error = new ClientError('請先回到組隊大廳；選角、排隊或遊戲中暫不匯入');
    error.phase = phase;
    throw error;
  }
  const lobby = await read('/lol-lobby/v2/lobby');
  const members = humanMembers(lobby);
  if (members.length === 0) throw new ClientError('目前大廳沒有可匯入的玩家');
  if (members.length > 5) throw new ClientError('目前大廳超過 5 位玩家，請先調整隊伍，或使用手動名單');
  const key = fingerprint(lobby);
  if (key === knownFingerprint) return null;
  const players = await Promise.all(members.map(async (member) => {
    const summonerId = String(member.summonerId);
    if (!/^\d+$/.test(summonerId) || summonerId === '0') throw new ClientError('無法辨識隊伍玩家，請重新讀取');
    const summoner = await read(`/lol-summoner/v1/summoners/${summonerId}`);
    const gameName = typeof summoner?.gameName === 'string' ? summoner.gameName.trim() : '';
    const tagLine = typeof summoner?.tagLine === 'string' ? summoner.tagLine.trim() : '';
    if (!gameName || !tagLine || gameName.includes('#') || tagLine.includes('#')) {
      throw new ClientError('無法取得完整 Riot ID，請稍候重新讀取');
    }
    if (member.puuid && summoner.puuid && member.puuid !== summoner.puuid) {
      throw new ClientError('隊伍玩家在讀取期間變動，請重新讀取');
    }
    return {
      id: typeof member.puuid === 'string' && member.puuid ? member.puuid : summonerId,
      name: `${gameName}#${tagLine}`, isLeader: Boolean(member.isLeader),
      firstPosition: member.firstPositionPreference || 'UNSELECTED',
      secondPosition: member.secondPositionPreference || 'UNSELECTED'
    };
  }));
  const latest = await read('/lol-lobby/v2/lobby');
  if (key !== fingerprint(latest) || await read('/lol-gameflow/v1/gameflow-phase') !== 'Lobby') {
    throw new ClientError('隊伍或偏好在讀取期間變動，請重新讀取');
  }
  if (new Set(players.map((player) => player.id)).size !== players.length || new Set(players.map((player) => player.name)).size !== players.length) {
    throw new ClientError('客戶端回傳重複玩家，請重新讀取');
  }
  const snapshot = {
    ...(typeof lobby.partyId === 'string' && lobby.partyId ? { partyId: lobby.partyId } : {}),
    players, fetchedAt: new Date().toISOString(),
    localPlayerId: lobby.localMember ? String(lobby.localMember.puuid || lobby.localMember.summonerId) : null,
    queueId: lobby.gameConfig?.queueId ?? null,
    mapId: lobby.gameConfig?.mapId ?? null,
    isCustom: Boolean(lobby.gameConfig?.isCustom)
  };
  return { key, snapshot };
}

// User-initiated reads, room verification and writes always resolve every Riot ID.
export async function readLobby({ discover = discoverConnection, request = requestClient, signal } = {}) {
  const connection = await discover({ signal });
  const result = await loadLobby(endpoint => request(connection, endpoint, { signal }));
  return result.snapshot;
}

// Keep connection details only for an active subscription. An unchanged poll does
// not re-fetch five summoners. Periodic full reads still pick up Riot ID changes.
export function createLobbyProbe({ discover = discoverConnection, request = requestClient, now = Date.now } = {}) {
  let connection;
  let lastKey;
  let recheckAt = 0;
  function reset() {
    connection = null;
    lastKey = undefined;
  }
  async function read(signal) {
    // A foreground request needs fresh account and player data, but a running
    // subscription already knows which client to contact. Never cache a result.
    lastKey = undefined;
    const active = connection;
    if (active) {
      try { return await readLobby({ discover: () => active, request, signal }); }
      catch (error) {
        if (signal.aborted || !(error instanceof ConnectionError)) throw error;
        reset();
      }
    }
    return readLobby({ discover, request, signal });
  }
  async function poll(signal, full = false) {
    try {
      const active = connection ?? await discover({ signal });
      signal.throwIfAborted();
      connection = active;
      const result = await loadLobby(endpoint => request(active, endpoint, { signal }), !full && now() < recheckAt ? lastKey : undefined);
      signal.throwIfAborted();
      if (!result) return null;
      lastKey = result.key;
      recheckAt = now() + 30000;
      return result.snapshot;
    } catch (error) {
      if (!signal.aborted) {
        lastKey = undefined;
        if (error instanceof ConnectionError || !(error instanceof ClientError)) reset();
      }
      throw error;
    }
  }
  return { read, poll, reset, invalidate() { lastKey = undefined; }, active: () => connection };
}
