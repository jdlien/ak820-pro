import { version } from '../package.json';
import { loadScreen, saveScreen } from './screen-history.js';
import { setupLighting } from './lighting.js';
import { parseGIF, decompressFrames } from 'gifuct-js';

const $ = (id) => document.getElementById(id);
const api = window.keyboard;
const screenContext = $('screen').getContext('2d', { alpha: false });
const LIMITS = { bytes: 20 * 1024 * 1024, dimension: 2048, pixels: 30_000_000 };
let device = { connected: false, maxFrames: 60, autoSync: false };
const lighting = setupLighting(api, () => device);
$('app-version').textContent = 'v' + version;
function setEditorMode(mode) {
  const gif=mode==='gif';
  $('lighting-panel').hidden=gif;$('gif-panel').hidden=!gif;
  document.title=gif?'AK820 GIF Editor':'AK820 Lighting Editor';
  $('editor-title').textContent=gif?'GIF Editor':'Lighting Editor';
  $('editor-purpose').textContent=gif?'Fn+Delete toggles the stored animation on the keyboard.':'Saved lighting runs with the editor closed.';
  lighting.visibilityChanged();
  if(gif)refreshScreen();
}
let source = null;
let prepared = null;
let lastUpload = null;
let viewLastUpload = false;
const visibleScreen = () => viewLastUpload ? lastUpload : prepared;
let fit = 'cover';
let preparing = false;
let uploading = false;
let readingScreen = false;
let generation = 0;
let debounce;
let playing = true;
let previewIndex = 0;
let previewEpoch = performance.now();
let lastPaint = -1;
const pause = () => new Promise((resolve) => setTimeout(resolve, 0));
const clamp = (value, min, max) => Math.min(max, Math.max(min, value));
const errorText = (error) => error?.message || String(error);
const formatBytes = (bytes) => bytes < 1024 * 1024 ? `${(bytes / 1024).toFixed(0)} KB` : `${(bytes / 1024 / 1024).toFixed(2)} MB`;

function message(text, type = '') {
  $('message').textContent = text;
  $('message').className = `message ${type}`;
  $('message').hidden = !text;
}

function updateControls() {
  $('screen-playback').disabled=!device.connected||!device.editorSupported||uploading||!!device.busy;
  $('screen-playback').textContent=device.animationPlaying?'Show dashboard':'Show on keyboard';
  $('read-keyboard').disabled=!device.connected||!device.editorSupported||uploading||!!device.busy;
  $('cancel-upload').hidden = !uploading;
  $('upload-button').disabled = !device.editorSupported || !device.connected || device.link === 'receiver' || viewLastUpload || !prepared || preparing || uploading || !!device.busy;
  $('upload-button').querySelector('span').textContent = uploading ? 'Sending to keyboard…' : 'Send to keyboard';
  $('dropzone').disabled = uploading;
  $('replace-button').disabled = uploading;
  for (const id of ['fps', 'frame-limit', 'trim-start', 'fit-cover', 'fit-contain']) $(id).disabled = uploading;
  $('upload-hint').textContent = uploading
    ? (readingScreen ? 'Reading the keyboard’s animation. Keep USB connected; Cancel leaves the keyboard unchanged.' : 'Keep the USB cable connected until the transfer finishes.')
    : device.connected && !device.editorSupported ? 'Install the matching Studio firmware before sending or reading keyboard animations. You can edit and preview locally.'
    : device.connected && device.link === 'receiver' ? 'Connect by USB to upload. Local editing is available.'
    : viewLastUpload && source ? 'Switch to the draft preview to upload your edit.'
    : preparing ? 'Preparing the screen preview…'
      : !source ? 'Choose a file and connect your keyboard to begin.'
        : !prepared ? 'Adjust the settings or choose a file to prepare a preview.'
          : !device.connected ? 'Connect your keyboard in wired mode to send this animation.'
            : 'Ready to send. This replaces the animation on your keyboard.';
  document.body.classList.toggle('busy', uploading);
}

