import test from 'node:test';
import assert from 'node:assert/strict';
import { createDeliveryQueue } from '../src/domain/discordDelivery.js';

const settings = { enabled: true, destinations: [{ id: 'a', label: '測試' }], activeDestinationId: 'a' };

test('傳送前失去授權時，不保留有效的重送操作', async () => {
  let latest;
  const queue = createDeliveryQueue({
    change: status => { latest = status; },
    send: () => { throw Object.assign(new Error('設定已變更'), { retryable: false }); }
  });
  assert.equal(await queue.submit(settings, [], 1), false);
  assert.equal(latest.state, 'error');
  assert.equal(latest.retry, false);
  assert.equal(queue.retry(settings, 1), false);
});

test('超出排隊上限的最新一輪會持續顯示未送達，舊輪完成不會誤報成功', async () => {
  const statuses = [], sent = [];
  const queue = createDeliveryQueue({ change: status => statuses.push(status), send: async (_, id) => sent.push(id) });
  const jobs = Array.from({ length: 7 }, (_, id) => queue.submit(settings, id, id));
  assert.deepEqual(await Promise.all(jobs), [true, true, true, true, true, false, false]);
  assert.deepEqual(sent, [0, 1, 2, 3, 4]);
  assert.equal(queue.busy, false);
  assert.equal(statuses.at(-1).round, 6);
  assert.equal(statuses.at(-1).state, 'error');
  assert.equal(queue.retry(settings, 6), false);
  assert.equal(await queue.submit(settings, 7, 7), true);
  assert.equal(statuses.at(-1).state, 'sent');
});

test('重抽仍依順序傳送，舊輪失敗不能改掉新輪狀態或重送', async () => {
  const statuses = [], sent = [], warnings = [];
  const first = Promise.withResolvers();
  const queue = createDeliveryQueue({
    change: value => statuses.push(value), warn: message => warnings.push(message),
    send: async (_, results, id) => {
      sent.push([results, id]);
      if (results === 1) await first.promise;
    }
  });
  const a = queue.submit(settings, 1, 'a1');
  const b = queue.submit(settings, 2, 'a2');
  assert.equal(queue.busy, true);
  assert.throws(() => queue.reset(), /傳送/);
  await Promise.resolve();
  assert.deepEqual(sent, [[1, 'a']]);
  first.reject(new Error('模擬失敗'));
  assert.deepEqual(await Promise.all([a, b]), [false, true]);
  assert.equal(warnings.length, 1);
  assert.equal(statuses.at(-1).round, 'a2');
  assert.equal(statuses.at(-1).state, 'sent');
  assert.equal(queue.retry(settings, 'a1'), false);
  assert.deepEqual(sent, [[1, 'a'], [2, 'a']]);
  assert.equal(queue.busy, false);
});

test('只重送最新一輪的原始結果，變更設定後舊按鈕失效', async () => {
  const statuses = [];
  let calls = 0;
  const queue = createDeliveryQueue({
    change: value => statuses.push(value), send: async () => { if (++calls !== 2) throw new Error('測試'); }
  });
  assert.equal(await queue.submit({ ...settings, enabled: false }, [], '1'), false);
  assert.equal(await queue.submit(settings, [], '2'), false);
  assert.equal(statuses.at(-1).retry, true);
  assert.equal(queue.retry({ ...settings }, '2'), false);
  assert.equal(queue.retry(settings, '1'), false);
  const retry = queue.retry(settings, '2');
  assert.equal(queue.retry(settings, '2'), false);
  assert.equal(await retry, true);
  assert.equal(queue.retry(settings, '2'), false);
  await queue.submit(settings, [], '3');
  queue.reset();
  assert.equal(queue.retry(settings, '3'), false);
  assert.equal(calls, 3);
});
