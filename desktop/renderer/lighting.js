import { setupBrightness } from './brightness.js';
import { setupPalettes } from './palettes.js';
import geometry from '../third-party/webhid/layout.cjs';
import onboard from '../third-party/webhid/modes.cjs';
import effects from '../src/effects.cjs';
const { FACTORY_KEYS: keys, BOARD_WIDTH: width, BOARD_HEIGHT: height } = geometry;
const $ = id => document.getElementById(id);
const value = id => $(id).value;
const show = (id, yes) => { $(id).hidden = !yes; };
const option = (label, val = label) => new Option(label, val);

// DOM physical key codes are layout-independent, as are the board's HID usages.
function usageFor(code) {
  if (/^Key[A-Z]$/.test(code)) return 4 + code.charCodeAt(3) - 65;
  if (/^Digit[0-9]$/.test(code)) return 30 + (+code.slice(5) + 9) % 10;
  if (/^F([1-9]|1[0-2])$/.test(code)) return 57 + Number(code.slice(1));
  return {
    Enter:40, Escape:41, Backspace:42, Tab:43, Space:44, Minus:45, Equal:46,
    BracketLeft:47, BracketRight:48, Backslash:49, Semicolon:51, Quote:52, Backquote:53,
    Comma:54, Period:55, Slash:56, CapsLock:57, Home:74, PageUp:75, Delete:76,
    PageDown:78, ArrowRight:79, ArrowLeft:80, ArrowDown:81, ArrowUp:82,
    ControlLeft:224, ShiftLeft:225, AltLeft:226, MetaLeft:227, ControlRight:228,
    ShiftRight:229, AltRight:230, MetaRight:231,
  }[code];
}

