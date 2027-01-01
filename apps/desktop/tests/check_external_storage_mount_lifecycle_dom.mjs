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
Object.defineProperty(win.navigator,'userAgent',{value:'Mozilla/5.0 (Windows NT 10.0; Win64; x64)',configurable:true});
win.requestAnimationFrame=cb=>setTimeout(cb,0);globalThis.requestAnimationFrame=win.requestAnimationFrame;globalThis.IS_REACT_ACT_ENVIRONMENT=true;
if(!win.HTMLDialogElement.prototype.showModal)win.HTMLDialogElement.prototype.showModal=function(){this.setAttribute('open','')};
if(!win.HTMLDialogElement.prototype.close)win.HTMLDialogElement.prototype.close=function(){this.removeAttribute('open')};
// Synthetic picker/IPC only. The test never reads mounted drives or runs mount.
window.calls=[];let next=0;let pickResult=null;let pendingPicker=null;let deferred=false;let denied=new Set();let opened=[];let pendingMount=null;let pendingConfirm=null;
const linuxDevice='/fixture/media/USB Å',windowsDevice='E:\\Test USB';
const folder=(raw)=>{
 const dir=raw===null||raw==='downloads'?'/fixture/source':raw==='documents'?'/fixture/right':raw;
 if(denied.has(dir))throw Error('Folder unavailable; reconnect the device');
 const sep=dir.includes('\\')?'\\':'/';const names=dir===linuxDevice?['Övning.txt']:dir===windowsDevice?['test.txt']:['original.txt','trusted-fixture.iso'];
 return {path:dir,parent:'/fixture',access:true,api:0,entries:names.map(name=>({name,path:dir+sep+name,isDir:false,sizeBytes:4,fileCount:1}))};
};
window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
window.__TAURI_INTERNALS__={
metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},
transformCallback:()=>++next,unregisterCallback:()=>{},
invoke:async(cmd,args={})=>{
 window.calls.push({cmd,args});
 switch(cmd){
 case 'browse_files':return folder(args.path);
 case 'list_file_locations':throw Error('Device enumeration forbidden in this fixture');
 case 'list_quick_locations':return [];
 case 'plugin:dialog|message':return new Promise(resolve=>{pendingConfirm=resolve});
 case 'iso_action':assert.equal(args.action,'mount');return new Promise(resolve=>{pendingMount=resolve});
 case 'plugin:dialog|open':if(deferred)return new Promise(resolve=>{pendingPicker=resolve});return pickResult;
 case 'plugin:event|listen':return ++next;
 case 'list_copy_jobs':return [];
 default:return null;
 }
}};
const out=path.join(temp,'bundled.mjs');await build({stdin:{contents:`export {Files} from './src/components/Files.tsx';export {default as React} from 'react';export {createRoot} from 'react-dom/client';export {act} from 'react';`,resolveDir:app,sourcefile:'fixture.tsx'},bundle:true,format:'esm',platform:'browser',outfile:out,loader:{'.css':'empty','.svg':'empty'},plugins:[{name:'skip-pdf-assets',setup(b){b.onResolve({filter:/\?url$/},()=>({path:'asset',namespace:'empty'}));b.onLoad({filter:/.*/,namespace:'empty'},()=>({contents:'export default "";',loader:'js'}));}}],define:{'process.env.NODE_ENV':'"development"'}});
const {Files,React,createRoot,act}=await import(pathToFileURL(out));const rootEl=document.createElement('div');document.body.appendChild(rootEl);const root=createRoot(rootEl);
const props={sv:false,mode:'browse',fullFormats:true,startPreference:'files',onStartPreferenceChange:()=>{},close:()=>{},add:paths=>opened.push({add:paths}),open:p=>opened.push({open:p}),extract:p=>opened.push({extract:p}),system:()=>{}};
const settle=async()=>await new Promise(r=>setTimeout(r,25));
const button=(text,selector='button')=>{let b=[...document.querySelectorAll(selector)].find(x=>x.textContent.trim()===text);assert.ok(b,'Missing '+text+' '+document.body.textContent);return b;};
const click=async(el)=>{await act(async()=>{el.click();await settle()})};
const browseCalls=()=>window.calls.filter(c=>c.cmd==='browse_files');
const row=(name,pane=0)=>document.querySelectorAll('.native-pane')[pane]?.querySelector(`.native-name[title="${name}"]`)?.closest('.file-entry');
// All commands are mocked in this isolated DOM. No OS mount or device scan occurs.
localStorage.setItem('fluxfiles-file-layout-v1',JSON.stringify({dual:true,grid:false,activePane:1,places:[[null],['documents']],selected:[0,0]}));
await act(async()=>{root.render(React.createElement(React.StrictMode,null,React.createElement(Files,props)));await settle()});
const split=()=>document.querySelector('[aria-label="Split view"]');
const pickerCount=()=>window.calls.filter(c=>c.cmd==='plugin:dialog|open').length;
const mountCount=()=>window.calls.filter(c=>c.cmd==='iso_action').length;
const beginMount=async()=>{
  const iso=row('trusted-fixture.iso',1);assert.ok(iso,'right pane fixture missing');
  await act(async()=>{iso.dispatchEvent(new win.KeyboardEvent('keydown',{bubbles:true,key:'F10',shiftKey:true}));await settle()});
  pendingConfirm=null;pendingMount=null;
  await click(button('Mount ISO…','.native-context button'));
  assert.ok(pendingConfirm,'expected mocked confirmation');
};
// A confirmation arriving after the scoped pane closes must not invoke even the mocked mount.
await beginMount();let before=mountCount();await click(split());assert.equal(document.querySelectorAll('.native-pane').length,1);
await act(async()=>{pendingConfirm('Yes');await settle()});assert.equal(mountCount(),before);
await click(split());assert.equal(document.querySelectorAll('.native-pane').length,2);
// Already-confirmed mocked mount finishes after its pane is hidden, then reopened.
await beginMount();await act(async()=>{pendingConfirm('Yes');await settle()});assert.ok(pendingMount);before=pickerCount();
await click(split());await click(split());await act(async()=>{pendingMount();await settle()});
assert.equal(pickerCount(),before,'abandoned request must not open the picker after pane reopens');
// A still-current authorized mocked mount does open the native chooser once, with cancel causing no browse.
await beginMount();await act(async()=>{pendingConfirm('Yes');await settle()});assert.ok(pendingMount);before=pickerCount();let oldBrowse=browseCalls().length;
pickResult=null;await act(async()=>{pendingMount();await settle()});assert.equal(pickerCount(),before+1);assert.equal(browseCalls().length,oldBrowse);
assert.ok(!window.calls.some(c=>c.cmd==='list_file_locations'||c.cmd==='manage_file'));
await act(async()=>root.unmount());console.log('PASS actual React with mocked IPC only: stale mount confirmation blocked, late completion after hide/reopen cannot launch picker, current authorized mock launches exactly one cancelable picker. No native mount.');win.close();process.exit(0);
