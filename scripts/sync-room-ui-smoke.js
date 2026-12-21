// Two independent Electron apps plus a loopback WebSocket server. Both use
// synthetic game fixtures and isolated, encrypted profiles under release/.
import { app } from 'electron';
import assert from 'node:assert/strict';
import { startParticipant, setApply } from './room-participant.js';
import { mkdirSync } from 'node:fs';
import { writeFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createSyncRoomServer } from '../server/syncRoomServer.js';
import { SyncRoomClient } from '../src/desktop/syncRoomClient.js';
import { parseRoomInvitation } from '../src/domain/roomInvitation.js';
import { formatCopyText } from '../src/domain/copyFormat.js';
import { applyDrawToStats } from '../src/domain/stats.js';

const root = fileURLToPath(new URL('../', import.meta.url));
const cloud = process.argv.includes('--cloud');
const output = path.join(root, 'release', cloud ? 'sync-room-cloud-ui-smoke' : 'sync-room-ui-smoke');
const run = Date.now() + '-' + process.pid;
const profile = path.join(output, run, 'controller');
mkdirSync(profile, { recursive: true });
app.setPath('userData', profile);
app.setPath('sessionData', profile);
app.disableHardwareAcceleration();
const screenshots = [];

async function createTestServer() {
  if (!cloud) return createSyncRoomServer({ port: 0 });
  const { Miniflare, Log, LogLevel, convertV4MiniflareOptions } = await import('miniflare');
  const mf = new Miniflare(convertV4MiniflareOptions({
    name: 'sync-room-ui-test',
    modules: ['server/cloudflare/worker.js', 'src/domain/syncRoom.js', 'src/domain/draw.js', 'src/domain/randomIndex.js',
      'src/domain/roomDiscovery.js', 'src/domain/roomVisibility.js', 'src/domain/roomIdentity.js']
      .map(file => ({ type: 'ESModule', path: path.join(root, file) })),
    modulesRoot: root, compatibilityDate: '2026-11-11', host: '127.0.0.1', port: 0,
    durableObjects: {
      SYNC_ROOMS: { className: 'SyncRoomDurableObject', useSQLite: true },
      TEAM_INDEX: { className: 'TeamIndexDurableObject', useSQLite: true }
    },
    resourcePersistencePath: path.join(output, run, 'runtime'),
    ratelimits: { ROOM_CONNECTION_LIMITER: { namespace_id: '2026111101', simple: { limit: 60, period: 60 } } },
    log: new Log(LogLevel.ERROR)
  }));
  try {
    const url = new URL(await mf.ready);
    return { url: url.origin.replace(/^http/u, 'ws') + '/rooms', close: () => mf.dispose() };
  } catch (error) { await mf.dispose(); throw error; }
}

async function openEntry(client, manual = true) {
  await client.run(async ({ $, wait, click }, manual) => {
    await wait(() => $('#open-sync-room:not(:disabled)'), '好友同步入口未就緒');
    click('好友同步');
    await wait(() => $('.sync-connect-dialog .manual-pairing'));
    if (manual) $('.sync-connect-dialog .manual-pairing').open = true;
    await wait(() => $('dialog.sync-connect-dialog[open]'));
  }, manual);
}

async function createRoom(host) {
  await host.run(async ({ $, cards, click, wait, check }) => {
    check($('.sync-connect-dialog [aria-label="自動套用我的分路"][aria-checked=true]'), '進房前未保留自動套用選項');
    click('建立房間');
    await wait(() => $('.sync-room-panel .primary-draw:not(:disabled)') && cards().length === 5, '未建立五人房間');
  });
  const state = await host.state();
  assert.equal(state.room.members.filter(member => member.manual).length, 4);
  return state.room;
}

