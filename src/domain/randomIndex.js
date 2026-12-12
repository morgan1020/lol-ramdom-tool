const uint32Range = 2 ** 32;

export function randomIndex(size) {
  if (!Number.isInteger(size) || size < 1 || size > uint32Range) {
    throw new RangeError('隨機範圍必須是 1 到 2³² 之間的整數');
  }
  if (size === 1) return 0;

  // 捨棄末端不足一組的數值，讓每個餘數對應相同數量的整數。
  const limit = uint32Range - (uint32Range % size);
  const sample = new Uint32Array(1);
  do {
    globalThis.crypto.getRandomValues(sample);
  } while (sample[0] >= limit);
  return sample[0] % size;
}
