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
for(const k of ['window','document','navigator','localStorage','HTMLElement','HTMLDialogElement','Event','CustomEvent','MouseEvent','KeyboardEvent','MutationObserver','getComputedStyle']) {
 const value=k==='window'?win:win[k];Object.defineProperty(globalThis,k,{value:typeof value==='function'&&k==='getComputedStyle'?value.bind(win):value,writable:true,configurable:true});
}
win.requestAnimationFrame=cb=>setTimeout(cb,0);globalThis.requestAnimationFrame=win.requestAnimationFrame;globalThis.IS_REACT_ACT_ENVIRONMENT=true;
if(!win.HTMLDialogElement.prototype.showModal)win.HTMLDialogElement.prototype.showModal=function(){this.setAttribute('open','')};
if(!win.HTMLDialogElement.prototype.close)win.HTMLDialogElement.prototype.close=function(){this.removeAttribute('open')};
window.calls=[];let next=0;let currentToken=null;let pendingSearch;
window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
window.__TAURI_INTERNALS__={
metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},
transformCallback:()=>++next,unregisterCallback:()=>{},
invoke:async(cmd,args={})=>{
 window.calls.push({cmd,args});
 switch(cmd){
 case 'begin_search_selection':currentToken='search-token-'+(++next);return currentToken;
 case 'pick_search_folder':if(args.token!==currentToken)throw Error('expired');return '/tmp/search-fixture';
 case 'revoke_search_selection':if(args.token===currentToken)currentToken=null;return true;
 case 'search_local_files':
   assert.equal(args.token,currentToken);assert.deepEqual(Object.keys(args).sort(),['filters','scanId','token']);currentToken=null;
   if(window.deferSearch)return new Promise(resolve=>{pendingSearch=resolve});
   return {folder:'/tmp/search-fixture',hits:[{relativePath:'Archive/report-1.pdf',logicalBytes:'4',modifiedSeconds:1600000000}],examined:5,skipped:{protected:1,linksOrMounts:1,changedOrUnreadable:0,other:0},partial:true,cancelled:false,reason:'result-limit',limit:50};
 case 'cancel_search_scan':if(pendingSearch){pendingSearch({folder:'/tmp/search-fixture',hits:[],examined:2,skipped:{protected:0,linksOrMounts:0,changedOrUnreadable:0,other:0},partial:true,cancelled:true,reason:'cancelled',limit:50});pendingSearch=null}return true;
 default:return null;
 }
}};
const out=path.join(temp,'bundled.mjs');await build({stdin:{contents:`export {AdvancedSearchLauncher} from './src/components/AdvancedSearchLauncher.tsx';export {default as React} from 'react';export {createRoot} from 'react-dom/client';export {act} from 'react';`,resolveDir:app,sourcefile:'fixture.tsx'},bundle:true,format:'esm',platform:'browser',outfile:out,loader:{'.css':'empty'},define:{'process.env.NODE_ENV':'"development"'}});
const {AdvancedSearchLauncher,React,createRoot,act}=await import(pathToFileURL(out));const rootEl=document.createElement('div');document.body.appendChild(rootEl);const root=createRoot(rootEl);const props={sv:false,disabled:false,os:'linux'};
const settle=async()=>{await new Promise(r=>setTimeout(r,25));};
const button=(text,selector='button')=>{let b=[...document.querySelectorAll(selector)].find(x=>x.textContent.trim()===text);assert.ok(b,'Missing '+text+' '+document.body.textContent);return b;};
const click=async(text,selector)=>{await act(async()=>{button(text,selector).click();await settle()})};
const change=async(selector,value)=>{
 await act(async()=>{const el=document.querySelector(selector);assert.ok(el);const prototype=el.tagName==='SELECT'?win.HTMLSelectElement.prototype:win.HTMLInputElement.prototype;
 Object.getOwnPropertyDescriptor(prototype,'value').set.call(el,value);el.dispatchEvent(new win.Event(el.tagName==='SELECT'?'change':'input',{bubbles:true}));await settle()})
};
await act(async()=>{root.render(React.createElement(React.StrictMode,null,React.createElement(AdvancedSearchLauncher,props)));await settle()});
await click('Search');assert.ok(button('Search folder').disabled);
await click('Choose folder');assert.ok(document.body.textContent.includes('/tmp/search-fixture'));assert.ok(button('Search folder').disabled);
await change('input[aria-label="Filename"]','../secret');assert.ok(button('Search folder').disabled);
await change('input[aria-label="Filename"]','report-?.pdf');await change('.advanced-search-form select','glob');
await change('.advanced-search-form input[inputmode="numeric"]','4');await change('.advanced-search-form input[type="date"]','2020-09-13');
assert.ok(!button('Search folder').disabled);await click('Search folder');
assert.ok(document.body.textContent.includes('Archive/report-1.pdf'));assert.ok(document.body.textContent.includes('4 B'));assert.ok(document.body.textContent.includes('Incomplete search'));assert.ok(button('Search folder').disabled);
const call=window.calls.find(c=>c.cmd==='search_local_files');assert.equal(call.args.filters.query,'report-?.pdf');assert.equal(call.args.filters.mode,'glob');assert.equal(call.args.filters.minBytes,'4');assert.equal(call.args.filters.modifiedAfter,1599955200);
await click('Choose folder');window.deferSearch=true;await click('Search folder');assert.ok(button('Close').disabled);
await click('Cancel');assert.ok(document.body.textContent.includes('Cancelled search'));assert.ok(!document.body.textContent.includes('Archive/report-1.pdf'));
await click('Close');await click('Search');await click('Choose folder');await click('Close');assert.ok(window.calls.some(c=>c.cmd==='revoke_search_selection'));
await act(async()=>root.unmount());
console.log('PASS actual React search component: metadata filters, path rejection, one-use token IPC, results and partial state, cooperative cancel, close revocation.');win.close();process.exit(0);
