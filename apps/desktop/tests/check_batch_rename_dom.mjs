import assert from 'node:assert/strict';
import path from 'node:path';
import { pathToFileURL, fileURLToPath } from 'node:url';
import {mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
// Optional local test harness dependency; does not add a production package.
// Set FLUXFILES_HAPPY_DOM_MODULE to the installed package's index.js path.
const {Window}=await import(process.env.FLUXFILES_HAPPY_DOM_MODULE?pathToFileURL(process.env.FLUXFILES_HAPPY_DOM_MODULE).href:'happy-dom');
const app=path.resolve(path.dirname(fileURLToPath(import.meta.url)),'..');
const temp=mkdtempSync(path.join(tmpdir(),'fluxfiles-nav-dom-'));
process.on('exit',()=>rmSync(temp,{recursive:true,force:true}));
const { build }=await import(pathToFileURL(path.join(app,'node_modules/esbuild/lib/main.js')).href);
const win=new Window({url:'http://localhost/'});
for(const k of ['window','document','navigator','localStorage','HTMLElement','HTMLInputElement','HTMLSelectElement','HTMLDialogElement','Event','CustomEvent','MouseEvent','KeyboardEvent','MutationObserver','getComputedStyle']) {
 const value=k==='window'?win:win[k];Object.defineProperty(globalThis,k,{value:typeof value==='function'&&k==='getComputedStyle'?value.bind(win):value,writable:true,configurable:true});
}
win.requestAnimationFrame=cb=>setTimeout(cb,0);globalThis.requestAnimationFrame=win.requestAnimationFrame;globalThis.IS_REACT_ACT_ENVIRONMENT=true;
if(!win.HTMLDialogElement.prototype.showModal)win.HTMLDialogElement.prototype.showModal=function(){this.setAttribute('open','')};
if(!win.HTMLDialogElement.prototype.close)win.HTMLDialogElement.prototype.close=function(){this.removeAttribute('open')};
window.calls=[];let next=0;let conflict=true;
window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
window.__TAURI_INTERNALS__={
metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},
transformCallback:()=>++next,unregisterCallback:()=>{},
invoke:async(cmd,args={})=>{window.calls.push({cmd,args});
 if(cmd==='batch_rename_files'){if(conflict)throw {message:'Destination already exists'};return args.changes.map(c=>c[1]);}return null;}
};
const out=path.join(temp,'bundled.mjs');await build({stdin:{contents:`export {BatchRenameDialog} from './src/components/BatchRenameDialog.tsx';export {default as React} from 'react';export {createRoot} from 'react-dom/client';export {act} from 'react';`,resolveDir:app,sourcefile:'fixture.tsx'},bundle:true,format:'esm',platform:'browser',outfile:out,loader:{'.css':'empty'},define:{'process.env.NODE_ENV':'"development"'}});
const {BatchRenameDialog,React,createRoot,act}=await import(pathToFileURL(out));const rootEl=document.createElement('div');document.body.appendChild(rootEl);const root=createRoot(rootEl);
let done=0,closed=0;
const row=name=>({name,path:'/fixture/'+name,isDir:false,sizeBytes:4,fileCount:1});
const props={sv:false,rows:[row('a.txt'),row('b.txt')],onClose:()=>closed++,onDone:()=>done++};
const settle=async()=>{await new Promise(r=>setTimeout(r,25));};
const button=text=>{let b=[...document.querySelectorAll('button')].find(x=>x.textContent.trim()===text);assert.ok(b);return b;};
const click=async(el)=>{await act(async()=>{el.click();await settle()})};
const field=text=>{let l=[...document.querySelectorAll('label')].find(x=>x.textContent.trim().startsWith(text));assert.ok(l,'Missing '+text);return l.querySelector('input,select')};
const edit=async(label,value)=>{await act(async()=>{const el=field(label);const proto=el.tagName==='SELECT'?win.HTMLSelectElement.prototype:win.HTMLInputElement.prototype;
 Object.getOwnPropertyDescriptor(proto,'value').set.call(el,value);el.dispatchEvent(new win.Event(el.tagName==='SELECT'?'change':'input',{bubbles:true}));await settle()})};
await act(async()=>{root.render(React.createElement(React.StrictMode,null,React.createElement(BatchRenameDialog,props)));await settle()});
assert.ok(button('Rename (2)').disabled);assert.ok(field('Keep file extensions').checked);
await edit('Find (literal text)','a');await edit('Replace with','b');assert.ok(button('Rename (2)').disabled);assert.ok(document.body.textContent.includes('Two or more targets'));
await edit('Replace with','year');await edit('Letter case','upper');
await click(field('Numbering'));await edit('Start at','9');await edit('Minimum digits','4');
assert.ok(document.body.textContent.includes('YEAR-0009.txt'));assert.ok(document.body.textContent.includes('B-0010.txt'));assert.ok(!button('Rename (2)').disabled);assert.equal(window.calls.length,0);
await click(button('Rename (2)'));assert.ok(document.body.textContent.includes('Destination already exists'));assert.equal(done,0);assert.deepEqual(window.calls.at(-1),{cmd:'batch_rename_files',args:{changes:[['/fixture/a.txt','YEAR-0009.txt'],['/fixture/b.txt','B-0010.txt']]}});
conflict=false;await click(button('Rename (2)'));assert.equal(done,1);
await click(button('Cancel'));assert.equal(closed,1);
await act(async()=>root.unmount());
console.log('PASS actual React batch rename dialog: preview, literal replace, case, number width, collision blocking, exact IPC, backend conflict, cancellation.');win.close();process.exit(0);
