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
const key=async(el,key,mods={})=>{const event=new win.KeyboardEvent('keydown',{bubbles:true,cancelable:true,key,...mods});await act(async()=>{el.dispatchEvent(event);await settle()});return event.defaultPrevented;};
const row=name=>{const el=document.querySelector(`.native-name[title="${name}"]`)?.closest('.file-entry');assert.ok(el);return el};
const context=()=>document.querySelector('.native-context');
const menuItem=text=>button(text,'.native-context [role=menuitem]');
const openMenu=async(name)=>{const el=row(name);await act(async()=>el.focus());await key(el,'F10',{shiftKey:true});assert.ok(context());return el};
await act(async()=>{root.render(React.createElement(React.StrictMode,null,React.createElement(Files,props)));await settle()});
// With alpha selected, keyboard focus on beta must address beta, never alpha.
await click(row('alpha.txt'));await act(async()=>row('beta.txt').focus());
assert.equal(await key(row('beta.txt'),'Enter'),true);
assert.equal(window.calls.filter(c=>c.cmd==='plugin:opener|open_path').at(-1)?.args.path,'/fixture/source/beta.txt');
assert.equal(row('beta.txt').getAttribute('aria-pressed'),'true');assert.equal(row('alpha.txt').getAttribute('aria-pressed'),'false');
// Modified row activation should not bubble to stale selected-row fallback.
await click(row('alpha.txt'));await act(async()=>row('beta.txt').focus());
const openedModifiedBefore=window.calls.filter(c=>c.cmd==='plugin:opener|open_path').length;
await key(row('beta.txt'),'Enter',{ctrlKey:true});
assert.equal(window.calls.filter(c=>c.cmd==='plugin:opener|open_path').length,openedModifiedBefore,'Ctrl+Enter must not invoke stale selected alpha through pane fallback');
await key(row('beta.txt'),' ',{ctrlKey:true});assert.equal(document.querySelector('.native-quick-look'),null,'Ctrl+Space must not preview stale selected alpha');
// Modifiers on the pane background likewise never activate a selection.
const pane=document.querySelector('.native-pane');await act(async()=>pane.focus());
for(const mods of [{ctrlKey:true},{metaKey:true},{altKey:true},{shiftKey:true}]){await key(pane,'Enter',mods);await key(pane,' ',mods);}
assert.equal(window.calls.filter(c=>c.cmd==='plugin:opener|open_path').length,openedModifiedBefore);assert.equal(document.querySelector('.native-quick-look'),null);
// Unmodified pane-level activation still targets its explicit selection.
assert.equal(await key(pane,'Enter'),true);assert.equal(window.calls.filter(c=>c.cmd==='plugin:opener|open_path').at(-1)?.args.path,'/fixture/source/alpha.txt');
assert.equal(await key(pane,' '),true);assert.equal(window.calls.filter(c=>c.cmd==='quick_look').at(-1)?.args.path,'/fixture/source/alpha.txt');
await click(document.querySelector('.native-quick-look [aria-label="Close"]'));
// Buttons in the pane retain normal Enter/Space activation (e.g. sorting).
if(!document.querySelector('.native-column-header'))await click(document.querySelector('[aria-label="List"]'));
await click(row('alpha.txt'));const sortName=button('Name','.native-column-header button');await act(async()=>sortName.focus());
const openedBefore=window.calls.filter(c=>c.cmd==='plugin:opener|open_path').length;
assert.equal(await key(sortName,'Enter'),false);assert.equal(await key(sortName,' '),false);
assert.equal(window.calls.filter(c=>c.cmd==='plugin:opener|open_path').length,openedBefore);
assert.equal(document.querySelector('.native-quick-look'),null);
// Space previews the focused file, distinct from an older selection.
await act(async()=>row('beta.txt').focus());assert.equal(await key(row('beta.txt'),' '),true);
assert.equal(window.calls.filter(c=>c.cmd==='quick_look').at(-1)?.args.path,'/fixture/source/beta.txt');
await click(document.querySelector('.native-quick-look [aria-label="Close"]'));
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
const panes=[...document.querySelectorAll('.native-pane')];assert.equal(panes.length,2);
assert.equal(panes[0].getAttribute('aria-label'),'Left files');assert.equal(panes[1].getAttribute('aria-label'),'Right files');
await act(async()=>panes[0].focus());assert.equal(await key(panes[0],'Tab'),false);assert.equal(document.activeElement,panes[0]);
assert.equal(await key(panes[0],'Tab',{shiftKey:true}),false);assert.equal(await key(panes[1],'Tab'),false);
await click(row('alpha.txt'));await click(row('beta.txt'),{ctrlKey:true});
await key(row('alpha.txt'),'F5');dialog=document.querySelector('.native-manage-dialog');assert.ok(dialog?.textContent.includes('/fixture/dest')&&dialog.textContent.includes('(1/2)'),document.body.textContent);
const before=window.calls.length;await click(button('Copy','.native-manage-dialog button'));
const refresh=window.calls.slice(before).filter(c=>c.cmd==='browse_files').map(c=>c.args.path);assert.ok(refresh.includes('/fixture/source')&&refresh.includes('/fixture/dest'),refresh);
await click(row('alpha.txt'));await key(row('alpha.txt'),'F6');dialog=document.querySelector('.native-manage-dialog');assert.ok(dialog.textContent.includes('/fixture/dest')&&dialog.textContent.includes('Move'));await click(button('Cancel','.native-manage-dialog button'));
// A visual swap never reloads folders or changes native command targets.
const splitBar=document.querySelector('.native-pane-swap-bar');
const swap=splitBar.querySelector('[aria-label="Swap file panes"]');
assert.ok(swap);const beforeSwap=window.calls.length;await click(swap);
const swappedPanes=[...document.querySelectorAll('.native-pane')];
assert.equal(swappedPanes[0],panes[1]);assert.equal(swappedPanes[1],panes[0]);
assert.equal(swappedPanes[0].getAttribute('aria-label'),'Left files');assert.equal(swappedPanes[1].getAttribute('aria-label'),'Right files');
assert.equal(window.calls.slice(beforeSwap).filter(c=>c.cmd==='browse_files'||c.cmd==='manage_file').length,0);
await click(row('alpha.txt'));await key(row('alpha.txt'),'F5');dialog=document.querySelector('.native-manage-dialog');assert.ok(dialog?.textContent.includes('/fixture/dest'));await click(button('Cancel','.native-manage-dialog button'));
const divider=document.querySelector('.native-layout-split');const sidebarDivider=document.querySelector('.native-layout-sidebar');
assert.equal(divider.getAttribute('aria-valuenow'),'50');
await key(divider,'ArrowRight');assert.equal(divider.getAttribute('aria-valuenow'),'55');
await key(divider,'End');assert.equal(divider.getAttribute('aria-valuenow'),'75');
await key(divider,'Home');assert.equal(divider.getAttribute('aria-valuenow'),'25');
await key(sidebarDivider,'End');assert.equal(sidebarDivider.getAttribute('aria-valuenow'),'360');
const savedGeometry=JSON.parse(localStorage.getItem('fluxfiles-file-layout-v1')).geometry;
assert.deepEqual(savedGeometry,{swapped:true,split:25,sidebar:360});
assert.equal(document.querySelector('.native-content').style.getPropertyValue('--flux-pane-left'),'25fr');
// Exercise actual JSX handlers with a synthetic pointer capture and fixed CSS box.
// This does not claim graphical pointer/viewport verification in native WebKit.
let capture=null;divider.setPointerCapture=id=>{capture=id};divider.hasPointerCapture=id=>capture===id;divider.releasePointerCapture=()=>{capture=null};
document.querySelector('.browser-panes').getBoundingClientRect=()=>({left:100,width:810});
const pointer=async (type,x,id=7)=>{await act(async()=>{divider.dispatchEvent(new win.PointerEvent(type,{bubbles:true,cancelable:true,pointerId:id,clientX:x,button:0}));await settle()})};
await pointer('pointerdown',305);assert.equal(capture,7);
await pointer('pointermove',625,8);assert.equal(divider.getAttribute('aria-valuenow'),'25','unrelated pointer ignored');
await pointer('pointermove',585);assert.equal(divider.getAttribute('aria-valuenow'),'60');
await pointer('pointerup',585);assert.equal(capture,null);
await pointer('pointermove',800);assert.equal(divider.getAttribute('aria-valuenow'),'60','released drag cannot resize');
await pointer('pointerdown',585);await pointer('pointercancel',585);await pointer('pointermove',100);assert.equal(divider.getAttribute('aria-valuenow'),'60','cancelled drag cannot resize');
assert.deepEqual(JSON.parse(localStorage.getItem('fluxfiles-file-layout-v1')).geometry,{swapped:true,split:60,sidebar:360});


