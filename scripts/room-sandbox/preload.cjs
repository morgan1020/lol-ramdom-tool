const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('sandbox', {
  act: (action, id = 0) => ipcRenderer.invoke('sandbox:act', action, id),
  onState: callback => ipcRenderer.on('sandbox:state', (_, value) => callback(value))
});
