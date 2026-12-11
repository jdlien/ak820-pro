'use strict';
const {test}=require('node:test'),assert=require('node:assert/strict');
const codec=require('../src/qmk-codec.cjs');
const palettes=require('../src/palettes.cjs');
const {FACTORY_KEYS}=require('../third-party/webhid/layout.cjs');
const input={type:'live',mode:1,brightness:5,speed:3,direction:0,palette:palettes['Vivid Rainbow'],
  colors:FACTORY_KEYS.map(()=> '#112233'),assignments:FACTORY_KEYS.map(()=> 'Ripples')};
test('the physical Enter and Delete keys use QMK LED order rather than factory packet order',()=>{
  const colors=[...input.colors];colors[FACTORY_KEYS.findIndex(k=>k.name==='Enter')]='#fa0102';
  colors[FACTORY_KEYS.findIndex(k=>k.name==='Delete')]='#03ef04';
  const bytes=codec.scene({...input,colors});
  assert.deepEqual([...bytes.subarray(48+56*3,51+56*3)],[250,1,2]);
  assert.deepEqual([...bytes.subarray(48+13*3,51+13*3)],[3,239,4]);
  const checksum=bytes.readUInt32LE(20);bytes.fill(0,20,24);assert.equal(codec.crc32(bytes),checksum);
});
test('palette presets, custom stops, classic rainbow and single-color maps stay distinct',()=>{
  for(const palette of Object.values(palettes)) assert.equal(codec.scene({...input,palette})[13],palette.length);
  assert.equal(codec.scene({...input,palette:undefined})[13],1);
  assert.equal(codec.scene({...input,palette:null})[13],0);
  assert.equal(codec.scene({...input,type:'map'})[13],0);
  assert.throws(()=>codec.scene({...input,palette:['#ffffff']}));
  assert.throws(()=>codec.scene({...input,assignments:Array(81).fill('unrecognized')}));
  assert.throws(()=>codec.scene({...input,colors:[]}));
});
test('animation data carries exact RGB565 bytes, quantized timing, and checksums',()=>{
  const frame=new Uint8Array(32768);frame.set([0,248,224,7]);
  const data=codec.animation({frames:[frame,frame],delaysMs:[100,200]});
  assert.deepEqual([...data.subarray(0,3)],[2,50,100]);
  assert.deepEqual([...data.subarray(256,260)],[0,248,224,7]);
  assert.equal(data.subarray(244,248).toString(),'STGI');
  assert.equal(data.readUInt32LE(248),codec.crc32(data.subarray(256)));
  assert.equal(data.readUInt32LE(252),codec.crc32(data.subarray(0,252)));
  assert.throws(()=>codec.animation({frames:[frame],delaysMs:[1000]}));
});

test('brightness curves round-trip every editor level and set the nearest firmware drive', () => {
  const curves = require('../src/brightness.cjs');
  const drive = require('../src/drive-q6.json');
  for (const name of Object.keys(curves.presets)) {
    const curve = name === 'custom' ? {name,points:[0,3,260,999]} : {name};
    for (const brightness of [1,2,3,4,5]) {
      const bytes = codec.scene({...input,curve,brightness});
      assert.deepEqual(curves.decode(bytes),{curve,brightness});
      if (name === 'factory') {
        assert.deepEqual(bytes,codec.scene({...input,brightness}));
        assert.equal(bytes[10],51*brightness);
      } else {
        const target = brightness===5 ? drive[255] : curves.pointsFor(curve)[brightness-1]*drive[255]/1000;
        const delta = Math.abs(drive[bytes[10]]-target);
        assert.ok(drive.every(q => Math.abs(q-target) >= delta));
      }
      assert.equal(curves.driveAt(curve,brightness),drive[bytes[10]]/drive[255]);
    }
  }
  assert.throws(()=>codec.scene({...input,curve:{name:'custom',points:[200,199,300,400]}}));
  const bytes=codec.scene({...input,brightness:3,curve:{name:'linear'}});
  bytes[373]=255;
  assert.equal(curves.decode(bytes).curve.name,'factory');
});