async function pasteAndJoin(guest, text) {
  await guest.run(async ({ $, click, wait, check }, text) => {
    const field = $('#sync-invitation');
    if (!field.closest('details').open) field.closest('details').querySelector('summary').click();
    await wait(() => field.closest('details').open && !field.disabled);
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(field, text);
    field.dispatchEvent(new Event('input', { bubbles: true }));
    await wait(() => field.form.querySelector('button:not(:disabled)') && $('p', field.form));
    check((await window.lolDesktop.syncRoom.getState()).state.connection === 'disconnected', '貼上邀請時自行連線');
    click('申請加入');
  }, text);
}

async function pending(host, guest) {
  await guest.run(async ({ $, cards, wait, check }) => {
    await wait(() => $('.sync-room-panel h1')?.textContent.includes('等待主持人核准加入'));
    check(!cards().length && !$('.copy-results,.primary-draw'), '未核准者看得到分路');
  });
  const { room } = await guest.state();
  assert.ok(room.pendingApproval && !room.members && !room.result);
  await host.run(async ({ button, wait }) => wait(() => button('核准 隊友#TW2')));
}

async function confirm(client, label) {
  await client.run(async ({ $, wait, click }, label) => {
    const dialog = () => $('dialog.confirm-dialog[open]');
    await wait(dialog);
    click(label, $('.dialog-footer', dialog()));
    await wait(() => !dialog(), '確認視窗未關閉');
  }, label);
}

async function together(host, guest, trusted = true) {
  await Promise.all([host, guest].map((client, index) => client.run(async ({ $, cards, wait, check }, own, trusted) => {
    await wait(() => $('.sync-room-panel .workspace-summary')?.textContent.includes('App 在線 2 人') &&
      (!trusted || $('[aria-label="已記住裝置"]')), '雙方尚未進入同一個房間', 23000);
    check(cards().length === 5 && $('.is-own-result')?.dataset.playerId === own, '本機帳號標記錯誤');
    check(cards().filter(card => $('.player-status', card)?.textContent === '手動換路').length === 3, '沒開 App 的隊友沒有保留');
    if (own === '隊友#TW2') check(!$('.primary-draw,.sync-role-picker,.delivery'), '隊員畫面出現主持人操作');
  }, index ? '隊友#TW2' : '房主#TW1', trusted)));
  const [a, b] = await Promise.all([host.state(), guest.state()]);
  assert.equal(a.room.roomId, b.room.roomId);
  assert.equal(a.room.members.filter(p => p.manual).length, 3);
  assert.equal(a.room.pendingMembers?.length ?? 0, 0);
  if (trusted) {
    assert.ok(a.trustedPeers.length === 1 && a.trustedPeers[0].canApprove);
    assert.ok(b.trustedPeers.length === 1 && b.trustedPeers[0].canAutoJoin);
  }
}

async function copy(client) {
  return client.run(async ({ $, wait }) => {
    window.testClipboard = '';
    $('.copy-results').click();
    await wait(() => window.testClipboard && $('[aria-label="已複製結果"]'));
    return window.testClipboard;
  });
}

async function draw(host, guest, version, receipt, retryStatus = false) {
  if (retryStatus) await guest.fixture({ failReceipt: true });
  await host.run(async ({ draw }) => draw(5));
  if (retryStatus) {
    await guest.run(async ({ $, wait, click }) => {
      await wait(() => $('[data-notice-id="receipt-failed"]'), '回報失敗未提供重送');
      click('重送狀態');
      await wait(() => !$('[data-notice-id="receipt-failed"]'));
    });
  }
  const [a, b] = await Promise.all([host, guest].map(client =>
    client.run(async ({ $, cards, roles, wait, check }, version, receipt) => {
      const state = async () => (await window.lolDesktop.syncRoom.getState()).state;
      await wait(async () => {
        const { room } = await state();
        return room?.resultVersion === version && Object.keys(room.applyStatus ?? {}).length === 2 &&
          $('[data-player-id="房主#TW1"] .receipt.applied') && $('[data-player-id="隊友#TW2"] .receipt.' + receipt);
      }, '兩端未顯示本輪套用狀態');
      check(roles().join() === '上路,打野,中路,下路,輔助', '分路排列或數量錯誤');
      const { room } = await state();
      check(cards().every(card => room.result.results.some(item =>
        item.name === card.dataset.playerId && item.main === $('.role-text', card).textContent)), '顯示分路與房間不符');
      return room.result;
    }, version, receipt)));
  assert.deepEqual(a, b);
  return a;
}

