// A tray icon exists only after the explicit background action. Leave the close
// button and room departure lifecycle untouched, including the tray's Quit item.
export function bindWindowTray(window, { Tray, Menu, icon }) {
  let tray;
  const dispose = () => {
    tray?.destroy();
    tray = null;
  };
  const restore = () => {
    if (window.isDestroyed()) return;
    if (window.isMinimized()) window.restore();
    window.show();
    window.focus();
    dispose();
  };
  const minimize = () => {
    if (window.isDestroyed()) return { ok: false, message: '視窗已關閉' };
    if (tray) return { ok: true };
    try {
      tray = new Tray(icon);
      tray.setToolTip('英雄聯盟抽籤工具 · 按一下開啟');
      tray.setContextMenu(Menu.buildFromTemplate([
        { label: '開啟抽籤工具', click: restore },
        { type: 'separator' },
        { label: '結束程式', click: () => { if (!window.isDestroyed()) window.close(); } }
      ]));
      tray.on('click', restore);
      window.hide();
      return { ok: true };
    } catch {
      dispose();
      return { ok: false, message: '無法建立系統匣圖示，請保留視窗或使用最小化' };
    }
  };
  window.on('closed', dispose);
  return { minimize, restore };
}
