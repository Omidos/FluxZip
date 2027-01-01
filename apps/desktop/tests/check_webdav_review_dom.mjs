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
const calls=[];const id="a".repeat(32),session="b".repeat(32),entry="c".repeat(32);let job=null;
let external=0;globalThis.fetch=async()=>{external++;throw Error("unexpected fetch")};win.fetch=globalThis.fetch;
win.__TAURI_INTERNALS__={metadata:{currentWindow:{label:"main"},currentWebview:{label:"main"}},transformCallback:()=>1,unregisterCallback:()=>{},invoke:async(cmd,args)=>{
 calls.push({cmd,args});
 if(cmd==="list_download_jobs"){assert.deepEqual(args,{});return job?[{...job}]:[];}
 if(cmd==="list_webdav_endpoint"){assert.deepEqual(args,{url:"https://nas.fixture.invalid/dav/",address:"192.168.9.4"});return {id:session,entries:[{id:entry,name:"<unsafe-looking>.txt",collection:false,length:5}]};}
 if(cmd==="pick_webdav_job"){assert.deepEqual(args,{session,entry});job={id,seq:1,phase:"queued",bytes:0,total:5};return {...job};}
 if(cmd==="close_webdav_session"){assert.deepEqual(args,{session});return;}
 assert.deepEqual(args,{id});
 if(cmd==="run_download_job"){job={...job,seq:2,phase:"done",bytes:5};return {bytes:5,sha256:"a".repeat(64),directorySynced:true};}
 if(cmd==="snapshot_download_job")return {...job};
 if(cmd==="forget_download_job"){job=null;return;}
 throw Error("unexpected IPC "+cmd);
}};
const temp=mkdtempSync(join(dir,".webdav-dom-"));
try{
 await build({entryPoints:[join(dir,"../src/components/DownloadReviewPanel.tsx")],outdir:temp,outExtension:{".js":".cjs"},bundle:true,packages:"external",platform:"node",format:"cjs",loader:{".css":"empty"}});
 const React=require("react"),{createRoot}=require("react-dom/client"),{act}=React,{DownloadReviewPanel}=require(join(temp,"DownloadReviewPanel.cjs"));const root=createRoot(document.body.appendChild(document.createElement("main")));
 const pause=()=>new Promise(r=>setTimeout(r,25));const button=text=>[...document.querySelectorAll("button")].find(b=>b.textContent===text);const click=async(el)=>{assert(el);await act(async()=>{el.click();await pause()})};
 await act(async()=>{root.render(React.createElement(DownloadReviewPanel,{sv:false}));await pause()});await click(button("HTTPS downloads (review mode) · 0"));assert(!document.querySelector('[aria-label="Private NAS WebDAV (review mode)"]'));assert(!calls.some(x=>x.cmd.includes("webdav")));
 await act(async()=>{root.render(React.createElement(DownloadReviewPanel,{sv:false,webdavAvailable:true}));await pause()});assert(!calls.some(x=>x.cmd.includes("webdav")));const url=document.querySelector('[aria-label="WebDAV HTTPS collection"]'),ip=document.querySelector('[aria-label="Private IP address"]');url.value="https://nas.fixture.invalid/dav/";ip.value="192.168.9.4";
 await click(button("Confirm and list…"));assert.equal(url.value,"");assert.equal(ip.value,"");assert.equal(calls.filter(x=>x.cmd==="list_webdav_endpoint").length,1);assert(document.body.textContent.includes("<unsafe-looking>.txt"));assert(!document.querySelector('unsafe-looking'));
 await click(button("Choose save destination…"));assert.equal(calls.filter(x=>x.cmd==="pick_webdav_job").length,1);assert.equal(calls.filter(x=>x.cmd==="run_download_job").length,0,"selected native destination never starts automatically");
 await click(button("Start"));assert.equal(calls.filter(x=>x.cmd==="run_download_job").length,1);assert(document.body.textContent.includes("Local SHA-256"));await click(button("Clear row"));await click(button("Close listing"));assert.equal(calls.filter(x=>x.cmd==="close_webdav_session").length,1);
 await act(async()=>root.unmount());assert.equal(external,0);console.log("PASS actual opt-in WebDAV React DOM: disabled feature hidden, explicit list only, URL/IP cleared, safe text, opaque selection, separate manual Start, shared real receipt, close; synthetic IPC only.");
}finally{rmSync(temp,{recursive:true,force:true});await win.happyDOM.close()}
