import {useEffect,useMemo,useRef,useState} from "react";
import type {InputSummary} from "../types";
import {Icon} from "./Icon";
export function BatchRenameDialog({sv,rows,onClose,onDone}:{sv:boolean;rows:InputSummary[];onClose:()=>void;onDone:()=>void}){
 const ref=useRef<HTMLDialogElement>(null);
 const [prefix,setPrefix]=useState("");const [suffix,setSuffix]=useState("");
 const [numbered,setNumbered]=useState(false);const [start,setStart]=useState(1);
 const [addDate,setAddDate]=useState(false);const [busy,setBusy]=useState(false);const [error,setError]=useState("");
 const date=new Date().toISOString().slice(0,10);
 const changes=useMemo(()=>rows.map((entry,i)=>{
   const dot=entry.isDir?-1:entry.name.lastIndexOf(".");
   const stem=dot>0?entry.name.slice(0,dot):entry.name,ext=dot>0?entry.name.slice(dot):"";
   const after=prefix+stem+suffix+(addDate?"-"+date:"")+(numbered?"-"+String(start+i).padStart(3,"0"):"")+ext;
   return {entry,after};
 }),[rows,prefix,suffix,addDate,date,numbered,start]);
 const valid=changes.length>1&&changes.some(c=>c.entry.name!==c.after)&&changes.every(c=>c.after.trim()&&!/[\\/\0:]/.test(c.after)&&!/[. ]$/.test(c.after)&&c.after!=="."&&c.after!=="..")&&new Set(changes.map(c=>c.after.toLocaleLowerCase())).size===changes.length;
 useEffect(()=>{const dialog=ref.current!;dialog.showModal();return()=>dialog.close();},[]);
 useEffect(()=>{const back=(event:Event)=>{event.preventDefault();event.stopImmediatePropagation();if(!busy)onClose();};window.addEventListener("fluxzip:fileBack",back,true);return()=>window.removeEventListener("fluxzip:fileBack",back,true);},[busy,onClose]);
 async function apply(){if(!valid||busy)return;setBusy(true);setError("");try{const {invoke}=await import("@tauri-apps/api/core");await invoke("batch_rename_files",{changes:changes.map(c=>[c.entry.path,c.after])});onDone();}catch(e){setError((e as {message?:string}).message??String(e));}finally{setBusy(false);}}
 return <dialog ref={ref} className="workflow-dialog native-batch-rename" aria-label={sv?"Byt namn på flera filer":"Batch rename"} onCancel={e=>{e.preventDefault();e.stopPropagation();if(!busy)onClose();}}>
  <header className="file-head"><h2>{sv?"Byt namn på flera filer":"Batch rename"}</h2><button className="icon-btn" disabled={busy} onClick={onClose} aria-label={sv?"Stäng":"Close"}><Icon name="x"/></button></header>
  <div className="batch-fields">
   <label>{sv?"Prefix":"Prefix"}<input className="text-input" value={prefix} onChange={e=>setPrefix(e.target.value)}/></label>
   <label>{sv?"Suffix":"Suffix"}<input className="text-input" value={suffix} onChange={e=>setSuffix(e.target.value)}/></label>
   <label className="batch-option"><input type="checkbox" checked={numbered} onChange={e=>setNumbered(e.target.checked)}/>{sv?"Numrering (001)":"Numbering (001)"}</label>
   {numbered&&<label>{sv?"Börja på":"Start at"}<input type="number" min={0} max={999999} className="text-input" value={start} onChange={e=>setStart(Math.max(0,Math.min(999999,Math.floor(Number(e.target.value)||0))))}/></label>}
   <label className="batch-option"><input type="checkbox" checked={addDate} onChange={e=>setAddDate(e.target.checked)}/>{sv?"Datum":"Date"} ({date})</label>
  </div>
  <div className="batch-preview"><div className="batch-preview-head"><span>{sv?"Före":"Before"}</span><span>{sv?"Efter":"After"}</span></div>{changes.map(c=><div key={c.entry.path}><span>{c.entry.name}</span><span>{c.after}</span></div>)}</div>
  {error&&<p role="alert" className="error-text">{error}</p>}
  {busy&&<progress/>}
  <footer className="op-actions"><button className="btn ghost" disabled={busy} onClick={onClose}>{sv?"Avbryt":"Cancel"}</button><button className="btn primary" disabled={!valid||busy} onClick={()=>void apply()}>{sv?"Byt namn":"Rename"} ({changes.length})</button></footer>
 </dialog>;
}
