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
window.calls=[];let next=0;let pick=0;let tokens={};let finishBegin=null;
window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
window.__TAURI_INTERNALS__={
metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},
transformCallback:()=>++next,unregisterCallback:()=>{},
invoke:async(cmd,args={})=>{
 window.calls.push({cmd,args});
 switch(cmd){
 case 'get_system_info':return {version:'0.5.1',os:'linux',cpuCores:8,hasSevenzip:false};
 case 'browse_files':return {path:'/tmp/test-fixture',parent:'/tmp',entries:[],access:true,api:0,allFilesAccess:false};
 case 'list_file_locations':case 'list_quick_locations':return [];
 case 'take_startup_archive':return null;
 case 'begin_duplicate_selection':case 'begin_clean_disk_selection':{const token='session-'+(++next);tokens[token]=true;window.lastBeginToken=token;if(window.deferBegin)return new Promise(resolve=>{finishBegin=()=>resolve(token);window.finishBegin=finishBegin});return token;}
 case 'clean_disk_roots':return [{label:'temp',path:'/tmp',requiresSubfolder:true}];
 case 'pick_duplicate_folder':case 'pick_clean_disk_folder':if(window.expireNext){window.expireNext=false;delete tokens[args.token];throw Error('Selection expired or denied.')}if(!tokens[args.token])throw Error('unauthorized');return '/tmp/test-fixture-'+(++pick);
 case 'clear_duplicate_selection':return;
 case 'revoke_duplicate_selection':case 'revoke_clean_disk_selection':delete tokens[args.token];return true;
 case 'scan_duplicates':if(!tokens[args.token]||'paths'in args||'path'in args)throw Error('invalid args');delete tokens[args.token];return {roots:['/tmp/test-fixture-1','/tmp/test-fixture-2'],indexed:3,bytesRead:'12',examined:3,groups:[{logicalBytesEach:'4',files:[{root:0,relativePath:'same.bin'},{root:1,relativePath:'copy.bin'}]}],comparison:[{relativePath:'missing.bin',status:'only-indexed-a'}],skipped:{protected:1,linksOrMounts:1,changedOrUnreadable:0,other:0},partial:false,cancelled:false,reason:null,deletionSupported:false};
 case 'scan_clean_disk':if(!tokens[args.token]||'paths'in args||'path'in args)throw Error('invalid args');delete tokens[args.token];return {scope:'/tmp/test-fixture-3',candidates:[{relativePath:'one.tmp',category:'temporary',ageDays:65,logicalBytes:'1024'},{relativePath:'two.temp',category:'temporary',ageDays:60,logicalBytes:'2048'}],logicalCandidateBytes:'3072',examined:5,skipped:{protected:1,recent:1,otherType:0,linksOrMounts:1,inaccessibleOrChanged:0,unknown:0},partial:false,cancelled:false,limitReason:null,deletionSupported:false};
 case 'plugin:event|listen':return ++next;
 default:return null;
 }
}};
const out=path.join(temp,'bundled.mjs');await build({stdin:{contents:`export {DuplicateFinderLauncher} from './src/components/DuplicateFinderLauncher.tsx';export {CleanDiskLauncher} from './src/components/CleanDiskLauncher.tsx';export {default as React} from 'react';export {createRoot} from 'react-dom/client';export {act} from 'react';`,resolveDir:app,sourcefile:'fixture.tsx'},bundle:true,format:'esm',platform:'browser',outfile:out,loader:{'.css':'empty'},define:{'process.env.NODE_ENV':'"development"'}});
const {DuplicateFinderLauncher,CleanDiskLauncher,React,createRoot,act}=await import(pathToFileURL(out));const rootEl=document.createElement('div');document.body.appendChild(rootEl);const root=createRoot(rootEl);const props={sv:false,disabled:false,os:'linux'};
const settle=async()=>{await new Promise(r=>setTimeout(r,25));};
const button=(text,selector='button')=>{let b=[...document.querySelectorAll(selector)].find(x=>x.textContent.trim()===text);assert.ok(b,'Missing '+text+' '+document.body.textContent);return b;};
const click=async(text,selector)=>{await act(async()=>{button(text,selector).click();await settle()})};
await act(async()=>{root.render(React.createElement(React.StrictMode,null,React.createElement(DuplicateFinderLauncher,props),React.createElement(CleanDiskLauncher,props)));await settle()});
await click('Compare');assert.ok(button('Analyze').disabled);
await click('Choose folder A');assert.ok(document.body.textContent.includes('/tmp/test-fixture-1'));
await click('Choose folder B');assert.ok(document.body.textContent.includes('/tmp/test-fixture-2'));
await click('Analyze');assert.ok(document.body.textContent.includes('same.bin'));assert.ok(button('Analyze').disabled);
await click('Folder comparison');assert.ok(document.body.textContent.includes('Only indexed in A'));assert.ok(button('Changes/deletion (disabled)').disabled);
await click('Close');await click('Tools');assert.ok(button('Analyze').disabled);
await click('Choose folder');assert.ok(document.body.textContent.includes('/tmp/test-fixture-3'));
await click('Analyze');assert.ok(document.body.textContent.includes('3.0 KiB'));assert.ok(button('Analyze').disabled);
await act(async()=>{document.querySelector('.clean-disk-row input').click();await settle()});
assert.ok(document.body.textContent.includes('2.0 KiB'));assert.ok(button('Clean (disabled; 0 bytes freed)').disabled);
await click('Close');await click('Compare');await click('Choose folder A');assert.ok(document.body.textContent.includes('/tmp/test-fixture-4'));await click('Close');
await click('Compare');await click('Choose folder A');assert.ok(document.body.textContent.includes('/tmp/test-fixture-5'));
window.expireNext=true;await click('Choose folder B');assert.ok(document.body.textContent.includes('Selection expired or was interrupted'));assert.ok(button('Analyze').disabled);assert.ok(!document.body.textContent.includes('/tmp/test-fixture-5'));
await click('Choose folder A');assert.ok(document.body.textContent.includes('/tmp/test-fixture-6'));await click('Close');
await click('Tools');await click('Choose folder');assert.ok(document.body.textContent.includes('/tmp/test-fixture-7'));window.expireNext=true;await click('Choose folder');
assert.ok(document.body.textContent.includes('Selection expired or was interrupted'));assert.ok(button('Analyze').disabled);assert.ok(!document.body.textContent.includes('/tmp/test-fixture-7'));
await click('Choose folder');assert.ok(document.body.textContent.includes('/tmp/test-fixture-8'));await click('Close');
// Trigger renderer expiry callback without waiting five minutes.
const nativeSetTimeout=globalThis.setTimeout;let expiryCallback;
globalThis.setTimeout=(fn,ms,...args)=>{if(ms===300000)expiryCallback=fn;return nativeSetTimeout(fn,ms,...args)};
await click('Compare');await click('Choose folder A');assert.ok(document.body.textContent.includes('/tmp/test-fixture-9'));assert.ok(expiryCallback);
await act(async()=>{expiryCallback();await settle()});assert.ok(button('Analyze').disabled);assert.ok(!document.body.textContent.includes('/tmp/test-fixture-9'));assert.ok(document.body.textContent.includes('Selection expired or was interrupted'));
await click('Choose folder A');assert.ok(document.body.textContent.includes('/tmp/test-fixture-10'));await click('Close');
globalThis.setTimeout=nativeSetTimeout;
await click('Compare');window.deferBegin=true;await click('Choose folder A');assert.ok(window.finishBegin);
await act(async()=>root.unmount());const deferredToken=window.lastBeginToken;
await act(async()=>{window.finishBegin();await settle()});assert.ok(window.calls.some(c=>c.cmd==='revoke_duplicate_selection'&&c.args.token===deferredToken));assert.ok(!window.calls.some(c=>c.cmd==='pick_duplicate_folder'&&c.args.token===deferredToken));assert.ok(!document.body.textContent.includes('/tmp/test-fixture-11'));
const scans=window.calls.filter(c=>['scan_duplicates','scan_clean_disk'].includes(c.cmd));
assert.equal(scans.length,2);assert.ok(scans.every(c=>Object.keys(c.args).sort().join(',')==='scanId,token'));
assert.ok(window.calls.some(c=>c.cmd==='revoke_duplicate_selection'&&!scans.some(s=>s.args.token===c.args.token)));
console.log('PASS actual React components in synthetic DOM: consent token-only IPC, one-shot, comparison, preview totals/exclusion, deletion disabled, close revocation, expired picker reselection, timer expiry, and late begin after unmount.');win.close();process.exit(0);