function applyStatus(status) {
  if (!status || typeof status !== 'object') return;
  const previousMax = device.maxFrames;
  device = { ...device, ...status };
  const maxFrames = Number.isInteger(device.maxFrames) && device.maxFrames > 0 ? Math.min(device.maxFrames, 1000) : 60;
  device.maxFrames = maxFrames;
  $('device-name').textContent = device.name || 'AJAZZ AK820 Pro';
  $('connection-pill').textContent = device.connected ? 'Connected' : 'Not connected';
  $('connection-pill').classList.toggle('connected', !!device.connected);
  $('connection-detail').textContent = device.message || (device.connected ? 'Wired connection ready.' : 'Connect by USB and switch the keyboard to wired mode.');
  $('frame-limit').max = String(maxFrames);
  $('frame-limit-hint').textContent = `${maxFrames}-frame app limit`;
  if (+$('frame-limit').value > maxFrames) $('frame-limit').value = maxFrames;
  if (previousMax !== maxFrames && source && !uploading) schedulePrepare();
  lighting.statusChanged();
  updateControls();
}

function animate(now) {
  const preview = visibleScreen();
  if (playing && preview) {
    const count = preview.previews.length;
    let index;
    if(preview.delaysMs){
      let at=Math.max(0,now-previewEpoch)%preview.delaysMs.reduce((sum,value)=>sum+value,0);
      index=0;while(index<count-1&&at>=preview.delaysMs[index]){at-=preview.delaysMs[index++];}
    }else index = Math.floor(Math.max(0, now - previewEpoch) / preview.interval) % count;
    if (index !== lastPaint) {
      screenContext.putImageData(preview.previews[index], 0, 0);
      lastPaint = previewIndex = index;
      $('preview-counter').textContent = `${index + 1} / ${count}`;
      $('preview-progress').style.width = `${(index + 1) / count * 100}%`;
    }
  }
  requestAnimationFrame(animate);
}

function refreshScreen() {
  const preview = visibleScreen();
  const count = preview?.previews.length || 0;
  previewEpoch = performance.now();
  lastPaint = -1;
  previewIndex = 0;
  $('preview-source').hidden = !(prepared && lastUpload);
  $('preview-source').textContent = viewLastUpload ? 'View draft' : 'View last upload';
  $('play-button').disabled = count < 2;
  $('preview-label').textContent = viewLastUpload && preview ? (preview.fromKeyboard ? 'READ FROM KEYBOARD' : 'LAST SENT BY STUDIO') :
    preview ? 'DRAFT' : source ? 'PREPARING PREVIEW' : 'NO SAVED UPLOAD';
  $('preview-note').textContent = preview && viewLastUpload ?
    preview.fromKeyboard ? 'Read directly from the keyboard’s stored animation. Read again after changing it elsewhere.' : `${preview.name} · Last successful upload from this computer. Use Read animation from keyboard to refresh it.` :
    preview ? 'Preview of your edit. Send it by wired USB to update the keyboard screen.' :
    'Upload an image or use Read animation from keyboard to preview the stored GIF.';
  if (preview) screenContext.putImageData(preview.previews[0], 0, 0);
  else screenContext.clearRect(0, 0, 128, 128);
  $('frame-count').textContent = count ? String(count) : '—';
  $('duration').textContent = count > 1 ? ((preview.delaysMs ? preview.delaysMs.reduce((sum,value)=>sum+value,0) : count * preview.interval) / 1000).toFixed(1) + ' s' : count ? 'Still' : '—';
  $('memory').textContent = count ? formatBytes(count * 128 * 128 * 2) : '—';
  $('preview-counter').textContent = count ? '1 / ' + count : '—';
  $('preview-progress').style.width = count ? (100 / count) + '%' : '0%';
  updateControls();
}

function setPrepared(value) {
  prepared = value;
  viewLastUpload = !source && !preparing && !!lastUpload;
  refreshScreen();
}

$('preview-source').onclick = () => {
  viewLastUpload = !viewLastUpload;
  refreshScreen();
};

function validateDimensions(width, height) {
  if (!Number.isInteger(width) || !Number.isInteger(height) || width < 1 || height < 1) throw new Error('The image has invalid dimensions.');
  if (width > LIMITS.dimension || height > LIMITS.dimension) throw new Error('Choose an image no larger than 2048 × 2048 pixels.');
}

