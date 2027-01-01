/** Test-only actual component with mocked native, no real paths/files/network. */
import assert from 'node:assert/strict';
import {createRequire} from 'node:module';
import {dirname,join} from 'node:path';
import {fileURLToPath,pathToFileURL} from 'node:url';
import {mkdtempSync,rmSync} from 'node:fs';
import {buildSync} from 'esbuild';
const dir=dirname(fileURLToPath(import.meta.url)),require=createRequire(import.meta.url);
const {Window}=await import(pathToFileURL(process.env.HAPPY_DOM_ENTRY).href);
const win=new Window({url:'http://local.invalid/',settings:{disableJavaScriptFileLoading:true,disableCSSFileLoading:true,disableIframePageLoading:true}});
for(const k of ['window','document','navigator','HTMLElement','HTMLInputElement','HTMLDialogElement','Node','Event','MouseEvent','KeyboardEvent','MutationObserver','requestAnimationFrame','cancelAnimationFrame']){const v=k==='window'?win:win[k];Object.defineProperty(globalThis,k,{value:typeof v==='function'&&['requestAnimationFrame','cancelAnimationFrame'].includes(k)?v.bind(win):v,writable:true,configurable:true})}
globalThis.IS_REACT_ACT_ENVIRONMENT=true;
const calls=[],foreign=[];globalThis.fetch=async()=>{foreign.push('fetch');throw Error('network prohibited')};win.fetch=globalThis.fetch;
const id='00112233445566778899aabbccddeeff',rootToken='11112233445566778899aabbccddeeff',childToken='22222233445566778899aabbccddeeff';
let aliases=[{id,name:'Fixture',active:false}],reconnects=0,failNextChild=false,canAttach=true;
const rootView={token:rootToken,aliasId:id,depth:0,current:'Fixture',rows:[{index:0,name:'Child',directory:true,sizeBytes:null},{index:1,name:'<script>inert</script>',directory:false,sizeBytes:10}],partial:true};
win.__TAURI_INTERNALS__={metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},transformCallback:()=>1,unregisterCallback:()=>{},invoke:async(cmd,args)=>{
 calls.push({cmd,args});
 if(cmd==='virtual_folder_list')return {aliases,canAttach,warning:null};
 if(cmd==='virtual_folder_reconnect'){assert.deepEqual(args,{aliasId:id,sv:false});if(++reconnects===1)return null;aliases=[{id,name:'Fixture',active:true}];return {aliases,canAttach,warning:null};}
 if(cmd==='virtual_folder_root'){assert.deepEqual(args,{aliasId:id});return rootView;}
 if(cmd==='virtual_folder_child'){assert.deepEqual(args,{viewToken:rootToken,rowIndex:0});if(failNextChild)throw Error('Configuration changed');return {token:childToken,aliasId:id,depth:1,current:'Child',rows:[{index:0,name:'file.txt',directory:false,sizeBytes:4}],partial:false};}
 if(cmd==='virtual_folder_up'){assert.deepEqual(args,{viewToken:childToken});return rootView;}
 if(cmd==='virtual_folder_detach'){assert.deepEqual(args,{aliasId:id,sv:false});aliases=[];return {aliases,canAttach,warning:null};}
 if(cmd==='virtual_folder_attach'){assert.deepEqual(args,{name:'New alias',sv:false});return null;}
 throw Error('unexpected IPC '+cmd);
}};
const temp=mkdtempSync(join(dir,'.virtual-folder-dom-'));
try{
 buildSync({entryPoints:[join(dir,'../src/components/VirtualFolderAccess.tsx')],outdir:temp,outExtension:{'.js':'.cjs'},bundle:true,jsx:'automatic',packages:'external',platform:'node',format:'cjs',define:{'import.meta.env':'{}'},logLevel:'silent'});
 const React=require('react'),{createRoot}=require('react-dom/client'),{act}=React,{VirtualFolderAccess}=require(join(temp,'VirtualFolderAccess.cjs'));
 const root=createRoot(document.body.appendChild(document.createElement('main'))),pause=()=>new Promise(r=>setTimeout(r,25));
 const buttons=t=>[...document.querySelectorAll('button')].filter(x=>x.textContent===t),button=t=>buttons(t)[0];
 const click=async(el)=>act(async()=>{assert(el);el.click();await pause()});
 await act(async()=>{root.render(React.createElement(React.StrictMode,null,React.createElement(VirtualFolderAccess,{sv:false})));await pause()});
 assert.equal(calls.length,0);await click(button('Virtual folders'));assert.equal(calls[0].cmd,'virtual_folder_list');assert(!button('Browse'));
 await click(button('Reconnect'));assert(!button('Browse'));await click(button('Reconnect'));assert(button('Browse'));
 await click(button('Browse'));assert(document.body.textContent.includes('<script>inert</script>'));assert.equal(document.querySelectorAll('script').length,0);assert(!button('<script>inert</script>'));assert(document.body.textContent.includes('up to 256 visible entries'));
 await click(button('Child'));assert(document.body.textContent.includes('file.txt'));assert(!button('file.txt'));await click(button('Up'));
 failNextChild=true;await click(button('Child'));assert(document.body.textContent.includes('Configuration changed'));assert(!button('Child'));assert(!button('Browse'));assert(!document.body.textContent.includes('<script>inert</script>'));
 await click(button('Refresh'));assert(button('Browse'));await click(button('Browse'));assert(button('Child'));assert(document.body.textContent.includes('512 private registry revisions'));

 await click(button('Detach alias'));assert(document.body.textContent.includes('No virtual folders yet.'));assert(!button('Child'));
 const input=document.querySelector('input');await act(async()=>{Object.getOwnPropertyDescriptor(win.HTMLInputElement.prototype,'value').set.call(input,'New alias');input.dispatchEvent(new win.Event('input',{bubbles:true}));await pause()});
 assert(!button('Choose folder and add…').disabled);await click(button('Choose folder and add…'));assert(document.body.textContent.includes('No virtual folders yet.'));
 canAttach=false;aliases=[{id,name:'Fixture',active:false}];await click(button('Refresh'));
 assert(button('Choose folder and add…').disabled);assert(!button('Detach alias').disabled);
 assert(document.body.textContent.includes('Space is reserved to detach existing aliases'));
 const attachCount=calls.filter(c=>c.cmd==='virtual_folder_attach').length;await click(button('Choose folder and add…'));assert.equal(calls.filter(c=>c.cmd==='virtual_folder_attach').length,attachCount);
 await click(button('Detach alias'));assert(document.body.textContent.includes('No virtual folders yet.'));assert(button('Choose folder and add…').disabled);

 assert(calls.every(x=>!Object.keys(x.args??{}).some(k=>/path/i.test(k))));assert.equal(win.localStorage.length,0);assert.deepEqual(foreign,[]);
 await click(button('Close'));assert(!document.querySelector('dialog[open]'));await act(async()=>root.unmount());console.log('PASS actual UI: explicit list, dormant reconnect and cancellation, opaque browse/up, inert non-openable file labels, alias-only detach and native attach args, no path input/network/storage (mock native).');
}finally{rmSync(temp,{recursive:true,force:true});await win.happyDOM.close()}
