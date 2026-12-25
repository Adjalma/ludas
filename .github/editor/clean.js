// Headless disposable Windows Server Core only. Never install on the host.
const fs=require('node:fs');
const cp=require('node:child_process');
const path=require('node:path');
const assert=require('node:assert/strict');
const exec=require('node:util').promisify(cp.execFile);
const native=require('./extension/native');
const win=require('./extension/windows');
const system=path.join(process.env.SystemRoot,'System32');
async function main(){
  assert(process.env.CONTAINER_SANDBOX_MOUNT_POINT || fs.existsSync('C:\\Windows\\System32\\cexecsvc.exe'),'container only');
  for(const command of ['rustc.exe','cl.exe','link.exe','cargo.exe']){
    assert.equal(cp.spawnSync('where.exe',[command]).status,1,command);
  }
  for (const prefix of ['C:\\Program Files (x86)','C:\\Program Files']){
    for (const name of ['Microsoft Visual Studio','Windows Kits','Rust']) assert(!fs.existsSync(path.join(prefix,name)),name);
  }
  console.log('Baseline: no Rust, Visual Studio or Windows Kits');
  const root='C:\\ld';
  fs.mkdirSync(root);
  assert(!fs.existsSync(path.join(system,'vcruntime140.dll')));
  const before=cp.spawnSync(path.join(__dirname,'extension/ludas-win32-x64.exe'),['--version']);
  console.log('Before setup: no VC runtime, exit',before.status);
  assert.equal(before.status>>>0,0xc0000135);
  let prompts=0;
  const vscode={workspace:{isTrusted:true,getConfiguration:()=>({get:()=>true})},
    window:{showInformationMessage:async (_,opt,action)=>{prompts++;return action}}};
  async function download(url,dest){
    await exec(path.join(system,'curl.exe'),['-q','--proto','=https','--proto-redir','=https','-fsSL','--retry','2','--output',dest,url]);
    console.log('Official bootstrapper downloaded');
  }
  async function run(file,args,options){
    if(path.basename(file)==='rustc.exe')return exec(file,args,options);
    // Replace interactive UI by headless MSVC + SDK selection only in this test.
    args[args.length-1]=args.at(-1).replace('--add Microsoft.VisualStudio.Workload.VCTools --includeRecommended',
      '--quiet --norestart --nocache --add Microsoft.VisualStudio.Component.VC.Tools.x86.x64 --add Microsoft.VisualStudio.Component.Windows11SDK.26100');
    console.log('Checking signature and installing MSVC x64 + SDK 26100');
    try {return await exec(file,args,options)} catch (e) {
      if(e.code===3010){console.log('Installer requested reboot');return;}
      console.log('Setup error',e.code,e.stderr?.slice(-600));
      throw e;
    }
  }
  await win.prepare({root,download,pt:false,vscode,run,system,runtimeOnly:true});
  console.log('System runtime available');
  const dir=await native.install(root,path.join(__dirname,'extension'),require('./extension/package.json').ludasSourceHash,false);
  const compiler=path.join(dir,'tools/bin/rustc.exe');
  // As in native.js, make the private rustc visible to the CLI and its children.
  const env={...process.env,RUSTC:compiler,CARGO_HOME:path.join(dir,'cargo')};
  for(const k of Object.keys(env)) if(k.toLowerCase()==='path')delete env[k];
  env.PATH=path.dirname(compiler)+path.delimiter+process.env.PATH;
  const opts={env,cwd:dir,encoding:'utf8'};
  const resolved=cp.execFileSync('where.exe',['rustc.exe'],opts).trim();
  assert.equal(resolved.toLowerCase(),compiler.toLowerCase());
  console.log('Only private rustc found:',resolved);
  fs.writeFileSync(path.join(dir,'main.ludas'),'func main() { print(6 * 7); }');
  const cli=path.join(dir,'ludas.exe');
  const params={root,compiler,download,pt:false,vscode,run,system};
  await win.prepare(params);
  assert.equal(prompts,1);
  const out=cp.execFileSync(cli,['run','main.ludas'],opts);
  assert.equal(out.trim(),'42');
  await win.prepare(params);
  assert.equal(prompts,1);
  console.log('After installation: 42, second check did not request setup');
}
main().catch(e=>{console.error(e.message);process.exitCode=1});
