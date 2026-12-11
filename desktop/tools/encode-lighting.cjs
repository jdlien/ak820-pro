'use strict';

// File-based interface for scripts and agents; the GUI uses the same encoder.
const { readFileSync, writeFileSync } = require('node:fs');
const { scene } = require('../src/qmk-codec.cjs');
const { FACTORY_KEYS } = require('../third-party/webhid/layout.cjs');
const { LIGHT_MODES } = require('../third-party/webhid/modes.cjs');
const presets = require('../src/palettes.cjs');

try {
  if (process.argv.length !== 4) throw Error('Usage: node encode-lighting.cjs INPUT.json OUTPUT.scene');
  const input = JSON.parse(readFileSync(process.argv[2], 'utf8'));
  const { type = 'mode', effect, color = '#ffffff', brightness = 5, speed = 3, direction = 0 } = input;
  const mode = input.mode ?? (type === 'mode' ? LIGHT_MODES.find(item => item.name === effect)?.id : 1);
  const colors = input.colors ?? FACTORY_KEYS.map(() => color);
  const assignments = input.assignments ?? (type === 'live' ? FACTORY_KEYS.map(() => effect) : undefined);
  let palette = input.palette;
  if (typeof palette === 'string') {
    if (!Object.hasOwn(presets, palette)) throw Error(`Unknown palette: ${palette}`);
    palette = presets[palette];
  }
  writeFileSync(process.argv[3], scene({type, mode, colors, assignments, brightness, speed, direction, palette}));
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