export function setupLighting(api, status) {
  const colors = keys.map(() => '#46d7ae');
  const assignments = keys.map(() => 'Ripples');
  const liveColors = [...colors];
  let phaseStart = performance.now();
  let origin = keys.find(k => k.name === 'G') || keys[0];
  let presses = [];
  let pressCount = 0;
  let previewTimer;
  let lastFrame;
  let previousType = 'mode';
  const paletteChoice = { mode:'Vivid Rainbow', live:'Vivid Rainbow' };
  const selected = new Set(keys.map((_,i) => i));
  let running = false, epoch = 0, timer, sending = false, stream, audio, analyser;
  let wirelessMusicBench = false;
  let bands = Array(21).fill(0);
  const canvas = $('key-map'), ctx = canvas.getContext('2d');
  ctx.scale(canvas.width/width, canvas.height/height);
  const info = text => { $('light-status').textContent = text; };
  let edited = false;
  let revision = 0;
  function markEdited() {
    edited = true;
    revision++;
    if ($('light-status').textContent === 'Reading saved lighting…') info('');
  }
  const panel = $('lighting-panel');
  for (const event of ['input', 'change']) panel.addEventListener(event, markEdited, true);
  for (const id of ['edit-palette', 'paint', 'assign', 'clear-map', 'atlas', 'topo', 'restore-map']) {
    $(id).addEventListener('click', markEdited, true);
  }
  const palette = setupPalettes(() => { markEdited(); stop(); info(''); }, info);
  palette.select(paletteChoice.mode);
  function studioMode() {
    return value('light-type') === 'mode' && +value('light-mode') !== 20 && !!palette.colors();
  }
  for (const mode of onboard.LIGHT_MODES) $('light-mode').add(option(mode.name,mode.id));
  $('light-mode').value='15';
  const mixed = option('Mixed effects', '');
  mixed.disabled = true;
  $('live-effect').add(mixed);
  for (const name of effects.names) $('live-effect').add(option(name));
  for (const [i,key] of keys.entries()) $('key-picker').add(option(key.name,i));
  $('live-effect').value = 'Ripples';
  const brightnessCurve = setupBrightness(() => draw());
  function hasRipples() {
    return value('light-type') === 'live' ? assignments.includes('Ripples') :
      value('light-type') === 'mode' && +value('light-mode') === 15;
  }
  function previewFrame() {
    const type = value('light-type');
    const seconds = (performance.now() - phaseStart) / 1000;
    const brightness = brightnessCurve.gain();
    let rippleFrame;
    if (hasRipples()) {
      const now = performance.now()/1000;
      let active = presses;
      if (!running && !presses.length) {
        active = [effects.demoRipple(origin,seconds,now,+value('led-speed'),palette.colors()?.length || 6)];
      }
      rippleFrame = effects.rippleColors(palette.colors(),active,now,brightness,+value('led-speed'),
        palette.value === 'single' ? (type === 'mode' ? keys.map(()=>value('led-color')) : liveColors) : undefined);
      if (type === 'mode') return rippleFrame;
    }
    if (type === 'live') return effects.liveColors(assignments,liveColors,seconds * (+value('led-speed') / 3),
      brightness,palette.value !== 'single',palette.colors(),rippleFrame);
    if (type === 'mode') return effects.onboardColors(+value('light-mode'),value('led-color'),palette.value !== 'single',
      brightness,+value('led-speed'),+value('led-direction'),seconds,origin,palette.colors());
    if (type === 'map') return colors.map(color => {
      const rgb = [1,3,5].map(i => Math.round(parseInt(color.slice(i,i+2),16) * brightness));
      return '#' + rgb.map(v => v.toString(16).padStart(2,'0')).join('');
    });
    return keys.map(() => '#000000');
  }
  function draw(frame = previewFrame()) {
    lastFrame = frame;
    ctx.clearRect(0,0,width,height);
    ctx.textAlign = 'center'; ctx.textBaseline = 'middle'; ctx.font = '8px sans-serif';
    keys.forEach((k,i) => {
      ctx.fillStyle = frame[i]; ctx.fillRect(k.x+1,k.y+1,k.w-2,k.h-2);
      ctx.strokeStyle = !$('key-editor').hidden && $('key-editor').open && selected.has(i) ? '#ffffff' : '#44484f';
      ctx.strokeRect(k.x+1,k.y+1,k.w-2,k.h-2);
      ctx.fillStyle = '#15171b'; ctx.fillRect(k.x+2,k.y+k.h-13,k.w-4,11);
      ctx.fillStyle = 'white'; ctx.fillText(k.name,k.x+k.w/2,k.y+k.h-7,k.w-4);
    });

  }
  function primaryAction() {
    const type = value('light-type');
    const receiver = status().link === 'receiver';
    if (type === 'music') return receiver ? 'previewMusic' : 'play';
    return 'apply';
  }
  function isFixedRippleSelection() {
    return +value('light-mode') === 15 && value('light-type') === 'mode' &&
      palette.value === 'Vivid Rainbow';
  }
  function update() {
    const type = value('light-type'), live = type === 'live', music = type === 'music', mode = type === 'mode';
    const m = onboard.LIGHT_MODES.find(m => m.id === +value('light-mode'));
    show('mode-field',mode); show('live-field',live); show('music-tools',music);
    show('key-editor',live || type === 'map');
    $('selection').textContent = selected.size + ' of ' + keys.length + ' keys selected.';
    show('selection',!music);
    show('color-field',true); show('bright-field',!music && (!mode || m.id !== 20));
    show('palette-tools',live || (mode && m.id !== 20));
    palette.setSingleColor(value('led-color'));
    // QMK scenes support a single color or palette on every effect.
    show('speed-field',live || (mode && m.speed));
    show('direction-field',mode && m.direction !== 'none'); show('assign',live);
    for (const id of ['clear-map','atlas','topo','restore-map']) show(id,type === 'map');
    show('mic-field',music && value('audio-source') === 'microphone');
    const dirs = m.direction === 'vertical' ? [['Up',2],['Down',3]] : [['Right',0],['Left',1]];
    if ($('led-direction').dataset.axis !== m.direction) {
      $('led-direction').replaceChildren(...dirs.map(([label,v]) => option(label,v)));
      $('led-direction').dataset.axis = m.direction;
    }
    const device = status();
    const receiver = device.connected && device.link === 'receiver';
    const unavailable = !device.connected || !!device.busy || sending;
    const custom = studioMode();
    const staticPalette = custom && m.id === 1;
    const streamPalette = custom && !staticPalette;
    const action = primaryAction();
    show('light-apply',action !== 'previewMusic');
    const actionLabels = {
      apply: 'Save to keyboard', staticPalette: 'Save to keyboard', still: 'Save still frame to keyboard',
      play: running === 'keyboard' ? 'Restart Studio playback' : 'Play while Studio is open',
    };
    $('light-apply').textContent = actionLabels[action] || 'Save to keyboard';
    if (sending) $('light-apply').textContent = 'Applying…';
    const fixedRipple = device.fixedRipples && isFixedRippleSelection();
    if (fixedRipple) {
      show('bright-field', false);
      show('speed-field', false);
      if (!sending) $('light-apply').textContent = 'Save Vivid Rainbow Ripples';
    }
    show('curve-panel',!$('bright-field').hidden);
    $('light-apply').disabled = unavailable || receiver || !(device.editorSupported || fixedRipple);
    if (receiver) $('light-apply').textContent = 'Connect USB to save';
    show('snapshot',false);
    $('snapshot').disabled = unavailable || !!running;
    show('preview-music',music && !running);
    $('light-guide').textContent = {
      mode: hasRipples() ? 'This preview demonstrates a ripple. Saved Ripples respond to your typing in every application.' : 'Choose an effect and palette, preview the colors, then save to the keyboard.',
      live: 'Choose an effect to see it move. Changes apply to all keys unless you select a group under Edit individual keys.',
      map: 'Choose a preset or select keys and paint them, then apply the colors to the keyboard.',
      music: 'Choose a sound source and start a preview or play on the keyboard.',
    }[type];
    const name = $('light-palette').selectedOptions[0]?.text || '';
    const link = receiver ? '2.4 GHz' : 'USB';
    let hint = 'Save this effect, palette, and key assignments to the keyboard. It runs in every app and after Studio closes, including over 2.4 GHz.';
    if (type === 'music') hint = 'Music reacts to audio on this computer while playback runs. Other lighting effects are stored on the keyboard.';
    if (!device.connected || receiver) hint = 'Connect the USB data cable to save changes. The slider may stay on 2.4 GHz. You can unplug the cable after saving.';
    else if (fixedRipple) hint = 'Save the firmware’s Vivid Rainbow Ripples. Adjust its brightness and speed on the keyboard.';
    else if (device.fixedRipples) hint = 'This firmware can save Ripples with Vivid Rainbow. Custom colors and effects require the editor firmware.';
    if (device.busy) hint = 'Waiting for the current keyboard operation to finish.';
    $('output-hint').textContent = hint;
    show('light-stop',running);
    show('test-ripple',running && hasRipples());
  }
  function stop(reason) {
    const active = running;
    presses = [];
    running = false; epoch++; clearTimeout(timer);
    stream?.getTracks().forEach(t => t.stop()); stream = null;
    if (audio) void audio.close().catch(() => {});
    audio = analyser = null;
    if (active) { void api?.stopAudio?.(); if (reason) info(reason); }
    update(); draw();
  }
  async function microphones() {
    if (!navigator.mediaDevices) return;
    const devices = await navigator.mediaDevices.enumerateDevices();
    const old = value('mic-device');
    $('mic-device').replaceChildren(option('System default',''), ...devices.filter(d => d.kind === 'audioinput' && d.deviceId)
      .map((d,i) => option(d.label || 'Microphone '+(i+1),d.deviceId)));
    if ([...$('mic-device').options].some(o => o.value === old)) $('mic-device').value = old;
  }
  async function startAudio(id) {
    const source = value('audio-source');
    const method = await api.startAudio(source);
    if (epoch !== id || method === 'monitor') return;
    const mic = value('mic-device');
    const media = method === 'playback' ? await navigator.mediaDevices.getDisplayMedia({audio:true,video:true}) :
      await navigator.mediaDevices.getUserMedia({audio:mic ? {deviceId:{exact:mic}} : true,video:false});
    if (!media.getAudioTracks().some(track => track.readyState === 'live')) {
      media.getTracks().forEach(track => track.stop());
      throw new Error('Audio capture is unavailable. Allow audio recording in the operating system settings or choose a microphone input.');
    }
    if (id !== epoch) { media.getTracks().forEach(t => t.stop()); return; }
    stream = media;
    media.getVideoTracks().forEach(t => t.stop());
    if (!media.getAudioTracks().length) throw new Error('No audio track was available.');
    media.getAudioTracks()[0].onended = () => stop('Audio input disconnected.');
    audio = new AudioContext(); analyser = audio.createAnalyser(); analyser.fftSize = 2048;
    audio.createMediaStreamSource(media).connect(analyser);
    await audio.resume();
    if (source === 'microphone') await microphones();
  }
  async function play(type, hardware) {
    running = hardware ? 'keyboard' : 'preview'; const id = ++epoch, start = performance.now();
    bands = Array(21).fill(0);
    update();
    if (hasRipples()) {
      canvas.focus({preventScroll:true});
      presses = [];
    }
    if (type === 'music') await startAudio(id);
    const receiverMusic = status().link === 'receiver' && type === 'music' && wirelessMusicBench;

    if (id !== epoch) return;
    info(receiverMusic && hardware ? 'Hardware test: receiver music profile 1, background 0. Compare with the physical LEDs.' : hardware ? (hasRipples() ? 'Ripples ready. Press a key in the Lighting tab to light a ring there. The keys stay dark between presses.' : 'Sending live lighting over USB.') : 'Preview on this computer. Wired USB enables live keyboard output.');
    async function tick() {
      if (id !== epoch) return;
      try {
        if (analyser) {
          const samples = new Float32Array(analyser.fftSize);
          analyser.getFloatTimeDomainData(samples);
          bands = effects.spectrum(samples,audio.sampleRate);
        }
        let palette = value('music-palette');
        if (palette === 'Selected color') palette = value('led-color');
        const frame = type === 'music' ? effects.musicColors(bands,palette,value('music-bg'),+value('music-gain'),value('music-style'),+value('bg-bright')/100,(performance.now()-start)/1000) :
          previewFrame();
        draw(frame);
        if (hardware) await api.liveFrame(receiverMusic ? {
          kind:'spectrum', amplitude:Math.min(100,5*+value('music-gain')),
          bands:bands.map(b => Math.round(Math.min(1,b*+value('music-gain'))*100)),
        } : frame);
        if (id === epoch) timer = setTimeout(tick,hardware ? 16 : 40);
      } catch (e) { if (id === epoch) stop(e.message); }
    }
    await tick();
  }
  $('preview-music').onclick = () => { if (!running) void play('music',false).catch(e => stop(e.message)); };
  $('light-apply').onclick = async () => {
    if (sending || !status().connected || status().busy) return;
    sending = true;
    if (running) stop();
    update();
    try {
      const type = value('light-type');
      const action = primaryAction();
      if (status().fixedRipples && isFixedRippleSelection()) {
        info(await api.saveVividRipples());
      } else if (action === 'still' || action === 'staticPalette') {
        await saveStill();
      } else if (action === 'play') {
        await play(type,true);
      } else if (action === 'previewMusic') {
        return;
      } else {
        const brightness = +value('led-bright');
        const snapshot = [...colors];
        const keyColors = type === 'map' ? snapshot : type === 'live' ? [...liveColors] : keys.map(() => value('led-color'));
        const savedRevision = revision;
        const result = await api.lighting({type,mode:+value('light-mode'),colors:keyColors,
          assignments:[...assignments],palette:palette.value === 'single' ? null : palette.colors(),
          brightness,curve:brightnessCurve.value(),speed:+value('led-speed'),direction:+value('led-direction')});
        if (revision === savedRevision) edited = false;
        if (type === 'map') localStorage.setItem('ak820.last-map',JSON.stringify({colors:snapshot,brightness,curve:brightnessCurve.value()}));
        info(result.message || 'Lighting saved to the keyboard.');
      }
    } catch (e) { stop(); info(e.message); } finally { sending = false; update(); }
  };
  $('light-stop').onclick = () => stop('Playback stopped.');
  $('light-type').onchange = () => {
    paletteChoice[previousType] = palette.value;
    previousType = value('light-type');
    brightnessCurve.cancel();
    $('key-editor').open = previousType === 'map';
    palette.select(paletteChoice[previousType] || 'single');
    phaseStart = performance.now();
    stop(); info('');
  };
  $('light-mode').onchange = () => {
    // Keep the chosen palette when changing effects.
    phaseStart = performance.now();
    stop(); info('');
  };
  for (const id of ['audio-source','mic-device']) $(id).onchange = () => { stop(); if (value('audio-source') === 'microphone') void microphones().catch(e => info(e.message)); };
  const toggle = i => { if (selected.has(i)) selected.delete(i); else selected.add(i); update(); draw(); };
  function triggerRipple(key) {
    const time = performance.now()/1000;
    if (running) info('Ripples follow your keypresses while the Lighting tab is active.');
    presses = presses.filter(press => time - press.time < effects.rippleLifetime(+value('led-speed'))).slice(-15);
    presses.push({key,time,phase:pressCount++ / (palette.colors()?.length || 6)});
    draw();
  }
  $('test-ripple').onclick = () => {
    triggerRipple(origin);
    canvas.focus({preventScroll:true});
  };
  document.addEventListener('keydown', e => {
    if ($('lighting-panel').hidden || $('palette-editor').open || !hasRipples() || e.repeat || e.code === 'Tab') return;
    if (e.target !== canvas && (!running || e.target.closest?.('input, select, textarea, [contenteditable="true"]'))) return;
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    if (e.target.closest?.('button, summary, a') && ['Space','Enter'].includes(e.code)) return;
    const usage = usageFor(e.code);
    const key = keys.find(k => k.usage === usage);
    if (key) { if (e.target === canvas) e.preventDefault(); triggerRipple(key); }
  }, true);
  canvas.onclick = e => {
    const bounds = canvas.getBoundingClientRect(), x = (e.clientX-bounds.left)*width/bounds.width, y = (e.clientY-bounds.top)*height/bounds.height;
    const i = keys.findIndex(k => x>=k.x && x<k.x+k.w && y>=k.y && y<k.y+k.h);
    if (i < 0) return;
    if (value('light-type') === 'live' && hasRipples() && !$('key-editor').open) {
      canvas.focus(); triggerRipple(keys[i]); return;
    }
    if (value('light-type') === 'mode') {
      origin = keys[i]; phaseStart = performance.now();
      if (studioMode() && +value('light-mode') === 15) { canvas.focus(); triggerRipple(origin); }
      else draw();
      return;
    }
    if (!$('key-editor').hidden) {
      $('key-editor').open = true;
      $('key-picker').value = i;
      if (!e.ctrlKey && !e.metaKey && !e.shiftKey) selected.clear();
      toggle(i);
    }
  };
  $('select-key').onclick = () => toggle(+value('key-picker'));
  $('select-all').onclick = () => { keys.forEach((_,i) => selected.add(i)); update(); draw(); };
  $('select-none').onclick = () => { selected.clear(); update(); draw(); };
  function paint() {
    const target = value('light-type') === 'live' ? liveColors : colors;
    selected.forEach(i => { target[i] = value('led-color'); });
    draw();
  }
  $('paint').onclick = paint;
  $('led-color').oninput = () => {
    palette.select('single');
    if (running && value('light-type') === 'mode') stop();
    update();
    if (value('light-type') === 'live' || value('light-type') === 'map') paint();
    else draw();
  };
  function assign() {
    if (!value('live-effect')) return;
    selected.forEach(i => { assignments[i] = value('live-effect'); });
    if (value('live-effect') === 'Rainbow Wave' && palette.value === 'single') palette.select('Vivid Rainbow');
    update(); draw();
    info(selected.size ? value('live-effect') + ' on ' + selected.size + ' keys.' : 'Select keys to change their effect.');
  }
  $('assign').onclick = $('live-effect').onchange = assign;
  for (const id of ['led-speed','led-direction']) $(id).oninput = () => draw();
  async function saveStill() {
    const frame = [...(lastFrame || previewFrame())];
    const name = $('light-palette').selectedOptions[0].text;
    const link = status().link === 'receiver' ? '2.4 GHz receiver' : 'wired keyboard';
    await api.lighting({kind:'map', colors:frame, brightness:5});
    localStorage.setItem('ak820.last-map',JSON.stringify({colors:frame,brightness:5}));
    info('Sent ' + name + ' to the ' + link + ' as ' + frame.length + ' per-key colors.');
  }
  $('snapshot').onclick = async () => {
    if (sending || running || !status().connected) return;
    sending = true; update();
    try { await saveStill(); }
    catch (e) { info(e.message); } finally { sending = false; update(); }
  };
  function schedulePreview() {
    clearInterval(previewTimer);
    if (!$('lighting-panel').hidden && !document.hidden) {
      previewTimer = setInterval(() => {
        if (!running && ['mode','live'].includes(value('light-type'))) draw();
      }, 60);
    }
  }
  schedulePreview();
  document.addEventListener('visibilitychange', schedulePreview);
  $('clear-map').onclick = () => { colors.fill('#000000'); draw(); };
  for (const [id,name] of [['atlas','Shortcut Atlas'],['topo','Topographic']]) $(id).onclick = () => {
    colors.splice(0,colors.length,...effects.preset(name,+value('key-picker'))); draw();
  };
  $('restore-map').onclick = () => {
    try {
      const saved = JSON.parse(localStorage.getItem('ak820.last-map'));
      if (!saved || !Array.isArray(saved.colors) || saved.colors.length !== keys.length || !saved.colors.every(c => /^#[0-9a-f]{6}$/i.test(c))) throw new Error();
      colors.splice(0,colors.length,...saved.colors); $('led-bright').value = saved.brightness; brightnessCurve.load(saved.curve); draw();
      info('Loaded the last map sent from this computer.');
    } catch { info('No saved map on this computer.'); }
  };
  api?.onBands?.(values => { bands = values; });
  api?.onStop?.(reason => stop(reason));
  window.addEventListener('pagehide', () => stop());
  if (api?.musicBench) void api.musicBench().then(allowed => { wirelessMusicBench = allowed; update(); }).catch(() => {});
  update(); draw();
  let pendingAutoRead = true;
  let reading = false;
  let connection;
  const canRead = () => status().connected && status().editorSupported && status().link !== 'receiver';

  async function loadSavedLighting() {
    if (reading || !canRead() || status().busy) return;
    pendingAutoRead = false;
    reading = true;
    const started = revision;
    info('Reading saved lighting…');
    try {
      const stored = await api.readLighting();
      if (started !== revision) return;
      if (!stored) {
        info('No Studio lighting scene is saved on this keyboard.');
        return;
      }
      stop();
      $('light-type').value = previousType = stored.type;
      $('light-mode').value = stored.mode;
      $('led-bright').value = stored.brightness;
      brightnessCurve.load(stored.curve);
      $('led-speed').value = stored.speed;
      $('led-color').value = stored.colors[0];
      $('key-editor').open = stored.type === 'map';
      colors.splice(0, keys.length, ...stored.colors);
      liveColors.splice(0, keys.length, ...stored.colors);
      assignments.splice(0, keys.length, ...stored.assignments);
      if (stored.type === 'live') {
        $('live-effect').value = assignments.every(effect => effect === assignments[0]) ? assignments[0] : '';
      }
      palette.selectColors(stored.palette);
      paletteChoice[stored.type] = palette.value;
      update();
      if ([...$('led-direction').options].some(opt => +opt.value === stored.direction)) {
        $('led-direction').value = stored.direction;
      }
      draw();
      edited = false;
      info(stored.active ? 'Loaded the lighting saved on the keyboard.' : 'Loaded the keyboard’s saved Studio scene. Save to keyboard to activate it.');
    } catch (error) {
      if (started === revision) info(error.message);
    } finally {
      reading = false;
      checkAutoRead();
    }
  }

  function checkAutoRead() {
    if (pendingAutoRead && !edited && !panel.hidden && canRead() && !status().busy && !reading) {
      void loadSavedLighting();
    }
  }
  $('read-lighting').onclick = () => void loadSavedLighting();
  return {
    visibilityChanged() {
      revision++;
      pendingAutoRead = true;
      if (panel.hidden) brightnessCurve.cancel();
      if (panel.hidden && running) stop('Music playback stopped when the lighting editor closed.');
      schedulePreview();
      checkAutoRead();
    },
    statusChanged() {
      const current = canRead() ? status().usbLocation || 'usb' : null;
      if (current !== connection) {
        connection = current;
        revision++;
        pendingAutoRead = true;
        if (reading) info('');
      }
      if (running && (status().busy || !status().connected)) stop('Playback stopped for the connection change or keyboard operation.');
      update();
      $('read-lighting').disabled = !canRead() || !!status().busy;
      checkAutoRead();
    },
  };
}
