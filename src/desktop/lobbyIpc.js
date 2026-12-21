import { watchClient } from './lcuEvents.js';
import path from 'node:path';
import { ClientError, createLobbyProbe } from './lcu.js';
import { applyCurrentPlayerRoles } from './applyRoles.js';

const failure = message => ({ ok: false, message });
const unavailable = () => failure('此測試環境未連線至 LoL 客戶端');

// electron . and a packaged app are normal launches. Other entry scripts are
// isolated, including new tests that may forget to install a lobby fixture.
export function clientAccess({ projectRoot, isPackaged, argv }) {
  const entry = argv[1] && path.resolve(argv[1]);
  const production = isPackaged || Boolean(entry && !path.relative(projectRoot, entry));
  const liveCheck = entry && !path.relative(path.join(projectRoot, 'scripts/desktop-smoke.js'), entry);
  const read = Boolean((production || liveCheck) && !argv.includes('--no-lcu'));
  return { production, read, apply: read && (production || argv.includes('--apply-roles')) };
}

export function createLobbySource(access, fixture, options) {
  if (fixture || !access.read) {
    const read = fixture?.read ?? unavailable;
    return {
      read: () => read(),
      poll: () => read(),
      reset() {},
      apply: (results, options) =>
        (fixture?.apply ?? unavailable)(results, options.expectedName, options.roomResultId, options.expectedPlayerId, options)
    };
  }
  const probe = createLobbyProbe(options);
  let events;
  return {
    read: async signal => ({ ok: true, lobby: await probe.read(signal) }),
    poll: async signal => {
      let lobby;
      try { lobby = await probe.poll(signal, events?.ready()); }
      finally { if (!signal.aborted) events?.update(probe.active()); }
      return lobby ? { ok: true, lobby } : null;
    },
    invalidate() { probe.invalidate(); },
    watch(wake) { events = watchClient(wake, options?.Socket); },
    interval: () => events?.ready() ? 30100 : 3000,
    reset() { events?.reset(); probe.reset(); },
    apply: access.apply
      ? async (results, options) => ({ ok: true, applied: await applyCurrentPlayerRoles(results, options) })
      : unavailable
  };
}

// Only push changes. A reorder or a new timestamp does not require the user to
// confirm the team again. The transition out of an error is always delivered.
function stateKey(reply) {
  if (!reply.ok) return JSON.stringify(reply.message);
  const { fetchedAt, players, ...lobby } = reply.lobby;
  return JSON.stringify([lobby, [...players].sort((a, b) => String(a.id).localeCompare(String(b.id)))]);
}

function hasActiveRoom(room) {
  const state = room.client.getState();
  return state.connection !== 'disconnected' || Boolean(state.room && !state.room.closed);
}

async function readSafely(operation, signal, trace) {
  try { return await operation(signal); }
  catch (error) {
    if (error instanceof ClientError) {
      trace.status = error.status;
      if (typeof error.phase === 'string') trace.phase = error.phase;
    }
    return failure(error instanceof ClientError ? error.message : '讀取客戶端失敗，請稍候再試');
  }
}

