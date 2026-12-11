'use strict';
const {EventEmitter}=require('node:events');
const {spawn}=require('node:child_process');
const fs=require('node:fs/promises');
const path=require('node:path');
const brightness=require('./brightness.cjs');
const codec=require('./qmk-codec.cjs');

class KeyboardService extends EventEmitter {
  constructor({cli,storage}) {
    super();
    this.cli=cli; this.storage=storage; this.busy=false; this.blocksClose=false;
    this.state={connected:false,name:'AJAZZ AK820 Pro · QMK',vendorId:0x0c45,productId:0x8009,
      link:'usb',protocol:'QMK',maxFrames:243,message:'Connect the USB data cable to save lighting and GIFs. Saved effects run wirelessly after disconnecting.'};
  }
  status(){return {...this.state,busy:this.busy};}
  changed(){this.emit('status',this.status());}
  async refreshAgentState(){
    const state=JSON.parse(await this.run(['state']));
    const connected = state.usbLocations.length === 1;
    const fixedRipples = connected && state.fixedRipples;
    let message = 'Connect the USB data cable to edit lighting or animations.';
    if (state.usbLocations.length > 1) message = 'Connect just one AK820 Pro to edit it.';
    if (connected) message = state.agentRunning ? 'USB keyboard available through AK820 Agent.' : 'USB keyboard available.';
    if (fixedRipples) message = 'USB keyboard available. Its firmware supports fixed Vivid Rainbow Ripples.';
    this.state = {...this.state, connected, usbLocation: connected ? state.usbLocations[0] : null, fixedRipples, editorSupported: connected && !fixedRipples, message};
    this.changed();
    return this.status();
  }
  async readLighting(){return this.operation(async()=>{
    const result=JSON.parse(await this.run(['settings']));
    if(!result.scene)return null;
    const bytes=Buffer.from(result.scene);
    const hex=rgb=>'#'+[...rgb].map(value=>value.toString(16).padStart(2,'0')).join('');
    const colors=Array(81),assignments=Array(81);
    codec.qmkOrder.forEach((source,led)=>{colors[source]=hex(bytes.subarray(48+led*3,51+led*3));assignments[source]=require('./effects.cjs').names[bytes[291+led]];});
    return {type:bytes[9]===2?'mode':bytes[15]===1?'map':'live',
      colors,assignments,...brightness.decode(bytes),speed:bytes[11],direction:bytes[12],mode:bytes[14],
      palette:bytes[13]>=2?Array.from({length:bytes[13]},(_,i)=>hex(bytes.subarray(24+i*3,27+i*3))):bytes[13]===1?undefined:null,active:result.active,saved:result.saved};
  }, {blocksClose:false});}
  async run(args,{progress,timeout=15000}={}) {
    return new Promise((resolve,reject) => {
      const child=spawn(this.cli,['studio',...args],{stdio:['ignore','pipe','pipe'],windowsHide:true});
      let output='',error='',line='';
      const timer=setTimeout(()=>{ child.kill(); reject(Error('The keyboard operation timed out. Reconnect before trying again.')); },timeout);
      child.stdout.on('data',chunk=>{
        output=(output+chunk).slice(-65536);
        if(progress){line+=chunk;const lines=line.split('\n');line=lines.pop();for(const text of lines){try{progress(JSON.parse(text));}catch{}}}
      });
      child.stderr.on('data',chunk=>{error=(error+chunk).slice(-4096);});
      child.once('error',e=>{clearTimeout(timer);reject(Error(`Could not start the Agent helper: ${e.message}`));});
      child.once('close',code=>{clearTimeout(timer);code===0?resolve(output.trim()):reject(Error(error.trim()||'The keyboard operation did not finish.'));});
    });
  }
  async operation(work, {blocksClose = true} = {}) {
    if (this.busy) throw Error('Wait for the current keyboard operation to finish.');
    this.busy = true;
    this.blocksClose = blocksClose;
    this.changed();
    try { return await work(); }
    finally {
      this.busy = false;
      this.blocksClose = false;
      this.changed();
    }
  }
  async temporary(bytes,work){
    await fs.mkdir(this.storage,{recursive:true});
    const folder=await fs.mkdtemp(path.join(this.storage,'transfer-'));
    try{const file=path.join(folder,'payload.bin');if(bytes!==null)await fs.writeFile(file,bytes,{mode:0o600});return await work(file,folder);}
    finally{await fs.rm(folder,{recursive:true,force:true});}
  }
  async lighting(input){return this.operation(()=>this.temporary(codec.scene(input),async file=>{
    const result=JSON.parse(await this.run(['lighting',file]));
    return {...result,message:'Lighting saved and read back from the keyboard. It continues in any app after Studio closes.'};
  }));}
  async upload(input){return this.operation(()=>this.temporary(codec.animation(input),async(file,folder)=>{
    const cancel=path.join(folder,'cancel');this.cancelFile=cancel;
    try{
      let warning='';
      await this.run(['upload',file,'--cancel',cancel],{timeout:30*60*1000,progress:p=>{
        if(p.warning)warning=p.warning;
        const ratio=p.total?p.done/p.total:0;
        const percent=p.phase==='erasing'?ratio*15:p.phase==='uploading'?15+ratio*75:p.phase==='verifying'?90:p.phase==='committing'?98:p.phase==='done'?100:0;
        this.emit('progress',{...p,percent:Math.round(percent)});
      }});
      this.state.animationPlaying=!warning;
      return {sent:true,verified:true,message:warning?`Image saved and verified. ${warning}`:'Image saved, checksum verified, and playback started.'};
    }finally{this.cancelFile=null;}
  }));}
  async cancelUpload(){if(this.cancelFile)await fs.writeFile(this.cancelFile,'cancel\n');}
  async screenPlayback(playing){return this.operation(async()=>{
    if(typeof playing!=='boolean')throw Error('Invalid screen playback setting.');
    const result=JSON.parse(await this.run([playing?'play':'stop']));
    this.state.animationPlaying=result.animationPlaying;return result;
  });}
  async readScreen(){return this.operation(()=>this.temporary(null,async(file,folder)=>{
    const cancel=path.join(folder,'cancel');this.cancelFile=cancel;
    try{
      await this.run(['download',file,'--cancel',cancel],{timeout:30*60*1000,progress:p=>this.emit('progress',{...p,percent:p.done/p.total*100})});
      const bytes=await fs.readFile(file),frames=[],delays=[];
      for(let i=0;i<bytes[0];i++){
        frames.push(Uint8Array.from(bytes.subarray(256+i*32768,256+(i+1)*32768)));
        delays.push(bytes[i+1]?bytes[i+1]*2:100);
      }
      return {frames,delaysMs:delays,name:'Keyboard animation'};
    }finally{this.cancelFile=null;}
  }));}
  async liveFrame(colors){
    if(this.busy)throw Error('Wait for the current keyboard operation.');
    if(!Array.isArray(colors)||colors.length!==81)throw Error('An audio frame needs 81 colors.');
    const frame=codec.qmkOrder.map(source=>codec.rgb(colors[source]));
    if(!this.frameChild){
      const child=spawn(this.cli,['studio','frames'],{stdio:['pipe','pipe','pipe'],windowsHide:true});
      this.frameChild=child;this.frameError='';this.frameLine='';
      child.stdout.on('data',chunk=>{
        if(this.frameChild!==child)return;
        this.frameLine+=chunk;
        if(this.frameLine.includes('\n')){this.frameLine='';const pending=this.framePending;this.framePending=null;pending?.resolve();}
      });
      child.stderr.on('data',chunk=>{this.frameError=(this.frameError+chunk).slice(-4096);});
      const fail=error=>{
        if(this.frameChild!==child)return;
        this.frameChild=null;
        const pending=this.framePending;this.framePending=null;
        pending?.reject(Error(error?.message||this.frameError.trim()||'Audio output stopped.'));
      };
      child.stdin.on('error',fail);
      child.once('error',fail);child.once('close',()=>fail());
    }
    if(this.framePending)throw Error('The previous audio frame is still in progress.');
    await new Promise((resolve,reject)=>{
      const timeout=setTimeout(()=>{this.frameChild?.kill();reject(Error('The audio frame timed out.'));},10000);
      this.framePending={resolve:()=>{clearTimeout(timeout);resolve();},reject:e=>{clearTimeout(timeout);reject(e);}};
      this.frameChild.stdin.write(JSON.stringify(frame)+'\n',error=>{if(error)this.framePending?.reject(error);});
    });
  }
  async stopFrames(){
    const child=this.frameChild;
    if(!child)return;
    this.frameChild=null;
    const pending=this.framePending;this.framePending=null;pending?.reject(Error('Audio playback stopped.'));
    await new Promise(resolve=>{
      const timeout=setTimeout(()=>{child.kill();resolve();},10000);
      child.once('close',()=>{clearTimeout(timeout);resolve();});
      child.stdin.end();
    });
  }
  async closeHandles(){await this.cancelUpload();await this.stopFrames();}
}
module.exports={KeyboardService};