function sniffImage(buffer) {
  const bytes = new Uint8Array(buffer);
  const view = new DataView(buffer);
  const text = (start, end) => String.fromCharCode(...bytes.subarray(start, end));
  if (bytes.length >= 10 && /^GIF8[79]a$/.test(text(0, 6))) return { kind: 'GIF' };
  if (bytes.length >= 24 && bytes[0] === 137 && text(1, 4) === 'PNG') return { kind: 'PNG', width: view.getUint32(16), height: view.getUint32(20) };
  if (bytes.length >= 12 && bytes[0] === 0xff && bytes[1] === 0xd8) {
    let offset = 2;
    while (offset + 4 <= bytes.length) {
      if (bytes[offset++] !== 0xff) throw new Error('This JPEG file is damaged.');
      while (bytes[offset] === 0xff) offset++;
      const marker = bytes[offset++];
      if (marker === 0xd9 || marker === 0xda) break;
      if (marker === 0x01 || (marker >= 0xd0 && marker <= 0xd7)) continue;
      if (offset + 2 > bytes.length) break;
      const length = view.getUint16(offset);
      if (length < 2 || offset + length > bytes.length) break;
      if ([0xc0, 0xc1, 0xc2, 0xc3, 0xc5, 0xc6, 0xc7, 0xc9, 0xca, 0xcb, 0xcd, 0xce, 0xcf].includes(marker) && length >= 8) {
        return { kind: 'JPEG', width: view.getUint16(offset + 5), height: view.getUint16(offset + 3) };
      }
      offset += length;
    }
    throw new Error('The JPEG dimensions could not be read.');
  }
  if (bytes.length >= 30 && text(0, 4) === 'RIFF' && text(8, 12) === 'WEBP') {
    const type = text(12, 16);
    if (type === 'VP8X') return { kind: 'WebP', width: 1 + bytes[24] + (bytes[25] << 8) + (bytes[26] << 16), height: 1 + bytes[27] + (bytes[28] << 8) + (bytes[29] << 16), animatedWebP: !!(bytes[20] & 2) };
    if (type === 'VP8 ' && bytes[23] === 0x9d && bytes[24] === 0x01 && bytes[25] === 0x2a) return { kind: 'WebP', width: view.getUint16(26, true) & 0x3fff, height: view.getUint16(28, true) & 0x3fff };
    if (type === 'VP8L' && bytes[20] === 0x2f) return { kind: 'WebP', width: 1 + ((bytes[22] & 0x3f) << 8 | bytes[21]), height: 1 + ((bytes[24] & 0xf) << 10 | bytes[23] << 2 | bytes[22] >> 6) };
  }
  throw new Error('Choose a valid GIF, PNG, JPEG or WebP image.');
}

async function loadFile(file) {
  if (!file || uploading) return;
  clearTimeout(debounce);
  const token = ++generation;
  preparing = true;
  $('processing-status').hidden = false;
  $('processing-text').textContent = 'Reading your image…';
  message('');
  source?.bitmap?.close();
  source = null;
  setPrepared(null);
  try {
    if (!file.size) throw new Error('This file is empty.');
    if (file.size > LIMITS.bytes) throw new Error('Choose a file smaller than 20 MB.');
    const buffer = await file.arrayBuffer();
    if (token !== generation) return;
    const info = sniffImage(buffer);
    let next;
    if (info.kind === 'GIF') {
      const gif = parseGIF(buffer);
      validateDimensions(gif.lsd.width, gif.lsd.height);
      const images = gif.frames.filter((frame) => frame.image);
      if (!images.length) throw new Error('This GIF does not contain any image frames.');
      let totalPixels = 0;
      let duration = 0;
      for (const frame of images) {
        const dim = frame.image.descriptor;
        validateDimensions(dim.width, dim.height);
        totalPixels += dim.width * dim.height;
        if (totalPixels > LIMITS.pixels) throw new Error('This GIF is too large to decode safely. Reduce its dimensions or number of frames, then try again.');
        if (dim.left >= gif.lsd.width || dim.top >= gif.lsd.height) throw new Error('This GIF contains a frame outside the image area.');
        duration += (frame.gce?.delay || 10) * 10;
      }
      next = { gif, images, width: gif.lsd.width, height: gif.lsd.height, duration, animated: images.length > 1, count: images.length, kind: 'GIF' };
    } else {
      validateDimensions(info.width, info.height);
      const mime = { PNG: 'image/png', JPEG: 'image/jpeg', WebP: 'image/webp' }[info.kind];
      const bitmap = await createImageBitmap(new Blob([buffer], { type: mime }));
      if (token !== generation) { bitmap.close(); return; }
      validateDimensions(bitmap.width, bitmap.height);
      next = { bitmap, width: bitmap.width, height: bitmap.height, duration: 0, animated: false, count: 1, kind: info.kind };
      if (info.animatedWebP) message('Animated WebP is imported as a still image. Use a GIF to upload an animation.');
    }
    if (token !== generation) { next.bitmap?.close(); return; }
    source = { ...next, name: file.name, size: file.size };
    $('drop-title').textContent = file.name;
    $('drop-description').textContent = 'Click to choose another file';
    $('file-detail').hidden = false;
    $('file-description').textContent = `${source.width} × ${source.height} · ${source.count} source ${source.count === 1 ? 'frame' : 'frames'} · ${formatBytes(file.size)}`;
    $('file-type').textContent = source.kind.toUpperCase();
    $('trim-control').hidden = !source.animated;
    $('trim-start').value = '0';
    $('trim-start').max = String(Math.max(0, (source.duration - 1) / 1000));
    $('trim-value').textContent = '0.0 s';
    await prepare(token);
  } catch (error) {
    if (token === generation) {
      source?.bitmap?.close();
      source = null;
      $('drop-title').textContent = 'Drop something you love';
      $('drop-description').textContent = 'Drag a GIF here, or browse files';
      $('file-detail').hidden = true;
      $('trim-control').hidden = true;
      viewLastUpload = !!lastUpload; refreshScreen();
      $('file-type').textContent = 'GIF + IMAGES';
      message(errorText(error), 'error');
    }
  } finally {
    if (token === generation) { preparing = false; $('processing-status').hidden = true; updateControls(); }
  }
}

