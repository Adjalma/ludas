'use strict';
const {test} = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const path = require('node:path');
const {prepare} = require('./windows');

async function scenario(t, {missing=true, consent=true, code=0, trusted=true,
                            revoke=false, configured=true, repaired=true, failure}={}) {
    const log = [];
    const root = await fs.mkdtemp(path.join(require('node:os').tmpdir(),'ludas win '));
    t.after(async () => {
        assert.deepEqual(await fs.readdir(root),[]);
        await fs.rmdir(root);
    });
    const workspace = {isTrusted:trusted, getConfiguration:()=>({get:()=>configured})};
    const window = {showInformationMessage:async (_,opts,action)=>{
        assert.equal(opts.modal,true);
        log.push('ask');
        return consent ? action : undefined;
    }};
    async function run(bin,args,opts) {
        if (bin === 'rustc.exe') {
            log.push('link');
            assert.equal(await fs.readFile(path.join(opts.cwd,'probe.rs'),'utf8'),'fn main() {}');
            if (missing) throw Object.assign(Error('rustc'),{stderr:failure || 'linker `link.exe` not found'});
            return;
        }
        log.push('installer');
        assert.equal(path.basename(bin),'powershell.exe');
        assert.deepEqual(Object.keys(opts.env).filter(k=>k.toLowerCase()==='psmodulepath'),['PSModulePath']);
        assert.equal(opts.env.PSModulePath,path.join(root,'WindowsPowerShell','v1.0','Modules'));
        const script=args.at(-1);
        assert.match(script,/Microsoft\.VisualStudio\.Workload\.VCTools --includeRecommended/);
        assert.match(script,/Get-AuthenticodeSignature[\s\S]*Microsoft Corporation[\s\S]*Start-Process/);
        assert.doesNotMatch(script,/ExecutionPolicy|Bypass|--quiet|--passive/i);
        if (code) throw Object.assign(Error('installer'),{code});
        missing = !repaired;
    }
    async function download(url,target) {
        assert.equal(url,'https://aka.ms/vs/17/release/vs_BuildTools.exe');
        assert.equal(path.dirname(path.dirname(target)),root);
        log.push('download');
        if (revoke) workspace.isTrusted=false;
    }
    return {log,go:()=>prepare({vscode:{workspace,window},root,compiler:'rustc.exe',pt:true,run,download,system:root})};
}
for (const [name,opts,error,events] of [
    ['ready',{missing:false},null,'link'],
    ['untrusted',{trusted:false},/Trust/,''],
    ['disabled',{configured:false},/Trust/,''],
    ['declined',{consent:false},/adiada/,'link ask'],
    ['revoked',{revoke:true},/Trust/,'link ask download'],
    ['unrelated compiler error',{failure:'syntax error'},/rustc/,'link'],
    ['approved',{},null,'link ask download installer link'],
    ['missing after setup',{repaired:false},/MSVC/,'link ask download installer link'],
    ['cancelled',{code:1602},/cancelada/,'link ask download installer'],
    ['restart',{code:3010},/Reinicie/,'link ask download installer'],
    ['installer error',{code:1},/Falha/,'link ask download installer']
]) test(name,async t=>{
    const {log,go}=await scenario(t,opts);
    if (error) await assert.rejects(go(),error);
    else await go();
    assert.equal(log.join(' '),events);
});

test('PowerShell 7 paths stay in the parent, including on installation failure', async t=>{
    const key = 'PsModulePath';
    const before = process.env[key];
    try {
        process.env[key]='C:/Program Files/PowerShell/7/Modules';
        const {go}=await scenario(t,{code:1602});
        await assert.rejects(go(),/cancelada/);
        assert.equal(process.env[key],'C:/Program Files/PowerShell/7/Modules');
    } finally {
        if(before===undefined) delete process.env[key];
        else process.env[key]=before;
    }
});

test('fresh Windows requests the runtime before running the CLI and checks it again',async t=>{
    const root = await fs.mkdtemp(path.join(require('node:os').tmpdir(),'LUDAS runtime '));
    t.after(()=>fs.rm(root,{recursive:true,force:true}));
    const dll=path.join(root,'vcruntime140.dll');
    const events=[];
    let agree=false;
    const vscode={
        workspace:{isTrusted:true,getConfiguration:()=>({get:()=>true})},
        window:{showInformationMessage:async (text,opts,action)=>{
            assert.match(text,/runtime/);
            events.push('prompt');
            return agree ? action : undefined;
        }}
    };
    const params={root,system:root,pt:true,runtimeOnly:true,vscode,
        download:async()=>events.push('download'),
        run:async()=>{events.push('setup');}};
    await assert.rejects(prepare(params),/adiada/);
    assert.deepEqual(events,['prompt']);
    agree=true;
    await assert.rejects(prepare(params),/MSVC/);
    params.run=async()=>{events.push('setup');await fs.writeFile(dll,'test')};
    await prepare(params);
    await prepare(params);
    assert.deepEqual(events,['prompt','prompt','download','setup','prompt','download','setup']);
    assert.deepEqual(await fs.readdir(root),['vcruntime140.dll']);
});
