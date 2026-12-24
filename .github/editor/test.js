const vscode = require('vscode');
const assert = require('node:assert/strict');
const fs = require('node:fs');
exports.run = async () => {
  assert(vscode.workspace.isTrusted);
  const ext = vscode.extensions.getExtension('ludas.ludas');
  assert.equal(ext.packageJSON.version,'0.15.4');
  const uri = vscode.Uri.joinPath(vscode.workspace.workspaceFolders[0].uri,'main.ludas');
  const doc = await vscode.workspace.openTextDocument(uri);
  await vscode.window.showTextDocument(doc);
  await ext.activate();
  assert.equal(doc.languageId,'ludas');
  const list = await vscode.commands.executeCommand('vscode.executeCompletionItemProvider',uri,new vscode.Position(0,0));
  assert(list.items.some(i=>i.label==='serve'));
  const done = new Promise((resolve,reject)=>{
    const timer=setTimeout(()=>reject(Error('No run task')),120000);
    const sub=vscode.tasks.onDidEndTaskProcess(e=>{
      if(e.execution.task.definition.type==='ludas'){
        clearTimeout(timer);sub.dispose();resolve(e.exitCode);
      }
    });
  });
  await vscode.commands.executeCommand('ludas.run');
  assert.equal(await done,0);
  fs.writeFileSync(process.env.LUDAS_RESULT,'OK');
};
