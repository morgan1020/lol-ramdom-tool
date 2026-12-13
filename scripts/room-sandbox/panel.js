const $ = selector => document.querySelector(selector);
if (location.hash === '#cloud') {
  $('.local').textContent = '公網測試 · WSS';
  $('.local').classList.add('gold');
  document.title = '多人測試沙盒 · 公網';
}
let last;
let busy = true;
let error = '';
let serial = 0;
const log = (text, failed = false) => {
  const entry = document.createElement('li');
  const time = document.createElement('time');
  time.textContent = new Date().toLocaleTimeString('zh-TW', { hour12: false });
  entry.append(time, text);
  if (failed) entry.className = 'error';
  $('ol').prepend(entry);
  $('ol').scrollTop = 0;
  if ($('ol').children.length > 80) $('ol').lastChild.remove();
};

function configure(button, label, disabled, pressed) {
  button.textContent = label;
  button.disabled = busy || disabled;
  if (pressed !== undefined) button.setAttribute('aria-pressed', String(pressed));
  return button;
}

function render() {
  const reset = $('[data-action="reset"]');
  reset.disabled = busy;
  const notice = $('#notice');
  notice.textContent = busy ? '正在處理，請稍候…' : error || (last?.changed ? '大廳名單已變更。確認前保留上輪分路，暫停抽籤。' :
    last?.offline ? '模擬大廳已離線。仍可試抽以檢查保護機制。' : '');
  notice.hidden = !notice.textContent;
  if (!last) return;
  const { rows, round, changed, offline, archived } = last;
  const active = rows.filter(row => row.present);
  const online = rows.filter(row => row.connected);
  const removable = active.filter(row => !row.active).at(-1);
  $('#round').textContent = round ? '第 ' + round + ' 輪' + (archived ? ' · 已封存' : '') : '準備抽籤';
  $('#summary').textContent = '大廳 ' + active.length + ' / 5 人　·　App 在線 ' + online.length + ' 人　·　' +
    online.filter(row => row.auto).length + ' 人自動換路';
  $('#confirm').hidden = !changed;
  $('#confirm').disabled = busy || offline;
  configure($('#draw'), round ? '再抽一次' : '開始抽籤', changed || rows.some(row => row.active && !row.connected));
  configure($('[data-action="offline"]'), offline ? '恢復大廳' : '大廳離線', changed, offline);
  const race = $('[data-action="race"]');
  race.dataset.id = removable?.id ?? 0;
  configure(race, removable ? '抽籤時移除' + removable.name : '抽籤時減員', !removable || changed || offline);
  const focus = document.activeElement;
  const focused = focus.closest('tbody') ? [focus.dataset.action, focus.dataset.id] : null;
  const body = $('tbody');
  body.replaceChildren();
  for (const row of rows) {
    const tr = body.insertRow();
    tr.dataset.seat = row.id;
    function add(cell, key, text, disabled, pressed) {
      const button = document.createElement('button');
      button.dataset.action = key;
      button.dataset.id = row.id;
      button.setAttribute('aria-label', row.name + ' ' + text);
      cell.append(button);
      return configure(button, text, disabled, pressed);
    }
    const player = tr.insertCell();
    const view = add(player, 'view', row.name, !row.active, row.visible);
    view.title = row.active ? (row.visible ? '隱藏視窗' : '查看 App 視窗') : '尚未開啟 App';
    view.className = 'player';
    if (!row.id) {
      const host = document.createElement('small');
      host.textContent = '主持人';
      player.append(host);
    }
    const link = tr.insertCell();
    if (!row.present) link.textContent = '不在大廳';
    else if (!row.id) link.textContent = row.connected ? '在線' : '離線';
    else add(link, 'app', row.active ? '關閉 App' : '開啟 App', changed || offline);
    if (row.connected) link.className = 'online';
    const mode = tr.insertCell();
    if (row.active) add(mode, 'auto', row.auto ? '自動' : '手動', !row.connected, row.auto);
    else mode.textContent = row.present ? '手動' : '—';
    const lane = tr.insertCell();
    lane.textContent = row.lane || '—';
    if (archived) lane.className = 'muted';
    const report = tr.insertCell();
    report.className = archived ? 'muted' : row.status;
    report.textContent = !row.lane ? '—' : archived ? '上一輪' :
      ({ applied: '已套用', failed: '套用失敗', manual: '手動換路' })[row.status] || (row.active ? '等待回報' : '手動換路');
    const actions = tr.insertCell();
    if (row.active) {
      add(actions, 'drop', '斷線重連', !row.connected || changed || offline);
      add(actions, 'fail', row.fail ? '解除失敗' : '換路失敗', !row.auto && !row.fail, row.fail);
    }
    if (row.id) add(actions, 'roster', row.present ? '離開' : '加入', changed || offline);
  }
  if (focused) {
    const next = [...body.querySelectorAll('button')].find(b => b.dataset.action === focused[0] && b.dataset.id === focused[1]);
    next?.focus({ preventScroll: true });
  }
}

function update(reply) {
  if (reply.state) last = reply.state;
  if (reply.fatal) error = reply.fatal;
  render();
}

window.sandbox.onState(reply => {
  if (reply.ready) {
    busy = false;
    log(reply.fatal || '已建立隔離房間，三個 App 已連線', Boolean(reply.fatal));
  }
  if (!busy) update(reply);
});

document.addEventListener('click', async event => {
  const button = event.target.closest('button[data-action]');
  if (!button || busy || button.disabled) return;
  const { action, id } = button.dataset;
  busy = true;
  error = '';
  render();
  try {
    const reply = await window.sandbox.act(action, Number(id || 0));
    if (reply.message) log(reply.message);
    if (reply.state) last = reply.state;
    if (reply.error) throw new Error(reply.error);
  } catch (failure) {
    error = failure.message;
    log(error, true);
  } finally {
    busy = false;
    render();
    document.body.dataset.completed = ++serial;
    document.body.dataset.error = error;
  }
});