export function registerLobbyIpc({ ipcMain, isSender, getWindow, getRoom, source, diagnose = () => {}, onLobby = () => {}, onFollow = () => {}, persistent = false }) {
  let watching = false;
  let timer;
  let background;
  let previous;
  let failures = 0;
  let foreground;
  let applying = false;
  let windowVersion = 0;

  let latest, dirty = false;
  source.watch?.(() => {
    if (!watching) return;
    const pending = dirty;
    dirty = true;
    if (!background && !pending) schedule(40);
  });
  function pause() {
    clearTimeout(timer);
    background?.abort();
    background = null;
  }
  function schedule(delay = source.interval?.() ?? 3000) {
    if (!watching || foreground || applying) return;
    clearTimeout(timer);
    timer = setTimeout(poll, dirty ? 40 : delay);
  }
  async function poll() {
    const window = getWindow();
    if (!persistent && (!window || window.isDestroyed())) return setFollow(false);
    dirty = false;
    const controller = new AbortController();
    background = controller;
    const started = performance.now();
    const trace = {};
    const reply = await readSafely(source.poll, controller.signal, trace);
    if (controller.signal.aborted) return;
    background = null;
    if (!persistent && (window !== getWindow() || window.isDestroyed())) return setFollow(false);
    if (dirty) { previous = undefined; source.invalidate?.(); return schedule(40); }
    failures = reply?.ok === false ? Math.min(4, failures + 1) : 0;
    if (reply) {
      const key = JSON.stringify([stateKey(reply), trace.phase]);
      if (key !== previous) {
        diagnose('follow', reply.ok ? 'ok' : 'failed', { ...trace, size: reply.lobby?.players.length, elapsed: performance.now() - started });
        previous = key;
        latest = reply;
        onLobby(reply, trace.phase);
        const target = getWindow();
        if (target && !target.isDestroyed()) target.webContents.send('lol:lobby-changed', reply);
      }
    }
    const interval = source.interval?.() ?? 3000;
    schedule(interval > 3000 ? interval : failures ? Math.min(30000, 4000 * 2 ** (failures - 1)) : interval);
  }
  function setFollow(enabled) {
    if (typeof enabled !== 'boolean') return failure('無效的隊伍跟隨設定');
    if (enabled !== watching) {
      watching = enabled;
      dirty = false;
      pause();
      source.reset();
      previous = latest = undefined;
      failures = 0;
      if (enabled) schedule(0);
    }
    return { ok: true };
  }

  // Explicit checks never reuse a lightweight observation. Coalesce only other
  // fresh reads and cancel the background work before a read or write.
  function getLobby() {
    if (applying) return Promise.resolve(failure('正在套用分路，請稍候再讀取'));
    if (foreground) return foreground.promise;
    pause();
    const controller = new AbortController();
    const started = performance.now();
    const trace = {};
    const promise = readSafely(source.read, controller.signal, trace).then(reply => {
      if (controller.signal.aborted) return failure('已停止讀取隊伍');
      foreground = null;
      diagnose('lobby', reply.ok ? 'ok' : 'failed', { ...trace, size: reply.lobby?.players.length, elapsed: performance.now() - started });
      // A failed refresh can temporarily replace the renderer's last good
      // snapshot. Let the identical team through once more on recovery.
      if (watching && previous !== JSON.stringify([stateKey(reply), undefined])) {
        previous = undefined;
        if (persistent) {
          latest = reply;
          onLobby(reply, trace.phase);
        }
      }
      schedule();
      return reply;
    });
    foreground = { controller, promise };
    return promise;
  }

  async function applyRoles(results, expectedName, roomResultId, localPlayerId) {
    const started = performance.now();
    const trace = { stage: 'authorization' };
    const reply = await applyAuthorized(results, expectedName, roomResultId, localPlayerId, trace);
    const outcome = reply.ok ? (reply.applied?.unchanged ? 'unchanged' : 'applied')
      : trace.stage === 'authorization' ? 'blocked' : 'failed';
    diagnose('apply', outcome, { ...trace, elapsed: performance.now() - started });
    return reply;
  }

  async function applyAuthorized(results, expectedName, roomResultId, localPlayerId, trace) {
    if (applying) return failure('正在套用分路，請稍候再試');
    if (typeof expectedName !== 'string' || !expectedName.trim()) return failure('無法確認登入帳號，未更改客戶端');
    const room = getRoom();
    const inRoom = roomResultId !== undefined;
    if (!inRoom && hasActiveRoom(room)) return failure('共享房間使用中，未套用本機抽籤結果');
    const result = inRoom ? room.getAuthorizedResult(roomResultId, expectedName) : null;
    if (inRoom && !result) return failure('本機未授權套用這次房間結果，未更改客戶端');
    const consent = JSON.stringify(result);
    const expectedPlayerId = inRoom ? room.getSessionPlayerId() : localPlayerId;
    if (typeof expectedPlayerId !== 'string' || !expectedPlayerId.trim()) {
      return failure('無法確認登入帳號，未更改客戶端');
    }
    const version = windowVersion;
    const isCurrent = () => {
      if (version !== windowVersion) return false;
      if (!inRoom) return !hasActiveRoom(room);
      return room.getSessionPlayerId() === expectedPlayerId &&
        JSON.stringify(room.getAuthorizedResult(roomResultId, expectedName)) === consent;
    };
    pause();
    applying = true;
    try {
      if (foreground) await foreground.promise;
      if (!isCurrent()) return failure('抽籤結果或登入帳號已變更，未更改客戶端');
      const rows = result?.results ?? results;
      trace.size = Array.isArray(rows) ? rows.length : undefined;
      trace.stage = 'validate';
      return await source.apply(rows, { expectedName, expectedPlayerId, roomResultId, expectedGroup: inRoom ? room.groupGuard?.() : undefined, isCurrent,
        onStage: stage => { trace.stage = stage; } });
    } catch (error) {
      trace.status = error?.status;
      return failure(error instanceof ClientError ? error.message : '套用分路失敗，請查看客戶端，不會自動重送');
    } finally {
      // Consume this round in the main process even if the renderer never
      // receives the IPC reply. Never consume a newer round while unwinding.
      if (inRoom && isCurrent()) room.skipCurrentResult();
      applying = false;
      schedule(previous === undefined ? 0 : 3000);
    }
  }

  const register = (channel, operation) => ipcMain.handle(channel, (event, ...args) =>
    isSender(event) ? operation(...args) : failure('不允許的客戶端操作來源'));
  register('lol:read-lobby', async () => {
    const reply = await getLobby();
    const room = getRoom();
    const signedIn = hasActiveRoom(room) && room.getSessionPlayerId();
    if (reply.ok && signedIn && signedIn !== reply.lobby.localPlayerId) {
      return failure('目前登入的帳號已變更，請離開好友同步後再重新加入。');
    }
    return reply;
  });
  register('lol:set-follow', enabled => {
    const reply = setFollow(enabled);
    if (reply.ok) onFollow(enabled);
    return persistent && enabled && latest ? { ...reply, latest } : reply;
  });
  register('lol:apply-roles', applyRoles);
  return {
    getLobby, setFollow, applyRoles,
    refresh() { if (watching) { pause(); source.reset(); previous = undefined; schedule(0); } },
    detach() {
      windowVersion += 1;
      setFollow(false);
      foreground?.controller.abort();
      foreground = null;
    }
  };
}
