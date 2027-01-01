import assert from "node:assert/strict";
import {mkdtempSync,rmSync,writeFileSync,readFileSync} from "node:fs";
import {dirname,join,resolve} from "node:path";
import {fileURLToPath,pathToFileURL} from "node:url";
import {execFileSync} from "node:child_process";
import {build} from "esbuild";
// Optional test-only DOM harness, no production dependency. A CLI path is
// optional and executes an actual existing archive engine on synthetic bytes.
const {Window}=await import(process.env.FLUXFILES_HAPPY_DOM_MODULE?pathToFileURL(process.env.FLUXFILES_HAPPY_DOM_MODULE).href:"happy-dom");
const app=resolve(dirname(fileURLToPath(import.meta.url)),"..");
const tmp=mkdtempSync(join(app,"tests/.recipes-dom-"));
const key="fluxfiles-compression-recipes-v1";
const payload=Buffer.from("Synthetic recipe test åäö 🧭\n".repeat(500));
const src=join(tmp,"fixture.txt");writeFileSync(src,payload);
const MiB=1024*1024;
let nativeProof=0;
try {
 for(const mobile of [false,true]){
  const win=new Window({url:"http://localhost/"});
  Object.defineProperty(win.navigator,"userAgent",{value:mobile?"Android 14":"Linux X11",configurable:true});
  for(const k of ["window","document","navigator","localStorage","HTMLElement","HTMLInputElement","HTMLSelectElement","Event","CustomEvent","MouseEvent","KeyboardEvent","MutationObserver"]){Object.defineProperty(globalThis,k,{value:k==="window"?win:win[k],configurable:true,writable:true});}
  globalThis.IS_REACT_ACT_ENVIRONMENT=true;
  win.requestAnimationFrame=cb=>setTimeout(cb,0);globalThis.requestAnimationFrame=win.requestAnimationFrame;
  win.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
  const requests=[];let callback=0;
  win.__TAURI_INTERNALS__={metadata:{currentWindow:{label:"main"},currentWebview:{label:"main"}},transformCallback:()=>++callback,unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
    if(cmd==="plugin:event|listen")return ++callback;
    if(cmd!=="start_compress")return null;
    const req=args.request;requests.push(req);
    // The production UI/bridge is exercised, with this explicit synthetic CLI
    // translation rather than a claim of native GUI IPC or physical-device QA.
    if(!mobile&&process.env.FLUXFILES_RECIPE_CLI&&nativeProof===0){
      assert.deepEqual(req.inputs,[src]);assert.equal(req.overwrite,"error");
      const flags=["compress",src,"-o",req.output,"--level",String(req.level),"--threads",String(req.threads),"--block-size",String(req.blockSize),"--password-stdin"];
      if(req.encryptHeaders)flags.push("--encrypt-headers");
      execFileSync(process.env.FLUXFILES_RECIPE_CLI,flags,{input:req.password+"\n",stdio:["pipe","pipe","pipe"]});
      const extracted=join(tmp,"extracted");
      assert.throws(()=>execFileSync(process.env.FLUXFILES_RECIPE_CLI,["extract",req.output,"-d",join(tmp,"wrong-pass"),"--password-stdin"],{input:"wrong\n",stdio:["pipe","pipe","pipe"]}));
      execFileSync(process.env.FLUXFILES_RECIPE_CLI,["extract",req.output,"-d",extracted,"--password-stdin"],{input:req.password+"\n",stdio:["pipe","pipe","pipe"]});
      assert.deepEqual(readFileSync(join(extracted,"fixture.txt")),payload);assert.deepEqual(readFileSync(src),payload);
      nativeProof++;
    }
    return {engine:"fixture",outputPaths:[req.output]};
  }};
  const bundle=join(tmp,`${mobile?"android":"desktop"}.mjs`);
  await build({stdin:{contents:`import React,{useState} from 'react';import {CompressView} from './src/components/CompressView';import {newCompressDraft} from './src/compressDraft';import {getMessages} from './src/i18n';import {startCompress} from './src/api';export {React};export {createRoot} from 'react-dom/client';export {act} from 'react';export function Fixture({source,output,sv=false,cpuCores=8}){const [draft,setDraft]=useState(()=>({...newCompressDraft(),outputPath:output}));return React.createElement(CompressView,{t:getMessages(sv?'sv':'en'),inputs:[{name:'fixture.txt',path:source,isDir:false,sizeBytes:1000,fileCount:1}],cpuCores,onChoose:()=>{},sv,onRemoveInput:()=>{},onClearInputs:()=>{},onPickOutput:async()=>null,onStart:req=>startCompress(req,()=>{}),draft,setDraft,onBack:()=>{}});}`,resolveDir:app,sourcefile:"recipe-fixture.tsx"},bundle:true,format:"esm",platform:"browser",outfile:bundle,define:{"process.env.NODE_ENV":"\"development\""}});
  const {Fixture,React,createRoot,act}=await import(pathToFileURL(bundle));
  const rootEl=document.createElement("div");document.body.appendChild(rootEl);
  let root=createRoot(rootEl);
  const output=mobile?"new.zip":join(tmp,"new.zip");
  const render=async(sv=false)=>{await act(async()=>root.render(React.createElement(Fixture,{source:src,output,sv})));};
  const remount=async(sv=false)=>{await act(async()=>root.unmount());root=createRoot(rootEl);await render(sv);};
  const btn=name=>{const el=[...document.querySelectorAll("button")].find(e=>e.textContent.trim()===name);assert.ok(el,`Missing ${name}: ${document.body.textContent}`);return el;};
  const click=async(el)=>{await act(async()=>{el.click();await new Promise(r=>setTimeout(r,5));});};
  const choose=async(id,value)=>{const el=document.querySelector(id);assert.ok(el,id);await act(async()=>{el.value=value;el.dispatchEvent(new Event("change",{bubbles:true}));});};
  const fill=async(id,value)=>{const el=document.querySelector(id);assert.ok(el,id);await act(async()=>{Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value").set.call(el,value);el.dispatchEvent(new Event("input",{bubbles:true}));el.dispatchEvent(new Event("change",{bubbles:true}));});};
  const firstOption=()=>document.querySelector("#compression-recipe").options[1].value;
  const start=()=>btn("Compress now");
  await render();assert.equal(requests.length,0);assert.equal(localStorage.getItem(key),null);
  await click(document.querySelector(".disclosure-toggle"));
  await choose("#comp-threads","2");await choose("#comp-block",String(MiB));
  await click(document.querySelector("#comp-require-password"));
  assert.equal(start().disabled,true);assert.match(document.body.textContent,/Enter a password/);
  await click(btn("Save settings"));assert.equal(requests.length,0);
  const stored=localStorage.getItem(key);assert.ok(stored);assert.deepEqual(JSON.parse(stored),[{profile:"fast_zip",level:6,threads:2,blockSize:MiB,volumeSize:null,requirePassword:true,encryptHeaders:false}]);
  assert.doesNotMatch(stored,/fixture|destination|"password"|"outputPath"/i);
  // Remount simulates closing/reopening a fresh review: defaults remain until
  // manually loading a recipe; no automatic use of past inputs/passwords.
  await remount();assert.equal(start().disabled,false);assert.equal(requests.length,0);
  await choose("#compression-recipe",firstOption());await click(btn("Load recipe"));
  assert.equal(requests.length,0);assert.equal(start().disabled,true);assert.equal(document.querySelector("#comp-threads").value,"2");
  assert.equal(document.querySelector("#comp-block").value,String(MiB));assert.equal(document.querySelector("#output-path").value,output);
  assert.equal(document.querySelector("#comp-pw").value,"");
  await fill("#comp-pw","fresh-synthetic-password");
  assert.equal(document.querySelector("#comp-pw").value,"fresh-synthetic-password");assert.equal(start().disabled,false);
  await click(btn("Save settings"));assert.equal(localStorage.getItem(key),stored);assert.doesNotMatch(localStorage.getItem(key),/fresh-synthetic/);
  await click(start());assert.equal(requests.length,1);assert.deepEqual(requests[0],{inputs:[src],output,downloads:true,...(mobile?{destination:"downloads"}:{}),format:"zip",level:6,threads:2,blockSize:MiB,volumeSize:null,password:"fresh-synthetic-password",encryptHeaders:false,overwrite:"error"});
  // Switching to TAR.ZST while encryption is requested must never dispatch.
  await choose("#archive-format","ultra_fast_zst");assert.equal(start().disabled,true);assert.match(document.body.textContent,/TAR.ZST cannot/);await click(start());assert.equal(requests.length,1);
  await fill("#comp-pw","");await click(document.querySelector("#comp-require-password"));assert.equal(start().disabled,false);
  if(!mobile){await choose("#comp-volume",String(100*MiB));assert.equal(start().disabled,true);await click(start());assert.equal(requests.length,1);await choose("#comp-volume","");}
  await click(start());assert.equal(requests.length,2);assert.equal(requests[1].format,"tar_zst");assert.equal(requests[1].password,null);assert.equal(requests[1].volumeSize,null);
  // Switching away from ZIP must use the same normalized non-ZIP block
  // property in the live request and recipe (7z native uses this option).
  await choose("#archive-format","smallest_7z");await click(btn("Save settings"));
  const seven=JSON.parse(localStorage.getItem(key)).find(r=>r.profile==="smallest_7z");
  assert.equal(seven.blockSize,2*MiB);await click(start());assert.equal(requests.length,3);assert.equal(requests[2].format,"seven_zip");assert.equal(requests[2].blockSize,seven.blockSize);
  // Save/load is bounded and explicitly selected; deleting a recipe only
  // changes local preference, not the current review or native files.
  await click(btn("Remove recipe"));await choose("#compression-recipe",firstOption());await click(btn("Remove recipe"));assert.equal(localStorage.getItem(key),"[]");assert.equal(requests.length,3);
  if(mobile){localStorage.setItem(key,JSON.stringify([{profile:"fast_zip",level:6,threads:0,blockSize:2*MiB,volumeSize:100*MiB,requirePassword:false,encryptHeaders:false}]));await remount();await choose("#compression-recipe",firstOption());await click(btn("Load recipe"));assert.match(document.body.textContent,/Split archives are not supported on Android/);assert.equal(requests.length,3);}
  await remount(true);assert.ok(btn("Spara inställningar"));assert.equal(requests.length,3);
  await act(async()=>root.unmount());win.close();
  console.log(`PASS actual ${mobile?"Android-layout":"desktop"} React review + synthetic Tauri start_compress bridge: manual save/load, fresh password, current destination, blocked TAR.ZST options, split compatibility and removal`);
 }
 if(process.env.FLUXFILES_RECIPE_CLI){assert.equal(nativeProof,1);console.log("PASS captured encrypted ZIP request through real CLI/router: wrong-password extraction refused, correct-password byte-identical extraction, source preserved");}
} finally {rmSync(tmp,{recursive:true,force:true});}
process.exit(0);
