// Two disposable GPUI clients. The server lives only while a client is open.
import { spawn } from 'node:child_process';
import { readFile, mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as wait } from 'node:timers/promises';
import { createSyncRoomServer } from '../server/syncRoomServer.js';

const exe = resolve(import.meta.dirname, '../release/gpui-duo.exe');
const bytes = await readFile(exe);
if (!bytes.includes('GPUI_SMOKE_BENCH') || !bytes.includes('GPUI_DUO')) {
  throw Error('需要 GPUI smoke 雙人測試版');
}
const server = await createSyncRoomServer({ host: '127.0.0.1', port: 0 });
async function player(role) {
  const dir = await mkdtemp(join(tmpdir(), 'gpui-duo-'));
  try {
    const env = { ...process.env, TEMP: dir, TMP: dir, APPDATA: dir, LOCALAPPDATA: dir,
      GPUI_DUO: role, LOL_ROOM_SERVICE_URL: server.url };
    delete env.GPUI_SMOKE_BENCH;
    delete env.GPUI_SMOKE_MENU;
    const child = spawn(exe, [], { cwd: dir, env, stdio: 'ignore' });
    await new Promise((resolve, reject) => {
      child.once('error', reject);
      child.once('exit', code => code === 0 ? resolve() : reject(Error(role + ' exit ' + code)));
    });
  } finally {
    await rm(dir, { recursive: true, force: true, maxRetries: 3 });
  }
}
const results = await Promise.allSettled([player('host'), wait(2100).then(() => player('guest'))]);
await server.close();
for (const result of results) if (result.status === 'rejected') throw result.reason;
