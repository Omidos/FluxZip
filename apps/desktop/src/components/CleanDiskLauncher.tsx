import { useState } from "react";
import { isTauri } from "../api";
import "./cleanDisk.css";
import {CleanWebDialog} from "./CleanWebDialog";
import {useNativeScanSelection} from "./useNativeScanSelection";

type Root = {label:string;path:string;requiresSubfolder:boolean};
type Candidate = {relativePath:string;category:string;ageDays:number;logicalBytes:string};
type Report = {
  scope:string;candidates:Candidate[];logicalCandidateBytes:string;examined:number;
  skipped:{protected:number;recent:number;otherType:number;linksOrMounts:number;inaccessibleOrChanged:number;unknown:number};
  partial:boolean;cancelled:boolean;limitReason:string|null;deletionSupported:false;
};

function size(value:bigint):string {
  const magnitude=value>=1073741824n?1073741824n:value>=1048576n?1048576n:value>=1024n?1024n:1n;
  const unit=magnitude===1073741824n?"GiB":magnitude===1048576n?"MiB":magnitude===1024n?"KiB":"B";
  return magnitude===1n?`${value} ${unit}`:`${value/magnitude}.${value%magnitude*10n/magnitude} ${unit}`;
}

export function CleanDiskLauncher({sv,disabled,os}:{sv:boolean;disabled:boolean;os?:string}){
  const [open,setOpen]=useState<"disk"|"web"|null>(null);
  return <><button type="button" className="nav-tab" disabled={disabled} onClick={()=>setOpen("disk")} title={sv?"Verktyg – CleanDisk och Clean Web":"Tools – CleanDisk and Clean Web"}>{sv?"Verktyg":"Tools"}</button>
    {open==="disk"&&<CleanDiskDialog sv={sv} supported={isTauri()&&os==="linux"} close={()=>setOpen(null)} web={()=>setOpen("web")}/>}
    {open==="web"&&<CleanWebDialog sv={sv} os={os} close={()=>setOpen(null)} back={()=>setOpen("disk")}/>}</>;
}

