import { app, BrowserWindow, ipcMain, net, protocol, session, shell, safeStorage, dialog, Menu, Tray, Notification, powerMonitor } from 'electron';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import manifest from '../../package.json' with { type: 'json' };
import { appUrl, resolveAsset } from './appProtocol.js';
import { createDiagnostics } from './diagnostics.js';
import { clientAccess, createLobbySource, registerLobbyIpc } from './lobbyIpc.js';
import { createAppTray } from './windowTray.js';
import { bindAppShutdown } from './syncRoomLifecycle.js';
import { DesktopDataStore } from './dataStore.js';
import { registerDataIpc } from './dataIpc.js';
import { createSystemEncryption } from './encryption.js';
import { registerSyncRoomIpc } from './syncRoomIpc.js';
import { createBackground } from './background.js';
let shutdown;
let background;

const directory = path.dirname(fileURLToPath(import.meta.url));
const assetRoot = path.resolve(directory, '../../dist');
const icon = path.join(assetRoot, 'favicon-dice.png');
const access = clientAccess({ projectRoot: path.resolve(directory, '../..'), isPackaged: app.isPackaged, argv: process.argv });
const csp = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: https://ddragon.leagueoflegends.com; connect-src 'self' https://ddragon.leagueoflegends.com; object-src 'none'; base-uri 'none'; frame-src 'none'; form-action 'none'";
let mainWindow;
let windowTray;
let lobby;
let fixture;
let syncRoom;

// Test launchers configure this in the main process before app.whenReady().
export function configureLobbyFixture(value) {
  if (lobby || !value || typeof value.read !== 'function') throw new Error('請在啟動視窗前設定模擬大廳');
  fixture = value;
}

function isAppSender(event) {
  return mainWindow && event.sender === mainWindow.webContents && event.senderFrame === mainWindow.webContents.mainFrame && event.senderFrame.url === appUrl;
}

protocol.registerSchemesAsPrivileged([{ scheme: 'lol-draw', privileges: { standard: true, secure: true, supportFetchAPI: true, corsEnabled: true } }]);

function createWindow(bounds) {
  mainWindow = new BrowserWindow({
    title: '英雄聯盟抽籤工具', width: 1040, height: 760, minWidth: 760, minHeight: 640,
    autoHideMenuBar: true, backgroundColor: '#f4f5f7',
    icon, ...bounds, show: false,
    webPreferences: { preload: path.join(directory, 'preload.cjs'), contextIsolation: true, nodeIntegration: false, sandbox: true }
  });
  const win = mainWindow;
  win.once('ready-to-show', () => { if (!win.isDestroyed() && !shutdown?.exiting) win.show(); });
  win.on('close', event => {
    if (!shutdown?.exiting) {
      event.preventDefault();
      void windowTray.close(win);
    }
  });
  win.webContents.on('render-process-gone', () => {
    if (!shutdown?.exiting && !win.isDestroyed()) windowTray.minimize();
  });
  mainWindow.webContents.on('will-navigate', (event) => event.preventDefault());
  mainWindow.webContents.on('will-attach-webview', (event) => event.preventDefault());
  mainWindow.webContents.setWindowOpenHandler(({ url }) => {
    try {
      const parsed = new URL(url);
      if (parsed.protocol === 'https:' && ['developer.riotgames.com', 'www.communitydragon.org', 'support.discord.com'].includes(parsed.hostname)) {
        void shell.openExternal(url);
      }
    } catch { /* Ignore invalid external URLs. */ }
    return { action: 'deny' };
  });
  void mainWindow.loadURL(appUrl);
  mainWindow.on('closed', () => { if (win === mainWindow) mainWindow = null; });
}

