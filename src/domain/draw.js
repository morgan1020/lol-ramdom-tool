import { randomIndex } from './randomIndex.js';

export const positions = ['上路', '打野', '中路', '下路', '輔助'];

export const SECONDARY_ROLE_ERROR_MESSAGE = '無法生成符合副位路線唯一性與位置覆蓋條件的結果，請重試';

export function validatePlayers(playerNames) {
  if (!Array.isArray(playerNames) || playerNames.some(name => typeof name !== 'string')) {
    throw new Error('玩家名單格式錯誤');
  }

  const cleaned = playerNames
    .map((name) => name.trim())
    .filter(Boolean);

  if (cleaned.length === 0) {
    throw new Error('請先加入玩家');
  }

  if (cleaned.length > positions.length) {
    throw new Error('抽籤人數已超過上限 5 人');
  }

  const unique = new Set(cleaned);
  if (unique.size !== cleaned.length) {
    throw new Error('抽籤名單包含重複玩家');
  }

  return cleaned;
}

export function createRouteKey(main, secondary) {
  return [main, secondary].sort((a, b) => a.localeCompare(b, 'zh-Hant')).join('|');
}

export function validatePreferredRoles(names, preferredRoles) {
  if (!preferredRoles || typeof preferredRoles !== 'object' || Array.isArray(preferredRoles)) {
    throw new Error('指定位置格式錯誤');
  }
  const roles = names.map(name => Object.hasOwn(preferredRoles, name) ? preferredRoles[name] ?? '' : '');
  if (roles.some(role => typeof role !== 'string')) throw new Error('指定位置格式錯誤');
  const constrainedRoles = roles.filter(Boolean);

  const invalidRoles = constrainedRoles.filter((role) => !positions.includes(role));
  if (invalidRoles.length > 0) {
    throw new Error(`指定位置不存在：${[...new Set(invalidRoles)].join('、')}`);
  }

  const duplicatedRoles = constrainedRoles.filter((role, index) => constrainedRoles.indexOf(role) !== index);
  if (duplicatedRoles.length > 0) {
    throw new Error(`指定位置重複：${[...new Set(duplicatedRoles)].join('、')}`);
  }
  return roles;
}

// 前 count 個索引依序代表各玩家的主位，其餘是沒人抽到的分路。
// 相同人數可共用所有合法的副位排列，無須依玩家名稱或實際主位重算。
function secondaryLayouts(count) {
  const layouts = [];
  function visit(picks) {
    const player = picks.length;
    if (player === count) {
      if (picks.some(role => role >= count)) layouts.push(picks);
      return;
    }
    for (let role = 0; role < positions.length; role++) {
      // 主位各異，因此只有互換主副位才會出現相同的無序組合。
      if (role === player || picks[role] === player) continue;
      visit([...picks, role]);
    }
  }
  visit([]);
  return layouts;
}

const layoutsByCount = new Map();

export function drawAssignments(playerNames, preferredRoles = {}, pickIndex = randomIndex) {
  const names = validatePlayers(playerNames);
  const fixed = validatePreferredRoles(names, preferredRoles);
  const available = positions.filter(role => !fixed.includes(role));
  const mains = fixed.map(role => role || available.splice(pickIndex(available.length), 1)[0]);

  let secondaries = [];
  if (names.length < positions.length) {
    const count = names.length;
    if (!layoutsByCount.has(count)) layoutsByCount.set(count, secondaryLayouts(count));
    const layouts = layoutsByCount.get(count);
    if (!layouts.length) throw new Error(SECONDARY_ROLE_ERROR_MESSAGE);
    const roles = [...mains, ...available];
    secondaries = layouts[pickIndex(layouts.length)].map(index => roles[index]);
  }

  return names.map((name, index) => ({
    name,
    main: mains[index],
    secondary: secondaries[index] ?? ''
  }));
}
