import assert from 'node:assert/strict';
import { writeFile } from 'node:fs/promises';
import path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';

// Keep operations in the isolated test window. No global mouse, keyboard or clipboard access.
export function uiDriver(win, output) {
  const contents = win.webContents;
  const errors = [];
  contents.setBackgroundThrottling(false);
  contents.on('preload-error', () => errors.push('preload 無法載入'));
  contents.on('console-message', event => {
    if (event.level !== 'error') return;
    if (event.sourceId?.startsWith('https://ddragon.leagueoflegends.com/')) return;
    errors.push(event.message.replace(/https?:\/\/\S+/g, '[網址]'));
  });

  function run(task, ...args) {
    return contents.executeJavaScript(`(${task})((${browserHelpers})(), ...${JSON.stringify(args)})`);
  }

  async function resize(width, height) {
    win.setContentSize(width, height);
    return run(async ({ wait }, w, h) => {
      await wait(() => Math.abs(innerWidth - w) <= 1 && Math.abs(innerHeight - h) <= 1, '視窗尺寸未更新');
      return { width: innerWidth, height: innerHeight };
    }, width, height);
  }

  async function clickAt(point) {
    win.show();
    win.focus();
    contents.sendInputEvent({ type: 'mouseMove', ...point });
    for (const type of ['mouseDown', 'mouseUp']) {
      contents.sendInputEvent({ type, button: 'left', clickCount: 1, ...point });
    }
    await delay(30);
  }

  async function key(keyCode, modifiers = []) {
    win.show();
    win.focus();
    contents.focus();
    for (const type of ['keyDown', 'keyUp']) contents.sendInputEvent({ type, keyCode, modifiers });
    await delay(75);
  }

  async function capture(filename) {
    win.show();
    win.focus();
    // Do not put the OS account name or fixture profile path in screenshots.
    const conceal = await contents.insertCSS('.data-directory { visibility: hidden !important; }');
    try {
      await run(async ({ all, wait, settle }) => {
        for (const close of all('.toast.is-success .toast-close')) close.click();
        await wait(() => !document.querySelector('.toast.is-success'), '成功通知尚未收起');
        await document.fonts.ready;
        await settle();
      });
      contents.invalidate();
      await delay(100);
      const image = await contents.capturePage();
      assert.ok(!image.isEmpty(), '畫面擷取失敗');
      await writeFile(path.join(output, filename), image.toPNG());
    } finally {
      await contents.removeInsertedCSS(conceal);
    }
  }
  return { run, resize, capture, clickAt, key, errors };
}

// Serialized together with a test callback. This function must not close over Node values.
function browserHelpers() {
  const $ = (selector, scope = document) => scope.querySelector(selector);
  const all = (selector, scope = document) => [...scope.querySelectorAll(selector)];
  const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
  const check = (passed, message) => { if (!passed) throw new Error(message); };
  const visible = element => Boolean(element?.getClientRects().length);
  const button = (label, scope) => all('button', scope).find(element => visible(element) &&
    (element.getAttribute('aria-label') === label || element.textContent.trim() === label));
  const click = (label, scope) => {
    const control = button(label, scope);
    check(control && !control.disabled, '找不到可操作的「' + label + '」');
    control.click();
  };
  const press = (key, target = document.activeElement) =>
    target.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));

  async function wait(predicate, message = predicate.toString(), timeoutMs = 6000) {
    const until = performance.now() + timeoutMs;
    do {
      await sleep(25);
      if (await predicate()) return;
    } while (performance.now() < until);
    const notices = all('[data-notice-id]').map(node => node.dataset.noticeId).join(', ');
    throw new Error('等待逾時，' + message + (notices ? '，通知 ' + notices : ''));
  }

  async function settle() {
    const animations = document.getAnimations().filter(animation => {
      const end = animation.effect?.getComputedTiming().endTime;
      return animation.playState === 'running' && Number.isFinite(end) && end < 2000;
    });
    await Promise.race([Promise.allSettled(animations.map(item => item.finished)), sleep(2000)]);
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  }

  function inside(element) {
    if (!visible(element)) return false;
    const box = element.getBoundingClientRect();
    return box.left >= -1 && box.right <= innerWidth + 1 && box.top >= -1 && box.bottom <= innerHeight + 1;
  }

  function pointAt(element) {
    const { x, y, width, height } = element.getBoundingClientRect();
    const point = { x: Math.round(x + width / 2), y: Math.round(y + height / 2) };
    check(element.contains(document.elementFromPoint(point.x, point.y)), '點擊位置被其他元件擋住');
    return point;
  }

  async function fill(selector, value) {
    const input = $(selector);
    check(input && !input.disabled, '無法輸入 ' + selector);
    input.focus();
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
    setter.call(input, value);
    input.dispatchEvent(new Event('input', { bubbles: true }));
    await wait(() => input.value === value, '欄位未更新 ' + selector);
  }

  async function openMenu(selector) {
    const trigger = typeof selector === 'string' ? $(selector) : selector;
    check(trigger && !trigger.disabled, '選單無法操作');
    trigger.click();
    const menu = () => document.getElementById(trigger.getAttribute('aria-controls'));
    await wait(() => visible(menu()), '選單未開啟');
    await settle();
    check(inside(menu()), '選單超出視窗');
    pointAt(menu());
    return menu();
  }

  async function select(selector, value) {
    const menu = await openMenu(selector);
    const option = all('[role=option]', menu).find(item => item.dataset.value === value);
    check(option && !option.disabled, '找不到可用的選項 ' + value);
    option.click();
    await wait(() => !menu.isConnected, '選單未關閉');
  }

  async function theme(value) {
    if (document.documentElement.dataset.theme !== value) click('切換深淺色模式');
    await wait(() => document.documentElement.dataset.theme === value, '主題未切換');
    await settle();
  }

  const cards = () => all('.roster-player-card');
  const labels = () => cards().map(card => $('.player-label', card).textContent.trim());
  const roles = () => all('.roster-player-card .table-role .role-text').map(role => role.textContent.trim());
  const nativeData = async () => {
    const result = await window.lolDesktop.initializeData({});
    check(result.ok, '找不到隔離桌面資料');
    return result.value.data;
  };

  async function draw(count) {
    await wait(() => $('.primary-draw:not(:disabled)'), '抽籤按鈕無法使用');
    const previous = $('.roster-player-card .table-role');
    $('.primary-draw').click();
    await wait(() => !previous?.isConnected && roles().length === count &&
      $('.primary-draw:not(:disabled)'), '抽籤未產生本輪分路');
    await settle();
  }

  async function checkIcons(count) {
    const icons = all('.table-role img.role-glyph').filter(visible);
    check(icons.length === count, '分路圖示數量錯誤');
    await Promise.all(icons.map(icon => icon.decode()));
    check(icons.every(icon => icon.naturalWidth && icon.naturalHeight), '分路圖示無法載入');
  }

  return {
    $, all, check, visible, button, click, press, wait, settle, inside, pointAt,
    fill, openMenu, select, theme, cards, labels, roles, nativeData, draw, checkIcons
  };
}
