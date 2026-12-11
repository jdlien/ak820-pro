'use strict';
const { spawn } = require('node:child_process');
const { spectrum } = require('./effects.cjs');
// PipeWire's PulseAudio compatibility layer also supplies this monitor source.
function captureMonitor(publish, failed) {
  const child = spawn('parec',['--raw','--format=s16le','--channels=1','--rate=22050',
    '--latency-msec=50','--device=@DEFAULT_MONITOR@'],{stdio:['ignore','pipe','pipe']});
  let remainder = Buffer.alloc(0), stopped = false, diagnostic = '';
  child.stderr.on('data', chunk => { diagnostic = (diagnostic + chunk).slice(-300); });
  child.stdout.on('data', chunk => {
    const data = Buffer.concat([remainder,chunk]);
    const end = data.length - data.length%2048;
    if (end) {
      const samples = Float32Array.from({length:1024},(_,i) => data.readInt16LE(end-2048+2*i)/32768);
      if (!stopped) publish(spectrum(samples,22050));
    }
    remainder = data.subarray(end);
  });
  child.once('error', error => { if (!stopped) failed(error.message); });
  child.once('exit', () => { if (!stopped) failed(diagnostic.trim() || 'Playback capture ended.'); });
  return () => { stopped = true; child.kill(); };
}
module.exports = { captureMonitor };
