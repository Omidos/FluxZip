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
const seen=[];const id="0123456789abcdef0123456789abcdef";let s={id,seq:3,phase:"done",bytes:4,total:4};let exists=true;
let external=0;globalThis.fetch=async()=>{external++;throw Error("unexpected external fetch")};win.fetch=globalThis.fetch;
win.__TAURI_INTERNALS__={metadata:{currentWindow:{label:"main"},currentWebview:{label:"main"}},transformCallback:()=>1,unregisterCallback:()=>{},invoke:async(cmd,args)=>{
 seen.push({cmd,args});
 if(cmd==="list_download_jobs"){assert.deepEqual(args,{});return exists?[{...s}]:[]}
 if(cmd==="pick_download_job"){exists=true;s={id,seq:1,phase:"queued",bytes:0,total:null};assert.deepEqual(args,{url:"https://example.invalid/synthetic-never-fetch"});return {...s}}
 assert.deepEqual(args,{id});
 if(cmd==="run_download_job"){s={...s,phase:"done",seq:2,bytes:4};return {bytes:4,sha256:"a".repeat(64),directorySynced:false}}
 if(cmd==="snapshot_download_job")return {...s};
 if(cmd==="forget_download_job"){exists=false;return;}
 throw Error("unexpected IPC "+cmd);
}};
const temp=mkdtempSync(join(dir,".download-dom-"));
try{
 await build({entryPoints:[join(dir,"../src/components/DownloadReviewPanel.tsx")],outdir:temp,outExtension:{".js":".cjs"},bundle:true,packages:"external",platform:"node",format:"cjs",loader:{".css":"empty"}});
 const React=require("react"),{createRoot}=require("react-dom/client"),{act}=React,{DownloadReviewPanel}=require(join(temp,"DownloadReviewPanel.cjs"));
 const root=createRoot(document.body.appendChild(document.createElement("main")));
 const pause=()=>new Promise(r=>setTimeout(r,25));
 const button=text=>[...document.querySelectorAll("button")].find(b=>b.textContent===text);
 const click=async(el)=>{assert(el);await act(async()=>{el.click();await pause()})};
 await act(async()=>{root.render(React.createElement(DownloadReviewPanel,{sv:false}));await pause()});
 assert.equal(seen.length,1);assert.equal(seen[0].cmd,"list_download_jobs");await click(button("HTTPS downloads (review mode) · 0"));
 assert.equal(seen.length,1);assert(document.body.textContent.includes("Download #1"),"existing terminal row recovered after full webview reload");assert(!document.body.textContent.includes("Local SHA-256"),"lost receipt never fabricated");await click(button("Clear row"));assert(!document.body.textContent.includes("Download #1"));const input=document.querySelector("input");
 input.value="https://example.invalid/synthetic-never-fetch";
 await click(button("Choose destination…"));assert.equal(input.value,"");
 assert.equal(seen.filter(x=>x.cmd==="run_download_job").length,0,"native confirmation never starts download");
 await click(button("Start"));
 assert.equal(seen.filter(x=>x.cmd==="run_download_job").length,1);
 assert(document.body.textContent.includes("Directory sync not confirmed"));
 assert(document.body.textContent.includes("Local SHA-256"));
 await click(button("Clear row"));assert(!document.body.textContent.includes("Download #2"));
 assert.equal(external,0);assert(seen.every(x=>["list_download_jobs","pick_download_job","snapshot_download_job","run_download_job","forget_download_job"].includes(x.cmd)));
 await act(async()=>root.unmount());
 console.log("PASS actual React download panel: explicit second Start, cleared URL, no ambient fetch, opaque IPC only, actual returned receipt and clear terminal row (mock native).");
}finally{rmSync(temp,{recursive:true,force:true});await win.happyDOM.close()}
