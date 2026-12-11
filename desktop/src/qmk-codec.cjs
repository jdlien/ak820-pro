'use strict';
const {FACTORY_KEYS} = require('../third-party/webhid/layout.cjs');
const brightness = require('./brightness.cjs');
const {names} = require('./effects.cjs');
const qmkKeys = [...FACTORY_KEYS].sort((a,b) => a.y-b.y || a.x-b.x);
const sourceOrder = new Map(FACTORY_KEYS.map((key,i) => [key.idx,i]));
const qmkOrder = qmkKeys.map(key => sourceOrder.get(key.idx));
const vivid = require('./palettes.cjs')['Vivid Rainbow'];
function rgb(value) {
  if (typeof value !== 'string' || !/^#[0-9a-f]{6}$/i.test(value)) throw Error('Choose a valid RGB color for every key.');
  return [1,3,5].map(offset => parseInt(value.slice(offset,offset+2),16));
}
function crc32(bytes) {
  let crc = 0xffffffff;
  for (const byte of bytes) {
    crc ^= byte;
    for(let i=0;i<8;i++) crc = (crc >>> 1) ^ (0xedb88320 & -(crc & 1));
  }
  return (crc ^ 0xffffffff) >>> 0;
}
function scene(input) {
  if (!input || !['mode','live','map'].includes(input.type) || !Number.isInteger(input.brightness) || input.brightness < 1 || input.brightness > 5 ||
      !Number.isInteger(input.speed) || input.speed < 1 || input.speed > 5 ||
      !Number.isInteger(input.direction) || input.direction < 0 || input.direction > 3 ||
      !Number.isInteger(input.mode) || input.mode < 1 || input.mode > 20)
    throw Error('Invalid lighting effect settings.');
  if (!Array.isArray(input.colors) || input.colors.length !== 81) throw Error('Choose colors for all 81 keys.');
  const colors = input.colors.map(rgb);
  const native = input.type !== 'map' && input.palette === undefined;
  const palette = input.type === 'map' || input.palette === null || native ? [] : input.palette;
  if (!Array.isArray(palette) || palette.length !== 0 && (palette.length < 2 || palette.length > 8)) throw Error('Use 2–8 palette colors.');
  const stops = palette.map(rgb);
  const assignments = input.type === 'live' ? input.assignments : Array(81).fill('Static On');
  if (!Array.isArray(assignments) || assignments.length !== 81 || assignments.some(name => !names.includes(name)))
    throw Error('Choose a supported effect for every key.');
  const bytes = Buffer.alloc(384);
  bytes.write('AKSTUD01',0,'ascii');
  bytes[8]=1; bytes[9]=input.type === 'mode'?2:1;
  brightness.encode(bytes,input.curve ?? {name:'factory'},input.brightness);
  bytes[11]=input.speed;
  bytes[12]=input.direction; bytes[13]=native?1:stops.length; bytes[14]=input.mode;
  bytes[15]=input.type==='map'?1:0;
  stops.forEach((color,i) => bytes.set(color,24+i*3));
  qmkOrder.forEach((source,led) => { bytes.set(colors[source],48+led*3); bytes[291+led]=names.indexOf(assignments[source]); });
  bytes.writeUInt32LE(crc32(bytes),20);
  return bytes;
}
function animation({frames,delaysMs}={}) {
  if (!Array.isArray(frames) || frames.length < 1 || frames.length > 243 ||
      !Array.isArray(delaysMs) || delaysMs.length !== frames.length) throw Error('Choose 1–243 image frames.');
  const bytes = Buffer.alloc(256+frames.length*32768,0);
  bytes[0]=frames.length;
  frames.forEach((frame,i) => {
    if (!(frame instanceof Uint8Array) || frame.byteLength !== 32768 || !Number.isFinite(delaysMs[i]) || delaysMs[i]<2 || delaysMs[i]>510)
      throw Error('Each image frame must be 128 × 128 RGB565 with a valid display duration.');
    bytes[1+i]=Math.max(1,Math.min(255,Math.round(delaysMs[i]/2)));
    bytes.set(frame,256+i*32768);
  });
  bytes.write('STGI',244,'ascii');
  bytes.writeUInt32LE(crc32(bytes.subarray(256)),248);
  bytes.writeUInt32LE(crc32(bytes.subarray(0,252)),252);
  return bytes;
}
module.exports={scene,animation,crc32,qmkOrder,qmkKeys,rgb};
