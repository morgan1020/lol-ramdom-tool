// Exercise the production bundle against isolated app data and synthetic IPC only.
import { app, BrowserWindow, ipcMain, session } from 'electron';
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { mkdirSync, mkdtempSync } from 'node:fs';
import { writeFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import manifest from '../package.json' with { type: 'json' };
import { formatCopyText } from '../src/domain/copyFormat.js';
import { configureLobbyFixture } from '../src/desktop/main.js';
import { appUrl } from '../src/desktop/appProtocol.js';
import { uiDriver } from './ui-smoke-driver.js';

const output = path.resolve('release/ui-smoke');
mkdirSync(output, { recursive: true });
app.setPath('userData', mkdtempSync(path.join(output, 'profile-')));
app.disableHardwareAcceleration();

// Never adopt an endpoint or send a message from the developer's environment.
process.env.LOL_ROOM_SERVICE_URL = 'disabled-for-ui-smoke';
let externalRequests = 0;
let blockedArtworkRequests = 0;
globalThis.fetch = async () => {
  externalRequests++;
  throw new Error('測試期間禁止主程序對外傳送');
};

const names = ['狐小七#TEST', '安妮塔#TEST', '秋刀魚#TEST', '檸檬糖#TEST', '小麥茶#TEST'];
const duplicateTeam = [names[0], '秋刀魚#RED', '秋刀魚#GREEN', ...names.slice(3)];
const fixture = {
  names: duplicateTeam, offline: true, applyOk: false, reads: 0, writes: [], sends: [], gate: null
};
const destinations = ['深夜小隊', '週末揪團'].map((label, index) => {
  const id = String(index + 1) + '23456789012345678';
  return { label, id, webhookUrl: 'https://discord.com/api/webhooks/' + id + '/synthetic_test_only' };
});

configureLobbyFixture({
  read() {
    fixture.reads++;
    if (fixture.offline) return { ok: false, message: 'LoL 客戶端已離線，請登入後再試。' };
    const players = fixture.names.map((name, index) => ({
      name, id: 'fixture-' + index, firstPosition: ['TOP', 'JUNGLE', 'MIDDLE', 'BOTTOM', 'UTILITY'][index],
      secondPosition: 'UNSELECTED'
    }));
    return { ok: true, lobby: { players, localPlayerId: players[0].id, fetchedAt: new Date().toISOString() } };
  },
  apply(results, expectedName, roomId, expectedPlayerId) {
    fixture.writes.push({ results, expectedName, roomId, expectedPlayerId });
    return fixture.applyOk
      ? { ok: true, applied: { name: expectedName, firstPosition: 'MIDDLE', secondPosition: 'UNSELECTED' } }
      : { ok: false, message: 'LoL 客戶端未接受這次變更。' };
  }
});

function isolateRequests() {
  session.defaultSession.webRequest.onBeforeRequest({ urls: ['http://*/*', 'https://*/*'] }, (request, reply) => {
    const url = new URL(request.url);
    const artwork = request.method === 'GET' && request.resourceType === 'image' &&
      url.origin === 'https://ddragon.leagueoflegends.com';
    if (artwork) blockedArtworkRequests++;
    else externalRequests++;
    reply({ cancel: true });
  });
}

function mockDiscord() {
  ipcMain.removeHandler('data:discord-send');
  ipcMain.handle('data:discord-send', async (_event, results, destinationId) => {
    fixture.sends.push({ results, destinationId });
    if (fixture.gate) await fixture.gate.promise;
    return { ok: true, value: String(fixture.sends.length) };
  });
}

async function initialLobby({ run, capture }) {
  await run(async ({ $, wait, theme }) => {
    await wait(() => $('.first-draw')?.textContent.includes('離線'), '離線時沒有手動加人入口');
    await theme('light');
  });
  await capture('offline-start.png');
  fixture.offline = false;
  await run(async ({ cards, labels, wait, check }) => {
    await wait(() => cards().length === 5, '客戶端恢復後沒有自動載入隊伍', 15000);
    check(labels().includes('秋刀魚 · 1') && labels().includes('秋刀魚 · 2'), '同名玩家沒有區分');
    check(labels().every(label => !label.includes('#')), '玩家標籤露出 Riot ID');
  });
  fixture.names = names;
  await run(async ({ $, click, wait, labels, check, roles, nativeData, button }) => {
    click('讀取 LoL 隊伍');
    await wait(() => labels().includes('安妮塔') && $('.primary-draw:not(:disabled)'));
    check(!roles().length && !$('.copy-results'), '準備名單不應抽籤');
    check(button('自動套用我的分路')?.getAttribute('aria-checked') === 'false', '未經選擇啟用自動套用');
    check(button('設定 Discord'), '未設定 Discord 時找不到入口');
    check(!Object.keys((await nativeData()).stats).length, '準備名單寫入統計');
  });
  assert.equal(fixture.writes.length, 0);
  await capture('ready.png');
}

async function layoutChecks(win, { run, resize, capture }) {
  const snapshot = async ({ $, all, check, cards, inside, pointAt, settle }) => {
    await settle();
    check(document.documentElement.scrollWidth <= innerWidth + 1, '整頁水平溢位');
    const boxes = cards().map(card => card.getBoundingClientRect());
    check(boxes.length === 5 && boxes.every(box => box.width > 0), '五張結果卡未完整顯示');
    check(boxes.every((box, index) => index === 0 ||
      (Math.abs(box.top - boxes[0].top) <= 1 && boxes[index - 1].right <= box.left + 1)), '桌面五人結果錯位');
    const roleTops = cards().map(card => $('.role-text', card).getBoundingClientRect().top);
    check(Math.max(...roleTops) - Math.min(...roleTops) <= 1, '自己與隊友的分路基準未對齊');
    for (const action of all('.primary-draw,.copy-results,.sync-role-picker [role=combobox],.draw-discord-menu [role=combobox]')) {
      check(inside(action), '桌面操作超出畫面 ' + action.className);
      pointAt(action);
    }
    check(all('.roster-player-card .player-label').every(label => label.clientWidth + 1 >= label.scrollWidth), '一般名稱被截斷');
    return { width: innerWidth, height: innerHeight, cardWidth: boxes[0].width };
  };
  const original = win.getContentSize();
  const minimum = win.getMinimumSize();
  await resize(1024, 721);
  const desktop = await run(snapshot);
  win.setMinimumSize(320, 480);
  await resize(744, 601);
  await capture('desktop-minimum.png');
  const minimumLayout = await run(snapshot);
  const wide = [];
  for (const [width, height] of [[1920, 1080], [2560, 1360]]) {
    await resize(width, height);
    wide.push(await run(snapshot));
    await capture('wide-results-' + width + '.png');
  }
  await resize(390, 844);
  await capture('five-player-mobile.png');
  await run(async ({ $, check, cards, pointAt, settle }) => {
    check(document.documentElement.scrollWidth <= innerWidth + 1, '五人窄視窗溢位');
    for (const card of cards()) {
      const role = $('.table-role', card);
      role.scrollIntoView({ block: 'center' });
      await settle();
      pointAt(role);
    }
    $('.primary-draw').scrollIntoView({ block: 'nearest' });
    await settle();
    pointAt($('.primary-draw'));
  });
  await resize(...original);
  win.setMinimumSize(...minimum);
  return { desktop, minimumLayout, wide, fivePlayerMobile: true };
}

async function desktopDiscord({ run, capture }) {
  await run(async ({ $, click, fill, wait, check, nativeData }, destination) => {
    click('設定 Discord');
    await wait(() => $('#discord-label') && $('dialog[open]'));
    await fill('#discord-label', destination.label);
    await fill('#discord-webhook', destination.webhookUrl);
    $('#discord-webhook').form.requestSubmit();
    await wait(() => $('.discord-destination-list')?.textContent.includes(destination.label));
    const saved = (await nativeData()).discord;
    check(!saved.enabled && !saved.destinations.some(entry => entry.webhookUrl), '新增頻道不應自動開啟或回傳 Webhook');
    click('關閉設定');
    await wait(() => !$('dialog[open]') && $('.draw-discord-menu [role=combobox]'));
  }, destinations[0]);
  assert.equal(fixture.sends.length, 0);
  const before = fixture.reads;
  await run(async ({ $, draw, all, check, roles, select }, id) => {
    await draw(5);
    check(roles().join() === '上路,打野,中路,下路,輔助', '五人結果沒有依分路排序');
    check(all('.is-own-result .self-badge').length === 1 && $('.receipt.manual'), '未標記自己的手動換路狀態');
    check(!$('.assignment-marker'), '純隨機結果有指定主位標記');
    await select('.draw-discord-menu [role=combobox]', id);
  }, destinations[0].id);
  assert.ok(fixture.reads > before, '未啟用自動套用仍需在抽籤前核對大廳');
  assert.equal(fixture.writes.length, 0);
  assert.equal(fixture.sends.length, 0);

  fixture.gate = Promise.withResolvers();
  try {
    const copy = await run(async ({ $, draw, check, wait, labels }) => {
      let allow = false;
      let copied = '';
      Object.defineProperty(navigator, 'clipboard', {
        value: { writeText: async text => {
          if (!allow) throw new DOMException('剪貼簿測試', 'NotAllowedError');
          copied = text;
        } }
      });
      await draw(5);
      check($('[data-notice-id="discord-delivery"].is-sending'), '缺少傳送中狀態');
      check($('.copy-results:not(:disabled)'), 'Discord 傳送中擋住複製');
      const players = labels();
      $('.copy-results').click();
      await wait(() => $('[data-notice-id="copy-results"]'), '剪貼簿權限不足時沒有提示');
      allow = true;
      $('.copy-results').click();
      await wait(() => copied && !$('[data-notice-id="copy-results"]'), '重新複製成功後仍顯示錯誤');
      check(!copied.includes('#TEST') && players.every(label => copied.includes(label)), '分享文字缺少玩家或露出 Riot ID');
      await draw(5);
      return copied;
    });
    assert.equal(fixture.sends.length, 1, '不同輪次的傳送未依序進行');
    assert.equal(copy, formatCopyText(fixture.sends[0].results), '複製沒有對應當輪 Discord 內容');
  } finally {
    fixture.gate.resolve();
    fixture.gate = null;
  }
  await run(async ({ $, wait }) => wait(() => $('[data-notice-id="discord-delivery"].is-sent')));
  assert.equal(fixture.sends.length, 2);
  assert.ok(fixture.sends.every(call => call.destinationId === destinations[0].id));
  for (const appearance of ['dark', 'light']) {
    await run(async ({ theme, checkIcons }, mode) => { await theme(mode); await checkIcons(5); }, appearance);
    await capture('desktop-' + appearance + '.png');
  }
}

async function applyAndRecover({ run, capture }) {
  await run(async ({ $, all, select, check, wait, openMenu, press, click, button, draw }) => {
    const picker = '.roster-player-card:has(.self-badge) .sync-role-picker [role=combobox]';
    await select(picker, '中路');
    check(!$('.has-result,.copy-results'), '修改主位後仍顯示上輪結果');
    const other = await openMenu('.roster-player-card:not(:has(.self-badge)) .sync-role-picker [role=combobox]');
    check($('[data-value="中路"]', other)?.disabled, '其他玩家仍能選取已指定的分路');
    press('Escape');
    await wait(() => !other.isConnected);
    click('自動套用我的分路');
    await wait(() => button('確認啟用'));
    click('確認啟用');
    await wait(() => button('自動套用我的分路').getAttribute('aria-checked') === 'true');
    await draw(5);
    await wait(() => $('[data-notice-id="apply-roles"]')?.textContent.includes('抽籤結果已保留'));
    check($('.is-own-result .role-text').textContent === '中路' && all('.assignment-marker').length === 1, '指定主位不正確');
    check($('.receipt.failed'), '套用失敗狀態沒有留在自己的卡片');
  });
  assert.equal(fixture.writes.length, 1);
  const first = fixture.writes[0];
  assert.deepEqual(first.results.map(row => row.name), names);
  assert.equal(first.expectedName, names[0]);
  assert.equal(first.expectedPlayerId, 'fixture-0');
  assert.equal(first.roomId, undefined);
  await capture('assigned-results.png');
  await capture('apply-failure.png');

  const stats = () => run(async ({ nativeData }) => (await nativeData()).stats);
  const before = await stats();
  for (const name of names) {
    assert.equal(Object.values(before[name]).reduce((a, b) => a + b, 0), 4, '抽籤應逐輪計入統計');
  }
  const sends = fixture.sends.length;
  fixture.offline = true;
  await run(async ({ $, wait, check, labels }) => {
    const original = labels().join();
    $('.primary-draw').click();
    await wait(() => $('[data-notice-id="draw-error"],[data-notice-id="lobby-read"]')?.textContent.includes('離線'));
    check($('[data-notice-id="apply-roles"]') && original === labels().join(), '讀取大廳失敗後遺失結果或套用狀態');
  });
  await capture('offline.png');
  assert.equal(fixture.writes.length, 1);
  fixture.offline = false;
  fixture.applyOk = true;
  await run(async ({ $, wait, check }) => {
    await wait(() => !$('[data-notice-id="draw-error"],[data-notice-id="lobby-read"]'), '同一隊伍恢復連線後仍顯示離線錯誤', 15000);
    check($('[data-notice-id="apply-roles"]') && $('.receipt.failed'), '恢復連線後遺失獨立的套用失敗提示');
  });
  await capture('offline-recovered.png');
  await run(async ({ $, click, wait }) => {
    click('重新套用');
    await wait(() => $('.receipt.applied') && !$('[data-notice-id="apply-roles"]'));
  });
  assert.deepEqual(fixture.writes, [first, first], '重試必須使用同一輪與同一帳號');
  assert.deepEqual(await stats(), before, '重試套用不應重複計入統計');
  assert.equal(fixture.sends.length, sends, '重試套用不應重送 Discord');
  await capture('apply-toast.png');

  fixture.names = [...names.slice(0, -1), '冰拿鐵#TEST'];
  await run(async ({ $, check, wait, labels, roles }) => {
    const previous = labels().join();
    $('.primary-draw').click();
    await wait(() => $('[data-notice-id="lobby-changed"]'));
    check(!$('[data-notice-id="draw-error"]'), '隊伍異動顯示重複錯誤');
    check($('.primary-draw').disabled && roles().length === 5 && labels().join() === previous, '隊伍異動後沒有保留前一輪');
  });
  assert.equal(fixture.writes.length, 2);
  assert.equal(fixture.sends.length, sends);
  assert.deepEqual(await stats(), before);
  await capture('changed-team.png');
  await run(async ({ $, click, wait, labels }) => {
    click('確認新名單');
    await wait(() => labels().includes('冰拿鐵') && !$('.has-result') && $('.primary-draw:not(:disabled)'));
  });
}

async function manualSwitch({ run, capture }) {
  await run(async ({ $, click, wait, check, select, cards, draw }) => {
    await select('.draw-discord-menu [role=combobox]', 'off');
    click('改用手動名單');
    await wait(() => $('.remove-player'));
    check(cards().length === 5 && !$('#player-name:not(:disabled)'), '滿隊時仍可新增玩家');
    click('移除 冰拿鐵');
    await wait(() => cards().length === 4 && $('#player-name'));
    await draw(8);
    check(!$('[aria-label="自動套用我的分路"]'), '手動名單仍顯示客戶端套用控制');
  });
  await capture('desktop-manual.png');
  await run(async ({ $, click, wait, cards, roles }) => {
    click('跟隨 LoL 大廳');
    await wait(() => cards().length === 5 && !$('.has-result'));
    click('改用手動名單');
    await wait(() => cards().length === 4 && roles().length === 8);
    click('跟隨 LoL 大廳');
    await wait(() => cards().length === 5);
  });
  assert.equal(fixture.writes.length, 2, '手動名單不應套用到遊戲');
}

async function settingsAndHeroes({ run, capture }) {
  await run(async ({ $, click, wait, select }, label, version) => {
    await select('.draw-discord-menu [role=combobox]', 'manage');
    await wait(() => $('dialog[open] .discord-destination-list'));
    click('刪除 ' + label);
    await wait(() => $('.confirm-dialog[open]'));
    click('確認刪除', $('.confirm-dialog[open]'));
    await wait(() => !$('.confirm-dialog[open]') && !$('.discord-destination-list'));
    click('關閉設定');
    await wait(() => !$('dialog[open]'));
    click('設定');
    await wait(() => $('dialog[open]'));
    click('好友同步', $('dialog[open]'));
    await wait(() => $('#settings-friends[aria-selected=true]'));
    await wait(() => $('.settings-app-version')?.textContent.includes('v' + version), '設定沒有顯示 App 版本');
  }, destinations[0].label, manifest.version);
  await capture('settings-light.png');
  await run(async ({ $, all, click, wait, check }) => {
    click('關閉設定');
    await wait(() => !$('dialog[open]'));
    click('歷史統計');
    await wait(() => $('.distribution')?.textContent.includes('%'));
    check(all('.distribution li').length === 5, '統計缺少分路資料');
  });
  await capture('stats-light.png');
  const before = await run(async ({ $, click, wait, nativeData, fill, check }) => {
    await fill('#stats-filter', '狐小七');
    await wait(() => $('.distribution h3')?.textContent === '狐小七');
    check($('.distribution header').textContent.includes('5.5 點'), '統計沒有反映副位的 0.5 點');
    click('清空紀錄');
    await wait(() => $('.confirm-dialog[open]'));
    click('取消', $('.confirm-dialog[open]'));
    await wait(() => !$('.confirm-dialog[open]') && $('.distribution'));
    click('關閉歷史統計');
    await wait(() => !$('dialog[open]'));
    const stats = (await nativeData()).stats;
    click('抽英雄');
    await wait(() => $('.champion-flow'));
    click('打野', $('.champion-flow'));
    await wait(() => $('.champion-actions button:not(:disabled)'));
    return stats;
  });
  // The same hero may legitimately be drawn twice. Validate both results
  // against the selected pool without requiring different names or URLs.
  const heroes = await run(async ({ $, wait, check, settle }) => {
    const names = [];
    for (let i = 0; i < 2; i++) {
      $('.champion-actions button').click();
      await settle();
      await wait(() => $('.champion-actions button:not(:disabled)')?.textContent.includes('重新抽一隻'));
      await wait(() => $('.champion-image-frame svg') && !$('.champion-image-frame img'), '英雄圖片離線時缺少替代圖示');
      const name = $('.champion-result h2').textContent.trim();
      check(name && name !== '這場玩誰？', '英雄圖片離線時沒有顯示名稱');
      names.push(name);
    }
    return names;
  });
  assert.ok(blockedArtworkRequests > 0, '未模擬英雄圖片載入失敗');
  await capture('champion.png');
  await run(async ({ $, all, check, click, wait }, heroes) => {
    click('英雄池一覽');
    await wait(() => $('dialog[open] .champion-position-picker [aria-pressed=true]')?.textContent === '打野');
    const pool = all('.champion-name-grid li').map(item => item.textContent);
    check(heroes.every(name => pool.includes(name)), '離線重抽的英雄不在選取的英雄池');
  }, heroes);
  await capture('pool.png');
  await run(async ({ $, click, wait, check }) => {
    click('關閉英雄池一覽');
    await wait(() => !$('dialog[open]'));
    const hero = $('.champion-result h2').textContent;
    click('抽分路');
    await wait(() => $('.draw-workspace')?.checkVisibility());
    const team = $('.roster-card-grid').textContent;
    click('抽英雄');
    await wait(() => $('.champion-result')?.checkVisibility());
    check($('.champion-result h2').textContent === hero && !$('.draw-workspace').checkVisibility(), '切換工具遺失英雄結果');
    click('抽分路');
    await wait(() => $('.draw-workspace')?.checkVisibility());
    check($('.roster-card-grid').textContent === team, '切換工具遺失分路名單或結果');
  });
  assert.deepEqual(await run(async ({ nativeData }) => (await nativeData()).stats), before, '抽英雄更動了分路統計');
}

async function desktopChecks(win, driver) {
  const { run, errors } = driver;
  await initialLobby(driver);
  await desktopDiscord(driver);
  const layouts = await layoutChecks(win, driver);
  await applyAndRecover(driver);
  await manualSwitch(driver);
  await settingsAndHeroes(driver);
  await run(async ({ $, click, wait, draw, labels, check }) => {
    await draw(5);
    await wait(() => $('.receipt.applied'));
    const original = labels().join();
    click('改用手動名單');
    await wait(() => $('.remove-player'));
    await draw(8);
    click('跟隨 LoL 大廳');
    await wait(() => $('.receipt.applied'), '手動抽籤覆蓋了原大廳的套用結果');
    check(labels().join() === original, '回到大廳時遺失原本分路');
  });
  assert.equal(fixture.writes.length, 3, '切換名單不可重新套用舊結果');
  await run(async ({ $, click, wait, button }) => {
    click('設定');
    await wait(() => $('dialog[open]'));
    click('一般', $('dialog[open]'));
    await wait(() => button('縮至系統匣'));
  });
  await run(async ({ openMenu }) => openMenu('#settings-panel [role=combobox]').then(() => true));
  await driver.capture('close-options.png');
  await driver.key('Escape');
  await run(async ({ $, select, check }) => {
    const picker = '#settings-panel [role=combobox]';
    await select(picker, 'quit');
    check($('.app-select[data-value=quit]'), '未變更關閉偏好');
    await select(picker, 'ask');
  });
  win.close();
  await run(async ({ $, wait }) => wait(() => $('.close-window-dialog[open]')));
  await driver.key('Escape');
  await run(async ({ $, wait, click }) => {
    await wait(() => !$('.close-window-dialog') && $('.settings-dialog[open]'));
    click('完成', $('.settings-dialog'));
  });
  win.close();
  await run(async ({ $, wait }) => wait(() => $('.close-window-dialog[open]')));
  await driver.capture('close-window.png');
  await run(({ $, click }) => {
    $('.close-window-dialog input').click();
    setTimeout(() => click('縮小到系統匣'), 50);
  });
  await once(win, 'closed');
  assert.ok(win.isDestroyed(), '未釋放視窗');
  app.emit('second-instance');
  const restored = BrowserWindow.getAllWindows()[0];
  await once(restored.webContents, 'did-finish-load');
  await uiDriver(restored, output).run(async ({ $, wait }) => wait(() => $('.receipt.applied'), '還原後未保留套用結果'));
  await uiDriver(restored, output).run(async ({ $, wait, click }) => {
    click('設定');
    await wait(() => $('#settings-general'));
    $('#settings-general').click();
    await wait(() => $('#settings-panel .app-select[data-value=tray]'), '未記住縮小到系統匣');
  });
  assert.deepEqual(errors, []);
  return {
    closeDialog: true, closePreferences: true, layouts, autoFollow: true, manualRoster: true, independentReceipts: true, completeIdsInNativePayload: true,
    changedRosterRequiresConfirmation: true, applyFailurePreservesResult: true,
    readFailurePreservesResult: true, offlineRecovery: true, trayRestores: true, settingsCrud: true,
    championDraw: true, offlineChampionRedraw: true, clipboardRetry: true,
    simulatedApplies: fixture.writes.length, simulatedDiscordSends: fixture.sends.length
  };
}

function checkHistoryContrast({ all, check, visible }) {
  const context = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
  function paint(color) {
    context.fillStyle = color;
    context.fillRect(0, 0, 1, 1);
  }
  function luminance() {
    const pixels = context.getImageData(0, 0, 1, 1).data;
    const [red, green, blue] = Array.from(pixels).map(value => {
      const channel = value / 255;
      return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * red + 0.7152 * green + 0.0722 * blue;
  }
  const chips = all('.known-chip').filter(visible);
  check(chips.length > 0, '未顯示歷史玩家');
  for (const chip of chips) {
    const layers = [];
    for (let node = chip; node; node = node.parentElement) layers.push(getComputedStyle(node).backgroundColor);
    paint('white');
    layers.reverse().forEach(paint);
    const background = luminance();
    paint(getComputedStyle(chip).color);
    const text = luminance();
    const ratio = (Math.max(text, background) + 0.05) / (Math.min(text, background) + 0.05);
    check(ratio >= 4.5, '歷史玩家文字對比不足 ' + ratio.toFixed(2));
  }
}

async function addManual({ $, cards, check, fill, wait }, name) {
  const field = $('#player-name');
  const count = cards().length;
  await fill('#player-name', name);
  field.form.requestSubmit();
  await wait(() => cards().length === count + 1, '手動新增玩家失敗');
  if (count < 4) {
    check(document.activeElement === $('#player-name') && !$('#player-name').value, '未保留連續輸入焦點');
  }
}

async function webSetup(win, { run, capture }) {
  await run(async ({ $, check, wait, theme }) => {
    await wait(() => $('#player-name'));
    check(!window.lolDesktop && !$('#open-sync-room,[aria-label="自動套用我的分路"]'), '網站版出現桌面功能');
    await theme('light');
  });
  await capture('empty.png');
  await run((_, list) => {
    localStorage.setItem('lolDrawStats', JSON.stringify({
      '咖啡凍#RED': { 打野: 2 }, '咖啡凍#BLUE': { 中路: 0.5 },
      海鹽蘇打: { 輔助: 1 }, 白玉糰子: { 上路: 2 }, 晚風: { 中路: 1 }
    }));
    localStorage.setItem('lolDiscordSync', JSON.stringify({
      schemaVersion: 2, enabled: false, activeDestinationId: list[0].id, destinations: list
    }));
  }, destinations);
  await win.loadURL(appUrl);
  await run(async ({ $, all, check, wait }) => {
    await wait(() => $('.known-chip'));
    check(all('.known-chip').length === 5, '歷史選人漏掉同名帳號');
    check(all('.known-chip').every(item => !item.textContent.includes('#')), '歷史選人顯示了 Riot ID 標籤');
    check(all('.known-chip').filter(item => item.textContent.includes('咖啡凍 · ')).length === 2, '同名玩家沒有分開標號');
  });
  for (const mode of ['dark', 'light']) {
    await run(async ({ theme }, value) => theme(value), mode);
    await run(checkHistoryContrast);
    await capture('history-' + mode + '.png');
  }
  await run(addManual, '狐小七');
  await run(async ({ $, check, cards, fill, wait }) => {
    await fill('#player-name', '狐小七');
    $('#player-name').form.requestSubmit();
    await wait(() => $('[data-notice-id="draw-error"]'));
    check(cards().length === 1, '重複名稱加入兩次');
  });
  await run(addManual, '檸檬糖');
  await run(async ({ $, click, check, cards, wait, select }) => {
    const history = $('.recent-players');
    if (!history.open) $('summary', history).click();
    click('咖啡凍 · 1', history);
    await wait(() => cards().length === 3);
    check($('[data-player-id="咖啡凍#RED"]'), '歷史選人沒有沿用原有帳號');
    check(!document.querySelector('[data-notice-id="draw-error"]'), '成功加入後仍保留輸入錯誤');
    if (history.open) $('summary', history).click();
    await select('.sync-role-picker [role=combobox]', '中路');
  });
}

async function webDiscord({ run }) {
  await run(async ({ $, check, openMenu, wait, press, select, click }, list) => {
    const trigger = $('.draw-discord-menu [role=combobox]');
    const menu = await openMenu(trigger);
    press('ArrowDown');
    press('ArrowDown');
    check(document.activeElement.dataset.value === list[1].id, '頻道鍵盤導覽順序錯誤');
    document.activeElement.click();
    await wait(() => !menu.isConnected && document.activeElement === trigger, '選完頻道沒有回到觸發按鈕');
    check(trigger.textContent.includes(list[1].label), '切換頻道失敗');
    const second = await openMenu(trigger);
    press('Escape');
    await wait(() => !second.isConnected && document.activeElement === trigger, 'Escape 沒有恢復焦點');
    await select(trigger, 'off');
    check(!JSON.parse(localStorage.getItem('lolDiscordSync')).enabled, '無法關閉自動傳送');
    await select(trigger, list[0].id);
    await select(trigger, 'manage');
    await wait(() => $('dialog[open] .discord-destination-trigger'));
    const settings = await openMenu('dialog[open] .discord-destination-trigger');
    press('Escape');
    await wait(() => !settings.isConnected);
    check($('dialog[open]'), '收起頻道選單時意外關閉設定視窗');
    click('關閉設定');
    await wait(() => !$('dialog[open]'));
  }, destinations);
  await run(async ({ $, all, check, wait, draw, click }, id) => {
    const fixture = window.testSite;
    fixture.failNext = true;
    await draw(6);
    const status = '[data-notice-id="discord-delivery"]';
    await wait(() => $(status + '.is-error'), '傳送失敗時未提供錯誤資訊');
    check(all('.table-role.is-secondary').length === 3, '未滿五人卻缺少副位');
    const stats = JSON.parse(localStorage.getItem('lolDrawStats'));
    check(!Object.hasOwn(stats, '咖啡凍') && Object.values(stats['咖啡凍#RED']).reduce((a, b) => a + b) === 3.5,
      '歷史抽籤產生另一筆無標籤紀錄或套用到錯誤帳號');
    check(all('.assignment-marker').length === 1, '手動主位標記不正確');
    const fixed = $('[data-player-id="狐小七"] .table-role .role-text');
    check(fixed?.textContent === '中路', '手動指定主位未保留');
    check(fixture.sent.length === 1 && fixture.sent[0].destination === id, '送到錯誤的頻道');
    check(!fixture.sent[0].message.allowed_mentions.parse.length, '不能啟用 Discord 提及');
    const before = localStorage.getItem('lolDrawStats');
    click('重送', $(status));
    await wait(() => $(status + '.is-sent'), '重送沒有回報成功');
    check(fixture.sent.length === 2 && JSON.stringify(fixture.sent[0]) === JSON.stringify(fixture.sent[1]), '重送內容或目的地改變');
    check(before === localStorage.getItem('lolDrawStats'), '重送訊息重複計入統計');
    $('.copy-results').click();
    await wait(() => fixture.copied);
    check(fixture.copied === fixture.sent[0].message.content, '複製結果與 Discord 訊息不相符');
  }, destinations[0].id);
}

async function keyboardAndFocus({ run, key }) {
  await run(async ({ $, wait, check, press }) => {
    const fixture = window.testSite;
    const before = fixture.sent.length;
    fixture.copied = '';
    $('.primary-draw').focus();
    press('c');
    await wait(() => fixture.copied, '按鈕聚焦時無法用 C 複製結果');
    check(!fixture.copied.includes('#RED') && !fixture.copied.includes('#BLUE'), '複製結果外洩帳號標籤');
    press('z');
    check(document.activeElement === $('#player-name'), 'Z 沒有聚焦可編輯的名單');
    press('x');
    check(!$('.sync-role-menu'), '輸入玩家名稱時誤開分路選單');
    $('.primary-draw').focus();
    press('x');
    await wait(() => $('.sync-role-menu'), '按鈕聚焦時無法用 X 設定主位');
    press('Escape');
    await wait(() => !$('.sync-role-menu'));
    check(fixture.sent.length === before, '鍵盤導覽誤觸抽籤');
  });
  await run(async ({ $, button, wait, check }) => {
    const trigger = button('設定');
    trigger.focus();
    trigger.click();
    await wait(() => $('.settings-dialog[open]'));
    check($('.settings-dialog').contains(document.activeElement), '設定開啟後焦點仍在背景');
  });
  await key('Tab');
  await run(({ $, check }) => {
    check(document.activeElement === $('.settings-nav [aria-selected="true"]'), 'Tab 未移入設定頁籤');
  });
  await key('Home');
  await run(async ({ $, wait, check, openMenu }) => {
    await wait(() => $('dialog[open] .discord-destination-trigger'), 'Home 未切換至 Discord 頁籤');
    check(document.activeElement === $('#settings-discord'), '設定選項切換後失焦');
    await openMenu('dialog[open] .discord-destination-trigger');
    check(document.activeElement.matches('[role=option]'), '下拉選單打開後未聚焦目前項目');
  });
  await key('Escape');
  await run(({ $, check }) => {
    check($('.settings-dialog[open]') && !$('.app-select-menu'), 'Esc 應先收起選單');
    check(document.activeElement === $('dialog[open] .discord-destination-trigger'), '選單收起後未回到觸發按鈕');
  });
  await key('Escape');
  await run(async ({ $, button, wait, check }) => {
    await wait(() => !$('dialog[open]'), 'Esc 沒有關閉設定');
    check(document.activeElement === button('設定'), 'Esc 關閉設定後未回到原按鈕');
  });
  await key('Tab', ['shift']);
  await run(({ button, check }) => {
    check(document.activeElement === button('切換深淺色模式'), 'Shift+Tab 無法回到主題按鈕');
  });
  for (const reverse of [false, true]) {
    await run(async ({ $, openMenu, settle }) => {
      const picker = $('.sync-role-picker [role=combobox]');
      picker.scrollIntoView({ block: 'center' });
      await settle();
      picker.focus();
      await openMenu(picker);
    });
    await key('Tab', reverse ? ['shift'] : []);
    await run(({ $, check, cards }, reverse) => {
      const expected = $('.remove-player', cards()[reverse ? 0 : 1]);
      check(!$('.sync-role-menu'), 'Tab 移出分路選單後未收起');
      check(document.activeElement === expected, (reverse ? 'Shift+Tab' : 'Tab') + ' 移出選單後焦點順序錯誤');
      document.activeElement.blur();
    }, reverse);
  }
}

async function mobileControls({ $, all, check, inside, pointAt, settle }) {
  await settle();
  const page = document.documentElement;
  check(page.scrollWidth <= page.clientWidth + 1, '手機網頁水平溢位 ' + page.scrollWidth + '/' + page.clientWidth);
  const controls = all('.primary-draw,.copy-results,.sync-role-picker [role=combobox],.remove-player,.draw-discord-menu [role=combobox]');
  check(controls.length === 9, '三人操作按鈕不完整');
  for (const control of controls) {
    control.scrollIntoView({ block: 'nearest' });
    check(inside(control), '窄視窗按鈕出界 ' + control.className);
    pointAt(control);
  }
  const input = $('#player-name');
  input.scrollIntoView({ block: 'nearest' });
  pointAt(input);
  window.scrollTo(0, 0);
}

async function webLayouts(driver) {
  const { run, capture, resize, clickAt } = driver;
  await resize(1120, 800);
  for (const mode of ['dark', 'light']) {
    await run(async ({ theme, checkIcons, wait, $ }, value) => {
      await theme(value);
      await checkIcons(6);
      await wait(() => !$('.copy-results[aria-label="已複製結果"]'));
    }, mode);
    await capture('website-results-' + mode + '.png');
  }
  await capture('secondary-results.png');
  await resize(320, 640);
  await capture('website-320.png');
  await run(mobileControls);
  await keyboardAndFocus(driver);
  await resize(390, 844);
  await run(mobileControls);
  await capture('website-mobile.png');
  await run(async ({ $, check, settle }) => {
    const history = $('.recent-players');
    if (!history.open) $('summary', history).click();
    history.scrollIntoView({ block: 'nearest' });
    await settle();
    check(document.documentElement.scrollWidth <= innerWidth + 1, '歷史玩家窄視窗水平溢位');
  });
  await run(checkHistoryContrast);
  await capture('history-mobile.png');
  const point = await run(async ({ $, pointAt, settle }) => {
    const remove = $('.roster-player-card .remove-player');
    remove.scrollIntoView({ block: 'center' });
    await settle();
    return pointAt(remove);
  });
  await clickAt(point);
  await run(async ({ $, wait, cards, check }) => {
    await wait(() => cards().length === 2, '無法點擊窄視窗移除按鈕');
    check(!$('.sync-role-menu,.copy-results,.has-result'), '刪除後意外開啟分路選單或保留舊結果');
  });
}

async function checkUnavailableStorage({ run, capture }, blocked) {
  await run(async ({ $, wait, check }, denied) => {
    await wait(() => $('#player-name'));
    if (denied) {
      let blocked = false;
      try { void window.localStorage; } catch { blocked = true; }
      check(blocked, '未成功模擬儲存權限拒絕');
    }
  }, blocked);
  await run(addManual, '茶茶');
  await run(async ({ $, draw, check, wait }, denied) => {
    await draw(2);
    await wait(() => $('[data-notice-id="history-warning"]')?.textContent.includes(denied ? '無法讀取瀏覽器統計' : '原有統計格式異常'));
    if (!denied) check(localStorage.getItem('lolDrawStats') === '損壞的測試資料', '損壞統計遭到覆寫');
  }, blocked);
  await capture(blocked ? 'storage-blocked.png' : 'storage-corrupt.png');
  await run(async ({ $, click, check, wait }, denied) => {
    click('設定');
    await wait(() => $('#settings-discord'));
    click('Discord', $('.settings-nav'));
    await wait(() => $('[data-notice-id="discord-settings-warning"]'));
    if (!denied) {
      click('重設 Discord 設定');
      await wait(() => $('.confirm-dialog[open]'));
      click('取消', $('.confirm-dialog'));
      await wait(() => !$('.confirm-dialog[open]'));
      check(localStorage.getItem('lolDiscordSync') === '損壞的測試資料', '取消重設時清除了原設定');
      click('重設 Discord 設定');
      await wait(() => $('.confirm-dialog[open]'));
      click('確認重設', $('.confirm-dialog'));
      await wait(() => $('#discord-webhook'));
      check(!localStorage.getItem('lolDiscordSync'), '無法重設損壞的 Discord 設定');
      check(localStorage.getItem('lolDrawStats') === '損壞的測試資料', '重設 Discord 破壞既有統計');
    }
  }, blocked);
}

async function websiteChecks() {
  const counts = {};
  for (const blocked of [false, true]) {
    const site = new BrowserWindow({
      show: false, width: 1040, height: 760, autoHideMenuBar: true,
      webPreferences: {
        preload: fileURLToPath(new URL('./ui-smoke-web.cjs', import.meta.url)),
        sandbox: true, contextIsolation: true, nodeIntegration: false,
        additionalArguments: blocked ? ['--deny-test-storage'] : []
      }
    });
    const driver = uiDriver(site, output);
    try {
      await site.loadURL(appUrl);
      site.show();
      if (!blocked) {
        await webSetup(site, driver);
        await webDiscord(driver);
        await webLayouts(driver);
        await driver.resize(1040, 760);
        await driver.run(async ({ $, draw, check, wait }) => {
          const saved = JSON.parse(localStorage.getItem('lolDiscordSync'));
          check(saved.enabled, '下一步應模擬其他分頁停用同步');
          localStorage.setItem('lolDiscordSync', JSON.stringify({ ...saved, enabled: false }));
          const count = window.testSite.sent.length;
          await draw(4);
          const status = '[data-notice-id="discord-delivery"]';
          await wait(() => $(status)?.textContent.includes('其他分頁'));
          check(!$(status + ' button') && window.testSite.sent.length === count, '分頁授權改變後仍可傳送或重送');
        });
        counts.simulatedDiscordSends = await driver.run(() => {
          localStorage.setItem('lolDrawStats', '損壞的測試資料');
          localStorage.setItem('lolDiscordSync', '損壞的測試資料');
          return window.testSite.sent.length;
        });
        await site.loadURL(appUrl);
      }
      await checkUnavailableStorage(driver, blocked);
      assert.deepEqual(driver.errors, []);
    } finally {
      site.destroy();
    }
  }
  return {
    ...counts, manualDraw: true, secondaryRoles: true, continuousEntry: true, historyContrast: true,
    retryPreservesResult: true, mobileWidths: [320, 390], mobileRemove: true, keyboardFocus: true,
    blockedStorage: true, corruptStorage: true, discordReset: true, staleDestinationBlocked: true
  };
}

const deadline = setTimeout(() => { console.error('UI 驗證逾時'); app.exit(1); }, 120000);
app.whenReady().then(async () => {
  isolateRequests();
  if (!BrowserWindow.getAllWindows().length) await once(app, 'browser-window-created');
  mockDiscord();
  const win = BrowserWindow.getAllWindows()[0];
  const driver = uiDriver(win, output);
  if (win.webContents.isLoading()) await once(win.webContents, 'did-finish-load');
  const desktop = await desktopChecks(win, driver);
  const website = await websiteChecks();
  assert.equal(externalRequests, 0, '測試出現未預期的網路請求，已攔截');
  const result = JSON.stringify({ desktop, website, blockedExternalRequests: externalRequests, blockedArtworkRequests }, null, 2);
  await writeFile(path.join(output, 'result.json'), result);
  console.log(result);
  clearTimeout(deadline);
  app.exit(0);
}).catch(error => {
  console.error(error.stack);
  clearTimeout(deadline);
  app.exit(1);
});
