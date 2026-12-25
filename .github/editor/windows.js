'use strict';
const path = require('node:path');
const fs = require('node:fs/promises');
const exec = require('node:util').promisify(require('node:child_process').execFile);
const url = 'https://aka.ms/vs/17/release/vs_BuildTools.exe';

// Only fixed PowerShell code. Neither the workspace nor its settings supply commands.
// Keep a read lock through signature validation and process startup.
const script = String.raw`
$ErrorActionPreference = 'Stop'
$file = Join-Path (Get-Location).Path 'vs_BuildTools.exe'
$lock = [IO.File]::OpenRead($file)
try {
    $sig = Get-AuthenticodeSignature -LiteralPath $file
    if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.GetNameInfo('SimpleName', $false) -ne 'Microsoft Corporation') {
        throw 'Invalid Microsoft Authenticode signature'
    }
    $params = '--wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended'
    $where = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (Test-Path -LiteralPath $where) {
        $vs = & $where -products Microsoft.VisualStudio.Product.BuildTools -version '[17.0,18.0)' -latest -property installationPath
        if ($LASTEXITCODE -ne 0) { throw 'vswhere failed' }
        if ($vs) {
            if ($vs -notmatch '^[A-Za-z]:\\[^"]+$') { throw 'Invalid installation path' }
            $params = 'modify --installPath "' + $vs + '" ' + $params
        }
    }
    $proc = Start-Process -FilePath $file -ArgumentList $params -PassThru -Wait
    exit $proc.ExitCode
} finally { $lock.Dispose() }
`;

async function probe(cwd, compiler, run=exec) {
    // Link a fixed, empty program outside the workspace. Never run the output.
    await fs.writeFile(path.join(cwd,'probe.rs'), 'fn main() {}');
    try {
        await run(compiler, ['probe.rs','-o','probe.exe'], {cwd,timeout:60000,windowsHide:true});
        return true;
    } catch (e) {
        if (/\blink\.exe\b|\bLNK1104\b|\bLNK1181\b|\b(kernel32|ucrt|msvcrt)\.lib\b/i.test(e.stderr || '')) return false;
        throw e;
    }
}

async function runtimeReady(system) {
    try {
        await fs.access(path.join(system,'vcruntime140.dll'));
        return true;
    } catch (error) {
        if (error.code === 'ENOENT') return false;
        throw error;
    }
}

async function prepare({vscode, root, compiler, download, pt, run=exec, system, runtimeOnly=false}) {
    if (runtimeOnly && await runtimeReady(system)) return;
    if (!runtimeOnly && !compiler) throw Error('Missing rustc path');
    const ready = folder => runtimeOnly ? runtimeReady(system) : probe(folder,compiler,run);
    const active = () => vscode.workspace.isTrusted &&
        vscode.workspace.getConfiguration('ludas').get('autoInstall');
    const folder = await fs.mkdtemp(path.join(root,'check-'));
    const msg = (en,br) => pt ? br : en;
    try {
        if (!active()) throw Error('Workspace Trust / ludas.autoInstall');
        if (await ready(folder)) return;
        const action = msg('Open Microsoft installer','Abrir instalador da Microsoft');
        const choice = await vscode.window.showInformationMessage(
            runtimeOnly ? msg('The Microsoft C++ runtime is missing. Install C++ Build Tools and Windows SDK?',
                'Falta o runtime do Microsoft C++. Instalar o Build Tools C++ e o Windows SDK?') :
            msg('LUDAS could not link a Windows program. Set up C++ Build Tools and the Windows SDK?',
                'A LUDAS não conseguiu gerar um executável. Preparar o Build Tools C++ e o Windows SDK?'),
            {modal:true,detail:msg(
                'Downloads the Microsoft installer and selects C++ with recommended components. Review the SDK, license and disk space before installing. Several GB and administrator approval may be needed.',
                'Baixa o instalador da Microsoft e seleciona C++ com os componentes recomendados. Confira o SDK, a licença e o espaço antes de instalar. Pode exigir vários GB e aprovação do administrador.')}, action);
        if (choice !== action || !active()) throw Error(msg('Setup postponed.','Instalação adiada.'));
        await download(url,path.join(folder,'vs_BuildTools.exe'));
        if (!active()) throw Error('Workspace Trust / ludas.autoInstall');
        try {
            // Windows PowerShell 5.1 cannot import the Security module from pwsh 7.
            // Limit module discovery to the system installation for this child only.
            const shell = path.join(system,'WindowsPowerShell','v1.0');
            const env = {...process.env};
            for (const key of Object.keys(env)) {
                if (key.toLowerCase() === 'psmodulepath') delete env[key];
            }
            env.PSModulePath = path.join(shell,'Modules');
            await run(path.join(shell,'powershell.exe'),
                ['-NoLogo','-NoProfile','-NonInteractive','-Command',script],
                {cwd:folder,windowsHide:true,env});
        } catch (e) {
            if ([3010,1641].includes(e.code)) throw Error(msg('Restart Windows before retrying.', 'Reinicie o Windows antes de tentar novamente.'));
            if ([1223,1602].includes(e.code)) throw Error(msg('Setup cancelled.', 'Instalação cancelada.'));
            throw Error(msg('Microsoft setup failed','Falha na preparação da Microsoft') +
                ' (' + e.code + ') ' + (e.stderr || e.code || ''));
        }
        if (!await ready(folder)) throw Error(msg(
            'Check MSVC x64 and Windows SDK in Visual Studio Installer. Reload VS Code.',
            'Confira MSVC x64 e Windows SDK no Visual Studio Installer. Reabra o VS Code.'));
    } finally {
        await fs.rm(folder,{recursive:true,force:true,maxRetries:3});
    }
}
module.exports = {prepare,probe};
