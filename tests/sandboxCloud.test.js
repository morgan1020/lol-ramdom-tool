import assert from 'node:assert/strict';
import test from 'node:test';
import { checkCloudEndpoint } from '../scripts/room-sandbox/cloud.js';
import { sandboxSeats, seats } from '../scripts/room-sandbox/seats.js';

const endpoint = 'wss://example.org/rooms';

test('公網沙盒只接受指定服務的 HTTPS 協定 2 健康檢查', async () => {
  assert.equal(await checkCloudEndpoint(endpoint, async (url, options) => {
    assert.equal(url, 'https://example.org/health');
    assert.equal(options.redirect, 'error');
    return Response.json({ ok: true, protocol: 2 });
  }), endpoint);
  for (const response of [
    Response.json({ ok: true, protocol: 1 }),
    Response.json({ ok: 'false', protocol: 2 }),
    Response.json({ ok: true, protocol: 2 }, { status: 503 }),
    new Response('invalid')
  ]) await assert.rejects(checkCloudEndpoint(endpoint, async () => response));
});

test('拒絕不合規的公網位址，且不送出請求', async () => {
  let calls = 0;
  for (const value of ['ws://localhost/rooms', 'https://example.org/rooms', 'wss://u:p@example.org/rooms',
    endpoint + '/other', endpoint + '?key=x', endpoint + '#x']) {
    await assert.rejects(checkCloudEndpoint(value, () => { calls++; }));
  }
  assert.equal(calls, 0);
});

test('公網模擬隊伍依識別碼隔離，本機保留原名單', () => {
  const first = sandboxSeats('012345abcdef');
  const second = sandboxSeats('012345abcdee');
  assert.equal(new Set([...first, ...second, ...seats]).size, 15);
  assert.deepEqual(sandboxSeats(), seats);
  assert.throws(() => sandboxSeats('invalid'));
});
