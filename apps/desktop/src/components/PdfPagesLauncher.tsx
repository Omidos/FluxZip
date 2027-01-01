import {useEffect,useRef,useState} from "react";
import {isTauri} from "../api";
type Invoke=typeof import("@tauri-apps/api/core").invoke;
type Operation={id:string;cancelled:boolean;invoke?:Invoke};
function sendCancel(op:Operation){op.cancelled=true;return op.invoke?.<boolean>("cancel_pdf_pages",{id:op.id})}
export function PdfPagesLauncher({sv,disabled,os}:{sv:boolean;disabled:boolean;os?:string}){
 const [available,setAvailable]=useState(false),[open,setOpen]=useState(false);
 useEffect(()=>{
  let active=true;setAvailable(false);setOpen(false);
  if(isTauri()&&os==="linux")void import("@tauri-apps/api/core").then(({invoke})=>active?invoke<boolean>("pdf_page_worker_available"):false).then(ok=>{if(active)setAvailable(ok===true)}).catch(()=>{});
  return()=>{active=false};
 },[os]);
 if(!available||!isTauri()||os!=="linux")return null;
 return <><button type="button" className="nav-tab" disabled={disabled} onClick={()=>setOpen(true)}>{sv?"PDF-sidor":"PDF pages"}</button>{open&&<PdfPagesDialog sv={sv} close={()=>setOpen(false)}/>}</>;
}
function PdfPagesDialog({sv,close}:{sv:boolean;close:()=>void}){
 const [ranges,setRanges]=useState<string[]>([""]),[busy,setBusy]=useState(false),[message,setMessage]=useState(""),[failed,setFailed]=useState(false);
 const mounted=useRef(false),active=useRef<Operation|null>(null);
 const say=(en:string,se:string)=>sv?se:en;
 useEffect(()=>{mounted.current=true;return()=>{mounted.current=false;const op=active.current;if(op){active.current=null;void sendCancel(op)?.catch(()=>{})}}},[]);
 async function run(){
  if(active.current)return;
  if(typeof crypto.randomUUID!=="function"){setFailed(true);setMessage(say("Secure request ID unavailable.","Säkert ärende-ID saknas."));return}
  const op:Operation={id:crypto.randomUUID(),cancelled:false};active.current=op;setBusy(true);setFailed(false);
  setMessage(say("Choose each PDF in the displayed order, then a new destination in native dialogs.","Välj varje PDF i visad ordning och därefter ett nytt mål i systemdialogerna."));
  const current=()=>mounted.current&&active.current===op;
  try{
   const {invoke}=await import("@tauri-apps/api/core");if(!current()||op.cancelled)return;op.invoke=invoke;
   const result=await invoke<{directorySynced:boolean}|null>("run_pdf_pages",{id:op.id,rangeSpecs:ranges,swedish:sv});
   if(!current())return;
   setMessage(result===null?say("Selection cancelled.","Valet avbröts."):result.directorySynced?say("Verified new PDF saved; originals preserved.","Verifierad ny PDF sparad; original bevarade."):say("Verified PDF saved; directory durability could not be confirmed.","Verifierad PDF sparad; mappens beständighet kunde inte bekräftas."));
  }catch(e){
   if(!current())return;const code=typeof e==="object"&&e!==null&&"code"in e?String(e.code):"";setFailed(true);
   setMessage(code==="cancelled"?say("Cancelled.","Avbruten."):code==="already_exists"?say("Choose a new PDF name.","Välj ett nytt PDF-namn."):code==="state_error"?say("Output published; completion state not confirmed.","Fil publicerad; slutstatus kunde inte bekräftas."):say("Could not complete safely. Check ranges, size, local destination, supported PDF format and sandbox.","Kunde inte slutföra säkert. Kontrollera sidintervall, storlek, lokalt mål, PDF-format och isolering."));
  }finally{if(current()){active.current=null;setBusy(false)}}
 }
 async function cancel(){
  const op=active.current;if(!op)return;const current=()=>mounted.current&&active.current===op;
  try{const request=sendCancel(op);if(!request){if(current())setMessage(say("Cancelled before starting.","Avbruten före start."));return}
   const ok=await request;if(current())setMessage(ok?say("Cancellation requested. Close any native picker.","Avbrott begärt. Stäng eventuell systemdialog."):say("Cancellation requested before start or after completion. Check final result.","Avbrott begärt före start eller efter slutförande. Kontrollera slutstatus."));
  }catch{if(current())setMessage(say("Cancellation not accepted; output may be committing.","Avbrott ej godkänt; filen kan vara på väg att publiceras."))}
 }
 return <dialog className="file-dialog" aria-label={say("PDF pages","PDF-sidor")} ref={el=>{if(el&&!el.open)el.showModal()}} onCancel={e=>{e.preventDefault();if(busy)void cancel();else close()}}>
  <header><h2>{say("Combine or extract PDF pages","Kombinera eller extrahera PDF-sidor")}</h2><button className="btn ghost" type="button" disabled={busy} onClick={close}>{say("Close","Stäng")}</button></header>
  <p>{say("Limited Linux pilot: one new PDF, up to 8 MiB total and 256 pages. Unencrypted ordinary PDFs only. Forms, annotations, links and metadata may be omitted. Not redaction.","Begränsad Linuxpilot: en ny PDF, max 8 MiB totalt och 256 sidor. Endast vanliga okrypterade PDF-filer. Formulär, anteckningar, länkar och metadata kan utelämnas. Inte maskering.")}</p>
  <label>{say("Number of source PDFs","Antal PDF-filer")} <select value={ranges.length} disabled={busy} onChange={e=>setRanges(old=>Array.from({length:Number(e.target.value)},(_,i)=>old[i]??""))}>{Array.from({length:8},(_,i)=><option key={i} value={i+1}>{i+1}</option>)}</select></label>
  <p>{say("Enter pages for each file, e.g. 3,1-2,5. Leave blank for all. Files are selected in order next.","Ange sidor för varje fil, t.ex. 3,1-2,5. Tomt = alla. Du väljer filerna i ordning nästa steg.")}</p>
  {ranges.map((range,i)=><label key={i}>{say("File","Fil")} {i+1} {say("pages","sidor")}<input type="text" maxLength={1024} value={range} disabled={busy} placeholder={say("All","Alla")} onChange={e=>setRanges(old=>old.map((v,j)=>j===i?e.target.value:v))}/></label>)}
  <div className="clean-disk-actions"><button type="button" className="btn primary" disabled={busy} onClick={()=>void run()}>{say("Choose files and save","Välj filer och spara")}</button>{busy&&<button type="button" className="btn ghost" onClick={()=>void cancel()}>{say("Cancel","Avbryt")}</button>}</div>
  {busy&&<progress aria-label={say("Working","Arbetar")}/>}
  {message&&<p role={failed?"alert":"status"}>{message}</p>}
 </dialog>;
}