function encodeScreen(input, output, context) {
  context.fillStyle = '#000';
  context.fillRect(0, 0, 128, 128);
  context.imageSmoothingEnabled = true;
  context.imageSmoothingQuality = 'high';
  const scale = fit === 'cover' ? Math.max(128 / input.width, 128 / input.height) : Math.min(128 / input.width, 128 / input.height);
  const width = input.width * scale;
  const height = input.height * scale;
  context.drawImage(input, (128 - width) / 2, (128 - height) / 2, width, height);
  const pixels = context.getImageData(0, 0, 128, 128);
  const bytes = new Uint8Array(128 * 128 * 2);
  for (let i = 0; i < 128 * 128; i++) {
    const p = i * 4;
    const red = pixels.data[p] >> 3;
    const green = pixels.data[p + 1] >> 2;
    const blue = pixels.data[p + 2] >> 3;
    const value = red << 11 | green << 5 | blue;
    bytes[i * 2] = value & 255;
    bytes[i * 2 + 1] = value >> 8;
    pixels.data[p] = Math.round(red * 255 / 31);
    pixels.data[p + 1] = Math.round(green * 255 / 63);
    pixels.data[p + 2] = Math.round(blue * 255 / 31);
  }
  output.frames.push(bytes);
  output.previews.push(pixels);
}

