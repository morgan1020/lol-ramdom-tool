import test from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { createAppTray } from '../src/desktop/windowTray.js';

test('關閉選擇與系統匣還原，不重複建立視窗', async () => {
  let window, dialogs = 0, windows = 0, quit = 0;
  class Tray extends EventEmitter { setToolTip() {} setContextMenu() {} destroy() {} }
  function createWindow() {
    windows++;
    window = { destroy() { window = null; }, getNormalBounds() {}, isDestroyed: () => false,
      isMinimized: () => false, show() {}, focus() {} };
  }
  const preferences = {};
  const tray = createAppTray({ Tray, Menu: { buildFromTemplate: x => x }, createWindow, getWindow: () => window,
    store: { state: { preferences }, savePreferences: async patch => Object.assign(preferences, patch) },
    dialog: { showMessageBox: async () => { dialogs++; return { response: 1, checkboxChecked: true }; } }, quit: () => quit++ });
  createWindow();
  for (let i = 0; i < 20; i++) {
    await tray.close(window);
    assert.equal(window, null);
    tray.restore();
    tray.restore();
  }
  assert.equal(windows, 21);
  assert.equal(dialogs, 1);
  preferences.closeAction = 'quit';
  await tray.close(window);
  assert.equal(quit, 1);
});

test('關閉詢問只接受目前視窗的一次有效回覆，重載時清除舊要求', async () => {
  const window = new EventEmitter();
  const requests = [];
  window.webContents = Object.assign(new EventEmitter(), {
    send: channel => requests.push(channel), isCrashed: () => false
  });
  let quits = 0;
  const tray = createAppTray({ store: { state: { preferences: {} } }, quit: () => quits++ });
  tray.ready(window);
  tray.answer(window, 'quit');
  await tray.close(window);
  tray.answer({}, 'quit');
  tray.answer(window, 'cancel');
  tray.answer(window, 'quit');
  await tray.close(window);
  window.webContents.emit('did-start-loading');
  tray.answer(window, 'quit');
  assert.equal(quits, 0);
  tray.ready(window);
  await tray.close(window);
  tray.answer(window, 'quit');
  tray.answer(window, 'quit');
  assert.equal(quits, 1);
  assert.deepEqual(requests, Array(3).fill('app:close-request'));
});

test('選單建立失敗保留視窗，圖示與選單可還原或完全結束', () => {
  let fail = true, window, icon, quits = 0;
  class Tray extends EventEmitter {
    constructor() { super(); icon = this; }
    setToolTip() {}
    setContextMenu(menu) { this.menu = menu; }
    destroy() { this.disposed = true; }
  }
  function createWindow() {
    window = { getNormalBounds: () => ({ width: 900 }), destroy() { window = null; } };
  }
  createWindow();
  const tray = createAppTray({ Tray, getWindow: () => window, createWindow, quit: () => quits++,
    Menu: { buildFromTemplate(items) { if (fail) throw new Error(); return items; } } });
  assert.equal(tray.minimize().ok, false);
  assert.ok(icon.disposed && window);
  fail = false;
  for (const restore of [() => icon.emit('click'), () => icon.emit('double-click'), () => icon.menu[0].click()]) {
    assert.ok(tray.minimize().ok);
    assert.equal(window, null);
    restore();
    assert.ok(icon.disposed && window);
  }
  tray.minimize();
  icon.menu.at(-1).click();
  assert.equal(quits, 1);
});
