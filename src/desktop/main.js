import { app, BrowserWindow, ipcMain, net, protocol, session, shell, safeStorage, dialog, Menu, Tray } from 'electron';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import manifest from '../../package.json' with { type: 'json' };
import { appUrl, resolveAsset } from './appProtocol.js';
import { createDiagnostics } from './diagnostics.js';
import { clientAccess, createLobbySource, registerLobbyIpc } from './lobbyIpc.js';
import { bindWindowTray } from './windowTray.js';
import { DesktopDataStore } from './dataStore.js';
import { registerDataIpc } from './dataIpc.js';
import { createSystemEncryption } from './encryption.js';
import { registerSyncRoomIpc } from './syncRoomIpc.js';
import { bindSyncRoomWindowLifecycle } from './syncRoomLifecycle.js';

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

function createWindow() {
  mainWindow = new BrowserWindow({
    title: '英雄聯盟抽籤工具', width: 1040, height: 760, minWidth: 760, minHeight: 640,
    autoHideMenuBar: true, backgroundColor: '#f4f5f7',
    icon,
    webPreferences: { preload: path.join(directory, 'preload.cjs'), contextIsolation: true, nodeIntegration: false, sandbox: true }
  });
  windowTray = bindWindowTray(mainWindow, { Tray, Menu, icon });
  // A fresh renderer has no memory of which round it handled. Keep the room
  // connected but never authorize the existing result as a new application.
  const detachRenderer = () => {
    lobby.detach();
    syncRoom.skipCurrentResult();
  };
  mainWindow.on('close', lobby.detach);
  mainWindow.webContents.on('did-start-navigation', event => {
    if (event.isMainFrame && !event.isSameDocument) detachRenderer();
  });
  mainWindow.webContents.on('render-process-gone', detachRenderer);
  mainWindow.on('close', syncRoom.revokeConsent);
  bindSyncRoomWindowLifecycle(mainWindow, syncRoom.client);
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
  mainWindow.on('closed', () => { lobby.detach(); windowTray = null; mainWindow = null; });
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
      send: access.production && !fixture ? undefined : async () => { throw new Error('測試環境不傳送 Discord 訊息'); }
    });
    registerDataIpc({ ipcMain, store, isSender: isAppSender, getWindow: () => mainWindow, dialog, shell });
    const bridge = { ipcMain, isSender: isAppSender, getWindow: () => mainWindow };
    const diagnose = createDiagnostics(store.directory);
    lobby = registerLobbyIpc({ ...bridge, diagnose, getRoom: () => syncRoom, source: createLobbySource(access, fixture) });
    syncRoom = registerSyncRoomIpc({ ...bridge, diagnose, directory: store.directory, encryption, getLobby: lobby.getLobby });
    session.defaultSession.setPermissionRequestHandler((_webContents, permission, callback) => callback(permission === 'clipboard-sanitized-write'));
    session.defaultSession.setPermissionCheckHandler((_webContents, permission) => permission === 'clipboard-sanitized-write');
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
    app.on('activate', () => { if (BrowserWindow.getAllWindows().length === 0) createWindow(); });
  });
  app.on('window-all-closed', () => { if (process.platform !== 'darwin') app.quit(); });
}