async function friendSettings(client) {
  await client.run(async ({ $, wait, click, check }) => {
    click('設定');
    await wait(() => $('#settings-friends'));
    $('#settings-friends').click();
    await wait(() => $('.settings-list li'));
    check($('[aria-label="自動加入好友房間"][aria-checked=true]'), '已記住裝置的自動加入未開啟');
  });
}

async function forget(client) {
  await friendSettings(client);
  await client.run(({ click }) => click('撤銷'));
  await confirm(client, '撤銷');
  await client.run(async ({ $, wait, click }) => {
    await wait(() => !$('.settings-list li'));
    click('關閉設定');
    await wait(() => !$('dialog[open]'));
  });
  assert.deepEqual((await client.state()).trustedPeers, []);
}

async function closeRoom(host) {
  await host.run(({ click }) => click('關閉房間'));
  await confirm(host, '關閉房間');
  await host.run(async ({ $, wait }) => wait(() => $('#open-sync-room:not(:disabled)')));
}

async function pair(host, guest, url) {
  await openEntry(guest);
  await guest.capture('friend-entry.png');
  await setApply(guest, true);
  await guest.run(async ({ $, wait, click }) => {
    click('加入目前隊伍');
    await wait(() => $('[data-notice-id="join-error"]')?.textContent.includes('找不到') &&
      $('#sync-invitation').closest('details').open, '找不到隊伍時沒有顯示邀請欄');
  });
  await openEntry(host);
  await setApply(host, true);
  const room = await createRoom(host);
  const invitation = await host.run(async ({ $, wait }) => {
    $('button.sync-room-code').click();
    await wait(() => $('[aria-label="已複製房間邀請"]'));
    return window.testClipboard;
  });
  assert.deepEqual(parseRoomInvitation(invitation), { roomId: room.roomId, url });

  // Do not guess which host to join when two rooms have the same roster.
  const alternate = new SyncRoomClient();
  try {
    await alternate.connect({ url, action: 'create', name: room.members[2].name });
    await alternate.command({ type: 'sync-lobby', names: room.members.map(member => member.name) });
    await guest.run(async ({ $, wait, click }) => {
      click('加入目前隊伍');
      await wait(() => $('[data-notice-id="join-error"]')?.textContent.includes('多個房間'));
    });
    await pasteAndJoin(guest, invitation);
    await pending(host, guest);
    await host.run(({ click }) => click('拒絕加入 隊友#TW2'));
    await openEntry(guest);
    await alternate.command({ type: 'leave' });
  } finally { alternate.destroy(); }

  await guest.run(({ click }) => click('加入目前隊伍'));
  await pending(host, guest);
  await host.capture('pending-approval.png');
  await guest.capture('guest-pending.png');
  await host.run(async ({ $, wait, click }) => {
    const box = $('.friend-request input[type=checkbox]');
    box.click();
    await wait(() => box.checked);
    click('核准 隊友#TW2');
  });
  await guest.run(async ({ button, click, wait }) => {
    await wait(() => button('記住主持人'));
    click('記住主持人');
  });
  await confirm(guest, '記住裝置');
  await together(host, guest);
  assert.equal((await guest.state()).room.roomId, room.roomId);
}

