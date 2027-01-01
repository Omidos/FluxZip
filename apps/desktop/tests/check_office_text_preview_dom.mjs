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
const forbidden=[];globalThis.fetch=async()=>{forbidden.push("fetch");throw Error("unexpected network");};win.fetch=globalThis.fetch;win.open=()=>{forbidden.push("open");throw Error("unexpected opener")};
if(!win.HTMLDialogElement.prototype.showModal)win.HTMLDialogElement.prototype.showModal=function(){this.setAttribute("open","")};
if(!win.HTMLDialogElement.prototype.close)win.HTMLDialogElement.prototype.close=function(){this.removeAttribute("open")};
const fixture="Åäö 🦊\n<script>inactive</script>\nhttps://example.invalid/x";
const calls=[];
win.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{calls.push({cmd,args});
 if(cmd==="quick_look"){
  if(args.path.endsWith(".pptm"))throw {message:"Office preview supports conventional DOCX, XLSX and PPTX files only"};
  if(args.path.endsWith(".pptx"))return {kind:"office_text",name:"fixture.pptx",mimeType:"text/plain",text:"Title Åäö 🦊\n<script>inert</script>\n"};
  if(args.path.endsWith(".xlsx"))return {kind:"office_text",name:"fixture.xlsx",mimeType:"text/plain",text:'A1: "<script>inert</script>"\nB1 [cached formula]: "9007199254740993"\n'};
  return {kind:"office_text",name:"fixture.docx",mimeType:"text/plain",text:fixture};
 }
 if(cmd==="cancel_preview")return true;
 throw Error("Unexpected native command "+cmd);
},transformCallback:()=>1,unregisterCallback:()=>{},metadata:{currentWindow:{label:"main"},currentWebview:{label:"main"}}};
const temp=mkdtempSync(join(dir,".office-preview-test-"));
try{
 buildSync({entryPoints:[join(dir,"../src/components/QuickLook.tsx")],outdir:temp,outExtension:{".js":".cjs"},bundle:true,packages:"external",platform:"node",format:"cjs",loader:{".css":"empty"},define:{"import.meta.env":"{}"},logLevel:"silent"});
 const React=require("react"),{createRoot}=require("react-dom/client"),{act}=React,{QuickLook}=require(join(temp,"QuickLook.cjs"));
 const root=createRoot(document.body.appendChild(document.createElement("div")));
 const pause=()=>new Promise(r=>setTimeout(r,25));
 const render=async path=>act(async()=>{root.render(React.createElement(React.StrictMode,null,React.createElement(QuickLook,{sv:false,path,name:path,onClose:()=>{},onNavigate:()=>{}})));await pause()});
 const q=selector=>document.querySelector(selector);
 await render("/fixture/fixture.docx");
 assert(q(".flux-office-preview"));assert(document.body.textContent.includes("not Word layout"));assert(document.body.textContent.includes("hidden content may appear"));
 assert.equal(q(".flux-source-content").textContent,fixture);assert(!q("script,img,iframe,a[href]"));
 const input=q("input[type=search]");
 await act(async()=>{Object.getOwnPropertyDescriptor(win.HTMLInputElement.prototype,"value").set.call(input,"inactive");input.dispatchEvent(new win.Event("input",{bubbles:true}));await pause()});
 assert.equal(q("mark").textContent,"inactive");
 assert.equal(calls.filter(c=>c.cmd==="quick_look").length,1);
 await render("/fixture/fixture.xlsx");assert(q(".flux-office-preview"));assert(document.body.textContent.includes("sheet1.xml"));assert(document.body.textContent.includes("formulas are never calculated"));assert(q(".flux-source-content").textContent.includes("9007199254740993"));assert(!q("script,img,iframe,a[href]"));
 await render("/fixture/fixture.pptx");assert(q(".flux-office-preview"));assert(document.body.textContent.includes("slide1.xml"));assert(document.body.textContent.includes("Nothing is executed"));assert(q(".flux-source-content").textContent.includes("Title Åäö 🦊"));assert(!q("script,img,iframe,a[href]"));
 await render("/fixture/unsupported.pptm");assert(!q(".flux-office-preview"));assert(q("[role=alert]").textContent.includes("DOCX, XLSX and PPTX files only"));
 assert.deepEqual(forbidden,[]);assert(calls.every(c=>["quick_look","cancel_preview"].includes(c.cmd)));
 await act(async()=>root.unmount());
 console.log("PASS actual QuickLook DOCX, XLSX and PPTX text mode, Unicode, honest non-fidelity note, inert hostile XML-derived text, source search, unsupported document type, no URL or network action");
}finally{rmSync(temp,{recursive:true,force:true});await win.happyDOM.close();}