function CleanDiskDialog({sv,supported,close,web}:{sv:boolean;supported:boolean;close:()=>void;web:()=>void}){
  const [roots,setRoots]=useState<Root[]>([]);
  const [rootLoaded,setRootLoaded]=useState(false);
  const [chosen,setChosen]=useState("");
  const [report,setReport]=useState<Report|null>(null);
  const [excluded,setExcluded]=useState<string[]>([]);
  const [busy,setBusy]=useState<string|null>(null);
  const [message,setMessage]=useState("");
  const [error,setError]=useState("");
  const [choosing,setChoosing]=useState(false);
  const resetSelection=()=>{setChosen("");setReport(null);setExcluded([]);setMessage("");setError(sv?"Valet har upphört. Välj mappen på nytt.":"Selection expired or was interrupted. Choose the folder again.")};
  const consent=useNativeScanSelection("clean_disk",resetSelection);
  const supportedRoot=supported&&rootLoaded;
  const label=(kind:string)=>kind==="app-cache"?(sv?"FluxFiles cache":"FluxFiles cache"):kind==="app-log"?(sv?"FluxFiles loggar":"FluxFiles logs"):kind==="cache"?"Cache":kind==="log"?(sv?"Logg":"Log"):"Temp";
  const getRoots=async()=>{
    if(!supported||rootLoaded)return;
    try{
      const {invoke}=await import("@tauri-apps/api/core");
      setRoots(await invoke<Root[]>("clean_disk_roots"));setRootLoaded(true);
    }catch{setError(sv?"Kunde inte läsa godkända platser.":"Could not resolve approved locations.")}
  };
  const choose=async()=>{
    setChoosing(true);setError("");setMessage("");
    try {
      const {invoke}=await import("@tauri-apps/api/core");
      const current=await consent.get();
      setChosen("");
      const path=await invoke<string|null>("pick_clean_disk_folder",{token:current,slot:0});
      if(consent.isCurrent(current)&&path){setChosen(path);setReport(null);setExcluded([])}
    }
    catch {consent.invalidate();if(consent.isLive())resetSelection()}
    finally{setChoosing(false)}
  };
  const start=async()=>{
    if(!supportedRoot||!chosen||busy)return;
    const grant=consent.take();if(!grant)return;setChosen("");
    setError("");setReport(null);setMessage("");setExcluded([]);
    const id=typeof crypto.randomUUID==="function"?crypto.randomUUID():Date.now().toString(36)+Math.random().toString(36).slice(2);
    setBusy(id);
    try {
      const {invoke}=await import("@tauri-apps/api/core");
      const value=await invoke<Report>("scan_clean_disk",{scanId:id,token:grant});
      setReport(value);
      setMessage(value.cancelled?(sv?"Analysen avbruten. Visat resultat är ofullständigt.":"Analysis cancelled. The preview is incomplete."):"");
    } catch (e) {
      // The native analyzer returns no private file names in its diagnostics.
      setError((sv?"Analysen kunde inte genomföras: ":"Analysis could not finish: ")+String(e));
    } finally {setBusy(null);consent.revoke(grant)}
  };
  const cancel=async()=>{
    if(!busy)return;
    try {
      const {invoke}=await import("@tauri-apps/api/core");
      const accepted=await invoke<boolean>("cancel_clean_disk_scan",{scanId:busy});
      setMessage(accepted?(sv?"Avbryter…":"Cancelling…"):(sv?"Analysen avslutas eller har inte startat ännu.":"Analysis is finishing or has not started yet."));
    }catch{setMessage(sv?"Avbrott kunde inte bekräftas.":"Cancellation could not be confirmed.")}
  };
  const selected=report?.candidates.filter(c=>!excluded.includes(c.relativePath))??[];
  const bytes=selected.reduce((total,row)=>total+BigInt(row.logicalBytes),0n);
  return <dialog className="file-dialog clean-disk-dialog" aria-label="CleanDisk"
    ref={el=>{if(el&&!el.open){el.showModal();void getRoots()}}}
    onCancel={e=>{e.preventDefault();if(busy)void cancel();else if(!choosing)close()}}>
    <header className="clean-disk-heading"><h2>CleanDisk</h2><div className="clean-disk-actions"><button className="btn ghost" type="button" disabled={!!busy||choosing} onClick={web}>Clean Web</button><button className="btn ghost" type="button" disabled={!!busy||choosing} onClick={close}>{sv?"Stäng":"Close"}</button></div></header>
    <p>{sv?"Skrivskyddad analys av en vald lokal mapp. Efter separat godkännande läses filnamn och metadata; åtkomsttid kan ändras. Avbrott sker mellan operationer. Inga filer raderas, öppnas för innehåll eller laddas upp.":"Read-only analysis of a selected local folder. After separate authorization, filenames and metadata are read; access time may change. Cancellation is cooperative. No files are deleted, opened for content, or uploaded."}</p>
    {!supported&&<p role="status">{sv?"Säker analys finns för närvarande endast i Linux. På den här plattformen är analys och rensning avstängda.":"Safe analysis is currently available only on Linux. Analysis and cleanup are disabled on this platform."}</p>}
    {supported&&<><details open={!chosen}><summary>{sv?"Godkända platser":"Approved locations"}</summary><ul className="clean-disk-roots">
      {roots.map((root,i)=><li key={i}><strong>{label(root.label)}</strong> {root.requiresSubfolder&&(sv?"(en egen undermapp)":"(your own subfolder)")} <code>{root.path}</code></li>)}
      {!rootLoaded&&<li>{sv?"Läser platser…":"Resolving locations…"}</li>}
    </ul></details>
    <div className="clean-disk-actions">
      <button type="button" className="btn secondary" disabled={!!busy||choosing||!rootLoaded} onClick={()=>void choose()}>{sv?"Välj mapp":"Choose folder"}</button>
      <button type="button" className="btn primary" disabled={!chosen||!!busy||choosing||!rootLoaded} onClick={()=>void start()}>{sv?"Analysera":"Analyze"}</button>
      {busy&&<button type="button" className="btn ghost" onClick={()=>void cancel()}>{sv?"Avbryt analys":"Cancel analysis"}</button>}
    </div>
    {chosen&&<p className="clean-disk-path"><code>{chosen}</code></p>}
    {busy&&<progress aria-label={sv?"Analyserar mapp":"Analyzing folder"}/>}
    </>}
    {message&&<p role="status">{message}</p>}
    {error&&<p role="alert" className="error-text">{error}</p>}
    {report&&<>
      {report.partial&&<p role="status"><strong>{sv?"Ofullständig analys":"Incomplete analysis"}</strong> · {report.limitReason??""}</p>}
      <div className="clean-disk-summary"><div><strong>{selected.length}</strong><span>{sv?"valda granskningskandidater":"selected review candidates"}</span></div><div><strong>{size(bytes)}</strong><span>{sv?"logisk filstorlek (inte bekräftat frigörbart)":"logical size (not confirmed reclaimable)"}</span></div></div>
      <p className="clean-disk-skipped">{sv?"Kontrollerade objekt":"Items examined"}: {report.examined} · {sv?"Skyddade":"Protected"}: {report.skipped.protected} · {sv?"Nyliga":"Recent"}: {report.skipped.recent} · {sv?"Länkar/monteringar":"Links/mounts"}: {report.skipped.linksOrMounts} · {sv?"Ej åtkomliga/ändrade":"Inaccessible/changed"}: {report.skipped.inaccessibleOrChanged} · {sv?"Oklassificerade":"Unclassified"}: {report.skipped.unknown+report.skipped.otherType}</p>
      {report.candidates.length>0?<div className="clean-disk-results" role="group" aria-label={sv?"Granskningskandidater":"Review candidates"}>{report.candidates.map(c=><label key={c.relativePath} className="clean-disk-row">
        <input type="checkbox" checked={!excluded.includes(c.relativePath)} onChange={()=>setExcluded(old=>old.includes(c.relativePath)?old.filter(x=>x!==c.relativePath):[...old,c.relativePath])}/>
        <span><strong>{c.relativePath}</strong><small>{label(c.category)} · {c.ageDays} {sv?"dagar":"days"}</small></span><span>{size(BigInt(c.logicalBytes))}</span>
      </label>)}</div>:<p>{sv?"Inga granskningskandidater hittades.":"No review candidates found."}</p>}
      <p>{sv?"Ålder och filnamn bevisar inte att en fil är oanvänd eller olåst. Kontrollera alltid urvalet.":"Age and filename do not prove a file is unused or unlocked. Always review the selection."}</p>
    </>}
    <label className="clean-disk-trash"><input type="checkbox" disabled checked={false}/>{sv?"Papperskorg – separat obestämt val (ännu inte tillgängligt)":"Trash – separate unchecked option (not yet available)"}</label>
    <button className="btn danger" disabled type="button">{sv?"Rensa (avstängt; 0 byte frigjorda)":"Clean (disabled; 0 bytes freed)"}</button>
  </dialog>
}
