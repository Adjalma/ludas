// Exercise the Windows PowerShell signature gate without installing system software.
const cp=require('node:child_process');
const path=require('node:path');
const fs=require('node:fs/promises');
const exec=require('node:util').promisify(cp.execFile);
const assert=require('node:assert/strict');
const {prepare}=require(path.resolve(process.env.LD_EXT,'windows.js'));
const system=path.join(process.env.SystemRoot,'System32');
const vscode={workspace:{isTrusted:true,getConfiguration:()=>({get:()=>true})},
  window:{showInformationMessage:async (_,options,action)=>action}};
async function test(valid) {
  let link=false;
  async function download(url,dest) {
    assert.equal(url,'https://aka.ms/vs/17/release/vs_BuildTools.exe');
    if(valid) await exec(path.join(system,'curl.exe'),['-q','--proto','=https','--proto-redir','=https','-fsSL','--retry','2','--output',dest,url]);
    else await fs.writeFile(dest,'invalid');
  }
  async function run(file,args,opts){
    if(file==='missing'){
      if(link)return;
      throw Object.assign(Error(),{stderr:'linker link.exe not found'});
    }
    const script=args.at(-1);
    const marker='    $proc = Start-Process';
    assert(script.includes(marker));
    const check=script.split(marker)[0]+
      '    Write-Output $params\n} finally { $lock.Dispose() }';
    const {stdout}=await exec(file,[...args.slice(0,-1),check],opts);
    assert.match(stdout,/--add Microsoft.VisualStudio.Workload.VCTools --includeRecommended/);
    link=true;
  }
  await prepare({root:process.cwd(),vscode,compiler:'missing',download,pt:false,run,system});
  assert(link);
}
(async()=>{
  await assert.rejects(test(false),/Invalid Microsoft Authenticode signature/);
  console.log('Unsigned file rejected');
  await test(true);
  console.log('Microsoft signature and workload OK (installer launch excluded)');
})().catch(e=>{console.error(e);process.exitCode=1});
