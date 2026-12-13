import { readFileSync } from 'node:fs';
import path from 'node:path';
import { discoverSyncRoom, SyncRoomClient, validateSyncRoomUrl } from './syncRoomClient.js';
import { createRoomTrust, RoomTrustError } from './roomTrust.js';
import { applyStatuses } from '../domain/syncRoom.js';

class StaleConsentError extends Error {}

function defaultServiceUrl() {
  try {
    const override = process.env.LOL_ROOM_SERVICE_URL;
    if (override) return validateSyncRoomUrl(override);
    if (!process.resourcesPath) return '';
    const config = JSON.parse(readFileSync(path.join(process.resourcesPath, 'room-service.json'), 'utf8'));
    return validateSyncRoomUrl(config.url);
  }
  catch { return ''; }
}

// Keep network sessions in the main process. The renderer only receives public room state.
export function registerSyncRoomIpc({ ipcMain, isSender, getWindow, directory, encryption, getLobby, diagnose = () => {},
  discover = discoverSyncRoom, createClient = (options) => new SyncRoomClient(options) }) {
  const configuredUrl = defaultServiceUrl();
  let session;
  let contextKey;
  let consent;
  let consentEpoch = 0;
  let contextVersion = 0;
  let connectionAttempt = 0;
  let connecting;
  let finding;
  function cancelDiscovery() {
    const request = finding;
    finding = null;
    // Never interrupt a manual connection (even one that replaced this
    // lookup) or a session which already completed its handshake.
    if (request && connecting === request && client.getState().connection !== 'connected') {
      connectionAttempt += 1;
      connecting = null;
      client.disconnect({ cancelJoin: true });
    }
  }
  const trust = createRoomTrust({ directory, encryption, getLobby, discover,
    getSession: () => session, getState: () => client.getState(), command: command => client.command(command),
    refresh: () => publish(client.getState()) });

  function revokeConsent() {
    consent = null;
    consentEpoch += 1;
  }

  // A renderer restart discards its local "already attempted" flag. Keep
  // the session but never replay that round's write on the replacement UI.
  function skipCurrentResult() {
    if (!session) return;
    session.afterVersion = Math.max(session.afterVersion, client.getState().room?.resultVersion ?? 0);
    revokeConsent();
  }

  function inspect(state) {
    const { room, memberId, serviceUrl, connection } = state;
    const member = room?.members?.find(entry => entry.id === memberId);
    const localIsHost = session?.action === 'create';
    const host = room?.members?.find(entry => entry.id === room.hostId);
    const current = connection === 'connected' && session && memberId === session.memberId &&
      room?.roomId === session.roomId && serviceUrl === session.serviceUrl && room.lobbySynced && !room.closed &&
      member?.approved && member.connected && member.name === session.name && (memberId === room.hostId) === localIsHost &&
      (!session.deviceId || member.deviceId === session.deviceId) &&
      (!session.automatic || (session.automatic.deviceId === host?.deviceId && session.automatic.name === host.name));
    const key = current ? JSON.stringify([
      room.hostId,
      room.members.map(entry => [entry.id, entry.name, Boolean(entry.manual), entry.approved, entry.connected]).sort(),
      room.drawMode, Object.entries(room.preferences ?? {}).sort()
    ]) : null;
    return { key, room, member, localIsHost };
  }

  function observe(state) {
    const current = inspect(state);
    if (current.key !== contextKey) {
      contextVersion += 1;
      revokeConsent();
      if (session && current.key) session.afterVersion = current.room.resultVersion;
    } else if (consent && consent !== JSON.stringify(current.room?.result)) revokeConsent();
    contextKey = current.key;
    return current;
  }

  function authorizedResult(state) {
    const { room } = observe(state);
    const result = room?.result;
    if (!session?.autoApply || session.leaving || !contextKey || !result || result.archived || result.version <= session.afterVersion) return null;
    if (session.action === 'create' && consent !== JSON.stringify(result)) return null;
    return result;
  }

  function publicState(state) {
    const result = authorizedResult(state);
    return {
      ...trust.visibleState(state),
      ...(configuredUrl ? { defaultServiceUrl: configuredUrl } : {}),
      ...(session?.action === 'create' ? { localIsHost: true } : {}),
      ...(contextKey ? { consentContext: contextVersion } : {}),
      ...(session ? { autoApply: session.autoApply, localSession: connectionAttempt } : {}),
      ...(result ? { authorizedResultId: result.id } : {})
    };
  }

  let lastResult;
  let connection = 'disconnected';
  const publish = state => {
    if (connection !== state.connection) {
      connection = state.connection;
      diagnose('connection', connection);
    }
    const result = state.room?.result;
    if (result && !result.archived && result.id !== lastResult) {
      diagnose('result', 'received', { size: result.results?.length });
      lastResult = result.id;
    }
    if (session && state.connection === 'disconnected' && !state.room) {
      trust.pause(session);
      session = null;
      revokeConsent();
    }
    const snapshot = publicState(state);
    const window = getWindow();
    if (window && !window.isDestroyed()) window.webContents.send('sync-room:state', snapshot);
    trust.observe(session, state);
  };
  const client = createClient({ onState: publish, canResume: getLobby ? trust.canResume : undefined,
    onRemoved: () => trust.pause(session, true) });
  const register = (channel, operation) => ipcMain.handle(channel, async (event, payload) => {
    if (!isSender(event)) return { ok: false, message: '不允許的房間操作來源' };
    const eventName = channel === 'sync-room:connect' ? 'connect' : channel === 'sync-room:disconnect' ? 'disconnect'
      : channel === 'sync-room:command' && ['draw', 'report-apply'].includes(payload?.type) ? payload.type : null;
    const started = performance.now();
    const record = outcome => {
      if (eventName) diagnose(eventName, outcome, { elapsed: performance.now() - started,
        size: client.getState().room?.result?.results?.length });
    };
    try {
      await operation(payload);
      record(eventName === 'report-apply' && applyStatuses.includes(payload.status) ? payload.status : 'ok');
      return { ok: true, state: publicState(client.getState()) };
    } catch (error) {
      record('error');
      if (error instanceof StaleConsentError || error instanceof RoomTrustError) return { ok: false, message: error.message };
      // Native network exceptions may contain the endpoint or session details.
      return { ok: false, message: client.getState().error || '房間操作失敗，請確認連線與房間狀態' };
    }
  });
  register('sync-room:get-state', () => trust.ready);
  ipcMain.handle('sync-room:discover', async (event, payload) => {
    if (!isSender(event)) return { ok: false, message: '不允許的房間操作來源' };
    try {
      if (payload?.autoJoin === true) {
        const attempt = connectionAttempt;
        const paused = { ok: true, match: { status: 'paused' } };
        const busy = () => connecting || session || client.getState().connection !== 'disconnected' || attempt !== connectionAttempt;
        if (finding || busy()) return paused;
        const request = {};
        finding = request;
        try {
          const match = await trust.find(payload);
          if (finding !== request || busy()) return paused;
          if (match.status !== 'found') return { ok: true, match: { status: match.status } };
          const connected = await connect({ action: 'join', url: payload.url, roomId: match.roomId,
            name: match.name, teamKey: match.teamKey, autoApply: payload.autoApply }, match.peer, match.hostTag, request);
          return connected ? { ok: true, match: { status: 'joined' } } : paused;
        } catch (error) {
          if (finding !== request) return paused;
          throw error;
        } finally { if (finding === request) finding = null; }
      }
      const { hostTag, ...match } = await discover(payload?.url, payload?.names);
      return { ok: true, match };
    }
    catch { return { ok: false, message: '無法查詢目前隊伍，請使用邀請加入。' }; }
  });
  async function connect(payload, automatic, expectedHost, discovery) {
    if (!payload || typeof payload !== 'object' || !['create', 'join'].includes(payload.action)) throw new Error('invalid');
    if (payload.autoApply !== undefined && typeof payload.autoApply !== 'boolean') throw new Error('invalid');
    if (payload.remember !== undefined && typeof payload.remember !== 'boolean') throw new Error('invalid');
    const attempt = ++connectionAttempt;
    connecting = discovery ?? {};
    session = null;
    revokeConsent();
    try {
      const { device, identity } = await trust.prepare(payload, automatic);
      if (attempt !== connectionAttempt) return false;
      await client.connect({ url: payload.url, action: payload.action, roomId: payload.roomId, name: payload.name,
        ...(device ? { device, expectedHost } : {}), ...(payload.teamKey !== undefined ? { teamKey: payload.teamKey } : {}) });
      if (attempt !== connectionAttempt) return false;
      const state = client.getState();
      if (state.connection !== 'connected' || !state.room) return false;
      session = { action: payload.action, name: payload.name.trim(), roomId: state.room.roomId,
        memberId: state.memberId, serviceUrl: state.serviceUrl, autoApply: payload.autoApply === true, afterVersion: state.room.resultVersion ?? 0,
        identity, deviceId: device?.key, automatic, checked: new Set(), blocked: new Set(), rememberHost: payload.remember === true };
      publish(state);
      return true;
    } finally {
      if (attempt === connectionAttempt) connecting = null;
    }
  }
  register('sync-room:connect', payload => {
    cancelDiscovery();
    return connect(payload);
  });
  async function drawWithConsent(revision, displayedContext) {
    const before = observe(client.getState());
    const eligible = contextKey && before.localIsHost;
    // A click must refer to the roster and settings the local App displayed.
    if (!eligible || displayedContext !== contextVersion) throw new StaleConsentError('房間狀態已變更，請重新確認');
    const afterVersion = before.room?.resultVersion;
    revokeConsent();
    const epoch = consentEpoch;
    publish(client.getState());
    const ack = await client.command({ type: 'draw', revision });
    const state = client.getState();
    const current = observe(state);
    if (epoch !== consentEpoch) return;
    const confirmed = inspect({ ...state, room: ack });
    if (confirmed.key !== contextKey) return;
    if (ack?.result && !ack.result.archived &&
      ack.result.version === afterVersion + 1 && JSON.stringify(ack.result) === JSON.stringify(current.room?.result)) {
      consent = JSON.stringify(ack.result);
    }
    publish(state);
  }
  register('sync-room:command', async (payload) => {
    if (!payload || typeof payload !== 'object') throw new Error('invalid');
    switch (payload.type) {
      case 'approve': {
        const current = session;
        await client.command({ type: 'approve', memberId: payload.memberId });
        if (payload.remember === true && current && current === session) await trust.rememberApproved(current, payload.memberId);
        return;
      }
      case 'remove': {
        const room = client.getState().room;
        const target = [...(room?.members ?? []), ...(room?.pendingMembers ?? [])].find(member => member.id === payload.memberId);
        if (session?.action === 'create' && target?.deviceId) session.blocked.add(target.deviceId);
        return client.command({ type: 'remove', memberId: payload.memberId });
      }
      case 'report-apply':
        if (applyStatuses.includes(payload.status) && payload.resultId === client.getState().room?.result?.id) skipCurrentResult();
        return client.command({ type: 'report-apply', resultId: payload.resultId, status: payload.status });
      case 'trust': return trust.remember(session, payload.memberId);
      case 'cancel-discovery': return cancelDiscovery();
      case 'forget': {
        if (typeof payload.id !== 'string' || !payload.id) throw new RoomTrustError('找不到這部受信任的裝置。');
        cancelDiscovery();
        const leaving = session?.automatic?.id === payload.id ? session : null;
        if (leaving) {
          session.autoApply = false;
          revokeConsent();
          trust.pause(session);
        }
        await trust.forget(payload.id);
        if (leaving && session === leaving) {
          try { await client.command({ type: 'leave' }); }
          catch { if (session === leaving) client.disconnect(); }
        }
        return;
      }
      case 'auto-apply':
        if (!session || payload.localSession !== connectionAttempt || typeof payload.enabled !== 'boolean') throw new Error('invalid');
        if (session.autoApply !== payload.enabled) {
          revokeConsent();
          session.autoApply = payload.enabled;
          session.afterVersion = client.getState().room?.resultVersion ?? session.afterVersion;
          publish(client.getState());
        }
        return;
      case 'sync-lobby': return client.command({ type: 'sync-lobby', names: payload.names });
      case 'draw-settings': return client.command({ type: 'draw-settings', drawMode: payload.drawMode, preferences: payload.preferences, revision: payload.revision });
      case 'draw': return drawWithConsent(payload.revision, payload.consentContext);
      case 'leave': case 'close': {
        const leaving = session;
        const paused = trust.pause(leaving, true);
        if (leaving) leaving.leaving = true;
        revokeConsent();
        publish(client.getState());
        return client.command({ type: payload.type }).finally(async () => {
          await paused;
          if (session && session === leaving) {
            session.afterVersion = client.getState().room?.resultVersion ?? session.afterVersion;
            session.leaving = false;
          }
        });
      }
      default: throw new Error('invalid');
    }
  });
  register('sync-room:disconnect', async () => {
    connectionAttempt += 1;
    finding = null;
    connecting = null;
    const paused = trust.pause(session, true);
    session = null;
    revokeConsent();
    client.disconnect();
    await paused;
  });
  return {
    client, skipCurrentResult,
    getSessionPlayerId: () => session?.identity?.localId,
    revokeConsent() { connectionAttempt += 1; session = null; revokeConsent(); },
    getAuthorizedResult(resultId, name) {
      const result = authorizedResult(client.getState());
      return result?.id === resultId && name === session?.name ? result : null;
    }
  };
}
