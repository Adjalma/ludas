'use strict';
const fs = require('node:fs/promises');
const {createReadStream} = require('node:fs');
const path = require('node:path');
const {createHash} = require('node:crypto');
const exec = require('node:util').promisify(require('node:child_process').execFile);
const host = process.platform + '-' + process.arch;
const windows = process.platform === 'win32';
const suffix = windows ? '.exe' : '';
const system = windows ? path.join(process.env.SystemRoot, 'System32') : '/usr/bin';
const tools = require('./native.json')[host];

async function verify(file, expected) {
    const hash = createHash('sha256');
    for await (const data of createReadStream(file)) hash.update(data);
    if (hash.digest('hex') !== expected) throw Error('SHA-256: ' + path.basename(file));
}

async function download(url, dest) {
    await exec(path.join(system, 'curl' + suffix),
        ['-q','--proto','=https','--proto-redir','=https','-fsSL','--retry','2',
            '--max-time','600','--output',dest,url], {cwd:path.dirname(dest),timeout:1200000});
}

async function provision(dir, fetchArchive) {
    const dest = path.join(dir, 'tools');
    await fs.mkdir(dest);
    for (const [component, digest] of Object.entries(tools.archives)) {
        const name = component + '-1.100.1-' + tools.target;
        const archive = path.join(dir, name + '.tar.gz');
        await fetchArchive('https://static.rust-lang.org/dist/2026-11-27/' + name + '.tar.gz', archive);
        await verify(archive, digest);
        const payload = component === 'rust-std' ? component + '-' + tools.target : component;
        // Only verified, version-pinned data. Never invoke archive installation scripts.
        await exec(path.join(system, 'tar' + suffix),
            ['-xzf',archive,'--strip-components=2',name + '/' + payload],
            {cwd:dest,timeout:300000,env:{...process.env,TAR_OPTIONS:''}});
        await fs.unlink(archive);
    }
    for (const name of ['cargo','rustc']) {
        await exec(path.join(dest,'bin',name + suffix), ['--version'], {cwd:dir,timeout:20000});
    }
}

async function install(root, assets, sourceHash, external, fetchArchive=download) {
    if (!tools?.binary) throw Error('Unsupported platform: ' + host);
    const key = tools.binary + '-' + sourceHash + (external ? '-external' : '');
    await fs.mkdir(root,{recursive:true,mode:0o700});
    const pointer = path.join(root,key + '.txt');
    const cli = dir => path.join(dir,'ludas' + suffix);
    try {
        const saved = await fs.readFile(pointer,'utf8');
        if (/^native-[a-zA-Z0-9]{6}$/.test(saved)) {
            const dir = path.join(root,saved);
            await verify(cli(dir),tools.binary);
            if (!external) await fs.access(path.join(dir,'tools/bin/rustc' + suffix));
            return dir;
        }
    } catch (e) {
        if (e.code !== 'ENOENT' && !e.message.startsWith('SHA-256:')) throw e;
    }
    const dir = await fs.mkdtemp(path.join(root,'native-'));
    try {
        const data = path.join(assets,'sources.json');
        await verify(data,sourceHash);
        const sources = JSON.parse(await fs.readFile(data,'utf8'));
        for (const [name, content] of Object.entries(sources)) {
            if (!name.split('/').every(part => /^[\w.-]+$/.test(part) && part !== '..' && part !== '.'))
                throw Error('Invalid SDK path');
            const file = path.join(dir,'sdk',name);
            await fs.mkdir(path.dirname(file),{recursive:true});
            await fs.writeFile(file,content,{flag:'wx'});
        }
        await fs.copyFile(path.join(assets,'ludas-' + host + suffix),cli(dir));
        await verify(cli(dir),tools.binary);
        if (!windows) await fs.chmod(cli(dir),0o700);
        await exec(cli(dir),['--version'],{cwd:dir,timeout:20000});
        if (!external) await provision(dir,fetchArchive);
        const receipt = path.join(dir,'complete.txt');
        await fs.writeFile(receipt,path.basename(dir));
        await fs.rename(receipt,pointer);
        return dir;
    } catch (error) {
        await fs.rm(dir,{recursive:true,force:true});
        throw error;
    }
}

exports.install = install;
const assert = require('node:assert/strict');
(async function main() {
    const tmp = await fs.mkdtemp(path.join(require('node:os').tmpdir(),'LUDAS host '));
    const assets = path.join(tmp,'assets');
    await fs.mkdir(assets);
    const bin = path.join(assets,'ludas-' + host + suffix);
    await fs.copyFile('dist/ludas' + suffix,bin);
    tools.binary = createHash('sha256').update(await fs.readFile(bin)).digest('hex');
    const raw = JSON.stringify({'SHA256SUMS':'test'});
    await fs.writeFile(path.join(assets,'sources.json'),raw);
    const dir = await install(tmp,assets,createHash('sha256').update(raw).digest('hex'),false);
    const env = {...process.env};
    for(const name of Object.keys(env)) if(name.toLowerCase()==='path')delete env[name];
    env.PATH=[path.join(dir,'tools/bin'),system,'/bin'].join(path.delimiter);
    env.CARGO_HOME=path.join(dir,'cargo');
    env.RUSTC=path.join(dir,'tools/bin/rustc'+suffix);
    console.log((await exec(env.RUSTC,['--print','sysroot'],{env})).stdout);
    const cli=path.join(dir,'ludas'+suffix);
    await exec(cli,['new','sample'],{cwd:tmp,env});
    for(const cmd of ['check','test','run']){
        const {stdout}=await exec(cli,[cmd],{cwd:path.join(tmp,'sample'),env});
        console.log(stdout);
        if(cmd==='run') assert.equal(stdout.trim(),'170');
    }
})();
