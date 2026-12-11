'use strict';
const {contextBridge}=require('electron');
const state={connected:true,editorSupported:true,protocol:'QMK',link:'usb',name:'AJAZZ AK820 Pro · QMK',autoSync:true,maxFrames:243};
const callbacks={status:[],progress:[],mode:[]};
const calls={statusReads:0,lightingReads:0,fixedRippleSaves:0,lighting:[],uploads:[],syncs:0,fix:[]};
let cancelled=false;
const wait=ms=>new Promise(resolve=>setTimeout(resolve,ms));
const publish=(kind,value)=>callbacks[kind].forEach(callback=>callback(value));
contextBridge.exposeInMainWorld('keyboard',{
  editorMode:'lighting',onEditorMode:callback=>callbacks.mode.push(callback),
  platform:'linux',musicBench:async()=>false,
  getStatus:async()=>{calls.statusReads++;return {...state};},
  saveVividRipples:async()=>{calls.fixedRippleSaves++;return 'Vivid Rainbow Ripples saved to the keyboard.';},
  readLighting:async()=>{
    calls.lightingReads++;
    publish('status',{...state,busy:true});
    await wait(80);
    publish('status',{...state,busy:false});
    return {type:'mode',mode:15,brightness:4,speed:5,direction:0,colors:Array(81).fill('#cc6611'),
      assignments:Array(81).fill('Static On'),palette:['#ff003c','#ff6500','#ffdf00','#00db50','#00ceff','#2445ff','#9700ff'],active:true};
  },
  lighting:async input=>{calls.lighting.push(input);return {saved:true,message:'Lighting saved to the keyboard.'};},
  receiver:async()=>({state:'Active',count:5,total:5}),
  setReceiverFix:async enabled=>{calls.fix.push(enabled);return {state:enabled?'Active':'Inactive',count:enabled?5:0,total:5};},
  syncTime:async()=>{calls.syncs++;return {message:'Clock sync requested from AK820 Agent.'};},
  cancelUpload:async()=>{cancelled=true;},
  upload:async input=>{
    cancelled=false;calls.uploads.push({frames:input.frames.length,bytes:input.frames[0].length,delays:input.delaysMs});
    for(const percent of [0,25,50,75,100]){publish('progress',{percent});await wait(100);if(cancelled)throw Error('Upload cancelled.');}
    return {sent:true,verified:true,message:'Image saved and checksum verified.'};
  },
  readScreen:async()=>{
    const frame=new Uint8Array(32768);for(let i=0;i<16384;i++)frame.set([224,7],i*2);
    return {frames:[frame,frame],delaysMs:[100,200],name:'Keyboard animation'};
  },
  onStatus:callback=>{callbacks.status.push(callback);},onProgress:callback=>{callbacks.progress.push(callback);},
  onStop:()=>{},onBands:()=>{},onTab:()=>{},stopAudio:async()=>{},liveFrame:async()=>{throw Error('No live output expected in persistent-lighting tests.');},
});
contextBridge.exposeInMainWorld('__editorTest',{calls:()=>structuredClone(calls),openMode:mode=>publish('mode',mode), status:patch=>{Object.assign(state,patch);publish('status',{...state});}});
