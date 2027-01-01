import {useState,useSyncExternalStore} from "react";
import {formatBytes} from "../format";
import {CopyQueue,isTerminal,type CopyPhase,type Transport} from "./copyQueue";
import "./copyQueue.css";
const invoke:Transport=async(command,args)=>{
  const {invoke}=await import("@tauri-apps/api/core");
  return invoke(command,args);
};
const queue=new CopyQueue(invoke);
const labels:Record<CopyPhase,[string,string]>={queued:["I kö","Queued"],running:["Kopierar","Copying"],paused:["Pausad","Paused"],verifying:["Verifierar","Verifying"],committing:["Slutför","Committing"],done:["Klar","Done"],failed:["Misslyckades","Failed"],cancelled:["Avbruten","Cancelled"]};
export function CopyQueuePanel({sv}:{sv:boolean}){
  const [expanded,setExpanded]=useState(false);
  const state=useSyncExternalStore(queue.subscribe,queue.getState);
  const t=(s:string,e:string)=>sv?s:e;
  const active=state.rows.filter(r=>!isTerminal(r.snapshot.phase)).length;
  return <section className="copy-queue" aria-label={t("Säker kopieringskö","Safe copy queue")}>
    <button className="copy-queue-toggle" type="button" aria-expanded={expanded} onClick={()=>setExpanded(v=>!v)}>{t("Kopieringskö","Copy queue")} · {state.recovery==="ready"?(active+" "+t("aktiva/i kö","active/queued")):state.recovery==="pending"?t("Kontrollerar status","Checking status"):t("Status okänd","Status unknown")}</button>
    {expanded&&<div className="copy-queue-body">
      <div className="copy-queue-actions">
        <button type="button" disabled={state.selecting||state.rows.length>=12} onClick={()=>void queue.pick("file")}>{t("Kopiera fil…","Copy file…")}</button>
        <button type="button" disabled={state.selecting||state.rows.length>=12} onClick={()=>void queue.pick("folder")}>{t("Kopiera mapp…","Copy folder…")}</button>
        <button type="button" onClick={()=>void queue.refresh()}>{t("Uppdatera","Refresh")}</button>
      </div>
      <small>{t("Välj källa och mål i systemets dialog. Befintliga filer ersätts aldrig.","Select source and destination in the system dialog. Existing files are never replaced.")}</small>
      {state.recovery==="unavailable"&&<p role="alert">{t("Kunde inte återställa jobbstatus. Uppdatera för att försöka igen.","Job recovery unavailable. Refresh to retry.")}</p>}
      {state.error&&<p role="alert">{state.error}</p>}
      {state.selecting&&<p role="status">{t("Väntar på ditt val…","Waiting for your selection…")}</p>}
      {state.rows.length>=12&&<p>{t("Ta bort avslutade jobb för att lägga till fler.","Clear finished jobs before adding more.")}</p>}
      {state.rows.map(row=>{
        const {id,phase,bytes,total}=row.snapshot;
        const final=isTerminal(phase);
        const disabled=row.unknown||row.pending!==null;
        return <article className="copy-queue-row" key={id}>
          <div className="copy-queue-summary">
            <strong>{row.kind==="file"?t("Fil","File"):row.kind==="folder"?t("Mapp","Folder"):t("Kopiering","Copy")} #{row.number}</strong>
            <span>{row.unknown?t("Status okänd","Status unknown"):labels[phase][sv?0:1]}</span>
            <span>{formatBytes(bytes)}{total!==null?" / "+formatBytes(total):""}</span>
          </div>
          {!row.unknown&&!final&&phase!=="queued"&&<progress aria-label={t("Kopieringsförlopp","Copy progress")} {...(total!==null&&total>0?{max:total,value:bytes}:{})}/>}
          <div className="copy-queue-actions">
            {phase==="queued"&&<button type="button" disabled={disabled||queue.isStarting(id)} onClick={()=>void queue.start(id)}>{t("Starta","Start")}</button>}
            {phase==="running"&&<button type="button" disabled={disabled} onClick={()=>void queue.action(id,"pause")}>{t("Pausa","Pause")}</button>}
            {phase==="paused"&&<button type="button" disabled={disabled} onClick={()=>void queue.action(id,"resume")}>{t("Fortsätt","Resume")}</button>}
            {["queued","running","paused","verifying"].includes(phase)&&<button type="button" disabled={disabled} onClick={()=>void queue.action(id,"cancel")}>{t("Avbryt","Cancel")}</button>}
            {final&&<button type="button" disabled={disabled} onClick={()=>void queue.action(id,"forget")}>{t("Ta bort rad","Clear row")}</button>}
            {row.absent&&row.unknown&&<button type="button" disabled={row.pending!==null||state.recovery!=="ready"} onClick={()=>queue.dismissAbsent(id)}>{t("Dölj lokal rad (status okänd)","Dismiss local row (status unknown)")}</button>}
          </div>
          {row.error&&<small role="status">{row.error}</small>}
        </article>;
      })}
    </div>}
  </section>;
}
