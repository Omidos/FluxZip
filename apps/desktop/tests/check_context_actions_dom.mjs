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
window.calls=[];let next=0;let pickResult=null;let denyDestination=false;const opened=[];
const folder=(raw)=>{const dir=raw==='/fixture/dest'||raw==='documents'?'/fixture/dest':'/fixture/source';const names=dir==='/fixture/source'?['alpha.txt','beta.txt','archive.zip']:[];return {path:dir,parent:'/fixture',access:!denyDestination||dir!=='/fixture/dest',api:0,entries:names.map(name=>({name,path:dir+'/'+name,isDir:false,sizeBytes:4,fileCount:1}))}};
window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
window.__TAURI_INTERNALS__={
metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},
transformCallback:()=>++next,unregisterCallback:()=>{},
invoke:async(cmd,args={})=>{
 window.calls.push({cmd,args});
 switch(cmd){
 case 'browse_files':return folder(args.path);
 case 'list_file_locations':case 'list_quick_locations':return [];
 case 'plugin:dialog|open':return pickResult;
 case 'manage_file':return args.path;
 case 'plugin:event|listen':return ++next;
 case 'archive_vfs_index':return {entries:[],format:'zip',encrypted:false};
 default:return null;
 }
}};
const out=path.join(temp,'bundled.mjs');await build({stdin:{contents:`export {Files} from './src/components/Files.tsx';export {default as React} from 'react';export {createRoot} from 'react-dom/client';export {act} from 'react';`,resolveDir:app,sourcefile:'fixture.tsx'},bundle:true,format:'esm',platform:'browser',outfile:out,loader:{'.css':'empty','.svg':'empty'},plugins:[{name:'skip-pdf-assets',setup(b){b.onResolve({filter:/\?url$/},()=>({path:'asset',namespace:'empty'}));b.onLoad({filter:/.*/,namespace:'empty'},()=>({contents:'export default "";',loader:'js'}));}}],define:{'process.env.NODE_ENV':'"development"'}});
const {Files,React,createRoot,act}=await import(pathToFileURL(out));const rootEl=document.createElement('div');document.body.appendChild(rootEl);const root=createRoot(rootEl);
const props={sv:false,mode:'browse',fullFormats:true,startPreference:'files',onStartPreferenceChange:()=>{},close:()=>{},add:paths=>opened.push({add:paths}),open:p=>opened.push({open:p}),extract:p=>opened.push({extract:p}),system:()=>{}};
const settle=async()=>{await new Promise(r=>setTimeout(r,25));};
const button=(text,selector='button')=>{let b=[...document.querySelectorAll(selector)].find(x=>x.textContent.trim()===text);assert.ok(b,'Missing '+text+' '+document.body.textContent);return b;};
const click=async(el,mods={})=>{await act(async()=>{el.dispatchEvent(new win.MouseEvent('click',{bubbles:true,button:0,...mods}));await settle()})};
const key=async(el,key,mods={})=>{await act(async()=>{el.dispatchEvent(new win.KeyboardEvent('keydown',{bubbles:true,key,...mods}));await settle()})};
const row=name=>{const el=document.querySelector(`.native-name[title="${name}"]`)?.closest('.file-entry');assert.ok(el);return el};
const context=()=>document.querySelector('.native-context');
const menuItem=text=>button(text,'.native-context [role=menuitem]');
const openMenu=async(name)=>{const el=row(name);await act(async()=>el.focus());await key(el,'F10',{shiftKey:true});assert.ok(context());return el};
await act(async()=>{root.render(React.createElement(React.StrictMode,null,React.createElement(Files,props)));await settle()});
await click(row('alpha.txt'));await click(row('beta.txt'),{ctrlKey:true});
assert.equal(document.querySelectorAll('.native-entry.selected').length,2);
let origin=await openMenu('beta.txt');
assert.equal(document.activeElement,menuItem('Open'));
await key(document.activeElement,'ArrowDown');assert.equal(document.activeElement,menuItem('Quick Look'));
await key(document.activeElement,'End');assert.equal(document.activeElement,menuItem('Close'));
await key(document.activeElement,'Home');assert.equal(document.activeElement,menuItem('Open'));
await key(document.activeElement,'Escape');assert.equal(context(),null);assert.equal(document.activeElement,origin);
await openMenu('beta.txt');const copy=menuItem('Copy');await act(async()=>copy.focus());await key(copy,'Enter');assert.equal(opened.length,0);assert.ok(!document.querySelector('.native-quick-look'));
await click(copy);assert.equal(context(),null);assert.equal(document.activeElement,origin);
await click(document.querySelector('[aria-label="Paste"]'));let dialog=document.querySelector('.native-manage-dialog');assert.ok(dialog.textContent.includes('(1/2)'));
await click(button('Copy','.native-manage-dialog button'));
const copies=window.calls.filter(c=>c.cmd==='manage_file'&&c.args.action==='copy');assert.deepEqual(copies.map(c=>c.args.path).sort(),['/fixture/source/alpha.txt','/fixture/source/beta.txt']);assert.ok(copies.every(c=>c.args.policy==='error'));
await click(row('alpha.txt'));await click(row('beta.txt'),{ctrlKey:true});await openMenu('alpha.txt');pickResult=null;await click(menuItem('Copy to…'));assert.equal(context(),null);assert.equal(document.querySelector('.native-manage-dialog'),null);
await openMenu('alpha.txt');pickResult='/fixture/dest';await click(menuItem('Move to…'));dialog=document.querySelector('.native-manage-dialog');assert.ok(dialog?.textContent.includes('/fixture/dest')&&dialog.textContent.includes('(1/2)'),document.body.textContent);await click(button('Cancel','.native-manage-dialog button'));assert.equal(window.calls.filter(c=>c.cmd==='manage_file'&&c.args.action==='move').length,0);
await openMenu('alpha.txt');await click(menuItem('Cut'));await click(document.querySelector('[aria-label="Paste"]'));dialog=document.querySelector('.native-manage-dialog');assert.ok(dialog.textContent.includes('(1/2)'));await click(button('Cancel','.native-manage-dialog button'));
await openMenu('alpha.txt');await click(menuItem('Compress…'));assert.deepEqual(opened.at(-1),{add:['/fixture/source/alpha.txt','/fixture/source/beta.txt']});
await act(async()=>root.unmount());
// Exact F5/F6 dual-pane destination and refresh of both local views.
localStorage.setItem('fluxfiles-file-layout-v1',JSON.stringify({dual:true,grid:false,activePane:0,places:[[null],['documents']],selected:[0,0]}));
const dual=createRoot(rootEl);await act(async()=>{dual.render(React.createElement(Files,props));await settle()});
assert.equal(document.querySelectorAll('.native-pane').length,2);await click(row('alpha.txt'));await click(row('beta.txt'),{ctrlKey:true});
await key(row('alpha.txt'),'F5');dialog=document.querySelector('.native-manage-dialog');assert.ok(dialog?.textContent.includes('/fixture/dest')&&dialog.textContent.includes('(1/2)'),document.body.textContent);
const before=window.calls.length;await click(button('Copy','.native-manage-dialog button'));
const refresh=window.calls.slice(before).filter(c=>c.cmd==='browse_files').map(c=>c.args.path);assert.ok(refresh.includes('/fixture/source')&&refresh.includes('/fixture/dest'),refresh);
await click(row('alpha.txt'));await key(row('alpha.txt'),'F6');dialog=document.querySelector('.native-manage-dialog');assert.ok(dialog.textContent.includes('/fixture/dest')&&dialog.textContent.includes('Move'));await click(button('Cancel','.native-manage-dialog button'));
await act(async()=>dual.unmount());
denyDestination=true;localStorage.setItem('fluxfiles-file-layout-v1',JSON.stringify({dual:true,grid:false,activePane:0,places:[[null],['documents']],selected:[0,0]}));
const denied=createRoot(rootEl);await act(async()=>{denied.render(React.createElement(Files,props));await settle()});await click(row('alpha.txt'));await key(row('alpha.txt'),'F5');
assert.equal(document.querySelector('.native-manage-dialog'),null);assert.ok(document.body.textContent.includes('accessible destination'));
await act(async()=>denied.unmount());denyDestination=false;
localStorage.removeItem('fluxfiles-file-layout-v1');
// The compression chooser cannot trigger file-manager mutation shortcuts.
const second=createRoot(rootEl);await act(async()=>{second.render(React.createElement(Files,{...props,mode:'compress'}));await settle()});await click(row('alpha.txt'));const el=row('alpha.txt');await key(el,'F2');await key(el,'Delete');await key(el,'c',{ctrlKey:true});await key(el,'v',{ctrlKey:true});assert.equal(document.querySelector('.native-manage-dialog'),null);assert.equal(document.querySelector('.native-batch-rename'),null);
await act(async()=>second.unmount());
console.log('PASS actual React context UI: focus/menu keyboard routing, multi-copy/cut selection, cancellation, archive action selection, dual-pane F5/F6 and refresh, chooser mutation shortcuts blocked.');win.close();process.exit(0);
