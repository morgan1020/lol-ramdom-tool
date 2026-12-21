// One Electron process per participant. Only the test controller talks to this
// script. Both sides load the production main process, preload and renderer.
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { sandboxLobby } from './room-sandbox/lcu.js';
import { mkdirSync, readFileSync, existsSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { app, ipcMain, session, dialog, BrowserWindow } from 'electron';
import { uiDriver } from './ui-smoke-driver.js';
import { validateSyncRoomUrl } from '../src/desktop/syncRoomClient.js';
import { sandboxSeats } from './room-sandbox/seats.js';

const { ROOM_SMOKE_ROLE: role, ROOM_SMOKE_RUN: run, LOL_ROOM_SERVICE_URL: endpoint } = process.env;
const service = new URL(validateSyncRoomUrl(endpoint));
const sandbox = /^seat[0-4]$/.test(role);
const cloud = sandbox && /^[a-f0-9]{12}$/.test(process.env.SANDBOX_TAG) &&
  service.protocol === 'wss:' && service.pathname === '/rooms';
const local = service.protocol === 'ws:' && service.hostname === '127.0.0.1' && service.port &&
  ['/sync', '/rooms'].includes(service.pathname);
assert.ok(process.send && (sandbox || ['host', 'guest'].includes(role)) && /^\d+-\d+$/.test(run) &&
  (local || cloud), '無效的測試服務或啟動參數');
const root = fileURLToPath(new URL('../', import.meta.url));
const output = path.join(root, 'release', sandbox ? 'room-sandbox' : service.pathname === '/rooms' ? 'sync-room-cloud-ui-smoke' : 'sync-room-ui-smoke');
const profile = path.join(output, cloud ? 'cloud' : '.', run, role);
mkdirSync(profile, { recursive: true });
app.setPath('userData', profile);
app.setPath('sessionData', profile);
app.disableHardwareAcceleration();
process.once('disconnect', () => app.quit());

// Restrict the native room transport to this run's selected server. Keep the
// native socket so disconnect/resume exercises the real client and protocol.
const sockets = new Set();
let group;
const nativeFetch = globalThis.fetch;
globalThis.fetch = (url, options) => {
  const target = new URL(url);
  assert.equal(target.origin, (cloud ? 'https://' : 'http://') + service.host);
  assert.equal(target.pathname, service.pathname + '/lookup');
  return nativeFetch(url, { ...options, redirect: 'error' });
};
globalThis.WebSocket = class extends globalThis.WebSocket {
  constructor(url, ...args) {
    assert.equal(new URL(url).origin, service.origin);
    if (cloud) assert.match(new URL(url).pathname, /^\/rooms\/[A-F0-9]{10}$/);
    super(url, ...args);
    sockets.add(this);
    this.addEventListener('message', event => {
      const { room } = JSON.parse(event.data);
      if (room?.protocol === 2) group = { id: room.roomId, online: room.members?.filter(m => m.connected).length };
    });
    this.addEventListener('close', () => sockets.delete(this));
  }
  send(message) {
    if (fixture.failReceipt && JSON.parse(message).type === 'report-apply') {
      fixture.failReceipt = false;
      throw new Error('模擬本輪狀態回報中斷');
    }
    return super.send(message);
  }
};
let blockedRequests = 0;
app.once('ready', () => {
  session.defaultSession.webRequest.onBeforeRequest({ urls: ['http://*/*', 'https://*/*'] }, (_, reply) => {
    blockedRequests++;
    reply({ cancel: true });
  });
});

const names = sandbox ? sandboxSeats(process.env.SANDBOX_TAG) : ['房主#TW1', '隊友#TW2', '小石#TW3', '小葉#TW4', '小草#TW5', '新朋友#TW6'];
const own = sandbox ? Number(role.at(-1)) : role === 'host' ? 0 : 1;
const fixture = { changed: false, offline: false, failApply: false, holdDiscord: false };
if (sandbox) fixture.roster = process.env.SANDBOX_ROSTER.split(',').map(Number);
const writes = [];
const sends = [];
const notices = [];
let delivery;
let heldRead;
const windowReady = once(app, 'browser-window-created');
const { configureLobbyFixture } = await import('../src/desktop/main.js');
async function beforeRead() {
  if (heldRead) {
    heldRead.started = true;
    await heldRead.promise;
  }
}
const diagnosticFile = path.join(profile, 'data', 'diagnostics.jsonl');
configureLobbyFixture(sandbox ? sandboxLobby({ names, own, fixture, attempts: writes, beforeRead }) : {
  notify(body) { notices.push(body); },
  async send(url, results) {
    assert.ok(url.endsWith('/synthetic_test_only'));
    sends.push({ results, destinationId: url.split('/').at(-2) });
    if (fixture.holdDiscord) {
      delivery = Promise.withResolvers();
      const response = await delivery.promise;
      if (!response.ok) throw new Error(response.message);
    }
  },
  async read() {
    if (fixture.offline) return { ok: false, message: '模擬大廳離線' };
    const players = [0, 1, 2, 3, fixture.changed ? 5 : 4].map(index => ({
      id: 'fixture-' + index, name: names[index], isLeader: index === 0,
      firstPosition: 'FILL', secondPosition: 'UNSELECTED'
    }));
    return { ok: true, lobby: {
      partyId: fixture.partyId ?? 'abcd1234-1234-4444-aaaa-111111111111', players, localPlayerId: 'fixture-' + own, mapId: 11, queueId: 420, isCustom: false, fetchedAt: new Date().toISOString()
    } };
  },
  apply(results, name, resultId, playerId) {
    const { main } = results.find(row => row.name === name) ?? {};
    writes.push({ name, playerId, resultId, main });
    if (!main || name !== names[own] || playerId !== 'fixture-' + own || fixture.failApply) {
      return { ok: false, message: '模擬客戶端無法套用分路' };
    }
    return { ok: true, simulated: true };
  }
});

async function launch() {
  let [, win] = await windowReady;
  dialog.showMessageBox = async () => ({ response: 0, checkboxChecked: false });
  if (sandbox) {
    win.hide();
    win.on('page-title-updated', event => event.preventDefault());
    win.setTitle('沙盒 · ' + names[own]);
    win.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
  }
  let driver = uiDriver(win, output);
  ipcMain.removeHandler('data:discord-send');
  ipcMain.handle('data:discord-send', async (event, results, destinationId) => {
    assert.equal(event.sender, win.webContents);
    sends.push({ results, destinationId });
    if (fixture.holdDiscord) {
      delivery = Promise.withResolvers();
      return delivery.promise;
    }
    return { ok: true, value: String(sends.length) };
  });

  async function initialize() {
    await driver.run(async ({ $, cards, wait, check }, serviceUrl, size) => {
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true, value: { writeText: async value => { window.testClipboard = value; } }
      });
      await wait(() => cards().length === size && ($('#open-sync-room:not(:disabled)') || $('.sync-room-panel')),
        '隔離 App 沒有完整大廳', 15000);
      const { state } = await window.lolDesktop.syncRoom.getState();
      check(state.defaultServiceUrl === serviceUrl, '測試同步服務位址錯誤');
      check(state.trustAvailable, '系統加密無法使用，無法測試裝置信任');
    }, endpoint, fixture.roster?.length ?? 5);
  }
  let contents = win.webContents;
  if (!contents.getURL() || contents.isLoading()) await once(contents, 'did-finish-load');
  await initialize();

  async function handle({ action, args }) {
    switch (action) {
      case 'draw-with-change': {
        assert.ok(sandbox && own === 0 && !heldRead);
        // Delay the simulated client response until the production UI is
        // actually checking the team for this draw. Never delay real LCU IPC.
        heldRead = Promise.withResolvers();
        try {
          await driver.run(async ({ $, wait, check }) => {
            const draw = $('.sync-room-panel .primary-draw:enabled');
            check(draw, '主持人目前無法抽籤');
            draw.click();
            await wait(() => $('.sync-room-panel[aria-busy=true]'), '沒有開始抽籤');
          });
          assert.ok(heldRead.started, '抽籤未發出大廳讀取');
          fixture.roster = args[0];
        } finally {
          heldRead.resolve();
          heldRead = null;
        }
        return;
      }
      case 'show': win.show(); win.focus(); return;
      case 'hide': win.hide(); return;
      case 'run': return driver.run(...args);
      case 'resize': return driver.resize(...args);
      case 'capture': {
        assert.match(args[0], /^[a-z0-9-]+\.png$/);
        return driver.capture(args[0]);
      }
      case 'fixture': Object.assign(fixture, args[0]); return;
      case 'visible': return (!win.isDestroyed() && win.isVisible());
      case 'crash': contents.forcefullyCrashRenderer(); return;
      case 'metrics': return { group, writes, sends, notices, windows: BrowserWindow.getAllWindows().length, blockedRequests,
        diagnostics: sandbox && existsSync(diagnosticFile) ? readFileSync(diagnosticFile, 'utf8').trim().split('\n').map(JSON.parse) : [], errors: driver.errors, visible: (!win.isDestroyed() && win.isVisible()) };
      case 'fail-delivery':
        assert.ok(delivery, '沒有待回覆的模擬 Discord 傳送');
        fixture.holdDiscord = false;
        delivery.resolve({ ok: false, message: '模擬傳送失敗' });
        delivery = null;
        return;
      case 'disconnect': {
        const open = [...sockets].filter(socket => socket.readyState === 1);
        assert.equal(open.length, 1);
        open[0].close();
        return;
      }
      case 'reload': {
        const loaded = once(contents, 'did-finish-load');
        contents.reload();
        await loaded;
        return initialize();
      }
      // Restore Electron's normal throttling for the tray scenario.
      case 'background': contents.setBackgroundThrottling(true); return;
      case 'restore': {
        app.emit('second-instance');
        win = BrowserWindow.getAllWindows()[0];
        contents = win.webContents;
        driver = uiDriver(win, output);
        await once(contents, 'did-finish-load');
        await initialize();
        return;
      }
      default: throw new Error('未知的測試操作');
    }
  }

  process.on('message', async request => {
    if (request.action === 'shutdown') return app.quit();
    try {
      if (request.action === 'close-window') {
        win.close();
        return await driver.run(async ({ $, wait, click }) => {
          await wait(() => $('.close-window-dialog[open]'));
          setTimeout(() => click('完全結束', $('.close-window-dialog')), 30);
        });
      }
      const value = await handle(request);
      process.send({ id: request.id, value });
    } catch (error) {
      process.send({ id: request.id, error: error.message });
    }
  });
  process.send({ id: 0 });
}

// Finish evaluating the ESM entry before Electron emits its ready event.
void launch().catch(error => {
  console.error(role, error.message);
  app.exit(1);
});
