import { drawAssignments, positions, validatePreferredRoles } from './draw.js';

function validateId(value, label) {
  if (typeof value !== 'string' || !/^[A-Za-z0-9_-]{1,128}$/.test(value)) {
    throw new Error(`${label}格式錯誤`);
  }
  return value;
}

export function validateRiotId(value) {
  if (typeof value !== 'string') throw new Error('請提供完整 Riot ID（名稱#標籤）');
  const name = value.trim();
  const parts = name.split('#');
  if (name.length > 200 || parts.length !== 2 || parts.some((part) => !part.trim() || part !== part.trim()) || /[\u0000-\u001f\u007f]/u.test(name)) {
    throw new Error('請提供完整 Riot ID（名稱#標籤）');
  }
  return name;
}

function timestamp(value) {
  if (!Number.isSafeInteger(value) || value < 0) throw new Error('房間時間格式錯誤');
  return value;
}

export function roundId(room, version) {
  return room.protocol === 2 ? [room.roomId, room.createdAt, version].join(':') : [room.roomId, version].join(':');
}

export function isRoomPlayerReady(member) {
  return member.approved && (member.manual === true || member.connected);
}

export const applyStatuses = ['applied', 'failed', 'manual'];

// Both servers and the client share the same command allowlist. Authentication,
// joining and connection status remain transport-only events.
export function roomCommand(command) {
  const { type, memberId, revision } = command ?? {};
  switch (type) {
    case 'transfer': return { type, memberId, revision };
    case 'remove': return { type, memberId };
    case 'approve': return { type, memberId, revision };
    case 'sync-lobby': return { type, names: command.names };
    case 'draw-settings': return { type, revision, drawMode: command.drawMode, preferences: command.preferences };
    case 'draw': return { type, revision };
    case 'report-apply': return { type, resultId: command.resultId, status: command.status };
    case 'leave': case 'close': return { type };
    default: throw new Error('不支援的房間操作');
  }
}

function invalidate(state) {
  if (state.result) state.result = { ...state.result, archived: true };
  delete state.applyStatus;
  delete state.applyRevision;
}

function updatePending(state, pendingMembers) {
  // Publish queue changes without expiring a draw based on the same roster.
  return { ...state, pendingMembers, drawRevision: state.drawRevision ?? state.revision, revision: state.revision + 1 };
}

function matchesDrawRevision(state, revision) {
  return Number.isSafeInteger(revision) && revision >= (state.drawRevision ?? state.revision) && revision <= state.revision;
}

export function createRoom({ roomId, hostId, hostName, deviceId, group }, now = Date.now()) {
  return {
    ...(group ? { protocol: 2, group } : {}),
    roomId: validateId(roomId, '房間代碼'),
    hostId: validateId(hostId, '成員識別'),
    revision: 0,
    createdAt: timestamp(now),
    members: [{ id: hostId, name: validateRiotId(hostName), approved: true, connected: true, ...(deviceId ? { deviceId } : {}) }],
    pendingMembers: [],
    resultVersion: 0,
    drawMode: 'random',
    preferences: {},
    result: null,
    closed: false
  };
}

