'use strict';
const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('briskSetup', {
  state: () => ipcRenderer.invoke('setup:state'),
  save: (address) => ipcRenderer.invoke('setup:save', address),
});