async function prepare(token) {
  if (!source) return;
  preparing = true;
  $('processing-status').hidden = false;
  $('processing-text').textContent = 'Preparing your screen preview…';
  setPrepared(null);
  const current = source;
  const fps = clamp(Math.round(+$('fps').value || 10), 2, 30);
  const max = clamp(Math.round(+$('frame-limit').value || device.maxFrames), 1, device.maxFrames);
  $('fps').value = fps;
  $('frame-limit').value = max;
  const interval = Math.max(2, Math.floor(1000 / fps / 2) * 2);
  const start = clamp(+$('trim-start').value * 1000 || 0, 0, Math.max(0, current.duration - 1));
  const targetCount = current.animated ? Math.min(max, Math.max(1, Math.ceil((current.duration - start) / interval))) : 1;
  const result = { frames: [], previews: [], interval };
  const destination = document.createElement('canvas');
  destination.width = destination.height = 128;
  const targetContext = destination.getContext('2d', { willReadFrequently: true, alpha: false });
  try {
    await pause();
    if (token !== generation) return;
    if (current.bitmap) encodeScreen(current.bitmap, result, targetContext);
    else {
      const composite = document.createElement('canvas');
      composite.width = current.width;
      composite.height = current.height;
      const context = composite.getContext('2d', { willReadFrequently: true });
      const patchCanvas = document.createElement('canvas');
      const patchContext = patchCanvas.getContext('2d');
      const backgroundIndex = current.gif.lsd.backgroundColorIndex;
      const background = current.gif.gct?.[backgroundIndex];
      const firstTransparentIndex = current.images[0].gce?.extras.transparentColorGiven ? current.images[0].gce.transparentColorIndex : null;
      if (background && firstTransparentIndex === null) {
        context.fillStyle = `rgb(${background.join(',')})`;
        context.fillRect(0, 0, composite.width, composite.height);
      }
      let elapsed = 0;
      for (let i = 0; i < current.images.length && result.frames.length < targetCount; i++) {
        if (token !== generation) return;
        const raw = current.images[i];
        const [frame] = decompressFrames({ ...current.gif, frames: [raw] }, true);
        const { left, top, width, height } = frame.dims;
        const restore = frame.disposalType === 3 ? context.getImageData(0, 0, composite.width, composite.height) : null;
        patchCanvas.width = width;
        patchCanvas.height = height;
        patchContext.putImageData(new ImageData(frame.patch, width, height), 0, 0);
        context.drawImage(patchCanvas, left, top);
        const end = elapsed + (frame.delay || 100);
        while (result.frames.length < targetCount && start + result.frames.length * interval < end) {
          encodeScreen(composite, result, targetContext);
        }
        if (frame.disposalType === 2) {
          context.clearRect(left, top, width, height);
          if (background && frame.transparentIndex === undefined) {
            context.fillStyle = `rgb(${background.join(',')})`;
            context.fillRect(left, top, width, height);
          }
        } else if (frame.disposalType === 3 && restore) {
          context.putImageData(restore, 0, 0);
        }
        elapsed = end;
        $('processing-text').textContent = `Preparing frame ${i + 1} of ${current.images.length}…`;
        await pause();
      }
    }
    if (token !== generation) return;
    if (!result.frames.length) throw new Error('No image frames could be prepared.');
    setPrepared(result);
  } catch (error) {
    if (token === generation) {
      $('preview-label').textContent = 'PREVIEW UNAVAILABLE';
      message(`Could not prepare this image. ${errorText(error)}`, 'error');
    }
  } finally {
    if (token === generation) { preparing = false; $('processing-status').hidden = true; updateControls(); }
  }
}

function schedulePrepare() {
  if (!source || uploading) return;
  clearTimeout(debounce);
  const token = ++generation;
  preparing = true;
  setPrepared(null);
  $('processing-status').hidden = false;
  $('processing-text').textContent = 'Preparing your screen preview…';
  debounce = setTimeout(() => prepare(token), 180);
}

function onProgress(progress) {
  if (!uploading) return;
  let value = typeof progress === 'number' ? progress : progress?.percent ?? progress?.percentage;
  if (progress?.phase === 'committing' || progress?.phase === 'done') $('cancel-upload').disabled = true;
  if (value === undefined && progress?.total) value = (progress.current ?? progress.sent ?? progress.completed ?? 0) / progress.total * 100;
  if (!Number.isFinite(value)) return;
  value = clamp(Math.round(value), 0, 100);
  $('upload-meter').setAttribute('aria-valuenow', String(value));
  $('upload-meter').querySelector('span').style.width = `${value}%`;
  $('upload-percent').textContent = `${value}%`;
}