async function resultLayouts(host, guest) {
  await host.run(async ({ theme, checkIcons }) => { await theme('light'); await checkIcons(5); });
  await host.capture('shared-result-light.png');
  await host.run(async ({ theme }) => theme('dark'));
  await host.capture('shared-result-dark.png');
  await guest.capture('guest-result.png');
  const original = await host.run(() => [innerWidth, innerHeight]);
  const compact = await host.send('resize', 760, 640);
  const visibleCards = await host.run(async ({ $, check, cards, settle, inside }) => {
    await settle();
    const root = document.documentElement;
    check(root.scrollWidth <= innerWidth + 1, '窄視窗有水平溢出');
    const action = $('.primary-draw');
    action.scrollIntoView({ block: 'nearest', behavior: 'instant' });
    await settle();
    check(inside(action) && inside($('.copy-results')), '窄視窗無法抽籤或複製');
    return cards().filter(inside).length;
  });
  await host.capture('compact-scroll.png');
  await host.send('resize', ...original);
  return { original, compact, visibleCards };
}

async function rounds(host, guest) {
  await host.run(async ({ $, wait, select, openMenu, check, press }) => {
    const picker = '[data-player-id="隊友#TW2"] .sync-role-picker';
    await select(picker + ' [role=combobox]', '輔助');
    await wait(() => $(picker).dataset.value === '輔助');
    const menu = await openMenu('.is-own-result [role=combobox]');
    check($('[data-value="輔助"]', menu)?.disabled, '已指定的分路仍可重複選擇');
    press('Escape');
    await wait(() => !menu.isConnected);
  });
  const first = await draw(host, guest, 1, 'applied');
  assert.equal(first.preferences['隊友#TW2'], '輔助');
  assert.equal(first.results.find(item => item.name === '隊友#TW2').main, '輔助');
  assert.equal(await copy(guest), formatCopyText(first.results));
  assert.equal((await host.metrics()).sends.length, 0);
  const layout = await resultLayouts(host, guest);

  // Rebuilding the renderer must not reapply the last round or allow another
  // member's result to be written on the guest's client.
  await guest.send('reload');
  await guest.run(async ({ $, wait, check }) => {
    await wait(() => $('.is-own-result .receipt.applied'));
    const api = window.lolDesktop;
    const { room } = (await api.syncRoom.getState()).state;
    for (const name of ['房主#TW1', '隊友#TW2']) {
      const reply = await api.applyRoles(room.result.results, name, room.result.id);
      check(!reply.ok, '不應接受其他玩家或已套用的結果');
    }
  });
  assert.equal((await guest.metrics()).writes.length, 1);
  await setApply(guest, false);
  await host.run(async ({ $, wait, check, click, fill, select }) => {
    click('設定 Discord');
    await wait(() => $('#discord-label') && $('dialog[open]'));
    await fill('#discord-label', '本機測試頻道');
    await fill('#discord-webhook', 'https://discord.com/api/webhooks/123456789012345678/synthetic_test_only');
    $('#discord-webhook').form.requestSubmit();
    await wait(() => $('.discord-destination-list')?.textContent.includes('本機測試頻道'));
    click('關閉設定');
    await wait(() => !$('dialog[open]') && $('.draw-discord-menu [role=combobox]'));
    check($('.draw-discord-menu').dataset.value === 'off', '新增頻道後不應自動傳送');
    await select('.draw-discord-menu [role=combobox]', '123456789012345678');
  });
  await host.fixture({ holdDiscord: true });
  const second = await draw(host, guest, 2, 'manual');
  assert.equal(second.preferences['隊友#TW2'], '輔助');
  await host.run(async ({ $, wait, check }) => {
    await wait(() => $('[data-notice-id="discord-delivery"].is-sending'));
    check($('.primary-draw:not(:disabled)'), '等待傳送時無法重抽');
  });
  assert.equal(await copy(host), formatCopyText(second.results));
  await host.send('fail-delivery');
  await host.run(async ({ $, wait, click, select }) => {
    await wait(() => $('[data-notice-id="discord-delivery"].is-error'));
    click('重送');
    await wait(() => $('[data-notice-id="discord-delivery"].is-sent'));
    await select('.draw-discord-menu [role=combobox]', 'off');
  });
  assert.deepEqual((await host.metrics()).sends,
    Array(2).fill({ results: second.results, destinationId: '123456789012345678' }));
  await setApply(guest, true);
  assert.equal((await guest.metrics()).writes.length, 1, '重新開啟套用時不得追寫前一輪');

  await guest.fixture({ failApply: true });
  const third = await draw(host, guest, 3, 'failed', true);
  assert.equal((await guest.metrics()).writes.length, 2, '只重送回報，不可再次套用');
  await guest.run(async ({ $, wait }) => wait(() => $('[data-notice-id="apply-roles"]')));
  assert.equal(await copy(guest), formatCopyText(third.results));
  await guest.capture('guest-apply-failed.png');
  const previous = (await host.state()).room;
  await host.run(async ({ $, wait, click }) => {
    click('讀取 LoL 隊伍');
    await wait(() => $('[data-notice-id="room-info"]')?.textContent.includes('重新搜尋'));
  });
  assert.deepEqual((await host.state()).room, previous, '延長找房時間不應改動抽籤或套用狀態');
  await guest.fixture({ failApply: false });
  return { layout, results: [first, second, third] };
}

