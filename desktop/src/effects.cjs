'use strict';
const { FACTORY_KEYS: keys, BOARD_WIDTH, BOARD_HEIGHT } = require('../third-party/webhid/layout.cjs');
const names = ['Off','Static On','Starlight','Fluttering','Dynamic Breathing','Colorful Fountain','Rainbow Wave','Following Currents','Peak Revolving','Ripples'];
const hex = rgb => '#' + rgb.map(v => Math.round(Math.max(0,Math.min(255,v))).toString(16).padStart(2,'0')).join('');
function wheel(hue) {
  return [0,4,2].map(offset => {
    const k = ((hue * 6 + offset) % 6 + 6) % 6;
    return 255 * (1 - Math.max(0, Math.min(k,4-k,1)));
  });
}
function channels(color) { return [1,3,5].map(i => parseInt(color.slice(i,i+2),16)); }
function paletteColor(stops, phase) {
  if (!stops) return wheel(phase);
  const position = (phase - Math.floor(phase)) * stops.length;
  const index = Math.floor(position) % stops.length;
  const mix = position - Math.floor(position);
  const from = channels(stops[index]);
  const to = channels(stops[(index + 1) % stops.length]);
  return from.map((channel,i) => channel + (to[i] - channel) * mix);
}
function preset(name, center) {
  const origin = keys[center] || keys[0];
  return keys.map(k => {
    if (name === 'Shortcut Atlas') {
      if (k.usage >= 0x3a && k.usage <= 0x45) return '#ad82fb';
      if (k.usage >= 0x49 && k.usage <= 0x52) return '#42d9af';
      if (['C','X','V','Z','Y','A','S'].includes(k.name.toUpperCase()) || k.usage >= 0xe0) return '#ffc15f';
      return '#192c41';
    }
    const ring = Math.floor(Math.hypot(k.x-origin.x,k.y-origin.y)/48);
    return ['#ffcb76','#d77461','#954b78','#593e73','#2b3959','#224b56'][ring%6];
  });
}
function liveColors(assignments, colors, time, brightness, colorful = true, stops, rippleFrame) {
  return keys.map((k,i) => {
    const x = k.x/BOARD_WIDTH, y = k.y/BOARD_HEIGHT;
    const seed = ((k.idx*73)%101)/101;
    const name = assignments[i];
    let phase = 0, amount = 1;
    switch (name) {
      case 'Ripples': return rippleFrame?.[i] || '#000000';
      case 'Off': return '#000000';
      case 'Static On':
        if (colorful) { phase = x; break; }
        return hex(channels(colors[i]).map(c => c*brightness));
      case 'Starlight': phase = seed + Math.floor(time+seed)/7; amount = (1-(time+seed)%1)**3; break;
      case 'Fluttering': phase = Math.floor(time*3+x*7)/8+x; amount = (1+Math.cos(6.28*(y-time-seed*0.15)))/2; break;
      case 'Dynamic Breathing': phase = x; amount = (1-Math.cos(time*3))/2; break;
      case 'Colorful Fountain': phase = Math.hypot(x-.58,(y-.4)*.45)*2-time; break;
      case 'Rainbow Wave': phase = y-time; break;
      case 'Following Currents': phase = x-time; break;
      case 'Peak Revolving': phase = Math.atan2(y-.5,x-.5)/(2*Math.PI)-time; break;
      default: throw new Error('Unknown live effect.');
    }
    if (names.indexOf(name) >= 5) amount = .2+.8*(1+Math.cos(phase*2*Math.PI))/2;
    const rgb = colorful ? paletteColor(stops,phase) : channels(colors[i]);
    return hex(rgb.map(v => v*amount*brightness));
  });
}
// Approximate the motion of the firmware modes on the layout. Reactive modes
// use a simulated key press. The preview never needs to listen to typing.
function onboardColors(mode, color, colorful, brightness, speed, direction, seconds, origin, stops) {
  const time = seconds * (0.3 + speed * 0.19);
  return keys.map(k => {
    const x = (k.x + k.w / 2) / BOARD_WIDTH;
    const y = (k.y + k.h / 2) / BOARD_HEIGHT;
    const distance = Math.hypot(k.x - origin.x, k.y - origin.y) / BOARD_WIDTH;
    const seed = ((k.idx * 73) % 101) / 101;
    let phase = time;
    let level = 1;
    switch (mode) {
      case 20: return '#000000';
      case 1: phase = x; break;
      case 2: case 3:
        level = (time + seed) % 1 < .18 ? 1 : .06;
        if (mode === 3) level = 1.06 - level;
        break;
      case 4: level = ((time + seed) % 1) ** 4; break;
      case 5: case 10: case 14: phase += direction === 2 || mode === 14 ? y : -y; break;
      case 6: phase += seed; break;
      case 7: case 17: level = .15 + .85 * (1 + Math.cos(time * Math.PI * 2)) / 2; break;
      case 9: case 13: case 15: phase -= distance * 2; break;
      case 12: phase += Math.atan2(y - .5, x - .5) / (2 * Math.PI) * (direction ? -1 : 1); break;
      case 11: case 16: case 18: case 19: phase += (direction ? x : -x) + (mode === 18 ? y : 0); break;
    }
    if ([5,9,10,11,12,13,14,15,16,18,19].includes(mode))
      level = .08 + .92 * ((Math.cos(phase * 2 * Math.PI) + 1) / 2) ** 3;
    let colorPhase = phase;
    if (stops && mode === 15) colorPhase = distance * 1.4 + time * .35;
    if (stops && [2,3,4].includes(mode)) colorPhase += seed;
    if (stops && [7,17].includes(mode)) colorPhase += x;
    const base = colorful ? paletteColor(stops,colorPhase) : channels(color);
    return hex(base.map(channel => channel * brightness * level));
  });
}
const rippleRates = [0.43, 0.58, 0.73, 1.45, 2.90];
const ringWidth = 0.17;
const maxDistance = Math.max(...keys.flatMap(a => keys.map(b => Math.hypot(a.x-b.x,a.y-b.y) / BOARD_WIDTH)));
function rippleLifetime(speed) {
  return (maxDistance + ringWidth) / rippleRates[speed - 1];
}
function demoRipple(key, elapsed, now, speed, stopCount) {
  const period = rippleLifetime(speed);
  return {key, time:now - elapsed % period, phase:Math.floor(elapsed / period) / stopCount};
}
// Studio's key-triggered version runs while its Lighting tab has focus.
function rippleColors(stops, presses, now, brightness, speed, singleColors) {
  const rate = rippleRates[speed - 1];
  return keys.map((key,i) => {
    const pixel = [0,0,0];
    for (const press of presses) {
      const radius = (now - press.time) * rate;
      const distance = Math.hypot(key.x - press.key.x,key.y - press.key.y) / BOARD_WIDTH;
      const intensity = Math.max(0,1 - Math.abs(radius - distance) / ringWidth);
      if (!intensity) continue;
      const trail = Math.max(0,radius - distance) / ringWidth;
      const rgb = singleColors ? channels(singleColors[i]) : paletteColor(stops,press.phase + distance * 1.6 + trail);
      for (let i = 0; i < 3; i++) pixel[i] = Math.max(pixel[i],rgb[i] * intensity * brightness);
    }
    return hex(pixel);
  });
}
// Twenty-one log-spaced frequency measurements on a fixed-duration sample window.
function spectrum(samples, rate) {
  const n = samples.length;
  const windowed = Array.from(samples,(v,i) => v*(.5-.5*Math.cos(2*Math.PI*i/(n-1))));
  return Array.from({length:21},(_,i) => {
    const hz = 70*(Math.min(8500,rate*.45)/70)**(i/20);
    const coeff = 2*Math.cos(2*Math.PI*hz/rate);
    let prev = 0, prev2 = 0;
    for (const v of windowed) {
      const next = v+coeff*prev-prev2;
      prev2 = prev; prev = next;
    }
    const power = Math.max(0,prev*prev+prev2*prev2-coeff*prev*prev2);
    return Math.min(1,4*Math.sqrt(power)/n);
  });
}
const backgroundColors = {
  Off: '#000000', White: '#ffffff', Red: '#ff0000', Orange: '#ff8400', Yellow: '#ffff00',
  Green: '#00ff00', Cyan: '#00ffff', Blue: '#0000ff', Purple: '#a43cff',
};
function musicColors(bands, palette, background, gain, style, backBrightness, time) {
  return keys.map(k => {
    const x = k.x/BOARD_WIDTH, height = Math.max(.04,1-k.y/(BOARD_HEIGHT-26));
    const level = Math.min(1,bands[Math.min(20,Math.floor(x*21))]*gain);
    const active = style === 'Pulse' ? level : level >= height ? 1 : 0;
    let rgb;
    switch (palette) {
      case 'Rainbow': rgb = wheel(x); break;
      case 'Reverse Rainbow': rgb = wheel(1-x); break;
      case 'Gradient': rgb = wheel((height+x)*.45); break;
      case 'Spectrum Cycle': rgb = wheel(time*.15); break;
      case 'Green/Yellow/Red': rgb = wheel((1-height)/3); break;
      default: rgb = channels(palette);
    }
    const back = background === 'Ambilight' ? wheel(x+time*.12) : channels(backgroundColors[background]);
    return hex(rgb.map((v,i) => v*active + back[i]*backBrightness*(1-active)));
  });
}
module.exports = { names, preset, liveColors, onboardColors, demoRipple, rippleLifetime, rippleColors, spectrum, musicColors };
