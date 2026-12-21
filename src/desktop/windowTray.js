export function createAppTray({ Tray, Menu, icon, getWindow, createWindow, quit, dialog, store }) {
  let tray, asking = false, bounds;
  let readyWindow, pendingWindow;
  function ready(window) {
    if (readyWindow === window) return;
    readyWindow = window;
    const contents = window.webContents;
    const reset = () => {
      window.removeListener('closed', reset);
      contents.removeListener('did-start-loading', reset);
      if (pendingWindow === window) pendingWindow = null;
      if (readyWindow === window) readyWindow = null;
    };
    contents.once('did-start-loading', reset);
    window.once('closed', reset);
  }
  function answer(window, action) {
    if (window !== pendingWindow || !['tray', 'quit', 'cancel'].includes(action)) return;
    if (action === 'tray') {
      const result = minimize();
      if (!result.ok) return result;
    }
    pendingWindow = null;
    if (action === 'quit') quit();
    return { ok: true };
  }
  function restore() {
    const window = getWindow();
    if (!window || window.isDestroyed()) createWindow(bounds);
    else {
      if (window.isMinimized()) window.restore();
      window.show();
      window.focus();
    }
    dispose();
  }
  function dispose() { tray?.destroy(); tray = null; }
  function minimize() {
    const window = getWindow();
    if (!window || tray) return { ok: true };
    try {
      tray = new Tray(icon);
      tray.setToolTip('英雄聯盟抽籤工具');
      tray.setContextMenu(Menu.buildFromTemplate([
        { label: '開啟抽籤工具', click: restore }, { type: 'separator' },
        { label: '完全結束程式', click: quit }
      ]));
      tray.on('click', restore);
      tray.on('double-click', restore);
      bounds = window.getNormalBounds();
      window.destroy();
      return { ok: true };
    } catch {
      dispose();
      return { ok: false, message: '無法縮至系統匣' };
    }
  }
  async function close(window) {
    if (asking || pendingWindow === window) return;
    asking = true;
    try {
      let action = store.state?.preferences.closeAction || 'ask';
      if (action === 'ask' && readyWindow === window && !window.webContents.isCrashed()) {
        pendingWindow = window;
        window.webContents.send('app:close-request');
        return;
      }
      // Startup failure may leave no React UI to handle the request.
      if (action === 'ask') {
        const { response, checkboxChecked } = await dialog.showMessageBox(window, {
          message: '要將抽籤工具縮小到系統匣嗎？', detail: '背景執行時仍可接收好友的抽籤結果。',
          buttons: ['完全結束', '縮小到系統匣', '取消'], defaultId: 1, cancelId: 2, checkboxLabel: '記住我的選擇'
        });
        if (response === 2) return;
        action = response === 1 ? 'tray' : 'quit';
        if (checkboxChecked) await store.savePreferences({ closeAction: action }).catch(() => dialog.showErrorBox('無法記住選擇', '請檢查資料檔。'));
      }
      if (action === 'quit') quit();
      else minimize();
    } finally { asking = false; }
  }
  return { restore, minimize, dispose, close, ready, answer };
}