await act(async()=>dual.unmount());
// Remount restores visual geometry but preserves logical pane identity.
const restoredDual=createRoot(rootEl);await act(async()=>{restoredDual.render(React.createElement(Files,props));await settle()});
assert.deepEqual([...document.querySelectorAll('.native-pane')].map(p=>p.getAttribute('data-pane-id')),['1','0']);
assert.equal(document.querySelector('.native-layout-split').getAttribute('aria-valuenow'),'60');
await act(async()=>restoredDual.unmount());
denyDestination=true;localStorage.setItem('fluxfiles-file-layout-v1',JSON.stringify({dual:true,grid:false,activePane:0,places:[[null],['documents']],selected:[0,0]}));
const denied=createRoot(rootEl);await act(async()=>{denied.render(React.createElement(Files,props));await settle()});await click(row('alpha.txt'));await key(row('alpha.txt'),'F5');
assert.equal(document.querySelector('.native-manage-dialog'),null);assert.ok(document.body.textContent.includes('accessible destination'));
await act(async()=>denied.unmount());denyDestination=false;
localStorage.removeItem('fluxfiles-file-layout-v1');
// The compression chooser cannot trigger file-manager mutation shortcuts.
const second=createRoot(rootEl);await act(async()=>{second.render(React.createElement(Files,{...props,mode:'compress'}));await settle()});await click(row('alpha.txt'));const el=row('alpha.txt');await key(el,'F2');await key(el,'Delete');await key(el,'c',{ctrlKey:true});await key(el,'v',{ctrlKey:true});assert.equal(document.querySelector('.native-manage-dialog'),null);assert.equal(document.querySelector('.native-batch-rename'),null);
await act(async()=>second.unmount());
console.log('PASS actual React context UI: focused row Enter/Space, modifier-safe fallback, native buttons, normal Tab, distinct dual panes, focus/menu keyboard routing, multi-copy/cut selection, cancellation, archive action selection, dual-pane F5/F6 and refresh, visual swap, bounded keyboard/pointer resizing, remount persistence, chooser mutation shortcuts blocked.');win.close();process.exit(0);
