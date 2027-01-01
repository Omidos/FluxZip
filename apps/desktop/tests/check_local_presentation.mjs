/**
 * Isolated real React/QuickLook and PDF.js canvas regression.
 * Happy DOM/Tauri IPC/fullscreen are explicit test harnesses, not a physical
 * fullscreen/device test. Inputs are generated local synthetic PNG/PDF only.
 */
import assert from "node:assert/strict";
import {createRequire} from "node:module";
import {mkdtempSync,rmSync} from "node:fs";
import {dirname,join} from "node:path";
import {fileURLToPath,pathToFileURL} from "node:url";
import {build} from "esbuild";

const dir=dirname(fileURLToPath(import.meta.url)),require=createRequire(import.meta.url);
const {Window}=await import(process.env.HAPPY_DOM_ENTRY?pathToFileURL(process.env.HAPPY_DOM_ENTRY).href:"happy-dom");
const nativeCanvas=require("@napi-rs/canvas");
const win=new Window({url:"http://local.invalid/",settings:{disableJavaScriptFileLoading:true,disableCSSFileLoading:true,disableIframePageLoading:true}});
for(const key of ["window","document","navigator","HTMLElement","HTMLCanvasElement","HTMLDialogElement","Node","Event","MouseEvent","KeyboardEvent","FocusEvent","MutationObserver","CustomEvent","requestAnimationFrame","cancelAnimationFrame","getComputedStyle"]){
 const value=key==="window"?win:win[key];Object.defineProperty(globalThis,key,{value:typeof value==="function"&&["requestAnimationFrame","cancelAnimationFrame","getComputedStyle"].includes(key)?value.bind(win):value,writable:true,configurable:true});
}
for(const key of ["DOMMatrix","ImageData","Path2D"]){if(nativeCanvas[key])Object.defineProperty(globalThis,key,{value:nativeCanvas[key],writable:true,configurable:true})}
Object.defineProperty(win.navigator,"userAgent",{configurable:true,value:"Mozilla/5.0 (X11; Linux x86_64)"});
globalThis.IS_REACT_ACT_ENVIRONMENT=true;
const forbidden=[];globalThis.fetch=async()=>{forbidden.push("fetch");throw Error("external fetch attempted")};win.fetch=globalThis.fetch;
if(!win.HTMLDialogElement.prototype.showModal)win.HTMLDialogElement.prototype.showModal=function(){this.setAttribute("open","")};
if(!win.HTMLDialogElement.prototype.close)win.HTMLDialogElement.prototype.close=function(){this.removeAttribute("open")};
const canvases=new WeakMap();
Object.defineProperty(win.HTMLCanvasElement.prototype,"getContext",{configurable:true,value:function(kind){
 if(kind!=="2d")return null;
 let canvas=canvases.get(this);if(!canvas||canvas.width!==this.width||canvas.height!==this.height){canvas=nativeCanvas.createCanvas(this.width||1,this.height||1);canvases.set(this,canvas);}
 return canvas.getContext("2d");
}});
Object.defineProperty(win.HTMLCanvasElement.prototype,"toBlob",{configurable:true,value:function(cb,type){
 assert.equal(type,"image/png");const actual=canvases.get(this);assert(actual);cb(new Blob([actual.toBuffer("image/png")],{type}));
}});
let full=null,requests=0,exits=0,fullscreenPolicy="success",pending=null;
Object.defineProperty(document,"fullscreenElement",{configurable:true,get:()=>full});
Object.defineProperty(win.HTMLElement.prototype,"requestFullscreen",{configurable:true,value:function(){
 requests++;
 if(fullscreenPolicy==="reject")return Promise.reject(Error("fullscreen unavailable"));
 const element=this;
 const finish=()=>{full=element;document.dispatchEvent(new win.Event("fullscreenchange"));};
 if(fullscreenPolicy==="defer")return new Promise(resolve=>{pending=()=>{finish();resolve();};});
 finish();return Promise.resolve();
}});
document.exitFullscreen=async()=>{exits++;full=null;document.dispatchEvent(new win.Event("fullscreenchange"));};

