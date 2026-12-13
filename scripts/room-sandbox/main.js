import { app, BrowserWindow, ipcMain } from 'electron';
import { mkdirSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { Sandbox } from './session.js';
import { cloudEndpoint } from './cloud.js';

const directory = fileURLToPath(new URL('.', import.meta.url));
const root = path.resolve(directory, '../..');
const cloud = process.argv.includes('--cloud');
const output = path.join(root, 'release', 'room-sandbox', cloud ? 'cloud' : '.');
const profile = path.join(output, Date.now() + '-' + process.pid, 'panel');
const check = process.argv.includes('--check');
mkdirSync(profile, { recursive: true });
app.setPath('userData', profile);
app.setPath('sessionData', profile);
app.disableHardwareAcceleration();

let panel, session, timer, deadline;
let stopping = false;
let busy = true;
let last = '';

async function close(code = 0) {
  if (stopping) return;
  stopping = true;
  clearInterval(timer);
  clearTimeout(deadline);
  await session?.stop();
  app.exit(code);
}

async function reset() {
  await session?.stop();
  if (stopping) throw new Error('控制台已關閉');
  session = new Sandbox(root, cloud ? await cloudEndpoint(root) : null);
  await session.start();
  return '已重設為五人隊伍與三個 App';
}

function publish(reply) {
  if (stopping || panel.isDestroyed()) return;
  const payload = JSON.stringify(reply);
  if (payload !== last) panel.webContents.send('sandbox:state', { ...reply, cloud });
  last = payload;
}

async function launch() {
  panel = new BrowserWindow({
    width: 1080, height: 792, minWidth: 900, minHeight: 640, show: !check,
    autoHideMenuBar: true, backgroundColor: '#0d0e10',
    webPreferences: {
      sandbox: true, contextIsolation: true, nodeIntegration: false, backgroundThrottling: false, offscreen: check,
      preload: path.join(directory, 'preload.cjs')
    }
  });
  panel.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
  panel.webContents.on('will-navigate', event => event.preventDefault());
  panel.on('closed', () => void close());
  ipcMain.handle('sandbox:act', async (event, action, id) => {
    if (busy || stopping || event.sender !== panel.webContents || event.senderFrame !== panel.webContents.mainFrame) {
      return { error: '控制台忙碌中' };
    }
    busy = true;
    const reply = {};
    try {
      reply.message = action === 'reset' ? await reset() : await session.act(action, id);
      reply.state = await session.snapshot();
    } catch (error) {
      reply.error = error.message;
      reply.state = await session?.snapshot().catch(() => null);
    } finally {
      last = '';
      busy = false;
    }
    return reply;
  });
  await panel.loadFile(path.join(directory, 'index.html'), { hash: cloud ? 'cloud' : 'local' });
  try {
    await reset();
    publish({ ready: true, state: await session.snapshot() });
    if (!check) panel.focus();
  } catch (error) {
    if (check) throw error;
    publish({ ready: true, fatal: error.message + '，請重設沙盒' });
  }
  busy = false;
  if (stopping) return;
  let polling = false;
  timer = setInterval(async () => {
    if (busy || polling || stopping || !session) return;
    polling = true;
    const current = session;
    const reply = await current.snapshot().then(state => ({ state }), () => ({ fatal: 'App 已關閉或離開房間，請重設沙盒' }));
    if (!busy && current === session) publish(reply);
    polling = false;
  }, 700);
  if (check) {
    const { verify } = await import('./verify.js');
    clearInterval(timer);
    await verify(panel, () => session, output);
    await close();
  }
}

app.on('window-all-closed', () => void close());
process.once('SIGINT', () => void close());
process.once('SIGTERM', () => void close());
if (check) deadline = setTimeout(() => { console.error('多人沙盒驗收逾時'); void close(1); }, 180000);
app.whenReady().then(launch).catch(error => { console.error(error.stack); void close(1); });
