'use strict';
const { contextBridge, ipcRenderer } = require('electron');
const subscribe = channel => callback => {
  const listener = (_event, value) => callback(value);
  ipcRenderer.on(channel, listener);
  return () => ipcRenderer.removeListener(channel, listener);
};
contextBridge.exposeInMainWorld('keyboard', {
  getStatus: () => ipcRenderer.invoke('keyboard:status'),
  upload: value => ipcRenderer.invoke('keyboard:upload', value),
  cancelUpload: () => ipcRenderer.invoke('keyboard:cancel-upload'),
  readScreen: () => ipcRenderer.invoke('keyboard:read-screen'),
  screenPlayback: playing => ipcRenderer.invoke('keyboard:screen-playback',playing),
  readLighting: () => ipcRenderer.invoke('keyboard:read-lighting'),
  platform: process.platform,
  saveVividRipples: () => ipcRenderer.invoke('keyboard:vivid-ripples'),
  lighting: input => ipcRenderer.invoke('keyboard:lighting', input),
  liveFrame: colors => ipcRenderer.invoke('keyboard:frame', colors),
  musicBench: () => ipcRenderer.invoke('keyboard:music-bench'),
  editorMode: process.argv.includes('--ak820-editor-mode=gif')?'gif':'lighting',
  onEditorMode: subscribe('editor:mode'),
  onNotice: subscribe('editor:notice'),
  startAudio: source => ipcRenderer.invoke('audio:start', source),
  stopAudio: () => ipcRenderer.invoke('audio:stop'),
  onBands: subscribe('audio:bands'),
  onStop: subscribe('studio:stop'),
  onProgress: subscribe('keyboard:progress'),
  onStatus: subscribe('keyboard:status'),
});
