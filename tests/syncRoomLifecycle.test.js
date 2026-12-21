import test from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { bindAppShutdown } from '../src/desktop/syncRoomLifecycle.js';

function setup(depart, queue = Promise.resolve()) {
  const app = new EventEmitter();
  const calls = [];
  const done = Promise.withResolvers();
  app.exit = code => { calls.push('exit'); done.resolve(code); };
  const shutdown = bindAppShutdown({
    app, store: { queue }, timeoutMs: 100,
    background: { stop: () => calls.push('stop') },
    windowTray: { dispose: () => calls.push('dispose') },
    lobby: { detach: () => calls.push('detach') },
    syncRoom: {
      depart() { calls.push('leave'); return depart(); },
      client: { disconnect: () => calls.push('disconnect') }
    }
  });
  function quit() {
    let prevented = false;
    app.emit('before-quit', { preventDefault() { prevented = true; } });
    assert.ok(prevented && shutdown.exiting);
  }
  return { quit, calls, done: done.promise };
}

test('重複結束只離開一次，等候儲存和離開完成後才斷線', async () => {
  const save = Promise.withResolvers();
  const f = setup(async () => {}, save.promise);
  f.quit();
  f.quit();
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(f.calls, ['stop', 'dispose', 'detach', 'leave']);
  save.resolve();
  assert.equal(await f.done, 0);
  assert.deepEqual(f.calls.slice(4), ['disconnect', 'exit']);
});

test('同步例外、離線及未回覆時仍可退出，遲到回覆不重複清理', async () => {
  const late = Promise.withResolvers();
  for (const depart of [() => { throw new Error(); }, () => Promise.reject(new Error()), () => late.promise]) {
    const f = setup(depart);
    f.quit();
    assert.equal(await f.done, 0);
    late.resolve();
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(f.calls, ['stop', 'dispose', 'detach', 'leave', 'disconnect', 'exit']);
  }
});