// Synthetic two-page PDF with landscape second page; no fonts or external data.
function pdf(){
 const stream=command=>"<< /Length "+Buffer.byteLength(command)+" >>\nstream\n"+command+"endstream";
 const bodies=[
 "<< /Type /Catalog /Pages 2 0 R >>",
 "<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>",
 "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Resources << >> /Contents 4 0 R /Annots [7 0 R] >>",
 stream("0 1 0 rg 0 0 200 300 re f\n"),
 "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Resources << >> /Contents 6 0 R >>",
 stream("0 0 1 rg 0 0 300 200 re f\n"),
 "<< /Type /Annot /Subtype /Square /Rect [20 20 80 80] /F 4 /AP << /N 8 0 R >> /Contents (synthetic annotation) >>",
 (()=>{const c="1 0 0 rg 0 0 60 60 re f\n";return "<< /Type /XObject /Subtype /Form /BBox [0 0 60 60] /Resources << >> /Length "+Buffer.byteLength(c)+" >>\nstream\n"+c+"endstream";})(),
 ];
 let text="%PDF-1.4\n",offsets=[0];
 for(const [i,body] of bodies.entries()){offsets.push(Buffer.byteLength(text));text+=(i+1)+" 0 obj\n"+body+"\nendobj\n";}
 const xref=Buffer.byteLength(text);text+="xref\n0 "+offsets.length+"\n0000000000 65535 f \n";
 for(const o of offsets.slice(1))text+=String(o).padStart(10,"0")+" 00000 n \n";
 text+="trailer\n<< /Size "+offsets.length+" /Root 1 0 R >>\nstartxref\n"+xref+"\n%%EOF\n";
 return [...Buffer.from(text)];
}
const imageCanvas=nativeCanvas.createCanvas(2,2);
imageCanvas.getContext("2d").fillRect(0,0,2,2);
const image=[...imageCanvas.toBuffer("image/png")];
let payload={kind:"image",name:"fixture.png",mimeType:"image/png",bytes:image};
const calls=[];let adjacent=0,closed=0;
win.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{calls.push({cmd,args});if(cmd==="quick_look")return payload;return null;},transformCallback:()=>1,unregisterCallback:()=>{},metadata:{currentWindow:{label:"main"},currentWebview:{label:"main"}}};
const temp=mkdtempSync(join(dir,".presentation-test-"));
try{
 const worker=pathToFileURL(require.resolve("pdfjs-dist/legacy/build/pdf.worker.min.mjs")).href;
 await build({entryPoints:[join(dir,"../src/components/QuickLook.tsx"),join(dir,"../src/components/LocalPresentation.tsx")],outdir:temp,outExtension:{".js":".cjs"},bundle:true,packages:"external",platform:"node",format:"cjs",loader:{".css":"empty"},define:{"import.meta.env":"{}"},plugins:[{name:"local-pdf-worker",setup(build){build.onResolve({filter:/pdf\.worker\.min\.mjs\?url$/},()=>({path:"worker",namespace:"test-worker"}));build.onLoad({filter:/.*/,namespace:"test-worker"},()=>({contents:"export default "+JSON.stringify(worker),loader:"js"}));}}],logLevel:"silent"});
 const {isLocalPresentationPayload}=require(join(temp,"LocalPresentation.cjs"));
 assert(isLocalPresentationPayload(payload,undefined,true));assert(!isLocalPresentationPayload(payload,"inside.png",true));assert(!isLocalPresentationPayload(payload,undefined,false));
 assert(!isLocalPresentationPayload({...payload,mimeType:"image/svg+xml"},undefined,true));
 assert(!isLocalPresentationPayload({...payload,bytes:[-1]},undefined,true));
 const React=require("react"),{createRoot}=require("react-dom/client"),{act}=React,{QuickLook}=require(join(temp,"QuickLook.cjs"));
 const root=createRoot(document.body.appendChild(document.createElement("main")));
 const pause=()=>new Promise(r=>setTimeout(r,25));
 const wrapper=(path,entry)=>React.createElement(React.StrictMode,null,React.createElement(QuickLook,{sv:false,path,entry,name:payload.name,onClose:()=>closed++,onNavigate:()=>adjacent++}));
 const el=s=>document.querySelector(s),button=text=>[...document.querySelectorAll("button")].find(b=>b.textContent===text);
 const render=async(path,entry)=>act(async()=>{root.render(wrapper(path,entry));await pause()});
 const click=async(el)=>{assert(el);await act(async()=>{el.click();await pause()});};
 const key=async(value)=>act(async()=>{(el(".flux-presentation-shell")||el("dialog")).dispatchEvent(new win.KeyboardEvent("keydown",{key:value,bubbles:true,cancelable:true}));await pause()});
 const until=async(predicate,label)=>{for(let i=0;i<80;i++){if(predicate())return;await act(async()=>{await pause()});}throw Error("Timeout: "+label+" "+document.body.textContent)};
 console.log("Testing image presentation and fullscreen lifecycle");
 await render("/fixture/one.png");
 assert.equal(requests,0);assert(button("Present"));assert.equal(document.querySelectorAll("img").length,1);
 await click(button("Present"));assert.equal(requests,1);assert(el(".flux-presenting"));assert.ok(full===el(".flux-presentation-shell"),"owned fullscreen element");assert(!el(".native-toolbar"));
 await key("ArrowRight");assert.equal(adjacent,0);
 await key("b");assert(el(".flux-presentation-body").hidden);assert.equal(el(".flux-presentation-body").getAttribute("aria-hidden"),"true");
 await click(button("Show again (B)"));assert(!el(".flux-presentation-body").hidden);
 await key("Escape");assert(!el(".flux-presenting"));assert.equal(full,null);assert(button("Present"));assert.equal(closed,0);assert.ok(document.activeElement===button("Present"),"focus returned to Present; actual "+document.activeElement?.textContent?.slice(0,100));
 // Do not request or exit fullscreen owned by another element.
 const unrelated=document.createElement("div");full=unrelated;const priorRequests=requests,priorExits=exits;
 await click(button("Present"));assert(document.body.textContent.includes("Window-filling mode"));
 await click(button("Stop (Esc)"));assert.ok(full===unrelated,"unrelated fullscreen preserved");assert.equal(requests,priorRequests);assert.equal(exits,priorExits);full=null;
 fullscreenPolicy="reject";await click(button("Present"));assert(document.body.textContent.includes("Window-filling mode"));
 await click(button("Stop (Esc)"));assert(button("Present"));
 fullscreenPolicy="defer";await click(button("Present"));assert(pending);await click(button("Stop (Esc)"));assert(!el(".flux-presenting"));
 // A late prior request cannot re-open or close a newer window-only session.
 await click(button("Present"));assert(el(".flux-presenting"));assert(document.body.textContent.includes("Window-filling mode"));
 await act(async()=>{pending();pending=null;await pause()});assert.equal(full,null);assert(el(".flux-presenting"));await click(button("Stop (Esc)"));
 fullscreenPolicy="success";await click(button("Present"));assert(el(".flux-presenting"));
 // Browser-owned Escape/exit emits fullscreenchange rather than a key event.
 await act(async()=>{await document.exitFullscreen();await pause()});assert(!el(".flux-presenting"));assert.ok(document.activeElement===button("Present"),"focus restored after external fullscreen exit");
 // Archive members cannot enter presentation; other native preview works.
 await render("/fixture/archive.zip","member.png");assert(!button("Present"));
 // Actual PDF.js rendering through a local canvas bridge, including page
 // change and portrait/landscape fit; fullscreen itself is simulated.
 console.log("Testing actual PDF page rendering and annotations");
 payload={kind:"pdf",name:"two.pdf",mimeType:"application/pdf",bytes:pdf()};
 await render("/fixture/two.pdf");
 await until(()=>el("canvas")&&el("canvas").style.visibility==="visible","first PDF page ready");
 const first=el("canvas");assert(first.height>first.width);
 const pixel=()=>[...canvases.get(el("canvas")).getContext("2d").getImageData(Math.floor(el("canvas").width/4),Math.floor(el("canvas").height*5/6),1,1).data];
 const normalPixel=pixel();assert(normalPixel[0]>200&&normalPixel[1]<40,"normal annotation red: "+normalPixel);
 // The explicit export must use the current visible normal canvas, including
 // its existing annotation appearance, not an offscreen annotation-free page.
 await click(button("Save visible page as PNG (includes displayed annotations)"));
 await until(()=>calls.some(c=>c.cmd==="save_rendered_page_png"),"visible page exported");
 const exportCall=calls.find(c=>c.cmd==="save_rendered_page_png");assert(exportCall.args instanceof Uint8Array);
 const exportedImage=await nativeCanvas.loadImage(Buffer.from(exportCall.args));
 const copied=nativeCanvas.createCanvas(exportedImage.width,exportedImage.height);copied.getContext("2d").drawImage(exportedImage,0,0);
 const exportedPixel=[...copied.getContext("2d").getImageData(Math.floor(copied.width/4),Math.floor(copied.height*5/6),1,1).data];
 assert.deepEqual(exportedPixel,normalPixel,"export exactly preserves visible red annotation pixels");
 fullscreenPolicy="success";await click(button("Present"));
 await until(()=>el("canvas")&&el("canvas").style.visibility==="visible","static presentation page ready");
 const staticPixel=pixel();assert(staticPixel[1]>200&&staticPixel[0]<40,"static page green, annotation hidden: "+staticPixel);
 assert(el(".flux-presenting"));assert(!button("Save visible page as PNG (includes displayed annotations)"));await key("ArrowRight");
 await until(()=>el("canvas")?.style.visibility==="visible"&&el("canvas").width>el("canvas").height,"landscape second page");
 assert(document.body.textContent.includes("2 / 2"));await key("ArrowRight");assert(document.body.textContent.includes("2 / 2"));
 await key("b");assert(el(".flux-presentation-body").hidden);await key("ArrowLeft");await key("b");
 assert(document.body.textContent.includes("2 / 2"));
 await key("ArrowLeft");await until(()=>el("canvas")?.style.visibility==="visible"&&el("canvas").height>el("canvas").width,"portrait previous page");
 await click(button("Stop (Esc)"));await until(()=>el("canvas")?.style.visibility==="visible","normal PDF restored");
 assert.equal(full,null);assert(document.body.textContent.includes("1 / 2"));assert.equal(adjacent,0);
 // A selection change must terminate only the owned fullscreen and render a
 // different selected file without auto-starting presentation.
 await click(button("Present"));payload={kind:"image",name:"next.png",mimeType:"image/png",bytes:image};await render("/fixture/next.png");
 assert(!el(".flux-presenting"));assert.equal(full,null);assert(button("Present"));
 assert.deepEqual(forbidden,[]);assert.equal(calls.filter(c=>c.cmd==="save_rendered_page_png").length,1);assert(calls.every(c=>["quick_look","cancel_preview","save_rendered_page_png"].includes(c.cmd)));
 await act(async()=>root.unmount());
 console.log("PASS direct selected image, truthful fullscreen fallback/lifecycle, blackout, no adjacent-file navigation, real synthetic two-page PDF canvas rendering including normal annotation red, explicit visible-PNG export red pixel and annotation-free presentation, manual page controls, no network/extra IPC.");
}finally{rmSync(temp,{recursive:true,force:true});await win.happyDOM.close();}
