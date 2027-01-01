import {useEffect,useMemo,useRef,useState} from "react";
import type {InputSummary} from "../types";
import {Icon} from "./Icon";
import {batchRenamePlan,defaultRenameOptions,type RenameOptions} from "./batchRename";
export function BatchRenameDialog({sv,rows,onClose,onDone}:{sv:boolean;rows:InputSummary[];onClose:()=>void;onDone:()=>void}){
 const ref=useRef<HTMLDialogElement>(null);const active=useRef(false);
 const [options,setOptions]=useState(()=>defaultRenameOptions(new Date().toISOString().slice(0,10)));
 const [busy,setBusy]=useState(false);const [error,setError]=useState("");
 const plan=useMemo(()=>batchRenamePlan(rows,options),[rows,options]);
 const edit=<K extends keyof RenameOptions>(key:K,value:RenameOptions[K])=>{if(active.current)return;setOptions(old=>({...old,[key]:value}));setError("")};
 const numeric=(value:string,min:number,max:number)=>Math.max(min,Math.min(max,Math.floor(Number(value)||0)));
 useEffect(()=>{const dialog=ref.current!;dialog.showModal();return()=>dialog.close();},[]);
 useEffect(()=>{const back=(event:Event)=>{event.preventDefault();event.stopImmediatePropagation();if(!busy)onClose();};window.addEventListener("fluxzip:fileBack",back,true);return()=>window.removeEventListener("fluxzip:fileBack",back,true);},[busy,onClose]);
 async function apply(){
   if(!plan.valid||active.current)return;
   active.current=true;setBusy(true);setError("");
   const changes=plan.changes.map(c=>[c.entry.path,c.after]);
   try{const {invoke}=await import("@tauri-apps/api/core");await invoke("batch_rename_files",{changes});onDone();}
   catch(e){setError((e as {message?:string}).message??String(e))}
   finally{active.current=false;setBusy(false)}
 }
 const invalid=plan.reason==="duplicate-name"?(sv?"Två eller fler mål får samma namn (även vid skiftlägesokänsligt filsystem).":"Two or more targets have the same name, including case-insensitive filesystems."):
   plan.reason==="invalid-name"?(sv?"Minst ett målnamn är ogiltigt på ett vanligt filsystem.":"At least one destination name is invalid on common filesystems."):"";
 return <dialog ref={ref} className="workflow-dialog native-batch-rename" aria-label={sv?"Byt namn på flera filer":"Batch rename"} onCancel={e=>{e.preventDefault();e.stopPropagation();if(!busy)onClose();}}>
  <header className="file-head"><h2>{sv?"Byt namn på flera filer":"Batch rename"}</h2><button className="icon-btn" disabled={busy} onClick={onClose} aria-label={sv?"Stäng":"Close"}><Icon name="x"/></button></header>
  <div className="batch-fields">
   <label>{sv?"Sök (exakt text)":"Find (literal text)"}<input className="text-input" maxLength={255} disabled={busy} value={options.find} onChange={e=>edit("find",e.target.value)}/></label>
   <label>{sv?"Ersätt med":"Replace with"}<input className="text-input" maxLength={255} disabled={busy||!options.find} value={options.replace} onChange={e=>edit("replace",e.target.value)}/></label>
   <label>{sv?"Prefix":"Prefix"}<input className="text-input" maxLength={255} disabled={busy} value={options.prefix} onChange={e=>edit("prefix",e.target.value)}/></label>
   <label>{sv?"Suffix":"Suffix"}<input className="text-input" maxLength={255} disabled={busy} value={options.suffix} onChange={e=>edit("suffix",e.target.value)}/></label>
   <label>{sv?"Skiftläge":"Letter case"}<select className="text-input" disabled={busy} value={options.letterCase} onChange={e=>edit("letterCase",e.target.value as RenameOptions["letterCase"])}><option value="none">{sv?"Oförändrat":"Unchanged"}</option><option value="lower">{sv?"Små bokstäver":"Lowercase"}</option><option value="upper">{sv?"Stora bokstäver":"Uppercase"}</option></select></label>
   <label className="batch-option"><input type="checkbox" disabled={busy} checked={options.keepExtension} onChange={e=>edit("keepExtension",e.target.checked)}/>{sv?"Behåll filändelser":"Keep file extensions"}</label>
   <label className="batch-option"><input type="checkbox" disabled={busy} checked={options.numbered} onChange={e=>edit("numbered",e.target.checked)}/>{sv?"Numrering":"Numbering"}</label>
   <label className="batch-option"><input type="checkbox" disabled={busy} checked={options.addDate} onChange={e=>edit("addDate",e.target.checked)}/>{sv?"Datum":"Date"} ({options.date})</label>
   {options.numbered&&<><label>{sv?"Börja på":"Start at"}<input type="number" min={0} max={999999} className="text-input" disabled={busy} value={options.start} onChange={e=>edit("start",numeric(e.target.value,0,999999))}/></label>
   <label>{sv?"Minsta antal siffror":"Minimum digits"}<input type="number" min={1} max={8} disabled={busy} className="text-input" value={options.digits} onChange={e=>edit("digits",numeric(e.target.value,1,8))}/></label></>}
  </div>
  <small>{sv?"Ordning: ersätt text, prefix/suffix, skiftläge, datum, nummer. Befintliga namn kontrolleras av filsystemet innan ändringar.":"Order: replace text, prefix/suffix, letter case, date, number. Existing names are checked by the filesystem before changes."}</small>
  <div className="batch-preview"><div className="batch-preview-head"><span>{sv?"Före":"Before"}</span><span>{sv?"Efter":"After"}</span></div>{plan.changes.map(c=><div key={c.entry.path}><span>{c.entry.name}</span><span className={!c.valid?"error-text":undefined}>{c.after}</span></div>)}</div>
  {invalid&&<p role="status" className="error-text">{invalid}</p>}
  {error&&<p role="alert" className="error-text">{error}</p>}
  {busy&&<progress/>}
  <footer className="op-actions"><button className="btn ghost" disabled={busy} onClick={onClose}>{sv?"Avbryt":"Cancel"}</button><button className="btn primary" disabled={!plan.valid||busy} onClick={()=>void apply()}>{sv?"Byt namn":"Rename"} ({plan.changes.length})</button></footer>
 </dialog>;
}
