import {useRef,useState,useSyncExternalStore} from "react";
import {formatBytes} from "../format";
import {isTerminal,type CopyPhase,type Transport} from "./copyQueue";
import {DownloadQueue} from "./downloadQueue";
import {WebDavReviewPanel} from "./WebDavReviewPanel";
import "./copyQueue.css";
const invoke:Transport=async(command,args)=>{const {invoke}=await import("@tauri-apps/api/core");return invoke(command,args)};
const queue=new DownloadQueue(invoke);
const labels:Record<CopyPhase,[string,string]>={queued:["I kö","Queued"],running:["Hämtar","Downloading"],paused:["Pausad","Paused"],verifying:["Verifierar","Verifying"],committing:["Slutför","Committing"],done:["Klar","Done"],failed:["Misslyckades","Failed"],cancelled:["Avbruten","Cancelled"]};
export function DownloadReviewPanel({sv,webdavAvailable=false}:{sv:boolean;webdavAvailable?:boolean}){
 const [expanded,setExpanded]=useState(false);const input=useRef<HTMLInputElement>(null);const state=useSyncExternalStore(queue.subscribe,queue.getState);
 const t=(s:string,e:string)=>sv?s:e;
 const message=(code:string)=>code==="busy"?t("Målet är upptaget. Starta om manuellt när det blir ledigt.","Destination busy. Retry manually when free."):code==="invalid_input"?t("Adressen eller det valda målet är inte tillåtet.","Address or selected destination not allowed."):code==="too_late"?t("Filen slutförs; avbrott är för sent.","Publishing file; cancellation is too late."):code==="cancelled"?t("Avbruten.","Cancelled."):t("Åtgärden kunde inte genomföras säkert.","Operation could not complete safely.");
 const active=state.rows.filter(r=>!isTerminal(r.snapshot.phase)).length;
 const pick=()=>{if(!input.current)return;const url=input.current.value;input.current.value="";void queue.pick(url)};
 return <section className="copy-queue" aria-label={t("HTTPS-hämtning, testläge","HTTPS download review mode")}>
  <button className="copy-queue-toggle" type="button" aria-expanded={expanded} onClick={()=>setExpanded(v=>!v)}>{t("HTTPS-hämtningar (testläge)","HTTPS downloads (review mode)")} · {state.recovery==="ready"?active:state.recovery==="pending"?t("Kontrollerar status","Checking status"):t("Status okänd","Status unknown")}</button>
  {expanded&&<div className="copy-queue-body">
   <small>{t("En offentlig HTTPS-adress, utan inloggning, frågeparametrar eller omdirigeringar. Välj ett nytt filnamn i systemdialogen och bekräfta; starta sedan manuellt. Inga filer öppnas. Befintliga filer ersätts aldrig.","One public HTTPS address, no login, query or redirects. Choose a new filename in the native dialog and confirm, then start manually. Files are never launched or overwritten.")}</small>
   <div className="copy-queue-actions">
    <input type="text" inputMode="url" aria-label={t("HTTPS-adress","HTTPS address")} autoComplete="off" autoCapitalize="none" spellCheck={false} maxLength={2048} ref={input} placeholder="https://…" disabled={state.selecting||state.rows.length>=12}/>
    <button type="button" disabled={state.selecting||state.rows.length>=12} onClick={pick}>{t("Välj mål…","Choose destination…")}</button>
    <button type="button" onClick={()=>void queue.refresh()}>{t("Uppdatera","Refresh")}</button>
   </div>
   {webdavAvailable&&<WebDavReviewPanel sv={sv} disabled={state.selecting||state.rows.length>=12} transport={invoke} pick={(session,entry)=>queue.pickWebdav(session,entry)}/>}
   {state.recovery==="unavailable"&&<p role="alert">{t("Kunde inte återställa jobbstatus. Uppdatera för att försöka igen.","Job recovery unavailable. Refresh to retry.")}</p>}
   {state.problem&&<p role="alert">{message(state.problem)}</p>}
   {state.selecting&&<p role="status">{t("Väntar på ditt val…","Waiting for your confirmation…")}</p>}
   {state.rows.map(row=>{const {id,phase,bytes,total}=row.snapshot;const final=isTerminal(phase);const locked=row.unknown||row.pending!==null;
    const verified=row.receipt&&phase==="done"&&row.receipt.bytes===bytes;
    return <article className="copy-queue-row" key={id}><div className="copy-queue-summary">
     <strong>{t("Hämtning","Download")} #{row.number}</strong><span>{row.unknown?t("Status okänd","Status unknown"):labels[phase][sv?0:1]}</span><span>{formatBytes(bytes)}{total!==null?" / "+formatBytes(total):""}</span>
    </div>
    {!row.unknown&&!final&&phase!=="queued"&&<progress aria-label={t("Hämtningsförlopp","Download progress")} {...(total!==null&&total>0?{max:total,value:bytes}:{})}/>}
    <div className="copy-queue-actions">
     {phase==="queued"&&<button type="button" disabled={locked||row.starting} onClick={()=>void queue.start(id)}>{t("Starta","Start")}</button>}
     {["queued","running","verifying"].includes(phase)&&<button type="button" disabled={locked} onClick={()=>void queue.cancel(id)}>{t("Avbryt","Cancel")}</button>}
     {final&&<button type="button" disabled={locked||row.starting} onClick={()=>void queue.forget(id)}>{t("Ta bort rad","Clear row")}</button>}
     {row.absent&&row.unknown&&<button type="button" disabled={row.pending!==null||state.recovery!=="ready"} onClick={()=>queue.dismissAbsent(id)}>{t("Dölj lokal rad (status okänd)","Dismiss local row (status unknown)")}</button>}
    </div>
    {row.problem&&<small role="status">{message(row.problem)}</small>}
    {verified&&<small>{t("Lokalt SHA-256 (inte en betrodd serverkontroll):","Local SHA-256 (not a trusted server checksum):")} <code>{row.receipt!.sha256}</code>{!row.receipt!.directorySynced&&<> · {t("Mappsynk ej bekräftad.","Directory sync not confirmed.")}</>}</small>}
    </article>
   })}
  </div>}
 </section>
}
