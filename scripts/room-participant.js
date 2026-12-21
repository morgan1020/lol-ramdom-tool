import { spawn } from 'node:child_process';
import path from 'node:path';

export function startParticipant(role, url, { run, root, screenshots = [], roster = [], tag = '' }) {
  const env = { ...process.env, LOL_ROOM_SERVICE_URL: url, ROOM_SMOKE_RUN: run, ROOM_SMOKE_ROLE: role,
    SANDBOX_ROSTER: roster.join(','), SANDBOX_TAG: tag };
  delete env.ELECTRON_RUN_AS_NODE;
  const child = spawn(process.execPath, [path.join(root, 'scripts', 'sync-room-ui-app.js'), '--no-lcu'], {
    cwd: root, env, stdio: ['ignore', 'inherit', 'inherit', 'ipc'], windowsHide: true
  });
  const ready = Promise.withResolvers();
  const waiting = new Map([[0, ready]]);
  const fail = error => {
    for (const request of waiting.values()) request.reject(error);
    waiting.clear();
  };
  child.once('error', fail);
  child.once('exit', code => fail(new Error(role + ' 測試視窗意外結束 ' + code)));
  child.on('message', ({ id, error, value }) => {
    const request = waiting.get(id);
    if (!request) return;
    if (error) request.reject(new Error(role + '：' + error));
    else request.resolve(value);
    waiting.delete(id);
  });
  let sequence = 0;
  const send = (action, ...args) => {
    if (!child.connected) return Promise.reject(new Error(role + ' 視窗已關閉，請重設'));
    const request = Promise.withResolvers();
    const id = ++sequence;
    waiting.set(id, request);
    child.send({ id, action, args }, error => { if (error) fail(error); });
    return request.promise;
  };
  const execute = (task, ...args) => send('run', task.toString(), ...args);
  return {
    get alive() { return child.connected; },
    ready: ready.promise, run: execute, send,
    state: () => execute(async () => (await window.lolDesktop.syncRoom.getState()).state),
    metrics: () => send('metrics'),
    fixture: options => send('fixture', options),
    async capture(name) { await send('capture', name); screenshots.push(name); },
    stop(closeWindow = false) {
      if (child.exitCode !== null || child.signalCode !== null || !child.pid) return;
      return new Promise((resolve, reject) => {
        const timeout = setTimeout(() => child.kill(), 5000);
        child.once('exit', code => {
          clearTimeout(timeout);
          if (closeWindow && (child.killed || code !== 0)) reject(new Error(role + ' 未隨視窗正常關閉'));
          else resolve();
        });
        if (child.connected) child.send({ action: closeWindow ? 'close-window' : 'shutdown' }, () => {});
        else child.kill();
      });
    }
  };
}

export async function setApply(client, enabled, expectChange = true) {
  await client.run(async ({ $, wait, check }, enabled, expectChange) => {
    const scope = $('dialog.sync-connect-dialog[open]') || $('.sync-room-panel');
    const control = () => $('[aria-label="自動套用我的分路"]', scope);
    await wait(() => control() && !control().disabled);
    if (control().getAttribute('aria-checked') === String(enabled)) {
      check(!expectChange, '自動套用開關初值錯誤');
      return;
    }
    control().click();
    if (enabled) {
      const confirm = () => [...document.querySelectorAll('dialog[open] button')].find(b => b.textContent === '確認啟用');
      await wait(confirm);
      confirm().click();
    }
    await wait(() => !control().disabled && control().getAttribute('aria-checked') === String(enabled));
  }, enabled, expectChange);
}
