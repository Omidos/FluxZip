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
globalThis.fetch=async()=>{throw Error("unexpected network");};win.fetch=globalThis.fetch;
if(!win.HTMLDialogElement.prototype.showModal)win.HTMLDialogElement.prototype.showModal=function(){this.setAttribute("open","")};
if(!win.HTMLDialogElement.prototype.close)win.HTMLDialogElement.prototype.close=function(){this.removeAttribute("open")};
const calls=[];let finishPending;
win.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{calls.push({cmd,args});
 if(cmd==="archive_vfs_index")return {format:"zip",encrypted:false,entries:[{name:"fixture.txt",path:"fixture.txt",parent:"",isDir:false,sizeBytes:4,encrypted:false}]};
 if(cmd==="quick_look"){
  if(args.path.endsWith("pending.zip"))return new Promise(resolve=>finishPending=resolve);
  return {kind:"text",name:"fixture.txt",text:"synthetic"};
 }
 if(cmd==="cancel_preview")return true;
 throw Error("Unexpected native command "+cmd);
},transformCallback:()=>1,unregisterCallback:()=>{},metadata:{currentWindow:{label:"main"},currentWebview:{label:"main"}}};
const temp=mkdtempSync(join(dir,".preview-predispatch-"));
try{
 buildSync({entryPoints:[join(dir,"../src/components/ArchiveBrowser.tsx"),join(dir,"../src/components/QuickLook.tsx")],outdir:temp,outExtension:{".js":".cjs"},bundle:true,packages:"external",platform:"node",format:"cjs",loader:{".css":"empty"},define:{"import.meta.env":"{}"},logLevel:"silent"});
 const React=require("react"),{createRoot}=require("react-dom/client"),{act}=React,{flushSync}=require("react-dom");
 const {ArchiveBrowser}=require(join(temp,"ArchiveBrowser.cjs")),{QuickLook}=require(join(temp,"QuickLook.cjs"));
 const root=createRoot(document.body.appendChild(document.createElement("div")));
 const pause=()=>new Promise(r=>setTimeout(r,25));
 const make=(Component,path,strict=false)=>{const props={sv:false,path,name:"fixture.txt",password:"synthetic-only-password",entry:"fixture.txt",onClose:()=>{},onDetails:()=>{}};const element=React.createElement(Component,props);return strict?React.createElement(React.StrictMode,null,element):element;};
 const dispatched=(cmd,path)=>calls.filter(c=>c.cmd===cmd&&c.args.path===path);
 const cancel=id=>calls.find(c=>c.cmd==="cancel_preview"&&c.args.requestId===id);
 for(const [Component,cmd] of [[ArchiveBrowser,"archive_vfs_index"],[QuickLook,"quick_look"]]){
  await act(async()=>{flushSync(()=>root.render(make(Component,"/fixture/abandoned.zip")));flushSync(()=>root.render(null));await pause()});
  assert.equal(dispatched(cmd,"/fixture/abandoned.zip").length,0,"closed before import must not issue "+cmd);
  await act(async()=>{flushSync(()=>root.render(make(Component,"/fixture/old.zip")));flushSync(()=>root.render(make(Component,"/fixture/new.zip")));await pause()});
  assert.equal(dispatched(cmd,"/fixture/old.zip").length,0,"replaced before import must not issue "+cmd);
  const started=dispatched(cmd,"/fixture/new.zip");assert.equal(started.length,1);
  await act(async()=>{root.render(null);await pause()});assert(cancel(started[0].args.requestId),"cancel a started "+cmd);
  await act(async()=>{root.render(make(Component,"/fixture/strict.zip",true));await pause()});
  assert.equal(dispatched(cmd,"/fixture/strict.zip").length,1,"StrictMode should not double dispatch "+cmd);
  await act(async()=>{root.render(null);await pause()});
 }
 await act(async()=>{root.render(make(QuickLook,"/fixture/pending.zip"));await pause()});
 const started=dispatched("quick_look","/fixture/pending.zip")[0];assert(started&&finishPending);
 await act(async()=>{root.render(null);await pause()});assert(cancel(started.args.requestId));
 await act(async()=>{finishPending({kind:"text",text:"late synthetic response"});await pause()});
 assert(!document.body.textContent.includes("late synthetic response"));
 await act(async()=>root.unmount());
 console.log("PASS ArchiveBrowser and QuickLook: abandoned/replaced before dispatch issue zero reads, StrictMode issues one, started request cancelled, late response ignored");
}finally{rmSync(temp,{recursive:true,force:true});await win.happyDOM.close();}
