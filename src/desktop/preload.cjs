const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('lolDesktop', {
  background: (action, value) => ipcRenderer.invoke('app:background', action, value),
  saveBoard: value => ipcRenderer.send('app:board', value),
  subscribe: (key, callback) => {
    if (!['background', 'stats', 'account', 'close-request'].includes(key)) return;
    const listener = (_, value) => callback(value);
    ipcRenderer.on('app:' + key, listener);
    if (key === 'close-request') ipcRenderer.send('app:close-ready');
    return () => ipcRenderer.removeListener('app:' + key, listener);
  },
  answerClose: action => ipcRenderer.invoke('app:answer-close', action),
  getVersion: () => ipcRenderer.invoke('app:version'),
  minimizeToTray: () => ipcRenderer.invoke('app:minimize-to-tray'),
  setLobbyFollow: (enabled) => ipcRenderer.invoke('lol:set-follow', enabled),
  onLobbyChange: (callback) => {
    const listener = (_event, reply) => callback(reply);
    ipcRenderer.on('lol:lobby-changed', listener);
    return () => ipcRenderer.removeListener('lol:lobby-changed', listener);
  },
  syncRoom: {
    discover: (options) => ipcRenderer.invoke('sync-room:discover', options),
    connect: (options) => ipcRenderer.invoke('sync-room:connect', options),
    command: (command) => ipcRenderer.invoke('sync-room:command', command),
    disconnect: () => ipcRenderer.invoke('sync-room:disconnect'),
    getState: () => ipcRenderer.invoke('sync-room:get-state'),
    onState: (callback) => {
      const listener = (_event, state) => callback(state);
      ipcRenderer.on('sync-room:state', listener);
      return () => ipcRenderer.removeListener('sync-room:state', listener);
    }
  },
  readLobby: () => ipcRenderer.invoke('lol:read-lobby'),
  applyRoles: (results, expectedName, roomResultId, expectedPlayerId) =>
    ipcRenderer.invoke('lol:apply-roles', results, expectedName, roomResultId, expectedPlayerId),
  initializeData: (legacy) => ipcRenderer.invoke('data:initialize', legacy),
  saveDataStats: (stats) => ipcRenderer.invoke('data:save-stats', stats),
  saveDataPreferences: (patch) => ipcRenderer.invoke('data:save-preferences', patch),
  changeDataDiscord: (action, payload) => ipcRenderer.invoke('data:discord-change', action, payload),
  sendDataDiscord: (results, destinationId) => ipcRenderer.invoke('data:discord-send', results, destinationId),
  importDataStats: (text, mode) => ipcRenderer.invoke('data:import-stats', text, mode),
  exportDataStats: () => ipcRenderer.invoke('data:export-stats'),
  openDataFolder: () => ipcRenderer.invoke('data:open-folder')
});
