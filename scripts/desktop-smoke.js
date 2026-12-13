// Isolated desktop smoke check. Never loads the user's saved Discord settings.
import { app, BrowserWindow } from 'electron';
import path from 'node:path';
import { writeFile } from 'node:fs/promises';
import { mkdirSync } from 'node:fs';
import { once } from 'node:events';
import '../src/desktop/main.js';
import { discoverConnection, preferenceEndpoint, requestClient } from '../src/desktop/lcu.js';

const output = path.resolve('release/smoke');
mkdirSync(output, { recursive: true });
app.setPath('userData', path.join(output, `profile-${Date.now()}`));
app.disableHardwareAcceleration();
app.whenReady().then(async () => {
const deadline = setTimeout(async () => {
  console.error('Desktop smoke timed out');
  try { await restorePreferences(); } catch (error) { console.error(error.message); }
  app.exit(1);
}, 90000);
const liveApply = process.argv.includes('--apply-roles');
const requireLobby = process.argv.includes('--require-lobby');
let baseline;
let writtenPreferences;

async function restorePreferences() {
  if (!baseline) return;
  const lobby = await requestClient(baseline.connection, '/lol-lobby/v2/lobby');
  const current = lobby.localMember;
  if (current?.puuid !== baseline.id || lobby.gameConfig?.queueId !== baseline.queueId || await requestClient(baseline.connection, '/lol-gameflow/v1/gameflow-phase') !== 'Lobby') {
    throw new Error('Cannot restore preferences: account, queue or phase changed; inspect client manually');
  }
  const actual = { firstPreference: current.firstPositionPreference, secondPreference: current.secondPositionPreference };
  if (JSON.stringify(actual) === JSON.stringify(baseline.preferences)) return;
  if (!writtenPreferences || JSON.stringify(actual) !== JSON.stringify(writtenPreferences)) throw new Error('Preferences changed independently; refusing to overwrite them');
  const body = baseline.fullTeam ? { firstPreference: baseline.preferences.firstPreference } : baseline.preferences;
  await requestClient(baseline.connection, preferenceEndpoint, { method: 'PUT', body });
  const restored = await requestClient(baseline.connection, '/lol-lobby/v2/lobby');
  if (restored.localMember.firstPositionPreference !== baseline.preferences.firstPreference || restored.localMember.secondPositionPreference !== baseline.preferences.secondPreference) throw new Error('Preference restore verification failed');
  console.log('Original client preferences restored and verified');
}

try {
  if (requireLobby && liveApply) throw new Error('--require-lobby 僅供唯讀驗收，不能搭配 --apply-roles');
  if (!BrowserWindow.getAllWindows().length) await once(app, 'browser-window-created');
  const window = BrowserWindow.getAllWindows()[0];
  if (!window) throw new Error('Desktop window missing');
  const errors = [];
  window.webContents.on('console-message', (event) => {
    if (event.level === 'error') errors.push(event.message);
  });
  if (window.webContents.isLoading()) await once(window.webContents, 'did-finish-load');
  if (liveApply) {
    if (process.argv.includes('--no-lcu')) throw new Error('Cannot use --apply-roles with --no-lcu');
    const connection = await discoverConnection();
    const lobby = await requestClient(connection, '/lol-lobby/v2/lobby');
    const own = await requestClient(connection, '/lol-summoner/v1/current-summoner');
    const fullTeam = lobby.members.filter(member => !member.isBot && !member.isSpectator).length === 5;
    const preferences = { firstPreference: lobby.localMember.firstPositionPreference, secondPreference: lobby.localMember.secondPositionPreference };
    const restorable = ['TOP', 'JUNGLE', 'MIDDLE', 'BOTTOM', 'UTILITY', 'FILL', 'UNSELECTED'];
    if (!own.puuid || own.puuid !== lobby.localMember.puuid || !restorable.includes(preferences.firstPreference) ||
      (!fullTeam && !restorable.includes(preferences.secondPreference))) throw new Error('Cannot safely restore the current account or preferences');
    baseline = { connection, fullTeam, id: own.puuid, name: own.gameName + '#' + own.tagLine, queueId: lobby.gameConfig.queueId, preferences };
    await writeFile(path.join(output, 'original-preferences.json'), JSON.stringify({ firstPreference: baseline.preferences.firstPreference, secondPreference: baseline.preferences.secondPreference }, null, 2));
  }
  const check = await window.webContents.executeJavaScript(`(async () => {
    const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
    for (let i = 0; i < 200; i++) {
      const candidate = document.querySelector('.solo-draw-workspace');
      const reading = candidate?.querySelector('.first-task p')?.textContent.startsWith('正在讀取');
      if (candidate?.getAttribute('aria-busy') === 'false' && !reading && candidate.querySelector('.player-label, .first-task p, [role="alert"]')) break;
      await sleep(100);
    }
    const panel = document.querySelector('.solo-draw-workspace');
    if (!panel || typeof window.lolDesktop?.readLobby !== 'function') throw new Error('Desktop bridge or panel missing');
    const playerCount = panel.querySelectorAll('.player-label').length;
    const error = panel.querySelector('[role="alert"], .first-task p')?.textContent || '';
    if (${requireLobby} && !playerCount) throw new Error('未讀到 LoL 組隊大廳，請登入並建立隊伍，停在尚未排隊的畫面再重試。' + error);
    if (!playerCount && (!error || error.startsWith('正在讀取') || ${liveApply})) throw new Error('Client read did not settle');
    let drawn = false;
    let appliedMessage = '';
    let applySucceeded = false;
    let ownDraw = [];
    if (playerCount) {
      const applyToggle = panel.querySelector('[aria-label="自動套用我的分路"]');
      if (!applyToggle || applyToggle.getAttribute('aria-checked') === 'true') throw new Error('Auto-apply must default to off in a fresh profile');
      if (${liveApply}) {
        applyToggle.click();
        for (let i = 0; i < 100 && applyToggle.getAttribute('aria-checked') !== 'true'; i++) await sleep(50);
        if (applyToggle.getAttribute('aria-checked') !== 'true' || ((playerCount === 5) !== ${Boolean(baseline?.fullTeam)}) ||
            panel.querySelector('.is-own-result')?.dataset.playerId !== ${JSON.stringify(baseline?.name || '')}) {
          throw new Error('Account or auto-apply setting changed');
        }
      }
      const draw = panel.querySelector('.primary-draw:not(:disabled)');
      if (!draw) throw new Error('Draw not available');
      draw.click();
      for (let i = 0; i < 250; i++) {
        if (panel.querySelector('[data-notice-id="draw-error"]')) break;
        if (panel.getAttribute('aria-busy') === 'false' && panel.querySelector('.has-result')) break;
        await sleep(100);
      }
      drawn = panel.querySelectorAll('.roster-card-grid .has-result').length === playerCount;
      if (!drawn) throw new Error(panel.querySelector('[data-notice-id="draw-error"]')?.textContent || 'Draw did not complete');
      if (${requireLobby}) {
        const cards = [...panel.querySelectorAll('.roster-player-card.has-result')];
        const mains = cards.map(card => card.querySelector('.table-role:not(.is-secondary) .role-text')?.textContent);
        if (playerCount > 5 || !mains.every(Boolean) || new Set(mains).size !== playerCount ||
            panel.querySelectorAll('.has-result.is-own-result').length !== 1) throw new Error('無法核對本人與全隊主位');
        for (const [index, card] of cards.entries()) {
          const sub = card.querySelectorAll('.is-secondary .role-text');
          if (sub.length !== (playerCount < 5 ? 1 : 0) || (sub.length && (!sub[0].textContent || sub[0].textContent === mains[index]))) {
            throw new Error('副位數量或內容不正確');
          }
        }
      }
      if (${liveApply}) {
        appliedMessage = panel.querySelector('[data-notice-id="apply-roles"]')?.textContent || '';
        const ownCard = panel.querySelector('.is-own-result');
        applySucceeded = Boolean(ownCard?.querySelector('.receipt.applied'));
        ownDraw = [...(ownCard?.querySelectorAll('.table-role .role-text') || [])].map(role => role.textContent);
      }
    }
    return { bridge: true, playerCount, error, drawn, appliedMessage, applySucceeded, ownDraw, nodeExposed: typeof window.require !== 'undefined' };
  })()`);
  if (liveApply && check.drawn) {
    const roles = { 上路: 'TOP', 打野: 'JUNGLE', 中路: 'MIDDLE', 下路: 'BOTTOM', 輔助: 'UTILITY' };
    writtenPreferences = { firstPreference: roles[check.ownDraw[0]], secondPreference: roles[check.ownDraw[1]] || baseline.preferences.secondPreference };
    const actual = await requestClient(baseline.connection, '/lol-lobby/v2/lobby');
    check.appliedPreferences = writtenPreferences;
    if (!check.applySucceeded) throw new Error(check.appliedMessage || 'Auto-apply did not succeed');
    if (actual.localMember.firstPositionPreference !== writtenPreferences.firstPreference || actual.localMember.secondPositionPreference !== writtenPreferences.secondPreference) throw new Error('Client preferences do not match the drawn roles');
  }
  if (check.nodeExposed) throw new Error('Node unexpectedly exposed to renderer');
  if (errors.length) throw new Error(errors.join('\n'));
  if (requireLobby) {
    console.log('LoL 大廳唯讀驗收通過，' + check.playerCount + ' 人，已核對本人與分路結果。未寫入遊戲或傳送 Discord。');
    clearTimeout(deadline);
    app.exit(0);
    return;
  }
  // The same production assets also work with no desktop bridge (the website runtime).
  const webWindow = new BrowserWindow({ show: false, webPreferences: { sandbox: true, contextIsolation: true, nodeIntegration: false } });
  await webWindow.loadURL('lol-draw://app/');
  const website = await webWindow.webContents.executeJavaScript(`(async () => {
    const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
    for (let i = 0; i < 50 && !document.querySelector('#player-name'); i++) await sleep(100);
    if (window.lolDesktop || document.querySelector('#open-sync-room, [aria-label="自動套用我的分路"]')) throw new Error('Desktop controls leaked into website');
    const input = document.querySelector('#player-name');
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, '網站測試玩家');
    input.dispatchEvent(new Event('input', { bubbles: true }));
    await sleep(50);
    input.form.requestSubmit();
    await sleep(50);
    document.querySelector('.primary-draw').click();
    for (let i = 0; i < 50 && !document.querySelector('.has-result'); i++) await sleep(100);
    if (document.querySelectorAll('.table-role').length !== 2) throw new Error('Website manual draw failed');
    return { desktopControls: false, manualDraw: true };
  })()`);
  check.website = website;
  webWindow.destroy();
  console.log(JSON.stringify(check));
  await writeFile(path.join(output, 'result.json'), JSON.stringify(check, null, 2));
  window.show();
  window.focus();
  window.webContents.invalidate();
  await new Promise((resolve) => setTimeout(resolve, 500));
  const screenshot = await window.webContents.capturePage();
  await writeFile(path.join(output, 'desktop.png'), screenshot.toPNG());
  await restorePreferences();
  clearTimeout(deadline);
  app.exit(0);
} catch (error) {
  try { await restorePreferences(); }
  catch (restoreError) { console.error(restoreError.message); }
  console.error(error.stack || error.message);
  clearTimeout(deadline);
  app.exit(1);
}
});
