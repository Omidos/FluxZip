import assert from "node:assert/strict";
import {createRequire} from "node:module";
import {dirname,join} from "node:path";
import {fileURLToPath,pathToFileURL} from "node:url";
import {mkdtempSync,rmSync} from "node:fs";
const dir=dirname(fileURLToPath(import.meta.url)),require=createRequire(import.meta.url),{buildSync}=require("esbuild");
const {Window}=await import(process.env.FLUXFILES_HAPPY_DOM_MODULE?pathToFileURL(process.env.FLUXFILES_HAPPY_DOM_MODULE).href:"happy-dom");
const win=new Window({url:"http://local.invalid/"});
for(const k of ["window","document","navigator","HTMLElement","HTMLInputElement","HTMLSelectElement","HTMLDialogElement","Node","Event","MouseEvent","KeyboardEvent","MutationObserver","requestAnimationFrame","cancelAnimationFrame"]){
 const v=k==="window"?win:win[k];Object.defineProperty(globalThis,k,{value:typeof v==="function"&&["requestAnimationFrame","cancelAnimationFrame"].includes(k)?v.bind(win):v,writable:true,configurable:true});
}
globalThis.IS_REACT_ACT_ENVIRONMENT=true;
if(!win.HTMLDialogElement.prototype.showModal)win.HTMLDialogElement.prototype.showModal=function(){this.setAttribute("open","")};
const calls=[];let available=false,resolveRun;
win.__TAURI_INTERNALS__={invoke:(cmd,args)=>{
 calls.push({cmd,args});
 if(cmd==="pdf_page_worker_available")return Promise.resolve(available);
 if(cmd==="run_pdf_pages")return new Promise(resolve=>{resolveRun=resolve});
 if(cmd==="cancel_pdf_pages")return Promise.resolve(true);
 throw Error("Unexpected native command "+cmd)
},transformCallback:()=>1,unregisterCallback:()=>{},metadata:{currentWindow:{label:"main"},currentWebview:{label:"main"}}};
const temp=mkdtempSync(join(dir,".pdf-pages-test-"));
try{
 buildSync({entryPoints:[join(dir,"../src/components/PdfPagesLauncher.tsx")],outdir:temp,outExtension:{".js":".cjs"},bundle:true,jsx:"automatic",packages:"external",platform:"node",format:"cjs",define:{"import.meta.env":"{}"},logLevel:"silent"});
 const React=require("react"),{createRoot}=require("react-dom/client"),{act}=React,{PdfPagesLauncher}=require(join(temp,"PdfPagesLauncher.cjs"));
 const host=document.body.appendChild(document.createElement("div")),root=createRoot(host);
 const component=(os="linux")=>React.createElement(React.StrictMode,null,React.createElement(PdfPagesLauncher,{sv:false,disabled:false,os}));
 const pause=()=>new Promise(r=>setTimeout(r,25));
 const button=label=>[...document.querySelectorAll("button")].find(b=>b.textContent===label);
 const click=label=>act(()=>button(label).click());
 const runCalls=()=>calls.filter(c=>c.cmd==="run_pdf_pages"),cancelCalls=()=>calls.filter(c=>c.cmd==="cancel_pdf_pages");
 await act(async()=>{root.render(component());await pause()});assert(!button("PDF pages"));
 act(()=>root.render(null));available=true;
 await act(async()=>{root.render(component());await pause()});assert(button("PDF pages"));click("PDF pages");
 const select=document.querySelector("select");await act(async()=>{select.value="2";select.dispatchEvent(new win.Event("change",{bubbles:true}));await pause()});
 const inputs=document.querySelectorAll("input[type=text]");assert.equal(inputs.length,2);
 await act(async()=>{Object.getOwnPropertyDescriptor(win.HTMLInputElement.prototype,"value").set.call(inputs[0],"3,1-2");inputs[0].dispatchEvent(new win.Event("input",{bubbles:true}));await pause()});
 click("Choose files and save");click("Cancel");await act(async()=>pause());assert.equal(runCalls().length,0);assert.equal(cancelCalls().length,0);
 click("Choose files and save");await act(async()=>pause());assert.equal(runCalls().length,1);
 const first=runCalls()[0].args,old=resolveRun;assert.deepEqual(first.rangeSpecs,["3,1-2",""]);assert.deepEqual(Object.keys(first).sort(),["id","rangeSpecs","swedish"]);
 act(()=>root.render(null));await act(async()=>pause());assert.equal(cancelCalls().at(-1).args.id,first.id);
 await act(async()=>{root.render(component());await pause()});click("PDF pages");click("Choose files and save");await act(async()=>pause());
 const second=runCalls()[1].args;assert.notEqual(first.id,second.id);const newer=resolveRun;
 await act(async()=>{old({directorySynced:true});await pause()});assert(!document.body.textContent.includes("Verified new PDF saved"));assert(button("Cancel"));
 click("Cancel");await act(async()=>pause());assert.equal(cancelCalls().at(-1).args.id,second.id);
 await act(async()=>{newer(null);await pause()});assert(document.body.textContent.includes("Selection cancelled"));
 await act(async()=>{root.render(component("windows"));await pause()});assert(!button("PDF pages"));
 await act(async()=>root.unmount());console.log("PASS actual PDF pages capability gating, ordered range-only IPC, early cancel no dispatch, scoped unmount cancel, stale result suppression");
}finally{rmSync(temp,{recursive:true,force:true});await win.happyDOM.close()}
