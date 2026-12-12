// Two isolated production windows with synthetic local-client data only.
import { app, ipcMain, screen } from 'electron';
import { mkdirSync } from 'node:fs';
import { once } from 'node:events';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { validateSyncRoomUrl } from '../src/desktop/syncRoomClient.js';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const role = process.env.SYNC_ROOM_DEMO_ROLE;
const profile = path.resolve(process.env.SYNC_ROOM_DEMO_PROFILE || '');
const output = path.join(root, 'release', 'sync-room-demo');
const relative = path.relative(output, profile);
const url = new URL(validateSyncRoomUrl(process.env.SYNC_ROOM_DEMO_URL));
if (!['host', 'guest'].includes(role) || !relative || relative.startsWith('..') || path.isAbsolute(relative) ||
  !['/sync', '/rooms'].includes(url.pathname.replace(/\/$/, ''))) {
  throw new Error('請透過 npm run room:demo 啟動隔離測試 App');
}
mkdirSync(profile, { recursive: true });
app.setPath('userData', profile);
app.disableHardwareAcceleration();
console.log(`啟動隔離視窗 ${role}`);

const names = ['測試主持人#DEMO', '測試朋友#DEMO', '測試隊友#DEMO1', '測試隊友#DEMO2', '測試隊友丙#DEMO'];
const firstPositions = ['TOP', 'JUNGLE', 'MIDDLE', 'FILL', 'UNSELECTED'];
const ownIndex = role === 'host' ? 0 : 1;
const ownId = 'demo-' + ownIndex;
const localRoom = { queueId: 420, mapId: 11, isCustom: false, localPlayerId: ownId };
process.on('message', message => { if (message?.type === 'shutdown') app.quit(); });
process.on('disconnect', () => app.quit());

const windowReady = once(app, 'browser-window-created');
const { configureLobbyFixture } = await import('../src/desktop/main.js');
configureLobbyFixture({
  read: () => ({ ok: true, lobby: {
    ...localRoom, fetchedAt: new Date().toISOString(),
    players: names.map((name, index) => ({
      name, id: 'demo-' + index, isLeader: index === 0, firstPosition: firstPositions[index], secondPosition: 'UNSELECTED'
    }))
  } }),
  apply(results, expectedName, resultId, expectedPlayerId) {
    const own = results.find(player => player.name === expectedName);
    if (!own || expectedName !== names[ownIndex] || expectedPlayerId !== ownId) {
      return { ok: false, message: '模擬大廳帳號或結果不符' };
    }
    firstPositions[ownIndex] = { 上路: 'TOP', 打野: 'JUNGLE', 中路: 'MIDDLE', 下路: 'BOTTOM', 輔助: 'UTILITY' }[own.main];
    console.log(`[${role}] 模擬套用分路 ${resultId || '本機'}`);
    return { ok: true, simulated: true };
  }
});

// These functions run in the isolated renderer. Only use the public bridge and
// real UI controls. The two profiles never share settings or connect on startup.
async function seedProfile(host) {
  const api = window.lolDesktop;
  for (let i = 0; i < 200 && !document.querySelector('#open-sync-room'); i++) {
    await new Promise(resolve => setTimeout(resolve, 50));
  }
  if (!document.querySelector('#open-sync-room')) throw new Error('測試設定初始化失敗');
  const preferences = await api.saveDataPreferences({ autoApplyRoles: true });
  if (!preferences.ok) throw new Error('無法預填模擬套用開關');
  if (host) {
    const result = await api.changeDataDiscord('configure', {
      label: '本機模擬頻道', webhookUrl: 'https://discord.com/api/webhooks/123456789012345678/synthetic_test_only'
    });
    if (!result.ok || result.value.discord.enabled) throw new Error('模擬頻道預填失敗');
  }
}

async function openRoomDialog(service, action) {
  async function waitFor(check, message) {
    for (let i = 0; i < 200; i++) {
      const value = check();
      if (value) return value;
      await new Promise(resolve => setTimeout(resolve, 50));
    }
    throw new Error(message);
  }
  const entry = await waitFor(() => document.querySelectorAll('.roster-player-card').length === 5 &&
    document.querySelector('#open-sync-room:not(:disabled)'), '找不到好友同步入口或合成大廳');
  entry.click();
  const dialog = await waitFor(() => document.querySelector('dialog.sync-connect-dialog[open]'), '無法開啟好友同步');
  const input = dialog.querySelector('#sync-server-url');
  if (!input) throw new Error('找不到同步服務位址');
  if (input.value !== service) {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, service);
    input.dispatchEvent(new Event('input', { bubbles: true }));
  }
  const button = await waitFor(() => [...dialog.querySelectorAll('.pair-actions button:not(:disabled)')]
    .find(item => item.textContent.trim() === action), '找不到' + action);
  if (input.value !== service || !dialog.querySelector('[role="switch"][aria-checked="true"]')) {
    throw new Error('好友同步測試欄位預填失敗');
  }
  button.focus();
}

async function launch() {
  const [, window] = await windowReady;
  ipcMain.removeHandler('data:discord-send');
  ipcMain.handle('data:discord-send', (event, results) => {
    if (event.sender !== window.webContents || role !== 'host') return { ok: false, message: '只有主持人傳送結果' };
    console.log(`[${role}] 模擬 Discord 傳送 ${results.length} 位玩家的分路`);
    return { ok: true, value: '12345' };
  });
  const title = `好友同步測試 — ${role === 'host' ? '主持人' : '加入者'}`;
  window.on('page-title-updated', event => event.preventDefault());
  window.setTitle(title);
  const { x, y, width, height } = screen.getPrimaryDisplay().workArea;
  const windowWidth = Math.min(1040, Math.max(760, Math.floor(width / 2)));
  window.setBounds({
    x: role === 'host' ? x : x + Math.max(0, width - windowWidth),
    y, width: windowWidth, height: Math.min(760, height)
  });
  const contents = window.webContents;
  if (!contents.getURL() || contents.isLoading()) await once(contents, 'did-finish-load');
  await contents.executeJavaScript(`(${seedProfile})(${role === 'host'})`);
  const ready = once(contents, 'did-finish-load');
  contents.reload();
  await ready;
  const action = role === 'host' ? '建立房間' : '加入目前隊伍';
  await contents.executeJavaScript(`(${openRoomDialog})(${JSON.stringify(url.href)}, ${JSON.stringify(action)})`);
  window.show();
  process.send?.({ type: 'ready' });
}

// Electron emits ready after the ESM entry has finished evaluating.
void launch().catch(error => {
  process.send?.({ type: 'failed', message: error.message });
  console.error(error.message);
  app.exit(1);
});
