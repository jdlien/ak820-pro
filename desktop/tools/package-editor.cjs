'use strict';
const path=require('node:path'),fs=require('node:fs');
async function main(){
  const {packager}=await import('@electron/packager');
  const root=path.resolve(__dirname,'../..'),desktop=path.join(root,'desktop');
  const platform=process.argv[2]||process.platform;
  if(!['linux','win32','darwin'].includes(platform))throw Error('Unsupported desktop platform.');
  const name=platform==='win32'?'ak820.exe':'ak820';
  const cli=process.env.AK820_PACKAGE_CLI||path.join(root,'ak820-agent/target/release',name);
  if(!fs.existsSync(cli))throw Error('Build the matching release CLI before packaging the editor: '+cli);
  const outputs=await packager({dir:desktop,out:path.join(desktop,'dist'),name:'AK820 Agent Editor',
    platform,arch:platform===process.platform?process.arch:'x64',overwrite:true,asar:false,prune:true,
    extraResource:[cli],appBundleId:'io.github.michael-pacheco.ak820-editor',
    extendInfo:platform==='darwin'?path.join(desktop,'packaging/macos/usage.plist'):undefined,
    ignore:[/^\/(test|research|dist|screenshots|media|packaging|tools|native)(\/|$)/,
      /^\/third-party\/ak820-dongle-fix(\/|$)/,
      /^\/src\/(device|device-worker|service|lighting|wireless-music|discovery|protocol|dongle-control)\.cjs$/]});
  if(platform==='darwin'){
    const {signAsync}=await import('@electron/osx-sign');
    for(const output of outputs)await signAsync({app:path.join(output,'AK820 Agent Editor.app'),
      identity:process.env.AK820_SIGN_IDENTITY||'-',hardenedRuntime:!!process.env.AK820_SIGN_IDENTITY,
      gatekeeperAssess:false,type:process.env.AK820_SIGN_IDENTITY?'distribution':'development'});
  }
  for(const output of outputs)console.log(output);
}
main().catch(error=>{console.error(error.message);process.exitCode=1;});
