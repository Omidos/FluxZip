import assert from "node:assert/strict";
import path from "node:path";
import {pathToFileURL,fileURLToPath} from "node:url";
import {mkdtempSync,rmSync} from "node:fs";
import {tmpdir} from "node:os";
// Optional local test harness; no production dependency.
const {Window}=await import(process.env.FLUXFILES_HAPPY_DOM_MODULE?pathToFileURL(process.env.FLUXFILES_HAPPY_DOM_MODULE).href:"happy-dom");
const app=path.resolve(path.dirname(fileURLToPath(import.meta.url)),"..");
const temp=mkdtempSync(path.join(tmpdir(),"fluxfiles-archive-dom-"));
process.on("exit",()=>rmSync(temp,{recursive:true,force:true}));
const {build}=await import(pathToFileURL(path.join(app,"node_modules/esbuild/lib/main.js")).href);
const win=new Window({url:"http://localhost/"});
for(const k of ["window","document","navigator","localStorage","HTMLElement","HTMLInputElement","HTMLSelectElement","HTMLDialogElement","Event","CustomEvent","MouseEvent","KeyboardEvent","MutationObserver","getComputedStyle"]){
 const value=k==="window"?win:win[k];Object.defineProperty(globalThis,k,{value:typeof value==="function"&&k==="getComputedStyle"?value.bind(win):value,writable:true,configurable:true});
}
win.requestAnimationFrame=cb=>setTimeout(cb,0);globalThis.requestAnimationFrame=win.requestAnimationFrame;globalThis.IS_REACT_ACT_ENVIRONMENT=true;
if(!win.HTMLDialogElement.prototype.showModal)win.HTMLDialogElement.prototype.showModal=function(){this.setAttribute("open","")};
if(!win.HTMLDialogElement.prototype.close)win.HTMLDialogElement.prototype.close=function(){this.removeAttribute("open")};
let id=0;let sessionCount=0;const calls=[];const indexed=[];let deferred=null;let nativeSession=null;let forceChanged=false;
const row=(name,parent="",encrypted=false,isDir=false)=>({name,path:parent?parent+"/"+name:name,parent,isDir,sizeBytes:isDir?0:4,encrypted});
const first={format:"zip",encrypted:true,entries:[row("Folder","",false,true),row("alpha.txt"),row("secret.txt","",true),row("inside.txt","Folder")]};
const second={format:"seven_zip",encrypted:false,entries:[row("new.txt")]};
window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
window.__TAURI_INTERNALS__={metadata:{currentWindow:{label:"main"},currentWebview:{label:"main"}},transformCallback:()=>++id,unregisterCallback:()=>{},
 invoke:async(cmd,args={})=>{
   calls.push({cmd,args});
   if(cmd==="archive_vfs_index"){
     const session="fixture-session-"+(++sessionCount);nativeSession=session;
     if(args.path==="/fixture/first.zip")return {...first,session};
     if(args.path==="/fixture/second.7z")return new Promise(resolve=>{deferred=()=>resolve({...second,session})});
     if(args.path==="/fixture/headers.7z"){if(args.password!=="fixture-only-pass")throw {message:"Incorrect password"};return {...second,session,encrypted:true,entries:[row("locked.txt","",true)]}}
     return {...second,session};
   }
   if(cmd==="close_archive_session"){if(args.session===nativeSession)nativeSession=null;return true}
   if(cmd==="quick_look"){
      assert.equal(args.archiveSession,nativeSession,"preview must carry exact native index session");
      if(forceChanged){forceChanged=false;nativeSession=null;throw {code:"archive_changed",message:"Archive selection changed or expired"}}
      return {kind:"text",name:args.entry,text:"Synthetic archive member."};
   }return null;
 }};
