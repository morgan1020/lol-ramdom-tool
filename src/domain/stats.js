import { positions } from './draw.js';
import { displayPlayerName } from './playerNames.js';
import { isValidPlayerName } from './statsBackup.js';

function rolePoints(counts, role) {
  const value = counts && Object.hasOwn(counts, role) ? counts[role] : 0;
  return Number.isFinite(value) && value >= 0 ? value : 0;
}

export function groupStatsByPlayerName(stats) {
  const grouped = new Map();
  for (const [id, counts] of Object.entries(stats)) {
    const name = displayPlayerName(id);
    const totals = grouped.get(name) ?? emptyStats();
    for (const role of positions) totals[role] += rolePoints(counts, role);
    grouped.set(name, totals);
  }
  return Object.fromEntries(grouped);
}

export function emptyStats() {
  return Object.fromEntries(positions.map((position) => [position, 0]));
}

export function normalizeStats(rawStats) {
  if (!rawStats || typeof rawStats !== 'object' || Array.isArray(rawStats)) {
    return {};
  }

  const normalized = [];
  for (const [name, values] of Object.entries(rawStats)) {
    const cleanedName = name.trim();
    if (!cleanedName) continue;
    normalized.push([cleanedName, Object.fromEntries(positions.map(role => [role, rolePoints(values, role)]))]);
  }
  return Object.fromEntries(normalized);
}

function playerCounts(stats, name) {
  if (!isValidPlayerName(name)) throw new Error('統計資料包含無效玩家名稱');
  if (!Object.hasOwn(stats, name)) stats[name] = emptyStats();
  return stats[name];
}

export function ensurePlayerStats(stats, playerName) {
  const normalized = normalizeStats(stats);
  playerCounts(normalized, playerName);
  return normalized;
}

export function applyDrawToStats(existing, drawResults) {
  const next = normalizeStats(existing);

  for (const { name, main, secondary } of drawResults) {
    if (!positions.includes(main) || (secondary && !positions.includes(secondary))) {
      throw new Error('抽籤結果包含未知分路');
    }
    const counts = playerCounts(next, name);
    counts[main] += 1;
    if (secondary) counts[secondary] += 0.5;
  }

  return next;
}

export function getPlayerTotal(values) {
  return positions.reduce((sum, role) => sum + rolePoints(values, role), 0);
}

export function getPlayerDistribution(counts) {
  const total = getPlayerTotal(counts);
  const roles = positions.map(role => {
    const points = rolePoints(counts, role);
    return { role, points, percent: total ? Math.round(points * 1000 / total) / 10 : 0 };
  });
  if (!total) return { total, roles, leaders: [], insight: '尚無抽籤紀錄' };

  // v1 的統計單位是主位 1 點、副位 0.5 點。比較點數，避免顯示比例四捨五入造成假平手。
  const highest = Math.max(...roles.map(entry => entry.points));
  const top = roles.filter(entry => entry.points === highest);
  const leaders = top.map(entry => entry.role);
  let insight;
  if (leaders.length === positions.length) insight = '五路平手，各占 20%';
  else if (leaders.length > 1) insight = `${leaders.join('、')}並列第一`;
  else if (highest === total) insight = `${leaders[0]}包辦全部點數`;
  else if (roles.every(entry => entry.points > 0)) insight = `五路都有分，${leaders[0]}領先`;
  else insight = `${leaders[0]}領先，占 ${top[0].percent}%`;
  return { total, roles, leaders, insight };
}

export function sortPlayerNames(stats) {
  return Object.entries(normalizeStats(stats))
    .map(([name, counts]) => ({ name, total: getPlayerTotal(counts) }))
    .sort((a, b) => b.total - a.total || a.name.localeCompare(b.name, 'zh-Hant'))
    .map(entry => entry.name);
}
