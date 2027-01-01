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
// Synthetic picker/IPC only. The test never reads mounted drives or runs mount.
window.calls=[];let next=0;let pickResult=null;let pendingPicker=null;let deferred=false;let denied=new Set();let opened=[];
const linuxDevice='/fixture/media/USB Å',windowsDevice='E:\\Test USB';
const folder=(raw)=>{
 const dir=raw===null||raw==='downloads'?'/fixture/source':raw==='documents'?'/fixture/right':raw;
 if(denied.has(dir))throw Error('Folder unavailable; reconnect the device');
 const sep=dir.includes('\\')?'\\':'/';const names=dir===linuxDevice?['Övning.txt']:dir===windowsDevice?['test.txt']:['original.txt'];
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
// Start in dual pane with a known right folder; choose the native device from its active pane.
localStorage.setItem('fluxfiles-file-layout-v1',JSON.stringify({dual:true,grid:false,activePane:1,places:[[null],['documents']],selected:[0,0]}));
await act(async()=>{root.render(React.createElement(React.StrictMode,null,React.createElement(Files,props)));await settle()});
assert.equal(document.querySelectorAll('.native-pane').length,2);
assert.ok(row('original.txt',0));assert.ok(row('original.txt',1));
assert.equal(window.calls.filter(c=>c.cmd==='list_file_locations').length,0);
const device=()=>button('Open device…');
const refresh=()=>document.querySelector('button[aria-label="Refresh folder"]');
let beforeCalls=browseCalls().length;await click(device());assert.equal(browseCalls().length,beforeCalls,'cancel must not browse');
let chooser=window.calls.filter(c=>c.cmd==='plugin:dialog|open').at(-1);assert.equal(chooser.args.options.directory,true);assert.equal(chooser.args.options.multiple,false);
pickResult=linuxDevice;await click(device());assert.equal(browseCalls().at(-1).args.path,linuxDevice);
assert.ok(row('Övning.txt',1));assert.ok(row('original.txt',0));assert.ok(!row('original.txt',1));
await click(row('Övning.txt',1));assert.ok(document.querySelector('.native-entry.selected'));
// The mounted directory disappears; explicit refresh must remove obsolete rows/actions.
denied.add(linuxDevice);await click(refresh());assert.equal(browseCalls().at(-1).args.path,linuxDevice);
assert.ok(!row('Övning.txt',1));assert.ok(row('original.txt',0));assert.ok(!document.querySelector('.native-entry.selected'));assert.ok(document.body.textContent.includes('Folder unavailable; reconnect the device'));
assert.equal(document.querySelectorAll('.native-footer-action')[0].disabled,true);
assert.equal(window.calls.filter(c=>c.cmd==='list_file_locations').length,0);
// A second explicitly chosen OS folder succeeds; Windows path travels unmodified.
pickResult=windowsDevice;await click(device());assert.equal(browseCalls().at(-1).args.path,windowsDevice);assert.ok(row('test.txt',1));assert.ok(row('original.txt',0));
assert.equal(window.calls.filter(c=>c.cmd==='list_file_locations').length,0);
// Closing the selected pane abandons its pending native chooser, before result.
deferred=true;await click(device());assert.ok(pendingPicker);beforeCalls=browseCalls().length;
await click(document.querySelector('[aria-label="Split view"]'));assert.equal(document.querySelectorAll('.native-pane').length,1);
await act(async()=>{pendingPicker(linuxDevice);await settle()});
assert.equal(browseCalls().length,beforeCalls,'closed right pane must not navigate from late picker');
// Restore dual pane for original unmount test.
deferred=false;await click(document.querySelector('[aria-label="Split view"]'));
// Native result that arrives after component close must not trigger navigation.
deferred=true;await click(device());assert.ok(pendingPicker);assert.equal(device().disabled,true);beforeCalls=browseCalls().length;
await act(async()=>root.unmount());await act(async()=>{pendingPicker(linuxDevice);await settle()});assert.equal(browseCalls().length,beforeCalls);
// Compression chooser retains explicit selections across navigation but never displays an obsolete directory.
deferred=false;localStorage.removeItem('fluxfiles-file-layout-v1');const chooserRoot=createRoot(rootEl);
await act(async()=>{chooserRoot.render(React.createElement(Files,{...props,mode:'compress'}));await settle()});
assert.ok(row('original.txt',0));await click(row('original.txt',0));
pickResult=linuxDevice;await click(device());assert.ok(!row('original.txt',0));assert.ok(document.body.textContent.includes('Folder unavailable; reconnect the device'));
assert.equal(browseCalls().at(-1).args.path,linuxDevice);await act(async()=>chooserRoot.unmount());
assert.ok(!window.calls.some(c=>['manage_file','iso_action','list_file_locations'].includes(c.cmd)));
console.log('PASS actual React: explicit native directory picker, no device enumeration, cancellation, correct active pane, exact Unicode/Windows paths, unplug failure clears obsolete rows/actions, late picker discarded after unmount.');win.close();process.exit(0);
