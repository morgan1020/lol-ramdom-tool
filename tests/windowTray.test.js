import test from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter, once } from 'node:events';
import { bindWindowTray } from '../src/desktop/windowTray.js';
import { bindSyncRoomWindowLifecycle } from '../src/desktop/syncRoomLifecycle.js';

function setup({ menuError = false } = {}) {
  const icons = [];
  const events = [];
  class Tray extends EventEmitter {
    constructor(icon) {
      super();
      this.icon = icon;
      icons.push(this);
    }
    setToolTip(text) { this.description = text; }
    setContextMenu(menu) { this.menu = menu; }
    destroy() { this.destroyed = true; }
  }
  const Menu = { buildFromTemplate: items => {
    if (menuError) throw new Error('原生選單建立失敗');
    return items;
  } };
  const window = new EventEmitter();
  window.isDestroyed = () => events.includes('closed');
  window.isMinimized = () => false;
  window.show = () => events.push('show');
  window.focus = () => events.push('focus');
  window.hide = () => events.push('hide');
  window.close = () => {
    const event = { preventDefault() { this.prevented = true; } };
    window.emit('close', event);
    if (!event.prevented) window.destroy();
  };
  window.destroy = () => { events.push('closed'); window.emit('closed'); };
  const tray = bindWindowTray(window, { Tray, Menu, icon: 'dice.png' });
  return { tray, window, icons, events };
}

test('明確要求背景執行才建立系統匣圖示，可用圖示、選單或再次開啟還原', () => {
  const { tray, icons, events } = setup();
  assert.equal(icons.length, 0);
  for (const restore of [icon => icon.emit('click'), icon => icon.menu[0].click(), tray.restore]) {
    const count = icons.length;
    assert.equal(tray.minimize().ok, true);
    assert.equal(tray.minimize().ok, true);
    assert.equal(icons.length, count + 1);
    const icon = icons.at(-1);
    assert.equal(icon.icon, 'dice.png');
    assert.match(icon.description, /抽籤/);
    restore(icon);
    assert.equal(icon.destroyed, true);
    assert.deepEqual(events.slice(-3), ['hide', 'show', 'focus']);
  }
});

test('關閉視窗不會留在背景，無法建立系統匣選單時視窗保持可見', () => {
  const normal = setup();
  normal.window.close();
  assert.deepEqual(normal.events, ['closed']);
  assert.equal(normal.icons.length, 0);
  assert.equal(normal.tray.minimize().ok, false);
  const failure = setup({ menuError: true });
  assert.equal(failure.tray.minimize().ok, false);
  assert.equal(failure.icons[0].destroyed, true);
  assert.deepEqual(failure.events, []);
});

test('縮入系統匣維持房間連線，從選單結束會共用正常離開與清理流程', async () => {
  const { tray, icons, window, events } = setup();
  bindSyncRoomWindowLifecycle(window, {
    getState: () => ({ connection: 'connected' }),
    command: async command => events.push(command.type),
    disconnect: () => events.push('disconnect')
  });
  tray.minimize();
  assert.deepEqual(events, ['hide']);
  const closed = once(window, 'closed');
  icons[0].menu.at(-1).click();
  await closed;
  assert.deepEqual(events, ['hide', 'leave', 'disconnect', 'closed']);
  assert.equal(icons[0].destroyed, true);
});
