import { useState } from "react";
import { isTauri } from "../api";
import "./duplicateFinder.css";
import {useNativeScanSelection} from "./useNativeScanSelection";

type Matched = {root:number;relativePath:string};
type Group = {logicalBytesEach:string;files:Matched[]};
type Result = {
  roots:string[];indexed:number;bytesRead:string;examined:number;
  groups:Group[];comparison:{relativePath:string;status:string}[];
  skipped:{protected:number;linksOrMounts:number;changedOrUnreadable:number;other:number};
  partial:boolean;cancelled:boolean;reason:string|null;deletionSupported:false;
};

function size(value:string|bigint):string{
  const bytes=typeof value==="bigint"?value:BigInt(value);
  const magnitude=bytes>=1073741824n?1073741824n:bytes>=1048576n?1048576n:bytes>=1024n?1024n:1n;
  const unit=magnitude===1073741824n?"GiB":magnitude===1048576n?"MiB":magnitude===1024n?"KiB":"B";
  return magnitude===1n?`${bytes} ${unit}`:`${bytes/magnitude}.${bytes%magnitude*10n/magnitude} ${unit}`;
}

export function DuplicateFinderLauncher({sv,disabled,os}:{sv:boolean;disabled:boolean;os?:string}){
  const [open,setOpen]=useState(false);
  return <><button type="button" className="nav-tab" disabled={disabled} onClick={()=>setOpen(true)} title={sv?"Dubbletter och jämförelse":"Duplicates and comparison"}>{sv?"Jämför":"Compare"}</button>
    {open&&<Finder sv={sv} supported={isTauri()&&os==="linux"} close={()=>setOpen(false)}/>}</>;
}
function Finder({sv,supported,close}:{sv:boolean;supported:boolean;close:()=>void}){
  const [paths,setPaths]=useState<[string,string]>(["",""]);
  const [result,setResult]=useState<Result|null>(null);
  const [choosing,setChoosing]=useState(false);
  const [busy,setBusy]=useState<string|null>(null);
  const [error,setError]=useState("");
  const [message,setMessage]=useState("");
  const [tab,setTab]=useState<"duplicates"|"comparison">("duplicates");
  const [filter,setFilter]=useState("all");
  const resetSelection=()=>{setPaths(["",""]);setResult(null);setMessage("");setError(sv?"Valet har upphört. Välj mapparna på nytt.":"Selection expired or was interrupted. Choose the folders again.")};
  const consent=useNativeScanSelection("duplicate",resetSelection);
  const change=(index:0|1,path:string)=>{
    setPaths(old=>index===0?[path,old[1]]:[old[0],path]);setResult(null);setMessage("");setError("");
  };
  const choose=async(index:0|1)=>{
    setChoosing(true);
    try{
      const {invoke}=await import("@tauri-apps/api/core");
      const current=await consent.get();
      change(index,"");
      const path=await invoke<string|null>("pick_duplicate_folder",{token:current,slot:index});
      if(consent.isCurrent(current)&&path)change(index,path);
    }
    catch{consent.invalidate();if(consent.isLive())resetSelection()}
    finally{setChoosing(false)}
  };
  const clear=async(index:0|1)=>{
    const current=consent.token.current;if(!current)return;
    setChoosing(true);
    try{const {invoke}=await import("@tauri-apps/api/core");await invoke("clear_duplicate_selection",{token:current,slot:index});if(consent.isCurrent(current))change(index,"")}
    catch{consent.invalidate();if(consent.isLive())resetSelection()}
    finally{setChoosing(false)}
  };
  const scan=async()=>{
    if(!supported||!paths[0]||busy)return;
    const grant=consent.take();if(!grant)return;setPaths(["",""]);
    const id=typeof crypto.randomUUID==="function"?crypto.randomUUID():Date.now().toString(36)+Math.random().toString(36).slice(2);
    setBusy(id);setResult(null);setError("");setMessage("");setTab("duplicates");setFilter("all");
    try{
      const {invoke}=await import("@tauri-apps/api/core");
      setResult(await invoke<Result>("scan_duplicates",{scanId:id,token:grant}));
    }catch(error){setError((sv?"Jämförelsen kunde inte genomföras: ":"Comparison could not finish: ")+String(error))}
    finally{setBusy(null);consent.revoke(grant)}
  };
  const cancel=async()=>{
    if(!busy)return;
    try{
      const {invoke}=await import("@tauri-apps/api/core");
      const accepted=await invoke<boolean>("cancel_duplicate_scan",{scanId:busy});
      setMessage(accepted?(sv?"Avbryter…":"Cancelling…"):(sv?"Analysen avslutas eller har inte startat ännu.":"Analysis is finishing or has not started yet."));
    }catch{setMessage(sv?"Avbrott kunde inte bekräftas.":"Cancellation could not be confirmed.")}
  };
  const matchLabel=(status:string)=>status==="identical"?(sv?"Identisk":"Identical"):status==="different"?(sv?"Olika innehåll/storlek":"Different content/size"):status==="only-indexed-a"?(sv?"Bara indexerad i A":"Only indexed in A"):status==="only-indexed-b"?(sv?"Bara indexerad i B":"Only indexed in B"):(sv?"Ej verifierad":"Unverified");
  const rows=result?.comparison.filter(row=>filter==="all"||row.status===filter)??[];
  const repeated=result?.groups.reduce((sum,g)=>sum+BigInt(g.logicalBytesEach)*BigInt(g.files.length-1),0n)??0n;
  return <dialog className="file-dialog duplicate-dialog" aria-label={sv?"Dubbletter och mappjämförelse":"Duplicates and folder comparison"} ref={el=>{if(el&&!el.open)el.showModal()}}
    onCancel={e=>{e.preventDefault();if(busy)void cancel();else if(!choosing)close()}}>
    <header className="duplicate-heading"><h2>{sv?"Dubbletter och jämförelse":"Duplicates and comparison"}</h2><button className="btn ghost" type="button" disabled={!!busy||choosing} onClick={close}>{sv?"Stäng":"Close"}</button></header>
    <p>{sv?"Skrivskyddad lokal kontroll. En mapp hittar dubbletter; välj två för att även jämföra samma relativa sökvägar. Filinnehåll läses efter separat godkännande; åtkomsttid kan ändras. Avbrott sker mellan läsningar. Filer raderas, flyttas, länkas eller laddas inte upp.":"Read-only local check. One folder finds duplicates; choose two to also compare matching relative paths. File contents are read only after separate authorization; access time may change. Cancellation is cooperative. Files are not deleted, moved, linked, or uploaded."}</p>
    {!supported?<p role="status">{sv?"Säker analys finns för närvarande endast i Linux. Funktionen är avstängd på denna plattform.":"Safe analysis is currently available only on Linux. It is disabled on this platform."}</p>:<>
      {([0,1] as const).map(index=><div className="duplicate-folder" key={index}><button type="button" className="btn secondary" disabled={!!busy||choosing} onClick={()=>void choose(index)}>{sv?"Välj mapp":"Choose folder"} {index===0?"A":"B"}</button><code>{paths[index]||(index===0?(sv?"Ingen mapp vald":"No folder selected"):(sv?"Valfritt":"Optional"))}</code>{paths[index]&&<button className="btn ghost" disabled={!!busy||choosing} type="button" onClick={()=>void clear(index)}>{sv?"Ta bort val":"Clear"}</button>}</div>)}
      <div className="duplicate-actions"><button className="btn primary" disabled={!paths[0]||!!busy||choosing} type="button" onClick={()=>void scan()}>{sv?"Analysera":"Analyze"}</button>{busy&&<button className="btn ghost" type="button" onClick={()=>void cancel()}>{sv?"Avbryt":"Cancel"}</button>}</div>
      {busy&&<progress aria-label={sv?"Läser filer":"Reading files"}/>}
    </>}
    {error&&<p role="alert" className="error-text">{error}</p>}
    {message&&<p role="status">{message}</p>}
    {result&&<>
      {result.partial&&<p role="status"><strong>{result.cancelled?(sv?"Avbruten analys":"Cancelled scan"):(sv?"Ofullständig analys":"Incomplete scan")}</strong> · {result.reason??""}</p>}
      <div className="duplicate-summary"><div><strong>{result.groups.length}</strong><span>{sv?"byteverifierade grupper":"byte-verified groups"}</span></div><div><strong>{size(repeated)}</strong><span>{sv?"logiskt upprepat innehåll (inte bekräftat frigörbart)":"logical repeated content (not confirmed reclaimable)"}</span></div></div>
      <p className="duplicate-details">{sv?"Indexerade filer":"Indexed files"}: {result.indexed} · {sv?"Uppskattad läskostnad":"Estimated read cost"}: {size(result.bytesRead)} · {sv?"Skyddade":"Protected"}: {result.skipped.protected} · {sv?"Länkar/monteringar":"Links/mounts"}: {result.skipped.linksOrMounts} · {sv?"Ändrade/ej åtkomliga":"Changed/inaccessible"}: {result.skipped.changedOrUnreadable} · {sv?"Övriga":"Other"}: {result.skipped.other}</p>
      {result.roots.length===2&&<div className="duplicate-actions"><button type="button" className="btn secondary" aria-pressed={tab==="duplicates"} onClick={()=>setTab("duplicates")}>{sv?"Dubbletter":"Duplicates"}</button><button type="button" className="btn secondary" aria-pressed={tab==="comparison"} onClick={()=>setTab("comparison")}>{sv?"Mappjämförelse":"Folder comparison"}</button></div>}
      {tab==="duplicates"?<div className="duplicate-list" aria-label={sv?"Verifierade grupper":"Verified groups"}>{result.groups.length?result.groups.map((g,i)=><section className="duplicate-group" key={i}><strong>{g.files.length} {sv?"identiska filer":"identical files"} · {size(g.logicalBytesEach)} {sv?"per fil":"per file"}</strong>{g.files.map(f=><div key={f.root+":"+f.relativePath}><b>{f.root===0?"A":"B"}</b> <code>{f.relativePath}</code></div>)}</section>):<p>{sv?"Inga verifierade grupper hittades i denna analys.":"No verified groups found in this scan."}</p>}</div>:
        <><label>{sv?"Visa":"Show"} <select className="select-input" value={filter} onChange={e=>setFilter(e.target.value)}><option value="all">{sv?"Alla":"All"}</option>{["identical","different","only-indexed-a","only-indexed-b","unverified"].map(status=><option key={status} value={status}>{matchLabel(status)}</option>)}</select></label>
        <div className="duplicate-list" aria-label={sv?"Mappjämförelse":"Folder comparison"}>{rows.length?rows.map(r=><div className="duplicate-compare-row" key={r.relativePath}><code>{r.relativePath}</code><span>{matchLabel(r.status)}</span></div>):<p>{sv?"Inga verifierade rader.":"No verified rows."}</p>}</div></>}
      <p>{sv?"Resultatet gäller filernas kontrollerade ögonblicksbild. Filer kan ändras därefter. Bara indexerad i en mapp betyder inte att filen säkert saknas i den andra.":"Results describe the verified file snapshot. Files can change afterward. Only indexed in one folder does not prove that the file is absent in the other."}</p>
    </>}
    <button type="button" className="btn danger" disabled>{sv?"Ändringar/radering (avstängt)":"Changes/deletion (disabled)"}</button>
  </dialog>
}