if (access.production && !app.requestSingleInstanceLock()) {
  app.quit();
} else {
  app.on('second-instance', () => windowTray?.restore());
  app.whenReady().then(async () => {
    const encryption = await createSystemEncryption(safeStorage);
    // Test and demo entry points must not fall through to a real Discord POST
    // when a synthetic handler is absent or installed too late.
    const store = new DesktopDataStore({
      directory: path.join(app.getPath('userData'), 'data'), encryption,
      send: access.production && !fixture ? undefined : fixture?.send ?? (async () => { throw new Error('測試環境不傳送 Discord 訊息'); })
    });
    const bridge = { ipcMain, isSender: isAppSender, getWindow: () => mainWindow };
    registerDataIpc({ ...bridge, store, dialog, shell, getBoard: () => background.load(),
      preparePreferences: patch => background.preparePreferences(patch), onGroupChange: () => background.configure() });
    const diagnose = createDiagnostics(store.directory);
    lobby = registerLobbyIpc({ ...bridge, diagnose, persistent: true,
      onLobby: (reply, phase) => background.changed(reply, phase), onFollow: enabled => background.configure(enabled),
      getRoom: () => syncRoom, source: createLobbySource(access, fixture) });
    syncRoom = registerSyncRoomIpc({ ...bridge, diagnose, directory: store.directory, encryption,
      onState: state => void background?.observed(state).catch(() => diagnose('result', 'failed')),
      onDraw: result => background.drawn(result), getLobby: lobby.getLobby });
    const quit = () => app.quit();
    windowTray = createAppTray({ Tray, Menu, icon, getWindow: bridge.getWindow, createWindow, quit, dialog, store });
    app.setAppUserModelId(manifest.name.includes('preview') ? 'tw.lolrandom.desktop.preview.v2' : 'tw.lolrandom.desktop');
    background = createBackground({ store, lobby, sync: syncRoom,
      send(channel, data) { mainWindow?.webContents.send(channel, data); },
      notify(body) {
        if (mainWindow?.isFocused() && mainWindow.isVisible()) return;
        if (fixture) return fixture.notify?.(body);
        if (!Notification.isSupported()) return;
        const toast = new Notification({ title: '英雄聯盟抽籤工具', body, icon });
        toast.once('click', () => { if (!shutdown?.exiting) windowTray.restore(); });
        toast.show();
      }
    });
    powerMonitor.on('resume', () => lobby.refresh());
    ipcMain.on('app:board', (event, value) => {
      if (!isAppSender(event)) return;
      background.save(value);
    });
    ipcMain.handle('app:background', (event, action, value) => {
      if (!isAppSender(event)) return;
      if (action === 'retry') return background.retry();
      if (action === 'discord') return background.retryDiscord(value);
      return background.snapshot();
    });
    shutdown = bindAppShutdown({ app, background, windowTray, lobby, syncRoom, store });
    session.defaultSession.setPermissionRequestHandler((_webContents, permission, callback) => callback(permission === 'clipboard-sanitized-write'));
    session.defaultSession.setPermissionCheckHandler((_webContents, permission) => permission === 'clipboard-sanitized-write');
    ipcMain.on('app:close-ready', event => {
      if (isAppSender(event)) windowTray.ready(mainWindow);
    });
    ipcMain.handle('app:answer-close', (event, action) => {
      if (isAppSender(event)) return windowTray.answer(mainWindow, action);
    });
    ipcMain.handle('app:version', event => isAppSender(event) ? manifest.version : null);
    ipcMain.handle('app:minimize-to-tray', event => isAppSender(event)
      ? windowTray.minimize()
      : { ok: false, message: '不允許的背景執行來源' });
    protocol.handle('lol-draw', async (request) => {
      try {
        const asset = resolveAsset(assetRoot, request.url);
        if (!asset || request.method !== 'GET') return new Response('Not found', { status: 404 });
        const response = await net.fetch(pathToFileURL(asset).href);
        const headers = new Headers(response.headers);
        headers.set('Content-Security-Policy', csp);
        return new Response(response.body, { status: response.status, headers });
      } catch { return new Response('Not found', { status: 404 }); }
    });
    createWindow();
    app.on('activate', () => windowTray.restore());
  });
  app.on('window-all-closed', () => {});
}
