import { readFile } from 'node:fs/promises';
import path from 'node:path';
import { validateSyncRoomUrl } from '../../src/desktop/syncRoomClient.js';

export async function checkCloudEndpoint(value, request = fetch) {
  const url = new URL(validateSyncRoomUrl(value));
  if (url.protocol !== 'wss:' || url.pathname !== '/rooms') throw new Error('公網沙盒需要 wss 服務，路徑須為 /rooms');
  const response = await request('https://' + url.host + '/health', {
    redirect: 'error', cache: 'no-store', signal: AbortSignal.timeout(10000)
  });
  const health = response.ok && await response.json();
  if (health?.ok !== true || health.protocol !== 2) throw new Error('房間服務未就緒或協定不是第 2 版');
  return url.href;
}

export async function cloudEndpoint(root) {
  if (process.env.LOL_SANDBOX_WSS) return checkCloudEndpoint(process.env.LOL_SANDBOX_WSS);
  const file = path.join(root, '.local', 'beta3-wss.txt');
  const value = await readFile(file, 'utf8').catch(() => '');
  if (!value.trim()) throw new Error('請先設定 .local/beta3-wss.txt');
  return checkCloudEndpoint(value.trim());
}