async function reconnect(guest, result) {
  const { memberId } = await guest.state();
  await guest.run(() => {
    window.connectionChanges = [];
    window.endTrace = window.lolDesktop.syncRoom.onState(next => window.connectionChanges.push(next.connection));
  });
  await guest.send('disconnect');
  await guest.run(async ({ $, wait, check }) => {
    await wait(() => window.connectionChanges.includes('reconnecting') &&
      window.connectionChanges.at(-1) === 'connected', '連線中斷後無法恢復', 12000);
    window.endTrace();
    check(!$('.has-result,.copy-results'), '顯示已失效的結果');
    check($('.archived-draw') && !$('.archived-draw').open && $('.archived-draw li'), '上一輪結果沒有以失效狀態保留');
  });
  const resumed = await guest.state();
  assert.equal(resumed.memberId, memberId);
  assert.deepEqual(resumed.room.result, { ...result, archived: true });
  assert.equal((await guest.metrics()).writes.length, 2);
}

async function rosterChange(host, guest, result) {
  await host.fixture({ offline: true });
  await host.run(async ({ $, wait }) => {
    $('.primary-draw').click();
    await wait(() => $('[data-notice-id="room-error"]')?.textContent.includes('模擬大廳離線'));
  });
  assert.equal(await copy(host), formatCopyText(result.results));
  await host.fixture({ offline: false });
  await host.run(async ({ $, wait }) => {
    await wait(() => !$('[data-notice-id="room-error"]') && $('.primary-draw:not(:disabled)'),
      '大廳恢復後仍顯示離線錯誤', 12000);
  });
  assert.equal(await copy(host), formatCopyText(result.results));
  await host.fixture({ changed: true });
  await host.run(async ({ $, wait, check }) => {
    // The first read on redraw may observe a new team before the poll.
    $('.primary-draw').click();
    await wait(() => $('[data-notice-id="room-changed"]')?.textContent.includes('新朋友'), '大廳變動未要求確認', 12000);
    check($('.primary-draw').disabled && $('[data-player-id="小草#TW5"].has-result'), '隊伍變動後應保留舊結果並禁止重抽');
    check($('[aria-label="讀取 LoL 隊伍"]').disabled, '隊伍變動後只能從顯示新名單的提示確認');
  });
  await guest.fixture({ changed: true });
  assert.equal(await copy(host), formatCopyText(result.results));
  assert.equal(await copy(guest), formatCopyText(result.results));
  await host.capture('team-change.png');
  await host.run(async ({ $, wait, click }) => {
    click('更新隊伍', $('[data-notice-id="room-changed"]'));
    await wait(() => $('[data-notice-id="room-info"]') && $('.primary-draw:not(:disabled)'));
  });
  for (const client of [host, guest]) {
    await client.run(async ({ $, wait }) => wait(() =>
      $('[data-player-id="新朋友#TW6"]') && !$('.has-result,.copy-results,[data-player-id="小草#TW5"]')));
    assert.deepEqual((await client.state()).room.result, { ...result, archived: true });
  }
}

