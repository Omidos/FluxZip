import assert from "node:assert/strict";
import {createRequire} from "node:module";
import {dirname,join} from "node:path";
import {fileURLToPath,pathToFileURL} from "node:url";
import {mkdtempSync,rmSync} from "node:fs";
const dir=dirname(fileURLToPath(import.meta.url)),require=createRequire(import.meta.url),{buildSync}=require("esbuild");
// Optional installed Happy DOM, no production dependency.
const {Window}=await import(process.env.HAPPY_DOM_ENTRY?pathToFileURL(process.env.HAPPY_DOM_ENTRY).href:"happy-dom");
const win=new Window({url:"http://local.invalid/",settings:{disableJavaScriptFileLoading:true,disableCSSFileLoading:true,disableIframePageLoading:true}});
for(const key of ["window","document","navigator","HTMLElement","HTMLInputElement","HTMLSelectElement","HTMLDialogElement","Node","Event","MouseEvent","KeyboardEvent","FocusEvent","MutationObserver","CustomEvent","requestAnimationFrame","cancelAnimationFrame","getComputedStyle"]){
 const value=key==="window"?win:win[key];Object.defineProperty(globalThis,key,{value:typeof value==="function"&&["requestAnimationFrame","cancelAnimationFrame","getComputedStyle"].includes(key)?value.bind(win):value,writable:true,configurable:true});
}
globalThis.IS_REACT_ACT_ENVIRONMENT=true;
const forbidden=[];const reject=(label)=>{forbidden.push(label);throw Error(label)};
globalThis.fetch=async()=>reject("network");win.fetch=globalThis.fetch;
const dbTrap={open:()=>reject("IndexedDB open"),deleteDatabase:()=>reject("IndexedDB delete"),databases:()=>reject("IndexedDB list")};
Object.defineProperty(globalThis,"indexedDB",{value:dbTrap,writable:true,configurable:true});
Object.defineProperty(win,"indexedDB",{value:dbTrap,configurable:true});
if(!win.HTMLDialogElement.prototype.showModal)win.HTMLDialogElement.prototype.showModal=function(){this.setAttribute("open","");};
if(!win.HTMLDialogElement.prototype.close)win.HTMLDialogElement.prototype.close=function(){this.removeAttribute("open");};
const items=Array.from({length:23},(_,i)=>`{"id":${i+1},"label":"Record-${String(i+1).padStart(2,"0")}","exact":90071992547409931234,"value":"Åäö 🦊","data":"<img src=https://example.invalid/x>","$types":{"exact":"custom-untrusted"}}`);
const source=`{"formatName":"dexie","formatVersion":1,"data":{"databaseName":"Fixture Å","databaseVersion":1.25,"tables":[{"name":"__proto__","schema":"++id","rowCount":25},{"name":"constructor","schema":"","rowCount":2},{"name":"empty","schema":"id","rowCount":0}],"data":[{"tableName":"constructor","inbound":false,"rows":[[90071992547409931234,{"v":"<script>x</script>"}],{"$":["x",{"v":"encoded"}],"$types":{"0":"custom"}}]},{"tableName":"__proto__","inbound":true,"rows":[${items.join(",")}]},{"tableName":"empty","inbound":true,"rows":[]}]}}`;
let previewSource=source;
const calls=[];
win.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{calls.push({cmd,args});if(cmd==="quick_look")return {kind:"text",name:"fixture.json",text:previewSource};return null;},transformCallback:()=>1,unregisterCallback:()=>{},metadata:{currentWindow:{label:"main"},currentWebview:{label:"main"}}};
const temp=mkdtempSync(join(dir,".dexie-preview-test-"));
try{
 buildSync({entryPoints:[join(dir,"../src/components/QuickLook.tsx"),join(dir,"../src/components/dexie-export.ts"),join(dir,"../src/components/json-tree.ts")],outdir:temp,outExtension:{".js":".cjs"},bundle:true,packages:"external",platform:"node",format:"cjs",loader:{".css":"empty"},define:{"import.meta.env":"{}"},logLevel:"silent"});
 const {identifyDexieExport,DEXIE_MAX_RECORDS,DEXIE_MAX_STORES}=require(join(temp,"dexie-export.cjs"));
 const {parseJsonTree}=require(join(temp,"json-tree.cjs"));
 const recognize=text=>{const parsed=parseJsonTree(text);assert(parsed.ok);return identifyDexieExport(parsed.root)};
 let result=recognize(source);assert.equal(result.kind,"dexie");
 assert.equal(result.database.name,"Fixture Å");assert.equal(result.database.version,"1.25");assert.deepEqual(result.database.stores.map(s=>s.name),["__proto__","constructor","empty"]);
 assert.equal(result.database.stores[0].declaredRows,"25");assert.equal(result.database.stores[0].records.length,23);
 assert.equal(result.database.stores[1].records[0].children[0].text,"90071992547409931234");assert.equal({}.custom,undefined);
 assert.equal(recognize('{"hello":"world"}').kind,"unknown");
 for(const bad of [
  source.replace('"formatVersion":1','"formatVersion":2'),
  source.replace('"formatVersion":1','"formatVersion":1,"formatVersion":1'),
  source.replace('"databaseName":"Fixture Å"','"databaseName":4'),
  source.replace('"rowCount":25','"rowCount":-1'),
  source.replace('"databaseVersion":1.25','"databaseVersion":0'),
  source.replace('"tableName":"empty"','"tableName":"missing"'),
  source.replace('"tableName":"empty"','"tableName":"constructor"'),
  source.replace('"inbound":true','"inbound":"true"'),
  source.replace('"rows":[]','"rows":{}')
 ])assert.equal(recognize(bad).kind,"invalid");
 const make=(count,rows)=>JSON.stringify({formatName:"dexie",formatVersion:1,data:{databaseName:"fixture",databaseVersion:1,tables:Array.from({length:count},(_,i)=>({name:String(i),schema:"",rowCount:rows.length})),data:Array.from({length:count},(_,i)=>({tableName:String(i),inbound:true,rows}))}});
 assert.equal(recognize(make(DEXIE_MAX_STORES+1,[])).kind,"limit");
 assert.equal(recognize(make(1,Array(DEXIE_MAX_RECORDS+1).fill(0))).kind,"limit");
 assert.equal(recognize(make(0,[])).kind,"dexie");
 const React=require("react"),{createRoot}=require("react-dom/client"),{act}=React,{QuickLook}=require(join(temp,"QuickLook.cjs"));
 const root=createRoot(document.body.appendChild(document.createElement("div")));
 const pause=()=>new Promise(r=>setTimeout(r,25));
 const wrapper=(path)=>React.createElement(React.StrictMode,null,React.createElement(QuickLook,{sv:false,path,name:"fixture.json",onClose:()=>{},onNavigate:()=>{throw Error("unexpected navigation")}}));
 const q=selector=>document.querySelector(selector);const all=selector=>[...document.querySelectorAll(selector)];
 const click=async(el)=>{assert(el);await act(async()=>{el.click();await pause()});};
 const render=async path=>act(async()=>{root.render(wrapper(path));await pause()});
 const choose=async value=>act(async()=>{const sel=q("select[aria-label='Object store']");sel.value=value;sel.dispatchEvent(new win.Event("change",{bubbles:true}));await pause()});
 const button=text=>all("button").find(b=>b.textContent===text);
 await render("/fixture/dexie.json");
 assert(q(".flux-indexeddb-view"));assert(document.body.textContent.includes("Fixture Å"));assert(document.body.textContent.includes("1.25"));
 assert.equal(all(".flux-indexeddb-records > li").length,20);assert(!document.body.textContent.includes("Record-21"));
 assert(document.body.textContent.includes("90071992547409931234"));assert(document.body.textContent.includes("Åäö 🦊"));assert(document.body.textContent.includes("Declared row count differs"));
 assert(!q("img,script,iframe,a[href]"));
 await click(button("Next page"));assert.equal(all(".flux-indexeddb-records > li").length,3);assert(document.body.textContent.includes("Record-23"));
 assert(button("Next page").disabled);assert(!button("Previous page").disabled);
 await choose("1");assert(button("Previous page").disabled);assert.equal(all(".flux-indexeddb-records > li").length,2);
 assert(document.body.textContent.includes("Key:"));assert(document.body.textContent.includes("Encoded record (key not interpreted)"));assert(document.body.textContent.includes("<script>x</script>"));assert(!q("script"));
 await choose("2");assert(document.body.textContent.includes("No exported records"));
 await click(button("Tree"));assert(q(".flux-json-tree"));
 await click(button("Source"));assert.equal(q("pre").textContent,source);
 await click(button("Database"));assert(q(".flux-indexeddb-view"));
 previewSource=source.replace('"formatVersion":1','"formatVersion":2');
 await render("/fixture/unknown-version.json");assert(!q(".flux-indexeddb-view"));assert.equal(q("pre").textContent,previewSource);assert(document.body.textContent.includes("unknown or invalid"));
 previewSource='{"arbitrary":"text"}';
 await render("/fixture/generic.json");assert(q(".flux-json-tree"));assert(!button("Database"));
 previewSource='{"formatName":"dexie"';
 await render("/fixture/invalid.json");assert.equal(q("pre").textContent,previewSource);
 assert.deepEqual(forbidden,[]);assert(calls.every(c=>["quick_look","cancel_preview"].includes(c.cmd)));
 await act(async()=>root.unmount());
 console.log("PASS recognized Dexie v1 envelope, opaque encoded records, exact numeric and Unicode, limits/malformed/unknown fallback, actual React paging/store/tree/source, no IndexedDB/network/active HTML");
}finally{rmSync(temp,{recursive:true,force:true});await win.happyDOM.close();}
