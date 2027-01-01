import assert from 'node:assert/strict';
import {createRequire} from 'node:module';
import {dirname,join} from 'node:path';
import {fileURLToPath,pathToFileURL} from 'node:url';
import {mkdtempSync,rmSync} from 'node:fs';
import {buildSync} from 'esbuild';
const dir=dirname(fileURLToPath(import.meta.url)),require=createRequire(import.meta.url);
const {Window}=await import(pathToFileURL(process.env.HAPPY_DOM_ENTRY).href);
const win=new Window({url:'http://local.invalid/',settings:{disableJavaScriptFileLoading:true,disableCSSFileLoading:true,disableIframePageLoading:true}});
for(const k of ['window','document','navigator','HTMLElement','HTMLDialogElement','Node','Event','MouseEvent','KeyboardEvent','MutationObserver','requestAnimationFrame','cancelAnimationFrame']){const v=k==='window'?win:win[k];Object.defineProperty(globalThis,k,{value:typeof v==='function'&&['requestAnimationFrame','cancelAnimationFrame'].includes(k)?v.bind(win):v,writable:true,configurable:true})}
globalThis.IS_REACT_ACT_ENVIRONMENT=true;
const calls=[],forbidden=[];globalThis.fetch=async()=>{forbidden.push('fetch');throw Error('network prohibited')};win.fetch=globalThis.fetch;
let resolvePending,rejectPending;
win.__TAURI_INTERNALS__={metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},transformCallback:()=>1,unregisterCallback:()=>{},invoke:(cmd,args)=>{calls.push({cmd,args});assert.equal(cmd,'inspect_selected_disk_image');assert.deepEqual(args,{swedish:false});return new Promise((resolve,reject)=>{resolvePending=resolve;rejectPending=reject})}};
const report={imageFormat:'RAW/IMG',imageBytes:400000,virtualBytes:400000,sectorBytes:512,partitionTable:'GPT',notes:['Read-only image metadata; partitions are not mounted or opened.','512-byte logical sectors only.'],partitions:Array.from({length:65},(_,i)=>({number:i+1,startLba:34+i*2,lastLba:35+i*2,sizeBytes:1024,partitionType:'SYNTHETIC',name:i===0?'<script>inert</script>':`Synthetic ${i+1}`,uniqueGuid:null}))};
const temp=mkdtempSync(join(dir,'.disk-image-dom-'));
try{
 buildSync({entryPoints:[join(dir,'../src/components/DiskImageInspector.tsx')],outdir:temp,outExtension:{'.js':'.cjs'},bundle:true,jsx:'automatic',packages:'external',platform:'node',format:'cjs',define:{'import.meta.env':'{}'},logLevel:'silent'});
 const React=require('react'),{createRoot}=require('react-dom/client'),{act}=React,{DiskImageInspectorLauncher}=require(join(temp,'DiskImageInspector.cjs'));
 const root=createRoot(document.body.appendChild(document.createElement('main'))),pause=()=>new Promise(r=>setTimeout(r,25));
 const q=s=>document.querySelector(s),button=s=>[...document.querySelectorAll('button')].find(x=>x.textContent===s),click=async s=>act(async()=>{assert(button(s));button(s).click();await pause()});
 await act(async()=>{root.render(React.createElement(React.StrictMode,null,React.createElement(DiskImageInspectorLauncher,{sv:false})));await pause()});
 assert.equal(calls.length,0);await click('Inspect disk image');assert.equal(calls.length,0);assert(document.body.textContent.includes('No device access, editing, mounting or extraction'));
 await click('Choose image…');assert.equal(calls.length,1);assert(button('Choose image…').disabled);assert(button('Close').disabled);
 await act(async()=>{resolvePending(report);await pause()});assert.equal(document.querySelectorAll('.copy-queue-row').length,32);assert(document.body.textContent.includes('<script>inert</script>'));assert.equal(document.querySelectorAll('script').length,0);assert(button('Previous').disabled);assert(document.body.textContent.includes('1/3'));
 await click('Next');assert.equal(document.querySelectorAll('.copy-queue-row').length,32);assert(document.body.textContent.includes('#33 Synthetic 33'));assert(!document.body.textContent.includes('<script>inert</script>'));
 await click('Next');assert.equal(document.querySelectorAll('.copy-queue-row').length,1);assert(document.body.textContent.includes('#65 Synthetic 65'));assert(button('Next').disabled);
 await click('Previous');assert.equal(document.querySelectorAll('.copy-queue-row').length,32);
 await click('Choose image…');assert.equal(calls.length,2);assert.equal(document.querySelectorAll('.copy-queue-row').length,0);
 await act(async()=>{resolvePending(null);await pause()});assert.equal(document.querySelectorAll('.copy-queue-row').length,0);assert(!q('[role=alert]'));
 await click('Choose image…');await act(async()=>{rejectPending({message:'/private/synthetic/path'});await pause()});assert(q('[role=alert]'));assert(!document.body.textContent.includes('/private/synthetic/path'));
 await click('Close');assert(!q('dialog'));assert.equal(win.localStorage.length,0);assert.equal(win.sessionStorage.length,0);assert.deepEqual(forbidden,[]);await act(async()=>root.unmount());console.log('PASS actual React: explicit chooser only and language-only IPC, 32/32/1 pages, inert labels, busy single request, null chooser cancellation and generic errors, no storage/network.');
}finally{rmSync(temp,{recursive:true,force:true});await win.happyDOM.close()}