const out=path.join(temp,"bundle.mjs");
await build({stdin:{contents:`export {ArchiveBrowser} from "./src/components/ArchiveBrowser.tsx";export {default as React} from "react";export {createRoot} from "react-dom/client";export {act} from "react";`,resolveDir:app,sourcefile:"fixture.tsx"},bundle:true,format:"esm",platform:"browser",outfile:out,loader:{".css":"empty",".svg":"empty"},plugins:[{name:"skip-pdf-assets",setup(b){b.onResolve({filter:/\?url$/},()=>({path:"asset",namespace:"empty"}));b.onLoad({filter:/.*/,namespace:"empty"},()=>({contents:'export default "";',loader:"js"}));}}],define:{"process.env.NODE_ENV":'"development"'}});
const {ArchiveBrowser,React,createRoot,act}=await import(pathToFileURL(out));const container=document.createElement("div");document.body.appendChild(container);const root=createRoot(container);
const props={sv:false,onClose:()=>{},onDetails:()=>{},onIndexed:p=>indexed.push(p)};
const settle=async()=>{await new Promise(r=>setTimeout(r,25))};
const render=async(file)=>{await act(async()=>{root.render(React.createElement(ArchiveBrowser,{...props,path:file}));await settle()})};
const findRow=name=>{const el=[...document.querySelectorAll(".native-archive-row")].find(x=>x.querySelector("span")?.textContent===name);assert.ok(el,"Missing row "+name);return el};
const key=async(el,key)=>{await act(async()=>{el.dispatchEvent(new win.KeyboardEvent("keydown",{bubbles:true,key}));await settle()})};
const focus=async(el)=>{await act(async()=>{el.focus();await settle()})};
const click=async(el)=>{assert.ok(el);await act(async()=>{el.click();await settle()})};
const edit=async(selector,value)=>{const el=document.querySelector(selector);assert.ok(el);await act(async()=>{Object.getOwnPropertyDescriptor(win.HTMLInputElement.prototype,"value").set.call(el,value);el.dispatchEvent(new win.Event("input",{bubbles:true}));await settle()})};
const quickCalls=()=>calls.filter(c=>c.cmd==="quick_look");
const closePreview=async()=>click(document.querySelector('.native-quick-look button[aria-label="Close"]'));
await render("/fixture/first.zip");
assert.ok(document.body.textContent.includes("FluxFiles only"));assert.ok(document.querySelector(".archive-password input"));
await focus(findRow("alpha.txt"));await key(findRow("alpha.txt"),"Enter");assert.equal(quickCalls().at(-1).args.entry,"alpha.txt");await closePreview();
// Keyboard focus on another row cannot preview the previous row.
await focus(findRow("secret.txt"));await key(findRow("secret.txt"),"Enter");assert.equal(quickCalls().length,1);assert.ok(document.body.textContent.includes("Enter the archive password"));
await edit(".archive-password input","fixture-only-pass");await focus(findRow("secret.txt"));await key(findRow("secret.txt")," ");assert.equal(quickCalls().at(-1).args.entry,"secret.txt");assert.equal(quickCalls().at(-1).args.password,"fixture-only-pass");await closePreview();
// Filtering removes old selection and footer/keyboard activation of hidden rows.
await focus(findRow("alpha.txt"));await edit(".native-archive-path input","secret");assert.ok(![...document.querySelectorAll(".native-footer button")].some(b=>b.textContent.trim()==="Preview"));const before=quickCalls().length;await key(document.querySelector(".native-archive-rows"),"Enter");assert.equal(quickCalls().length,before);
await edit(".native-archive-path input","");await focus(findRow("Folder"));await key(findRow("Folder"),"Enter");assert.ok(findRow("inside.txt"));await focus(findRow("inside.txt"));await key(findRow("inside.txt"),"Enter");assert.equal(quickCalls().at(-1).args.entry,"Folder/inside.txt");
await render("/fixture/second.7z");assert.ok(!document.querySelector(".native-quick-look"));assert.ok(!document.querySelector(".native-archive-row"));assert.ok(!document.querySelector(".archive-password"));
assert.equal(calls.filter(c=>c.cmd==="archive_vfs_index").at(-1).args.password,null);
await act(async()=>{deferred();await settle()});assert.ok(findRow("new.txt"));assert.ok(document.body.textContent.includes("can take longer"));
assert.equal(indexed.at(-1),"/fixture/second.7z");
await render("/fixture/headers.7z");assert.ok(document.body.textContent.includes("Incorrect password"));await edit(".archive-browser-error input","fixture-only-pass");
await click(document.querySelector(".archive-browser-error button"));assert.ok(findRow("locked.txt"));await focus(findRow("locked.txt"));await key(findRow("locked.txt"),"Enter");assert.equal(quickCalls().at(-1).args.password,"fixture-only-pass");assert.equal(quickCalls().at(-1).args.entry,"locked.txt");await closePreview();
// An abandoned old metadata request must not repopulate the new view.
await render("/fixture/second.7z");const late=deferred;await render("/fixture/first.zip");assert.ok(findRow("alpha.txt"));
await act(async()=>{late();await settle()});assert.ok(findRow("alpha.txt"));assert.ok(![...document.querySelectorAll(".native-archive-row")].some(row=>row.textContent.includes("new.txt")));assert.equal(indexed.at(-1),"/fixture/first.zip");
// Native replacement/expiry error must clear current rows, password and
// preview rather than silently re-open the changed path.
const invalidated=nativeSession;forceChanged=true;await focus(findRow("alpha.txt"));await key(findRow("alpha.txt"),"Enter");
assert.ok(!document.querySelector(".native-quick-look"));assert.ok(!document.querySelector(".native-archive-row"));
assert.ok(document.body.textContent.includes("Reindex before previewing"));
assert.ok(calls.some(c=>c.cmd==="close_archive_session"&&c.args.session===invalidated));
await click(document.querySelector(".archive-browser-error button"));assert.ok(findRow("alpha.txt"));assert.notEqual(nativeSession,invalidated);
const last=nativeSession;await act(async()=>root.unmount());await settle();
assert.ok(calls.some(c=>c.cmd==="close_archive_session"&&c.args.session===last));
console.log("PASS actual React archive browser: focused member activation, hidden selection cleared, encrypted member password prompt/retry, path change clears stale rows/preview/password, stale async response rejected, scoped format note, native session expiry/reindex and close revocation.");win.close();process.exit(0);
