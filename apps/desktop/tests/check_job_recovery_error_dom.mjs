/** Test-only synthetic DOM and Tauri IPC. No real network or selected files. */
import assert from "node:assert/strict";
import {createRequire} from "node:module";
import {mkdtempSync,rmSync} from "node:fs";
import {dirname,join} from "node:path";
import {fileURLToPath,pathToFileURL} from "node:url";
import {build} from "esbuild";
const dir=dirname(fileURLToPath(import.meta.url)),require=createRequire(import.meta.url);
const {Window}=await import(pathToFileURL(process.env.HAPPY_DOM_ENTRY).href);
const win=new Window({url:"http://local.invalid/",settings:{disableJavaScriptFileLoading:true,disableCSSFileLoading:true,disableIframePageLoading:true}});
for(const k of ["window","document","navigator","HTMLElement","Event","MouseEvent","KeyboardEvent","MutationObserver","CustomEvent","getComputedStyle"]){const v=k==="window"?win:win[k];Object.defineProperty(globalThis,k,{value:k==="getComputedStyle"?v.bind(win):v,writable:true,configurable:true})}
globalThis.IS_REACT_ACT_ENVIRONMENT=true;
const calls=[];let fail=true;const done="a".repeat(32),active="b".repeat(32);let items=[{id:done,seq:4,phase:"done",bytes:5,total:5},{id:active,seq:1,phase:"queued",bytes:0,total:null}];
let external=0;globalThis.fetch=async()=>{external++;throw Error("unexpected fetch")};win.fetch=globalThis.fetch;
win.__TAURI_INTERNALS__={metadata:{currentWindow:{label:"main"},currentWebview:{label:"main"}},transformCallback:()=>1,unregisterCallback:()=>{},invoke:async(cmd,args)=>{calls.push({cmd,args});assert(["list_copy_jobs","list_download_jobs"].includes(cmd));assert.deepEqual(args,{});if(fail)throw {code:"error",message:"private diagnostics not shown"};return items.map(x=>({...x}));}};
const temp=mkdtempSync(join(dir,".recovery-dom-"));
try{
 await build({entryPoints:[join(dir,"../src/components/CopyQueuePanel.tsx"),join(dir,"../src/components/DownloadReviewPanel.tsx")],outdir:temp,outExtension:{".js":".cjs"},bundle:true,packages:"external",platform:"node",format:"cjs",loader:{".css":"empty"}});
 const React=require("react"),{createRoot}=require("react-dom/client"),{act}=React,{CopyQueuePanel}=require(join(temp,"CopyQueuePanel.cjs")),{DownloadReviewPanel}=require(join(temp,"DownloadReviewPanel.cjs"));
 const root=createRoot(document.body.appendChild(document.createElement("main")));const pause=()=>new Promise(r=>setTimeout(r,25));const buttons=text=>[...document.querySelectorAll("button")].filter(b=>b.textContent===text);const click=async(el)=>{assert(el);await act(async()=>{el.click();await pause()})};
 await act(async()=>{root.render(React.createElement(React.Fragment,null,React.createElement(CopyQueuePanel,{sv:false}),React.createElement(DownloadReviewPanel,{sv:false})));await pause()});
 const headings=[...document.querySelectorAll(".copy-queue-toggle")];assert.equal(headings.length,2);assert(headings.every(b=>b.textContent.includes("Status unknown")&&!b.textContent.includes("· 0")));for(const b of headings)await click(b);
 assert.equal([...document.querySelectorAll('[role="alert"]')].filter(e=>e.textContent.includes("Job recovery unavailable")).length,2);
 fail=false;for(const b of buttons("Refresh"))await click(b);assert.equal([...document.querySelectorAll('[role="alert"]')].filter(e=>e.textContent.includes("Job recovery unavailable")).length,0);
 assert.equal(buttons("Clear row").length,2);assert.equal(buttons("Start").length,2);
 fail=true;for(const b of buttons("Refresh"))await click(b);assert(!document.body.textContent.includes("private diagnostics not shown"));assert.equal(buttons("Dismiss local row (status unknown)").length,0);fail=false;for(const b of buttons("Refresh"))await click(b);
 // Previous view removed both; recovered terminal row disappears, active
 // absence stays explicitly unknown until local dismiss (never cancel).
 items=[];for(const b of buttons("Refresh"))await click(b);assert.equal(buttons("Clear row").length,0);assert.equal(buttons("Dismiss local row (status unknown)").length,2);
 fail=true;for(const b of buttons("Refresh"))await click(b);assert(buttons("Dismiss local row (status unknown)").every(b=>b.disabled));for(const b of buttons("Dismiss local row (status unknown)"))await click(b);assert.equal(buttons("Dismiss local row (status unknown)").length,2);fail=false;for(const b of buttons("Refresh"))await click(b);assert(buttons("Dismiss local row (status unknown)").every(b=>!b.disabled));
 const before=calls.length;for(const b of buttons("Dismiss local row (status unknown)"))await click(b);assert.equal(calls.length,before);assert.equal(buttons("Dismiss local row (status unknown)").length,0);assert.equal(external,0);
 await act(async()=>root.unmount());console.log("PASS actual React recovery error/absence: unknown count instead of zero, generic retry error clears, terminal ghost disappears, active missing local dismiss only; no native mutation.");
}finally{rmSync(temp,{recursive:true,force:true});await win.happyDOM.close()}
