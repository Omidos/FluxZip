/** Test-only synthetic DOM and Tauri IPC. No real file selection or network. */
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { mkdtempSync, rmSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath,pathToFileURL } from 'node:url';
import { build } from 'esbuild';
const dir=dirname(fileURLToPath(import.meta.url)), require=createRequire(import.meta.url);
const {Window}=await import(pathToFileURL(process.env.HAPPY_DOM_ENTRY).href);
const win=new Window({url:'http://local.invalid/',settings:{disableJavaScriptFileLoading:true,disableCSSFileLoading:true,disableIframePageLoading:true}});
for(const key of ['window','document','navigator','HTMLElement','HTMLCanvasElement','Event','MouseEvent','MutationObserver','CustomEvent','getComputedStyle']){
 const v=key==='window'?win:win[key];Object.defineProperty(globalThis,key,{value:key==='getComputedStyle'?v.bind(win):v,writable:true,configurable:true});
}
const seen=[]; let completion; let foreign=0;let encodeCallback;
const png=new Uint8Array([137,80,78,71,13,10,26,10]);
win.HTMLCanvasElement.prototype.toBlob=function(cb,type){assert.equal(type,'image/png');encodeCallback=()=>cb(new Blob([png],{type}));};
globalThis.fetch=async()=>{foreign++;throw Error('network denied')};win.fetch=globalThis.fetch;
win.__TAURI_INTERNALS__={metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},transformCallback:()=>1,unregisterCallback:()=>{},invoke:async(cmd,args)=>{
 seen.push({cmd,args});
 if(cmd==='images_to_pdf_native'||cmd==='save_rendered_page_png')return new Promise(resolve=>{completion=resolve});
 if(cmd==='cancel_image_pdf')return true;
 throw Error('unexpected IPC '+cmd);
}};
globalThis.IS_REACT_ACT_ENVIRONMENT=true;
const temp=mkdtempSync(join(dir,'.pdf-exports-dom-'));
try{
 await build({entryPoints:[join(dir,'../src/components/ImagePdfAction.tsx'),join(dir,'../src/components/RenderedPageExport.tsx')],outdir:temp,outExtension:{'.js':'.cjs'},bundle:true,packages:'external',platform:'node',format:'cjs'});
 const React=require('react'),{createRoot}=require('react-dom/client'),{act}=React;
 const {ImagePdfAction}=require(join(temp,'ImagePdfAction.cjs')),{RenderedPageExport}=require(join(temp,'RenderedPageExport.cjs'));
 const root=createRoot(document.body.appendChild(document.createElement('main')));const onBusy=()=>{};
 const Harness=({ready,page})=>{const ref=React.useRef(null);return React.createElement(React.Fragment,null,React.createElement(ImagePdfAction,{sv:false}),React.createElement('canvas',{ref,width:20,height:10}),React.createElement(RenderedPageExport,{canvas:ref,ready,page,sv:false,onBusy}));};
 const delay=()=>new Promise(r=>setTimeout(r,20));
 const click=async(el)=>{assert(el);await act(async()=>{el.click();await delay()})};
 const button=t=>[...document.querySelectorAll('button')].find(b=>b.textContent===t);
 const action=()=>document.querySelector('button[aria-label="Images to PDF"]');
 const render=async(ready,page)=>act(async()=>{root.render(React.createElement(React.StrictMode,null,React.createElement(Harness,{ready,page})));await delay()});
 await render(false,1);assert.equal(seen.length,0);assert(button('Save visible page as PNG (includes displayed annotations)').disabled);
 await click(action());assert.equal(seen.length,1);assert.equal(seen[0].cmd,'images_to_pdf_native');assert.deepEqual(Object.keys(seen[0].args).sort(),['requestId','sv']);assert.match(seen[0].args.requestId,/^[0-9a-f]{32}$/);
 await click(button('Cancel'));assert.deepEqual(seen[1].args,{requestId:seen[0].args.requestId});
 await act(async()=>{completion('/fixture/real-generated.pdf');await delay()});assert(document.body.textContent.includes('Saved new PDF: /fixture/real-generated.pdf'));await click(button('Close'));
 await render(true,1);await click(button('Save visible page as PNG (includes displayed annotations)'));assert.equal(seen.length,2,'no native call until actual canvas encoding');
 await act(async()=>{encodeCallback();await delay()});assert.equal(seen[2].cmd,'save_rendered_page_png');assert.deepEqual([...seen[2].args],[...png]);assert(seen[2].args instanceof Uint8Array);
 await act(async()=>{completion(null);await delay()});assert(document.body.textContent.includes('No file saved.'));
 await click(button('Save visible page as PNG (includes displayed annotations)'));await render(true,2);await act(async()=>{encodeCallback();await delay()});assert.equal(seen.length,3,'changed page must not be sent');
 await click(button('Save visible page as PNG (includes displayed annotations)'));await act(async()=>{encodeCallback();await delay()});assert.equal(seen[3].cmd,'save_rendered_page_png');
 await act(async()=>{completion('/fixture/page.png');await delay()});assert(document.body.textContent.includes('Saved new PNG: /fixture/page.png'));
 assert.equal(foreign,0);await act(async()=>root.unmount());console.log('PASS actual React actions: explicit click, native-only IPC, scoped cancel, already-rendered canvas raw bytes only, stale page suppressed, honest cancellation/receipt, no network (mock native).');
}finally{rmSync(temp,{recursive:true,force:true});await win.happyDOM.close()}
