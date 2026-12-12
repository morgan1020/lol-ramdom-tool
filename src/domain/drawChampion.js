import { randomIndex } from './randomIndex.js';

export const EMPTY_CHAMPION_POOL_ERROR_MESSAGE = '英雄池不可為空';

export function validateChampionPool(champions) {
  if (!Array.isArray(champions)) {
    throw new Error('英雄池格式錯誤');
  }

  if (champions.length === 0) {
    throw new Error(EMPTY_CHAMPION_POOL_ERROR_MESSAGE);
  }

  return champions;
}

export function drawChampion(champions) {
  const pool = validateChampionPool(champions);
  const selected = pool[randomIndex(pool.length)];

  return { ...selected };
}