async function waitForNoWindows(client) {
  const deadline = Date.now() + 5000;
  while ((await client.metrics()).windows && Date.now() < deadline) {
    await new Promise(resolve => setTimeout(resolve, 50));
  }
  assert.equal((await client.metrics()).windows, 0);
}

async function afterRestart(host, guest, room) {
  // Neither app clicks "join" or "approve" here. The only retained state is
  // the independent userData directory for each participant.
  await together(host, guest);
  await friendSettings(guest);
  await guest.capture('friends-settings.png');
  await guest.send('background');
  await guest.run(async ({ $, click, wait }) => {
    $('#settings-general').click();
    await wait(() => $('#settings-general[aria-selected=true]'));
    setTimeout(() => click('縮至系統匣'), 50);
  });
  await waitForNoWindows(guest);
  assert.equal((await guest.metrics()).visible, false);
  await host.run(async ({ draw, wait }) => {
    await draw(5);
    await wait(async () => Object.keys((await window.lolDesktop.syncRoom.getState()).state.room.applyStatus ?? {}).length === 2);
  });
  const result = (await host.state()).room.result;
  assert.equal((await guest.metrics()).writes.length, 1);
  assert.equal((await guest.metrics()).visible, false);
  await guest.send('restore');
  assert.equal((await guest.metrics()).visible, true);
  await guest.capture('guest-rejoined.png');

  await forget(guest);
  await guest.run(async ({ $, wait }) => wait(() => $('#open-sync-room:not(:disabled)')));
  await host.run(async ({ $, wait }) => wait(() => $('.workspace-summary')?.textContent.includes('App 在線 1 人')));
  await forget(host);
  await openEntry(guest);
  await guest.run(({ click }) => click('加入目前隊伍'));
  await pending(host, guest);
  await host.run(({ click }) => click('核准 隊友#TW2'));
  await together(host, guest, false);
  await host.run(({ click }) => click('移除 隊友#TW2'));
  await confirm(host, '取消');
  await together(host, guest, false);
  await host.run(({ click }) => click('移除 隊友#TW2'));
  await confirm(host, '確認移出');
  await openEntry(guest);
  assert.equal((await host.state()).room.members.filter(p => p.manual).length, 4);
  await pasteAndJoin(guest, room.roomId);
  await pending(host, guest);
  await closeRoom(host);
  await guest.run(async ({ $, wait }) => wait(() => $('#open-sync-room:not(:disabled)')));
  return result;
}

async function checkEffects(host, guest, rounds, guestRounds, stats, expectedSends) {
  const hostMetrics = await host.metrics();
  const guestMetrics = await guest.metrics();
  assert.equal(hostMetrics.sends.length, expectedSends);
  assert.equal(guestMetrics.sends.length, 0);
  const writes = (results, name, playerId) => results.map(result => ({
    name, playerId, resultId: result.id, main: result.results.find(row => row.name === name).main
  }));
  assert.deepEqual(hostMetrics.writes, writes(rounds, '房主#TW1', 'fixture-0'));
  assert.deepEqual(guestMetrics.writes, writes(guestRounds, '隊友#TW2', 'fixture-1'));
  for (const metrics of [hostMetrics, guestMetrics]) {
    assert.deepEqual(metrics.errors, []);
    assert.equal(metrics.blockedRequests, 0);
  }
  const readStats = async ({ nativeData }) => (await nativeData()).stats;
  assert.deepEqual(await host.run(readStats), stats, '主持人未完整記錄每一輪，或重複記錄');
  assert.deepEqual(await guest.run(readStats), {}, '隊員接收結果時重複記錄統計');
  return { hostWrites: hostMetrics.writes.length, guestWrites: guestMetrics.writes.length, sends: hostMetrics.sends.length };
}