// Authentication belongs to the transport. In particular, `connection` is a
// server-only event; clients must never be allowed to forward that command.
export function reduceRoom(state, actorId, command, { now = Date.now(), createMemberId } = {}) {
  if (state.closed) throw new Error('房間已關閉，請重新建立或加入房間');
  validateId(actorId, '成員識別');
  if (!command || typeof command !== 'object' || Array.isArray(command)) throw new Error('房間指令格式錯誤');
  const pendingMembers = state.pendingMembers ?? [];
  const member = state.members.find((entry) => entry.id === actorId) ?? pendingMembers.find((entry) => entry.id === actorId);
  if (command.type !== 'join' && !member) throw new Error('你不在這個房間內');
  if (!['join', 'connection', 'leave'].includes(command.type) && !member.connected) throw new Error('連線中斷，請重新連線');
  const next = { ...state, members: state.members.map((entry) => ({ ...entry })), pendingMembers: [...pendingMembers] };
  const own = next.members.find((entry) => entry.id === actorId);
  const requireHost = () => {
    if (actorId !== state.hostId) throw new Error('只有主持人可以執行此操作');
  };
  const prunePreferences = () => {
    const names = new Set(next.members.map((entry) => entry.name));
    next.preferences = Object.fromEntries(Object.entries(next.preferences || {}).filter(([name]) => names.has(name)));
  };

  switch (command.type) {
    case 'transfer': {
      requireHost();
      if (!state.protocol || command.revision !== state.revision || actorId === command.memberId ||
        !next.members.some(m => m.id === command.memberId && m.connected && m.approved && !m.manual && m.deviceId)) {
        throw new Error('無法轉交，請確認隊友仍在線上');
      }
      next.hostId = command.memberId;
      break;
    }
    case 'sync-lobby': {
      requireHost();
      if (!Array.isArray(command.names) || command.names.length < 1 || command.names.length > 5) throw new Error('LoL 大廳需要 1～5 位玩家');
      const names = command.names.map(validateRiotId);
      if (new Set(names.map(name => name.toLowerCase())).size !== names.length || !names.includes(own.name)) throw new Error('無法確認 LoL 大廳名單或主持人的 Riot ID');
      if (next.members.some(entry => !entry.manual && !names.includes(entry.name))) {
        throw new Error('有 App 成員不在目前的 LoL 大廳，請先從同步房間移除該成員');
      }
      if (state.lobbySynced && names.length === state.members.length && names.every(name => state.members.some(entry => entry.name === name))) return state;
      next.lobbySynced = true;
      next.members = names.map(name => next.members.find(entry => entry.name === name)
        ?? { id: createMemberId(), name, approved: true, connected: false, manual: true });
      prunePreferences();
      invalidate(next);
      break;
    }
    case 'draw-settings': {
      if (!state.protocol || !own?.approved) requireHost();
      if (!matchesDrawRevision(state, command.revision)) throw new Error('房間狀態已變更，請確認後再設定');
      if (!['random', 'custom'].includes(command.drawMode) || !command.preferences || typeof command.preferences !== 'object' || Array.isArray(command.preferences)) throw new Error('抽籤設定格式錯誤');
      const names = next.members.map((entry) => entry.name);
      const entries = Object.entries(command.preferences);
      if (entries.some(([name, role]) => !names.includes(name) || !positions.includes(role)) || (command.drawMode === 'random' && entries.length)) throw new Error('抽籤設定包含無效玩家或位置');
      validatePreferredRoles(names, command.preferences);
      const previous = state.preferences || {};
      if (actorId !== state.hostId && names.some(name => name !== own.name && previous[name] !== command.preferences[name])) {
        throw new Error('只能指定自己的位置');
      }
      if ((state.drawMode || 'random') === command.drawMode && entries.length === Object.keys(previous).length && entries.every(([name, role]) => previous[name] === role)) return state;
      next.drawMode = command.drawMode;
      next.preferences = Object.fromEntries(entries);
      invalidate(next);
      break;
    }
    case 'join': {
      validateId(command.memberId, '成員識別');
      if (actorId !== command.memberId || [...next.members, ...pendingMembers].some((entry) => entry.id === command.memberId)) throw new Error('成員識別不符或已加入房間');
      const name = validateRiotId(command.name);
      const existing = next.members.find(entry => entry.name.toLowerCase() === name.toLowerCase());
      if (state.lobbySynced && !existing) throw new Error('此 Riot ID 不在主持人讀取的 LoL 大廳名單內');
      if (existing && (!state.lobbySynced || !existing.manual)) throw new Error('此 Riot ID 已在房間內');
      if (!existing && state.members.length >= 5) throw new Error('房間已達 5 人上限');
      if (pendingMembers.some(entry => entry.name.toLowerCase() === name.toLowerCase())) throw new Error('此 Riot ID 已申請加入');
      if (pendingMembers.length >= 4) throw new Error('等待核准的申請已滿');
      const joining = { id: command.memberId, name: existing?.name ?? name, approved: false, connected: true,
        ...(command.deviceId ? { deviceId: command.deviceId } : {}),
        ...(command.teamKey ? { joinedTeam: command.teamKey } : {}) };
      return updatePending(state, [...pendingMembers, joining]);
    }
    case 'approve': {
      requireHost();
      if (next.members.some(entry => entry.id === command.memberId && entry.approved)) return state;
      if (command.revision !== undefined && !matchesDrawRevision(state, command.revision)) throw new Error('房間狀態已變更，請重新核准');
      const target = pendingMembers.find(entry => entry.id === command.memberId);
      if (!target) throw new Error('找不到要核准的玩家');
      if (!target.connected) throw new Error('申請者已離線，請等候重新連線');
      const seat = next.members.findIndex(entry => entry.name.toLowerCase() === target.name.toLowerCase());
      if (state.lobbySynced && seat === -1) throw new Error('此 Riot ID 不在主持人讀取的 LoL 大廳名單內');
      if (seat !== -1 && (!state.lobbySynced || !next.members[seat].manual)) throw new Error('此 Riot ID 已在房間內');
      if (seat === -1 && next.members.length >= 5) throw new Error('房間已達 5 人上限');
      const { joinedTeam, ...identity } = target;
      const approved = { ...identity, name: next.members[seat]?.name ?? target.name, approved: true };
      if (seat === -1) next.members.push(approved);
      else next.members[seat] = approved;
      next.pendingMembers = pendingMembers.filter(entry => entry.id !== target.id);
      invalidate(next);
      break;
    }
    case 'report-apply': {
      if (!own?.approved) throw new Error('請等待主持人核准加入');
      if (!state.result || state.result.archived || state.result.id !== command.resultId) throw new Error('此抽籤結果已失效');
      if (!applyStatuses.includes(command.status)) throw new Error('套用狀態格式錯誤');
      if (state.applyStatus?.[actorId] === command.status) return state;
      // This is a receipt for the current result. It must never invalidate a
      // draw, change its consent context or allow reporting on behalf of others.
      return { ...state, applyRevision: (state.applyRevision ?? 0) + 1,
        applyStatus: { ...state.applyStatus, [actorId]: command.status } };
    }
    case 'connection': {
      if (typeof command.connected !== 'boolean') throw new Error('連線狀態格式錯誤');
      if (!own) {
        if (member.connected === command.connected) return state;
        return updatePending(state, pendingMembers.map(entry => entry.id === actorId ? { ...entry, connected: command.connected } : entry));
      }
      if (own.connected === command.connected) return state;
      own.connected = command.connected;
      invalidate(next);
      break;
    }
    case 'draw': {
      requireHost();
      if (state.lobbySynced && !matchesDrawRevision(state, command.revision)) throw new Error('房間狀態已變更，請確認後再抽籤');
      if (!next.members.every(member => isRoomPlayerReady(member))) {
        throw new Error('所有玩家中，使用 App 加入者都需通過核准並保持連線才能抽籤');
      }
      const version = state.resultVersion + 1;
      delete next.applyStatus;
      delete next.applyRevision;
      // Only these sessions saw the original draw. A new device taking a
      // manual seat is not entitled to another team's archived roster.
      next.resultReaders = next.members.filter(player => !player.manual).map(player => player.id);
      next.result = {
        ...(state.protocol ? { captain: actorId } : {}),
        id: roundId(state, version),
        version,
        results: drawAssignments(next.members.map((entry) => entry.name), state.preferences || {}),
        preferences: { ...(state.preferences || {}) },
        createdAt: timestamp(now)
      };
      next.resultVersion = version;
      break;
    }
    case 'leave': {
      if (!own) return updatePending(state, pendingMembers.filter(entry => entry.id !== actorId));
      if (actorId === state.hostId) {
        const eligible = state.protocol ? next.members.filter(m => m.id !== actorId && m.deviceId && m.connected && m.approved && !m.manual) : [];
        if (eligible.length) next.hostId = eligible[Math.floor(Math.random() * eligible.length)].id;
        else next.closed = true;
      }
      if (state.lobbySynced && !next.closed) {
        delete own.deviceId;
        Object.assign(own, { id: createMemberId(), manual: true, approved: true, connected: false });
      }
      else next.members = next.members.filter((entry) => entry.id !== actorId);
      prunePreferences();
      invalidate(next);
      break;
    }
    case 'remove': {
      requireHost();
      if (command.memberId === state.hostId) throw new Error('主持人不能移除自己，請使用離開或關閉房間');
      const target = next.members.find(entry => entry.id === command.memberId);
      if (pendingMembers.some(entry => entry.id === command.memberId)) {
        return updatePending(state, pendingMembers.filter(entry => entry.id !== command.memberId));
      }
      if (!target) throw new Error('找不到要移除的玩家');
      if (state.lobbySynced) {
        if (target.manual) throw new Error('請從 LoL 大廳更新名單');
        delete target.deviceId;
        Object.assign(target, { id: createMemberId(), manual: true, approved: true, connected: false });
      } else next.members = next.members.filter(entry => entry.id !== command.memberId);
      prunePreferences();
      invalidate(next);
      break;
    }
    case 'close': {
      requireHost();
      if (state.protocol) throw new Error('請使用離開同步，隊長將由其他成員接任');
      next.closed = true;
      invalidate(next);
      break;
    }
    default:
      throw new Error('不支援的房間指令');
  }
  if (next.closed) {
    next.result = null;
    delete next.resultReaders;
  }
  next.revision = state.revision + 1;
  next.drawRevision = next.revision;
  return next;
}
