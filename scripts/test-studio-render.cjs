'use strict';
const fs=require('node:fs'),path=require('node:path'),os=require('node:os'),assert=require('node:assert/strict');
const {spawnSync}=require('node:child_process');
const root=path.resolve(__dirname,'..');
const qmk=process.env.AK820_QMK_HOME||path.join(root,'.studio-qmk');
const kb=path.join(qmk,'keyboards/a_jazz/ak820pro');
const codec=require('../desktop/src/qmk-codec.cjs');
const effects=require('../desktop/src/effects.cjs');
const {FACTORY_KEYS,BOARD_WIDTH}=require('../desktop/third-party/webhid/layout.cjs');
const scratch=fs.mkdtempSync(path.join(os.tmpdir(),'ak820-render-'));
try{
  const program=path.join(scratch,'render');
  const compile=spawnSync('cc',['-std=c11','-O2','-Wall','-Wextra','-I'+__dirname,'-I'+kb,path.join(__dirname,'studio_render_harness.c'),'-lm','-o',program],{encoding:'utf8'});
  assert.equal(compile.status,0,compile.stderr);
  const palettes=[null,undefined,...Object.values(require('../desktop/src/palettes.cjs'))];
  const times=[237,739,1317,2743];
  const inputs=[],expected=[];
  const base={type:'live',mode:1,brightness:5,speed:3,direction:0,colors:FACTORY_KEYS.map((k,i)=>'#'+((i*4781+0x284083)&0xffffff).toString(16).padStart(6,'0'))};
  function add(input,time,presses=[]){
    const scene=codec.scene(input),tail=Buffer.alloc(5+presses.length*8);tail.writeUInt32LE(time);tail[4]=presses.length;
    presses.forEach((press,i)=>{tail.writeUInt32LE(press.at,5+i*8);tail[9+i*8]=press.key;tail[10+i*8]=press.phase;});
    inputs.push(Buffer.concat([scene,tail]));
    const ripple=effects.rippleColors(input.palette,presses.map(p=>({time:p.at/1000,key:codec.qmkKeys[p.key],phase:p.phase/(input.palette?.length||6)})),time/1000,1,input.speed,input.palette===null?input.colors:undefined);
    const reference=input.type==='mode'&&input.mode!==15?effects.onboardColors(input.mode,input.colors[0],input.palette!==null,1,input.speed,input.direction,time/1000,FACTORY_KEYS.find(k=>k.name==='G'),input.palette):
      input.type==='mode'?ripple:effects.liveColors(input.assignments,input.colors,time/1000*input.speed/3,1,input.palette!==null,input.palette,ripple);
    expected.push(codec.qmkOrder.flatMap(index=>codec.rgb(reference[index])));
    return scene;
  }
  let first;
  for(const palette of palettes)for(const name of effects.names)for(const speed of [1,2,3,4,5])for(const time of times){
    first=add({...base,speed,palette,assignments:Array(81).fill(name)},time,name==='Ripples'?[{key:49,at:50,phase:0},{key:56,at:120,phase:1}]:[]);
  }
  for(const palette of palettes)for(let mode=1;mode<=20;mode++)for(const speed of [1,2,3,4,5])for(const direction of [0,1,2,3])for(const time of times){
    add({...base,type:'mode',mode,speed,direction,palette,colors:Array(81).fill('#37adcf'),assignments:Array(81).fill('Static On')},time,mode===15?[{key:49,at:100,phase:0}]:[]);
  }
  // Compare the demo and firmware when the crest reaches the most distant pair.
  let distance=0, origin, destination;
  for (const a of codec.qmkKeys) for (const b of codec.qmkKeys) {
    const separation=Math.hypot(a.x-b.x,a.y-b.y)/BOARD_WIDTH;
    if (separation>distance) { distance=separation; origin=a; destination=b; }
  }
  const arrivals=[];
  const laser=require('../desktop/src/palettes.cjs')['Laser Arcade'];
  for (const [i,rate] of [.43,.58,.73,1.45,2.90].entries()) {
    const speed=i+1, arrival=distance/rate;
    const period=effects.rippleLifetime(speed);
    assert.ok(period >= (distance+.17)/rate);
    const start=5;
    const demo=effects.demoRipple(origin,0,start,speed,laser.length);
    assert.equal(demo.time,start);
    const atArrival=effects.demoRipple(origin,arrival,start+arrival,speed,laser.length);
    assert.ok(Math.abs(atArrival.time-demo.time)<1e-9);
    const white=Array(81).fill('#ffffff');
    const frame=effects.rippleColors(null,[demo],start+arrival,1,speed,white);
    assert.equal(frame[FACTORY_KEYS.indexOf(destination)],'#ffffff');
    const pixel=inputs.length*243+codec.qmkKeys.indexOf(destination)*3;
    arrivals.push({speed,arrival,pixel});
    add({...base,type:'mode',mode:15,palette:null,colors:white,speed},Math.round((start+arrival)*1000),
        [{key:codec.qmkKeys.indexOf(origin),at:start*1000,phase:0}]);
    const second=effects.demoRipple(origin,period,period,speed,laser.length);
    assert.equal(effects.rippleColors(laser,[second],period,1,speed)[FACTORY_KEYS.indexOf(origin)],laser[1]);
  }
  const run=spawnSync(program,[],{input:Buffer.concat(inputs),maxBuffer:16e6});assert.equal(run.status,0,run.stderr.toString());
  assert.equal(run.stdout.length,expected.length*243);
  for(const {speed,arrival,pixel} of arrivals){
    const rgb=Array.from(run.stdout.subarray(pixel,pixel+3));
    assert.ok(rgb.every(channel=>channel>=253),JSON.stringify({speed,arrival,rgb}));
    console.log(origin.name, "to", destination.name, "speed",speed,"arrival (ms)",Math.round(arrival*1000),"firmware RGB",rgb);
  }
  let worst=0,wrong=0;
  expected.forEach((frame,i)=>frame.forEach((value,j)=>{const delta=Math.abs(value-run.stdout[i*243+j]);worst=Math.max(worst,delta);if(delta>2){wrong++;if(wrong<4)console.error({fixture:i,channel:j,expected:value,actual:run.stdout[i*243+j]});}}));
  assert.equal(wrong,0,`${wrong} channels differ by more than 2/255; worst ${worst}`);
  const sceneFile=path.join(scratch,'scene.bin');fs.writeFileSync(sceneFile,first);
  const persistence=spawnSync(program,[sceneFile]);assert.equal(persistence.status,0,persistence.stderr.toString());
  console.log(`${expected.length} firmware/preview fixtures passed (${expected.length*243} color channels, tolerance 2/255, worst ${worst}).`);
  console.log('Interrupted scene save, bounded reload, partial-frame rejection, stream restore and abandoned-frame timeout passed.');
}finally{fs.rmSync(scratch,{recursive:true,force:true});}