async function verify(url, start) {
  let host = start('host');
  let guest = start('guest');
  await Promise.all([host.ready, guest.ready]);
  const solo = await host.run(async ({ $, cards, draw, wait, check }) => {
    await draw(5);
    check($('.receipt.manual'), '預設不應自動更改分路');
    await wait(() => $('.copy-results'));
    return cards().map(card => ({ name: card.dataset.playerId, main: $('.role-text', card).textContent, secondary: '' }));
  });
  const original = await copy(host);
  console.log('驗證首次找房、邀請、核准與雙向裝置信任');
  await pair(host, guest, url);
  console.log('驗證指定主位、重抽、手動換路、失敗回報與 Discord 重送');
  const { results, layout } = await rounds(host, guest);
  await reconnect(guest, results[2]);
  await together(host, guest);
  const fourth = await draw(host, guest, 4, 'applied');
  results.push(fourth);
  console.log('驗證大廳離線、名單變動及一般抽籤結果保留');
  await rosterChange(host, guest, fourth);
  await closeRoom(host);
  assert.equal(await copy(host), original);
  const stats = [solo, ...results.map(item => item.results)].reduce(applyDrawToStats, {});
  const first = await checkEffects(host, guest, results, [results[0], results[2], fourth], stats, 2);
  await Promise.all([host.stop(true), guest.stop(true)]);

  console.log('重啟兩端，驗證自動加入、背景套用及撤銷信任');
  host = start('host');
  await host.ready;
  await openEntry(host);
  const room = await createRoom(host);
  guest = start('guest');
  await guest.ready;
  const next = await afterRestart(host, guest, room);
  const second = await checkEffects(host, guest, [next], [next], applyDrawToStats(stats, next.results), 0);
  console.log('驗證 v2 自動建組、裝置配對、背景結果與異常終止');
  await verifyGroupV2(host, guest);
  await Promise.all([host.stop(true), guest.stop(true)]);
  return {
    v2Group: true, v2HeadlessRegroup: true, v2TrayAndCrash: true, realLoopbackWebSocket: true, cloudflareLocalRuntime: cloud, isolatedElectronProcesses: 2,
    realDesktopIpc: true, syntheticLobby: true, systemClipboardUntouched: true,
    invitationCopiesServiceAndRoom: true, invitationRequiresExplicitJoin: true, roomCodeJoin: true,
    missingMatchFallsBackToInvitation: true, ambiguousMatchFallsBackToInvitation: true,
    approval: true, mutualTrust: true, autoJoinAndApproveAfterRestart: true, revocation: true,
    fivePlayers: true, manualParticipants: 3, fixedMain: true, identicalResults: true,
    ownRoleOnly: true, guestReports: ['applied', 'manual', 'failed'], trayApplyAndRestore: true, normalCloseExits: true,
    offlineRecoveryKeepsResult: true,
    guestReloadWithoutReplay: true, reconnectPreservesArchivedResult: true, reviewChangedTeam: true,
    statusRetryWithoutReapply: true, renewDiscoveryPreservesResult: true,
    ordinaryAndRoomResultsPreservedSeparately: true, removeMember: true, closeRoom: true,
    discordOptional: true, drawAndCopyAvailableDuringDiscordDelivery: true, simulatedRetry: true,
    hostOnlyHistory: true, sharedRounds: results.length + 1, first, afterRestart: second,
    layout, screenshots
  };
}

app.whenReady().then(async () => {
  let server;
  const participants = [];
  const timeout = setTimeout(() => { console.error('好友同步測試逾時'); app.exit(1); }, 180000);
  try {
    server = await createTestServer();
    assert.match(server.url, /^ws:\/\/127\.0\.0\.1:\d+\/(sync|rooms)$/);
    const report = await verify(server.url, role => {
      const client = startParticipant(role, server.url, { root, run, screenshots });
      participants.push(client);
      return client;
    });
    await writeFile(path.join(output, 'result.json'), JSON.stringify(report, null, 2));
    console.log(JSON.stringify(report));
  } catch (error) {
    console.error(error.stack);
    process.exitCode = 1;
  } finally {
    await Promise.all(participants.map(client => client.stop()));
    await server?.close();
    clearTimeout(timeout);
    app.exit(process.exitCode || 0);
  }
});

