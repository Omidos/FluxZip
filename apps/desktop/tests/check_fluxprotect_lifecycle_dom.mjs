import assert from "node:assert/strict";
import {createRequire} from "node:module";
import {dirname,join} from "node:path";
import {fileURLToPath,pathToFileURL} from "node:url";
import {mkdtempSync,rmSync} from "node:fs";
const dir=dirname(fileURLToPath(import.meta.url)), require=createRequire(import.meta.url), {buildSync}=require("esbuild");
const {Window}=await import(process.env.FLUXFILES_HAPPY_DOM_MODULE?pathToFileURL(process.env.FLUXFILES_HAPPY_DOM_MODULE).href:"happy-dom");
const win=new Window({url:"http://local.invalid/"});
for(const k of ["window","document","navigator","HTMLElement","HTMLInputElement","HTMLDialogElement","Node","Event","MouseEvent","KeyboardEvent","MutationObserver","requestAnimationFrame","cancelAnimationFrame"]){
 const v=k==="window"?win:win[k];Object.defineProperty(globalThis,k,{value:typeof v==="function"&&["requestAnimationFrame","cancelAnimationFrame"].includes(k)?v.bind(win):v,writable:true,configurable:true});
}
globalThis.IS_REACT_ACT_ENVIRONMENT=true;
if(!win.HTMLDialogElement.prototype.showModal)win.HTMLDialogElement.prototype.showModal=function(){this.setAttribute("open","")};
const calls=[];let resolveRun;
win.__TAURI_INTERNALS__={invoke:(cmd,args)=>{
 calls.push({cmd,id:args.id});
 if(cmd==="run_fluxprotect"){assert.equal(args.password,"synthetic-only-passphrase");assert.equal(document.querySelector("input[type=password]").value,"");return new Promise(resolve=>{resolveRun=resolve})}
 if(cmd==="cancel_fluxprotect")return Promise.resolve(true);
 throw Error("Unexpected native command "+cmd)
},transformCallback:()=>1,unregisterCallback:()=>{},metadata:{currentWindow:{label:"main"},currentWebview:{label:"main"}}};
const temp=mkdtempSync(join(dir,".backup-test-"));
try{
 buildSync({entryPoints:[join(dir,"../src/components/FluxProtectLauncher.tsx")],outdir:temp,outExtension:{".js":".cjs"},bundle:true,jsx:"automatic",packages:"external",platform:"node",format:"cjs",define:{"import.meta.env":"{}"},logLevel:"silent"});
 const React=require("react"),{createRoot}=require("react-dom/client"),{act}=React,{FluxProtectLauncher}=require(join(temp,"FluxProtectLauncher.cjs"));
 const host=document.body.appendChild(document.createElement("div")),root=createRoot(host);
 const component=()=>React.createElement(React.StrictMode,null,React.createElement(FluxProtectLauncher,{sv:false,disabled:false,os:"linux"}));
 const pause=()=>new Promise(r=>setTimeout(r,25));
 const button=label=>[...document.querySelectorAll("button")].find(b=>b.textContent===label);
 const click=label=>act(()=>button(label).click());
 const open=()=>{act(()=>root.render(component()));click("FluxProtect");document.querySelector("input[type=password]").value="synthetic-only-passphrase"};
 open();
 click("Create version");click("Cancel");
 await act(async()=>pause());assert.deepEqual(calls,[]);assert(document.body.textContent.includes("Cancelled before starting"));
 click("Close");open();click("Create version");act(()=>root.render(null));
 await act(async()=>pause());assert.deepEqual(calls,[]);
 open();click("Create version");await act(async()=>pause());
 assert.equal(calls.length,1);const id=calls[0].id,older=resolveRun;assert.equal(calls[0].cmd,"run_fluxprotect");
 act(()=>root.render(null));await act(async()=>pause());
 assert.deepEqual(calls,[{cmd:"run_fluxprotect",id},{cmd:"cancel_fluxprotect",id}]);
 open();click("Create version");await act(async()=>pause());const newer=resolveRun;
 assert.equal(calls.length,3);assert.notEqual(calls[2].id,id);
 // A late success from an unmounted operation must not overwrite new UI.
 await act(async()=>{older({directorySynced:true});await pause()});assert(!document.body.textContent.includes("Verified output written"));assert(button("Cancel"));
 click("Cancel");await act(async()=>pause());assert.deepEqual(calls[3],{cmd:"cancel_fluxprotect",id:calls[2].id});
 await act(async()=>{newer(null);await pause()});assert(document.body.textContent.includes("Selection cancelled"));
 await act(async()=>root.unmount());
 console.log("PASS actual React FluxProtect early cancel/unmount no IPC, started unmount scoped cancel, new request ID, password cleared, explicit cancel");
}finally{rmSync(temp,{recursive:true,force:true});await win.happyDOM.close()}
