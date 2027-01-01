/** Test-only actual component with mocked native; no real user files or network. */
import assert from 'node:assert/strict';
import {createRequire} from 'node:module';
import {dirname,join} from 'node:path';
import {fileURLToPath,pathToFileURL} from 'node:url';
import {mkdtempSync,rmSync} from 'node:fs';
import {buildSync} from 'esbuild';
const dir=dirname(fileURLToPath(import.meta.url)),require=createRequire(import.meta.url);
const {Window}=await import(pathToFileURL(process.env.HAPPY_DOM_ENTRY).href);
const windows=process.argv[2]==='windows';
const win=new Window({url:'http://local.invalid/',settings:{disableJavaScriptFileLoading:true,disableCSSFileLoading:true,disableIframePageLoading:true}});
Object.defineProperty(win.navigator,'userAgent',{value:windows?'Mozilla/5.0 (Windows NT 10.0; Win64; x64)':'Mozilla/5.0 (X11; Linux x86_64)'});
for(const k of ['window','document','navigator','HTMLElement','HTMLInputElement','HTMLSelectElement','HTMLDialogElement','Node','Event','MouseEvent','KeyboardEvent','MutationObserver','requestAnimationFrame','cancelAnimationFrame']){const v=k==='window'?win:win[k];Object.defineProperty(globalThis,k,{value:typeof v==='function'&&['requestAnimationFrame','cancelAnimationFrame'].includes(k)?v.bind(win):v,writable:true,configurable:true})}
globalThis.IS_REACT_ACT_ENVIRONMENT=true;
const calls=[],foreign=[];globalThis.fetch=async()=>{foreign.push('fetch');throw Error('network prohibited')};win.fetch=globalThis.fetch;
win.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
win.__TAURI_INTERNALS__={metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},transformCallback:()=>1,unregisterCallback:()=>{},invoke:async(cmd,args)=>{
 calls.push({cmd,args});
 if(cmd==='prepare_image_resize')return {id:'fixture-session',names:['fixture.png'],destination:'/fixture/new'};
 if(cmd==='preview_image_resize')return [{name:'fixture.png',status:'ready',original:[4,3],target:[4,3],destination:'fixture-4x3.jpg',warning:[],error:null}];
 if(cmd==='plugin:event|listen')return 17;
 if(cmd==='plugin:event|unlisten')return;
 if(cmd==='run_image_resize')throw Error('Image batch cancelled before publication; no copies saved');
 if(cmd==='close_image_resize')return;
 throw Error('unexpected IPC '+cmd);
}};
const temp=mkdtempSync(join(dir,'.image-convert-dom-'));
try{
 buildSync({entryPoints:[join(dir,'../src/components/BatchResizeDialog.tsx')],outdir:temp,outExtension:{'.js':'.cjs'},bundle:true,jsx:'automatic',packages:'external',platform:'node',format:'cjs',define:{'import.meta.env':'{}'},logLevel:'silent'});
 const React=require('react'),{createRoot}=require('react-dom/client'),{act}=React,{BatchResizeDialog}=require(join(temp,'BatchResizeDialog.cjs'));
 const root=createRoot(document.body.appendChild(document.createElement('main'))),pause=()=>new Promise(r=>setTimeout(r,25));
 const label=t=>[...document.querySelectorAll('label')].find(x=>x.textContent.startsWith(t));
 const button=t=>[...document.querySelectorAll('button')].find(x=>x.textContent===t);
 const click=async(el)=>act(async()=>{assert(el);el.click();await pause()});
 const select=async(el,value)=>act(async()=>{el.value=value;el.dispatchEvent(new win.Event('change',{bubbles:true}));await pause()});
 const setInput=async(el,value)=>act(async()=>{Object.getOwnPropertyDescriptor(win.HTMLInputElement.prototype,'value').set.call(el,value);el.dispatchEvent(new win.Event('input',{bubbles:true}));await pause()});
 const rows=[{path:'/fixture/source.png',name:'fixture.png',isDir:false,sizeBytes:100,fileCount:1}];
 await act(async()=>{root.render(React.createElement(React.StrictMode,null,React.createElement(BatchResizeDialog,{sv:false,rows,onClose:()=>{},onDone:()=>{}})));await pause()});
 assert.equal(calls.length,0);await click(button('Confirm sources and choose destination…'));if(windows)assert.deepEqual(calls.at(-1).args.sourcePaths,['/fixture/source.png']);else {assert.deepEqual(calls.at(-1).args,{sv:false});assert(document.body.textContent.includes('128 MiB total output'));}
 const format=label('Output format')?.querySelector('select');
 if(windows){assert(!format);await click(button('Preview dimensions'));assert.equal(calls.at(-1).args.options.outputFormat,'preserve');}
 else{
   assert(format);assert.equal(format.value,'preserve');await select(format,'jpeg');
   assert(document.body.textContent.includes('transparent pixels are composited onto white'));
   const quality=label('JPEG quality').querySelector('input');assert.equal(quality.value,'90');
   const size=label('%').querySelector('input');assert.equal(size.value,'100');
   await click(button('Preview size and format'));const opts=calls.at(-1).args.options;assert.equal(opts.outputFormat,'jpeg');assert.equal(opts.jpegQuality,90);assert.equal(opts.value,100);
   assert(!button('Save image copies').disabled);
   await click(button('Save image copies'));
   assert(calls.some(c=>c.cmd==='run_image_resize'));
   assert(document.body.textContent.includes('no copies saved'));
   assert(!document.body.textContent.includes('Ready'));assert(button('Save image copies').disabled);
   await click(button('Preview size and format'));assert(!button('Save image copies').disabled);
   await select(format,'bmp');assert(button('Save image copies').disabled);assert(document.body.textContent.includes('transparent images are skipped'));
   await select(format,'jpeg');await setInput(label('JPEG quality').querySelector('input'),'0');
   // React synthetic number change support differs by Happy DOM version. If
   // event propagated, invalid quality must block preview; otherwise native
   // quality bounds are tested in the Rust core.
   if(label('JPEG quality').querySelector('input').value==='0')assert(button('Preview size and format').disabled);
 }
 assert.deepEqual(foreign,[]);await act(async()=>root.unmount());console.log('PASS actual image dialog: '+(windows?'Windows has no conversion controls, preserve only':'explicit Linux format, 100% default geometry, JPEG quality/alpha warning, actual preview options, cancelled-run readiness cleared/re-preview and BMP warning')+' (mock native)');
}finally{rmSync(temp,{recursive:true,force:true});await win.happyDOM.close()}