async function verifyGroupV2(host, guest) {
  const enable = async client => {
    await openEntry(client, false);
    if (client === guest) await client.capture('v2-entry.png');
    await client.run(({ click }) => click('好友自動同步'));
    await confirm(client, '啟用同步');
  };
  await Promise.all([enable(host), enable(guest)]);
  await host.run(async ({ $, wait }) => wait(() => $('.friend-request input'), '新裝置沒有配對請求', 20000));
  const current = await host.state();
  assert.equal(current.room.protocol, 2);
  assert.equal(current.localIsHost, true);
  assert.equal(current.room.pendingMembers[0].fingerprint, (await guest.state()).fingerprint);
  await host.run(({ $, click }) => {
    $('.friend-request input').click();
    click('核准 隊友#TW2');
  });
  await guest.run(async ({ button, wait, click }) => {
    await wait(() => button('記住隊長'));
    click('記住隊長');
  });
  await confirm(guest, '記住裝置');
  await guest.run(async ({ $, wait, check }) => {
    await wait(async () => (await window.lolDesktop.syncRoom.getState()).state.groupVerified);
    check(document.querySelectorAll('.sync-role-picker').length === 1, '成員只應能指定自己');
    check(!$('.primary-draw'), '成員不能抽籤');
  });
  await host.send('resize', 760, 640);
  await host.capture('v2-team-compact.png');
  // Both renderers are gone before either synthetic client changes lobby.
  await Promise.all([host, guest].map(c => c.run(() => {
    setTimeout(() => window.lolDesktop.minimizeToTray(), 30);
  })));
  await Promise.all([host, guest].map(waitForNoWindows));
  const partyId = 'bbbb1234-1234-4444-bbbb-111111111111';
  await host.fixture({ partyId });
  const waitGroup = async (app, online) => {
    for (let attempt = 0; attempt < 100; attempt++) {
      const metrics = await app.metrics();
      assert.equal(metrics.windows, 0);
      if (metrics.group?.id !== current.room.roomId && metrics.group?.online === online) return metrics.group.id;
      await new Promise(resolve => setTimeout(resolve, 150));
    }
    throw Error('背景切換大廳後沒有自動建組或配對');
  };
  const id = await waitGroup(host, 1);
  await guest.fixture({ partyId });
  assert.equal(await waitGroup(guest, 2), id);
  assert.equal(await waitGroup(host, 2), id);
  await Promise.all([host.send('restore'), guest.send('restore')]);
  assert.equal((await guest.state()).groupVerified, true);
  await guest.send('crash');
  await waitForNoWindows(guest);
  const before = await guest.metrics();
  assert.equal(before.windows, 0);
  await host.run(async ({ draw, wait }) => {
    await draw(5);
    await wait(async () => Object.keys((await window.lolDesktop.syncRoom.getState()).state.room.applyStatus ?? {}).length === 2);
  });
  const after = await guest.metrics();
  assert.equal(after.writes.length, before.writes.length + 1);
  assert.equal(after.notices.length, before.notices.length + 1);
  assert.match(after.notices.at(-1), /已成功套用/);
  await guest.send('restore');
  await guest.send('reload');
  const restored = await guest.metrics();
  assert.equal(restored.writes.length, after.writes.length);
  assert.equal(restored.notices.length, after.notices.length);
  await host.run(({ click }) => click('轉交隊長給 隊友#TW2'));
  await confirm(host, '確認轉交');
  await guest.run(async ({ $, wait }) => wait(() => $('.primary-draw:enabled')));
  assert.equal((await guest.state()).localIsHost, true);
}
