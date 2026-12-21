import { app, BrowserWindow } from 'electron';
import { once } from 'node:events';
import { writeFileSync, existsSync } from 'node:fs';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { createSyncRoomServer } from '../server/syncRoomServer.js';

const dir = process.env.V2_TEST_PROFILE;
const old = process.env.V2_BASE === '1';
app.setPath('userData', dir);
app.setPath('sessionData', dir);
delete process.env.LOL_ROOM_SERVICE_URL;
const signal = (key, value) => writeFileSync(join(dir, key), JSON.stringify(value));
function fail(error) { signal('failed', String(error.stack || error)); app.exit(1); }
process.on('unhandledRejection', fail);
process.on('uncaughtException', fail);
setTimeout(() => fail(Error('timeout')), 240000).unref();
let win;
const started = performance.now();
const names = [1,2,3,4,5].map(i => 'Demo' + i + '#TW');
let mode = 'lobby';
async function wait(check) {
  for (let i = 0; i < 600; i++) {
    if (await check()) return;
    await sleep(30);
  }
  throw Error(String(check));
}
const js = source => win.webContents.executeJavaScript(source);
async function stage(name, extra = {}) {
  signal(name, { windows: BrowserWindow.getAllWindows().length, ...extra });
  await wait(() => existsSync(join(dir, name + '.go')));
}
async function ready() {
  if (win.webContents.isLoading() || !win.webContents.getURL()) await once(win.webContents, 'did-finish-load');
  await wait(() => js("document.querySelectorAll('.roster-player-card').length === 5"));
}
async function drop() {
  const renderer = win.webContents.getOSProcessId();
  await js("setTimeout(() => window.lolDesktop.minimizeToTray(), 5); true");
  await wait(() => win.isDestroyed() || !win.isVisible());
  if (win.isDestroyed() === old) throw Error('tray');
  return renderer;
}
async function restore() {
  const start = performance.now();
  app.emit('second-instance');
  win = BrowserWindow.getAllWindows()[0];
  await ready();
  await wait(() => win.isVisible());
  const cards = await js("Array.from(document.querySelectorAll('.roster-player-card.has-result'), c => c.textContent)");
  if (JSON.stringify(cards) !== original) throw Error('result lost');
  return performance.now() - start;
}
let original;
async function run() {
  const first = once(app, 'browser-window-created');
  const main = await import(old ? '../release/v2/base/src/desktop/main.js' : '../src/desktop/main.js');
  main.configureLobbyFixture({
    read: async () => mode === 'lobby' ? { ok: true, lobby: {
      players: names.map((name, index) => ({ name, id: 'demo' + index, isLeader: !index })),
      localPlayerId: 'demo0', mapId: 11, queueId: 420, isCustom: false
    } } : { ok: false, message: mode }
  });
  [, win] = await first;
  await ready();
  await stage('startup', { ms: performance.now() - started });
  await stage('idle');
  await js("document.querySelector('.primary-draw:enabled').click()");
  await wait(() => js("document.querySelectorAll('.roster-player-card.has-result').length === 5"));
  original = JSON.stringify(await js("Array.from(document.querySelectorAll('.roster-player-card.has-result'), c => c.textContent)"));
  await stage('draw');
  await stage('tray', { renderer: await drop() });
  await stage('restore', { ms: await restore() });
  const server = await createSyncRoomServer({ port: 0 });
  const connect = await js('window.lolDesktop.syncRoom.connect(' + JSON.stringify({ action:'create', url:server.url, name:names[0] }) + ')');
  if (!connect.ok) throw Error('connect');
  await js('window.lolDesktop.syncRoom.command(' + JSON.stringify({type:'sync-lobby', names}) + ')');
  await stage('sync');
  await js("window.lolDesktop.syncRoom.command({type:'leave'})");
  await server.close();
  await wait(() => js("document.querySelectorAll('.roster-player-card.has-result').length === 5"));
  for (const state of ['game', 'offline', 'lobby']) {
    mode = state;
    await js('window.lolDesktop.setLobbyFollow(false)');
    await js('window.lolDesktop.setLobbyFollow(true)');
    await sleep(200);
    if (state !== 'lobby') await stage(state);
  }
  const times = [];
  for (let i=1; i<=20; i++) {
    const renderer = await drop();
    await stage('cycle'+i, { renderer });
    times.push(await restore());
  }
  await stage('end', { times });
  app.quit();
}
run().catch(fail);
