import {useEffect,useRef,useState} from "react";
import {formatBytes} from "../format";
type Entry={path:string;name:string;parent:string;isDir:boolean;sizeBytes:number};
type Index={session:string;entries:Entry[]};
type View={name:string;imageBytes:number;index:Index};
type Preview={name:string;kind:"text"|"hex";sizeBytes:number;displayedBytes:number;text:string;truncated:boolean};
type Invoke=typeof import("@tauri-apps/api/core").invoke;
type Active={id:string;cancelled:boolean;invoke?:Invoke};
const PAGE=32,MAX_PREVIEW=4*1024*1024;
function sendCancel(op:Active){op.cancelled=true;return op.invoke?.<boolean>("cancel_selected_iso",{requestId:op.id})}
function release(session:string){void import("@tauri-apps/api/core").then(({invoke})=>invoke("close_selected_iso",{session})).catch(()=>{})}
export function IsoViewerLauncher({sv}:{sv:boolean}){const [open,setOpen]=useState(false);return <><button type="button" className="copy-queue-toggle" onClick={()=>setOpen(true)}>{sv?"Bläddra i ISO":"Browse ISO"}</button>{open&&<IsoViewer sv={sv} close={()=>setOpen(false)}/>}</>}
function IsoViewer({sv,close}:{sv:boolean;close:()=>void}){
 const t=(s:string,e:string)=>sv?s:e;
 const [view,setView]=useState<View|null>(null),[preview,setPreview]=useState<Preview|null>(null),[page,setPage]=useState(0),[busy,setBusy]=useState(false),[message,setMessage]=useState(""),[failed,setFailed]=useState(false);
 const live=useRef(false),active=useRef<Active|null>(null),session=useRef<string|null>(null);
 useEffect(()=>{live.current=true;return()=>{live.current=false;const op=active.current;if(op){active.current=null;void sendCancel(op)?.catch(()=>{})}const selected=session.current;if(selected){session.current=null;release(selected)}}},[]);
 function begin(){if(active.current)return null;if(typeof crypto.randomUUID!=="function"){setFailed(true);setMessage(t("Säkert ärende-ID saknas.","Secure request ID unavailable."));return null}const op:Active={id:crypto.randomUUID(),cancelled:false};active.current=op;setBusy(true);setFailed(false);setMessage("");return op;}
 const current=(op:Active)=>live.current&&active.current===op;
 function finish(op:Active){if(current(op)){active.current=null;setBusy(false)}}
 function handleError(e:unknown){const code=typeof e==="object"&&e!==null&&"code"in e?String(e.code):"";setFailed(true);setMessage(code==="cancelled"?t("Avbruten.","Cancelled."):code==="archive_changed"?t("ISO-filen har ändrats eller valet gått ut. Välj den igen.","ISO changed or the selection expired. Select it again."):t("Kunde inte läsa ISO-filen säkert. Kontrollera filtyp och stöd.","Could not read the ISO safely. Check file type and supported layout."));if(code==="archive_changed"){const old=session.current;session.current=null;if(old)release(old);setView(null);setPreview(null)}}
 async function choose(){const op=begin();if(!op)return;const old=session.current;session.current=null;if(old)release(old);setView(null);setPreview(null);setPage(0);
  try{const {invoke}=await import("@tauri-apps/api/core");if(!current(op)||op.cancelled)return;op.invoke=invoke;const result=await invoke<View|null>("open_selected_iso",{requestId:op.id,swedish:sv});if(!current(op)||op.cancelled){if(result?.index.session)release(result.index.session);return}if(!result){setMessage(t("Valet avbröts.","Selection cancelled."));return}if(!/^[a-f0-9]{48}$/.test(result.index.session)){handleError({code:"archive_changed"});return}session.current=result.index.session;setView(result);}
  catch(e){if(current(op))handleError(e)}finally{finish(op)}
 }
 async function read(entry:Entry){const selected=session.current;if(!selected||entry.isDir||entry.sizeBytes>MAX_PREVIEW)return;const op=begin();if(!op)return;setPreview(null);
  try{const {invoke}=await import("@tauri-apps/api/core");if(!current(op)||op.cancelled||session.current!==selected)return;op.invoke=invoke;const result=await invoke<Preview>("preview_selected_iso",{session:selected,member:entry.path,requestId:op.id});if(current(op)&&!op.cancelled&&session.current===selected)setPreview(result);}
  catch(e){if(current(op))handleError(e)}finally{finish(op)}
 }
 async function cancel(){const op=active.current;if(!op)return;try{const request=sendCancel(op);if(!request){if(current(op))setMessage(t("Avbruten före start.","Cancelled before starting."));return}const ok=await request;if(current(op))setMessage(ok?t("Avbrott begärt. Stäng eventuell systemdialog.","Cancellation requested. Close any native picker."):t("Inväntar slutresultat.","Awaiting final result."))}catch{if(current(op))setMessage(t("Avbrott kunde inte bekräftas.","Cancellation could not be confirmed."))}}
 const pages=view?Math.max(1,Math.ceil(view.index.entries.length/PAGE)):1;
 return <dialog className="file-dialog" aria-label={t("Bläddra i ISO","Browse ISO")} ref={el=>{if(el&&!el.open)el.showModal()}} onCancel={e=>{e.preventDefault();if(busy)void cancel();else close()}}>
  <header><h2>{t("Bläddra i ISO","Browse ISO")}</h2><button className="btn ghost" disabled={busy} type="button" onClick={close}>{t("Stäng","Close")}</button></header>
  <p>{t("Linuxpilot: primär ISO9660 nivå 1, högst 4 GiB. Visa filnamn och valda filers enkla text eller hex. Ingen montering, start, extrahering, ändring eller fysisk enhet.","Linux pilot: primary ISO9660 Level-1, up to 4 GiB. View file names and selected members as plain text or hex only. No mounting, boot, extraction, writes or physical devices.")}</p>
  <button className="btn primary" type="button" disabled={busy} onClick={()=>void choose()}>{t("Välj ISO…","Choose ISO…")}</button>{busy&&<><progress aria-label={t("Läser ISO","Reading ISO")}/><button type="button" className="btn ghost" onClick={()=>void cancel()}>{t("Avbryt","Cancel")}</button></>}
  {message&&<p role={failed?"alert":"status"}>{message}</p>}
  {view&&<><div className="copy-queue-summary"><strong>{view.name}</strong><span>{formatBytes(view.imageBytes)} · {view.index.entries.length} {t("poster","entries")}</span></div>
   <div className="duplicate-list" aria-label={t("ISO-innehåll","ISO contents")}>{view.index.entries.slice(page*PAGE,(page+1)*PAGE).map(entry=><article className="copy-queue-row" key={entry.path}><code style={{overflowWrap:"anywhere"}}>{entry.path}</code><span>{entry.isDir?t("Mapp","Folder"):formatBytes(entry.sizeBytes)}</span>{!entry.isDir&&<button type="button" className="btn secondary" disabled={busy||entry.sizeBytes>MAX_PREVIEW} aria-label={`${t("Förhandsvisa","Preview")} ${entry.path}`} onClick={()=>void read(entry)}>{t("Förhandsvisa","Preview")}</button>}</article>)}</div>
   {pages>1&&<div className="copy-queue-actions"><button type="button" disabled={page===0||busy} onClick={()=>setPage(v=>v-1)}>{t("Föregående","Previous")}</button><span>{page+1}/{pages}</span><button type="button" disabled={page+1>=pages||busy} onClick={()=>setPage(v=>v+1)}>{t("Nästa","Next")}</button></div>}
   <p>{t("Förhandsvisning: filer högst 4 MiB, visar upp till 64 KiB text eller 256 byte hex.","Preview: files up to 4 MiB, displays up to 64 KiB text or 256 bytes hex.")}</p></>}
  {preview&&<section aria-label={t("Förhandsvisning","Preview")}><strong>{preview.name}</strong><p>{preview.kind==='hex'?"HEX":t("Text","Text")} · {formatBytes(preview.displayedBytes)}/{formatBytes(preview.sizeBytes)}{preview.truncated?t(" · Förkortad"," · Truncated"):""}</p><pre style={{whiteSpace:"pre-wrap",overflowWrap:"anywhere",maxHeight:"18rem",overflow:"auto"}}>{preview.text}</pre></section>}
 </dialog>
}
