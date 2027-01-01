/** Actual Files entry point; all IPC and local file rows are synthetic. */
import assert from 'node:assert/strict';
import path from 'node:path';
import {pathToFileURL,fileURLToPath} from 'node:url';
import {mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
const {Window}=await import(pathToFileURL(process.env.HAPPY_DOM_ENTRY).href);
const app=path.resolve(path.dirname(fileURLToPath(import.meta.url)),'..');
const temp=mkdtempSync(path.join(tmpdir(),'fluxfiles-virtual-files-dom-'));
const {build}=await import(pathToFileURL(path.join(app,'node_modules/esbuild/lib/main.js')).href);
const win=new Window({url:'http://local.invalid/',settings:{disableJavaScriptFileLoading:true,disableCSSFileLoading:true,disableIframePageLoading:true}});
for(const k of ['window','document','navigator','localStorage','HTMLElement','HTMLInputElement','HTMLSelectElement','HTMLDialogElement','Event','CustomEvent','MouseEvent','KeyboardEvent','MutationObserver','getComputedStyle']){
 const v=k==='window'?win:win[k];Object.defineProperty(globalThis,k,{value:typeof v==='function'&&k==='getComputedStyle'?v.bind(win):v,writable:true,configurable:true});
}
Object.defineProperty(win.navigator,'userAgent',{value:'Mozilla/5.0 (X11; Linux x86_64)',configurable:true});
win.requestAnimationFrame=cb=>setTimeout(cb,0);globalThis.requestAnimationFrame=win.requestAnimationFrame;globalThis.IS_REACT_ACT_ENVIRONMENT=true;
const calls=[],foreign=[];let next=0;
globalThis.fetch=async()=>{foreign.push('fetch');throw Error('network prohibited')};win.fetch=globalThis.fetch;
win.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
win.__TAURI_INTERNALS__={metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},
 transformCallback:()=>++next,unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
  calls.push({cmd,args});
  switch(cmd){
   case 'browse_files':return {path:'/fixture/source',parent:'/fixture',access:true,api:0,entries:[]};
   case 'list_quick_locations':case 'list_copy_jobs':return [];
   case 'plugin:event|listen':return ++next;
   case 'virtual_folder_list':return {aliases:[],canAttach:true,warning:null};
   case 'virtual_folder_attach':assert.deepEqual(args,{name:'Fixture',sv:false});return null;
   default:return null;
  }
 }};
try{
 const out=path.join(temp,'bundled.mjs');
 await build({stdin:{contents:`export {Files} from './src/components/Files.tsx';export {default as React} from 'react';export {createRoot} from 'react-dom/client';export {act} from 'react';`,resolveDir:app,sourcefile:'fixture.tsx'},bundle:true,format:'esm',platform:'browser',outfile:out,loader:{'.css':'empty','.svg':'empty'},plugins:[{name:'skip-pdf-assets',setup(b){b.onResolve({filter:/\?url$/},()=>({path:'asset',namespace:'empty'}));b.onLoad({filter:/.*/,namespace:'empty'},()=>({contents:'export default "";',loader:'js'}));}}],define:{'process.env.NODE_ENV':'"development"'}});
 const {Files,React,createRoot,act}=await import(pathToFileURL(out));
 const el=document.body.appendChild(document.createElement('main')),settle=()=>new Promise(r=>setTimeout(r,25));
 const props={sv:false,mode:'browse',fullFormats:true,startPreference:'files',onStartPreferenceChange:()=>{},close:()=>{},add:()=>{},open:()=>{},extract:()=>{},system:()=>{}};
 const matching=t=>[...document.querySelectorAll('button')].filter(e=>e.textContent.trim()===t);
 const click=async(e)=>{assert(e);await act(async()=>{e.click();await settle()})};
 let root=createRoot(el);await act(async()=>{root.render(React.createElement(React.StrictMode,null,React.createElement(Files,props)));await settle()});
 assert.equal(matching('Virtual folders').length,1);assert.equal(calls.filter(c=>c.cmd.startsWith('virtual_folder')).length,0);
 await click(matching('Virtual folders')[0]);assert(document.querySelector('dialog[aria-label="Virtual folders"][open]'));
 assert(calls.some(c=>c.cmd==='virtual_folder_list'&&Object.keys(c.args).length===0));
 const input=document.querySelector('dialog[aria-label="Virtual folders"] input');
 await act(async()=>{Object.getOwnPropertyDescriptor(win.HTMLInputElement.prototype,'value').set.call(input,'Fixture');input.dispatchEvent(new win.Event('input',{bubbles:true}));await settle()});
 await click(matching('Choose folder and add…')[0]);assert(calls.some(c=>c.cmd==='virtual_folder_attach'));
 assert(calls.filter(c=>c.cmd.startsWith('virtual_folder')).every(c=>!Object.keys(c.args??{}).some(k=>/path/i.test(k))));
 await act(async()=>root.unmount());
 root=createRoot(el);await act(async()=>{root.render(React.createElement(Files,{...props,mode:'compress'}));await settle()});
 assert.equal(matching('Virtual folders').length,0);await act(async()=>root.unmount());
 Object.defineProperty(win.navigator,'userAgent',{value:'Mozilla/5.0 (Windows NT 10.0; Win64; x64)',configurable:true});
 root=createRoot(el);await act(async()=>{root.render(React.createElement(Files,props));await settle()});
 assert.equal(matching('Virtual folders').length,0);await act(async()=>root.unmount());
 assert.deepEqual(foreign,[]);
 console.log('PASS actual Files entry: one Linux browse-only alias launcher, no eager registry call, open and selected-folder native attach IPC without path input, absent in compress and Windows fixtures.');
}finally{win.close();rmSync(temp,{recursive:true,force:true})}
process.exit(0);