$('screen-playback').onclick=async()=>{try{const state=await api.screenPlayback(!device.animationPlaying);applyStatus(state);}catch(error){message(error.message,'error');}};
$('read-keyboard').onclick = async () => {
  if(uploading||device.busy)return;
  uploading=true;readingScreen=true;$('cancel-upload').disabled=false;
  $('upload-progress').hidden=false;onProgress(0);updateControls();message('Reading the stored animation. You can cancel without changing the keyboard.');
  try {
    const result=await api.readScreen();
    const previews=result.frames.map(raw=>{
      const frame=new ImageData(128,128),bytes=new Uint8Array(raw);
      for(let i=0;i<16384;i++){
        const color=bytes[i*2]|bytes[i*2+1]<<8,p=i*4;
        frame.data[p]=Math.round((color>>11)*255/31);frame.data[p+1]=Math.round(((color>>5)&63)*255/63);
        frame.data[p+2]=Math.round((color&31)*255/31);frame.data[p+3]=255;
      }
      return frame;
    });
    lastUpload={previews,interval:result.delaysMs[0],delaysMs:result.delaysMs,name:result.name,fromKeyboard:true};
    viewLastUpload=true;refreshScreen();await saveScreen(lastUpload);message('Loaded the animation directly from the keyboard.','success');
  }catch(error){message(error.message,'error');}
  finally{uploading=false;readingScreen=false;updateControls();}
};
$('cancel-upload').onclick = () => { $('cancel-upload').disabled = true; void api.cancelUpload().catch(e => message(e.message,'error')); };
$('file-input').addEventListener('change', (event) => { loadFile(event.target.files[0]); event.target.value = ''; });
$('dropzone').addEventListener('click', () => $('file-input').click());
$('replace-button').addEventListener('click', () => $('file-input').click());
document.addEventListener('dragover', (event) => event.preventDefault());
document.addEventListener('drop', (event) => event.preventDefault());
for (const name of ['dragenter', 'dragover']) $('dropzone').addEventListener(name, (event) => { event.preventDefault(); if (!uploading) $('dropzone').classList.add('dragging'); });
for (const name of ['dragleave', 'drop']) $('dropzone').addEventListener(name, () => $('dropzone').classList.remove('dragging'));
$('dropzone').addEventListener('drop', (event) => { event.preventDefault(); loadFile(event.dataTransfer.files[0]); });
for (const mode of ['cover', 'contain']) $(`fit-${mode}`).addEventListener('click', () => {
  fit = mode;
  for (const value of ['cover', 'contain']) { $(`fit-${value}`).classList.toggle('selected', mode === value); $(`fit-${value}`).setAttribute('aria-pressed', String(mode === value)); }
  schedulePrepare();
});
for (const id of ['fps', 'frame-limit']) $(id).addEventListener('change', schedulePrepare);
$('trim-start').addEventListener('input', () => { $('trim-value').textContent = `${(+$('trim-start').value).toFixed(1)} s`; schedulePrepare(); });
$('cancel-button').addEventListener('click', () => {
  generation++;
  clearTimeout(debounce);
  preparing = false;
  $('processing-status').hidden = true;
  $('preview-label').textContent = source ? 'PREPARATION CANCELED' : lastUpload ? 'LAST SENT BY STUDIO' : 'NO SAVED UPLOAD';
  message('Image preparation canceled. Adjust a setting or choose a file to try again.');
  updateControls();
});
$('play-button').addEventListener('click', () => {
  playing = !playing;
  if (playing && visibleScreen()) previewEpoch = performance.now() - previewIndex * visibleScreen().interval;
  $('play-button').textContent = playing ? 'Ⅱ' : '▶';
  $('play-button').setAttribute('aria-label', playing ? 'Pause preview' : 'Play preview');
  $('play-button').title = playing ? 'Pause preview' : 'Play preview';
});
$('upload-button').addEventListener('click', async () => {
  if (!api || !device.connected || device.link === 'receiver' || viewLastUpload || !prepared || preparing || uploading) return;
  uploading = true;
  $('cancel-upload').disabled = false;
  $('upload-progress').hidden = false;
  onProgress(0);
  updateControls();
  message('');
  try {
    const result = await api.upload({ frames: prepared.frames, delaysMs: prepared.frames.map(() => prepared.interval) });
    if (!result?.sent) throw new Error(result?.message || 'The connection service did not confirm that the transfer was sent.');
    onProgress(100);
    lastUpload = { previews: prepared.previews, interval: prepared.interval, name: source.name };
    viewLastUpload = true;
    refreshScreen();
    let storageWarning = '';
    try { await saveScreen(lastUpload); }
    catch { storageWarning = ' Studio could not save this preview for the next session.'; }
    const confirmation = result.message || 'Animation data sent.';
    message((/check.*keyboard/i.test(confirmation) ? confirmation : `${confirmation} Check your keyboard display to confirm the result.`) + storageWarning, 'success');
  } catch (error) { message(`Upload did not complete. ${errorText(error)} Check the keyboard before retrying.`, 'error'); }
  finally { uploading = false; updateControls(); }
});

refreshScreen();
loadScreen().then(saved => {
  if (saved && !lastUpload) {
    lastUpload = saved;
    viewLastUpload = !source && !preparing;
    refreshScreen();
  }
}).catch(() => {});
requestAnimationFrame(animate);
updateControls();
if (api) {
  api.onStatus?.(applyStatus);
  api.onProgress?.(onProgress);
  api.getStatus().then(applyStatus).catch(error => { $('connection-detail').textContent = errorText(error); });
} else {
  $('connection-detail').textContent = 'Open AK820 Agent to apply your changes.';
}

api?.onEditorMode?.(setEditorMode);
api?.onNotice?.(text=>message(text));
setEditorMode(api?.editorMode||'lighting');
