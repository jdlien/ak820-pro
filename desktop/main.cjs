'use strict';
const path = require('node:path');
const { pathToFileURL } = require('node:url');
const { app, BrowserWindow, ipcMain, powerMonitor, dialog, session } = require('electron');
const { KeyboardService } = require('./src/qmk-service.cjs');
const fs = require('node:fs');
const os = require('node:os');
// Reuse the owner's saved Studio palettes and screen history.
app.setPath('userData', path.join(app.getPath('appData'), 'ak820-studio'));
function helperCLI() {
  const name = process.platform === 'win32' ? 'ak820.exe' : 'ak820';
  const candidates = [process.env.AK820_CLI, path.join(process.resourcesPath, name),
    path.join(__dirname, 'native', name), path.join(__dirname, '..', 'ak820-agent', 'target', 'release', name),
    path.join(os.homedir(), '.local/share/ak820-agent/bin', name), '/usr/bin/ak820'];
  return candidates.find(file => file && fs.existsSync(file)) || name;
}
if (process.platform === 'linux' && !app.commandLine.hasSwitch('ozone-platform'))
  app.commandLine.appendSwitch('ozone-platform','x11');
const { captureMonitor } = require('./src/linux-audio.cjs');
// Wireless Music Rhythm stays in hardware qualification until physically verified.
const wirelessMusicBench = process.argv.includes('--test-receiver-music');
process.env.AK820_MUSIC_BENCH = wirelessMusicBench ? '1' : '0';
const keyboard = new KeyboardService({cli:helperCLI(),storage:path.join(app.getPath('userData'),'qmk-transfers')});
let stopMonitor, audioIntent;
async function stopAudio() {
  audioIntent = null;
  stopMonitor?.();
  stopMonitor = null;
  await keyboard.stopFrames();
}
let editorMode = process.argv.includes('--editor=gif') ? 'gif' : 'lighting';
let window;
let timer;
let quitting = false;
const localPage = pathToFileURL(path.join(__dirname, 'renderer', 'index.html')).href;
if (!app.requestSingleInstanceLock()) app.quit();
else {
  app.on('second-instance', (_event,argv) => {
    if (keyboard.busy) {
      window?.webContents.send('editor:notice','Finish or cancel the current transfer before opening another editor.');
      window?.focus();
      return;
    }
    editorMode=argv.includes('--editor=gif')?'gif':'lighting';
    window?.webContents.send('editor:mode',editorMode);
    window?.setTitle(editorMode==='gif'?'AK820 GIF Editor':'AK820 Lighting Editor');
    if (window) { if (window.isMinimized()) window.restore(); window.focus(); }
  });
  app.whenReady().then(() => {
    // This app needs no network access and loads only bundled assets.
    session.defaultSession.webRequest.onBeforeRequest((details, callback) =>
      callback({ cancel: !['file:', 'data:', 'blob:', 'devtools:'].some(p => details.url.startsWith(p)) }));
    const local = contents => contents === window?.webContents && contents.getURL() === localPage;
    session.defaultSession.setPermissionRequestHandler((contents, permission, callback, details) => {
      const microphone = permission === 'media' && audioIntent === 'microphone' &&
        details.mediaTypes?.length === 1 && details.mediaTypes[0] === 'audio';
      callback(local(contents) && (microphone || (permission === 'display-capture' && audioIntent === 'playback')));
    });
    session.defaultSession.setDisplayMediaRequestHandler((request, callback) => {
      if (['win32','darwin'].includes(process.platform) && audioIntent === 'playback' && request.audioRequested &&
          request.frame === window.webContents.mainFrame && request.frame.url === localPage)
        callback({ video: request.frame, audio: 'loopback' });
      else callback(null);
    }, {useSystemPicker:process.platform === 'darwin'});
    window = new BrowserWindow({
      title: editorMode==='gif'?'AK820 GIF Editor':'AK820 Lighting Editor', width: 1240, height: 900, minWidth: 760, minHeight: 650,
      backgroundColor: '#111216', autoHideMenuBar: true,
      webPreferences: { additionalArguments:['--ak820-editor-mode='+editorMode], preload: path.join(__dirname, 'preload.cjs'), contextIsolation: true, backgroundThrottling: false,
        nodeIntegration: false, sandbox: true, webSecurity: true },
    });
    window.setMenu(null);
    window.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
    window.webContents.on('will-navigate', event => event.preventDefault());
    window.webContents.on('will-attach-webview', event => event.preventDefault());
    window.loadFile(path.join(__dirname, 'renderer', 'index.html'));
    const handle = (channel, callback) => ipcMain.handle(channel, async (event, ...args) => {
      if (event.senderFrame !== window.webContents.mainFrame || event.senderFrame.url !== localPage)
        throw new Error('Only the local app can control the keyboard.');
      return callback(...args);
    });
    // Status polling uses the Agent. The lighting view reads its scene separately.
    handle('keyboard:status', () => keyboard.refreshAgentState());
    timer = setInterval(() => void keyboard.refreshAgentState().catch(() => {}), 5000);
    handle('keyboard:upload', async input => { await stopAudio(); return keyboard.upload(input); });
    handle('keyboard:cancel-upload', () => keyboard.cancelUpload());
    handle('keyboard:read-screen', async () => { await stopAudio(); return keyboard.readScreen(); });
    handle('keyboard:screen-playback', playing => keyboard.screenPlayback(playing));
    handle('keyboard:read-lighting', () => keyboard.readLighting());
    handle('keyboard:vivid-ripples', () => keyboard.operation(() => keyboard.run(['vivid-ripples'])));
    handle('keyboard:lighting', async input => { await stopAudio(); return keyboard.lighting(input); });
    handle('keyboard:frame', colors => keyboard.liveFrame(colors));
    handle('keyboard:music-bench', () => wirelessMusicBench);
    handle('audio:stop', stopAudio);
    handle('audio:start', async source => {
      await stopAudio();
      if (!['microphone','playback'].includes(source)) throw new Error('Unknown audio source.');
      audioIntent = source;
      if (source === 'playback' && process.platform === 'linux') {
        stopMonitor = captureMonitor(bands => window.webContents.send('audio:bands', bands),
          reason => { stopAudio(); window.webContents.send('studio:stop', reason); });
        return 'monitor';
      }
      return source;
    });
    window.webContents.on('render-process-gone', () => { stopAudio(); void keyboard.closeHandles(); });
    window.on('closed', stopAudio);
    powerMonitor.on('suspend', () => {
      stopAudio();
      window.webContents.send('studio:stop', 'Computer suspended. Start live lighting again after wake.');
    });
    keyboard.on('status', value => {
      if (!window.isDestroyed()) window.webContents.send('keyboard:status', value);
    });
    keyboard.on('progress', value => {
      if (!window.isDestroyed()) window.webContents.send('keyboard:progress', value);
    });
    window.on('close', event => {
      if (quitting) return;
      if (keyboard.blocksClose) {
        event.preventDefault();
        void dialog.showMessageBox(window, {
          type: 'info', title: 'Keyboard operation in progress',
          message: 'Let the current transfer finish before closing the editor.', buttons: ['OK'],
        });
      }
    });
  });
  app.on('window-all-closed', () => app.quit());
  app.on('before-quit', event => {
    if (quitting) return;
    if (keyboard.blocksClose) { event.preventDefault(); return; }
    event.preventDefault();
    quitting = true;
    clearInterval(timer);
    void keyboard.closeHandles().finally(() => app.quit());
  });
}
