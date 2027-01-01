import {useState} from "react";
import {isTauri} from "../api";
import {useNativeScanSelection} from "./useNativeScanSelection";
import "./advancedSearch.css";

type Hit={relativePath:string;logicalBytes:string;modifiedSeconds:number};
type Report={folder:string;hits:Hit[];examined:number;skipped:{protected:number;linksOrMounts:number;changedOrUnreadable:number;other:number};partial:boolean;cancelled:boolean;reason:string|null;limit:number};
const epoch=(day:string,end=false)=>day?Math.floor(Date.parse(day+"T00:00:00Z")/1000)+(end?86399:0):null;
function size(value:string){
  const n=BigInt(value);const units=[[1073741824n,"GiB"],[1048576n,"MiB"],[1024n,"KiB"]] as const;
  const unit=units.find(([scale])=>n>=scale);
  return unit?`${n/unit[0]}.${n%unit[0]*10n/unit[0]} ${unit[1]}`:`${n} B`;
}
function date(seconds:number){const formatted=new Date(seconds*1000);return Number.isFinite(formatted.getTime())?formatted.toISOString().slice(0,19).replace("T"," ")+" UTC":"—"}
export function AdvancedSearchLauncher({sv,disabled,os}:{sv:boolean;disabled:boolean;os?:string}){
  const [open,setOpen]=useState(false);
  return <><button type="button" className="nav-tab" disabled={disabled} onClick={()=>setOpen(true)} title={sv?"Avancerad filsökning":"Advanced file search"}>{sv?"Sök":"Search"}</button>
    {open&&<SearchDialog sv={sv} supported={isTauri()&&os==="linux"} close={()=>setOpen(false)}/>}</>;
}
function SearchDialog({sv,supported,close}:{sv:boolean;supported:boolean;close:()=>void}){
  const [folder,setFolder]=useState("");
  const [query,setQuery]=useState("");
  const [mode,setMode]=useState<"text"|"glob">("text");
  const [min,setMin]=useState("");const [max,setMax]=useState("");
  const [after,setAfter]=useState("");const [before,setBefore]=useState("");
  const [limit,setLimit]=useState(250);
  const [choosing,setChoosing]=useState(false);const [busy,setBusy]=useState<string|null>(null);
  const [error,setError]=useState("");const [status,setStatus]=useState("");const [report,setReport]=useState<Report|null>(null);
  const reset=()=>{setFolder("");setReport(null);setStatus("");setError(sv?"Valet har upphört. Välj mappen igen.":"Selection expired or was interrupted. Choose the folder again.")};
  const consent=useNativeScanSelection("search",reset);
  const choose=async()=>{
    setChoosing(true);setError("");setStatus("");setReport(null);
    try{
      const {invoke}=await import("@tauri-apps/api/core");const current=await consent.get();setFolder("");
      const path=await invoke<string|null>("pick_search_folder",{token:current,slot:0});
      if(consent.isCurrent(current)&&path)setFolder(path);
    }catch{consent.invalidate();if(consent.isLive())reset()}
    finally{setChoosing(false)}
  };
  const filterValid=Boolean(query||min||max||after||before)&&(!min||/^\d{1,20}$/.test(min))&&(!max||/^\d{1,20}$/.test(max))
    &&(!min||!max||BigInt(min)<=BigInt(max))&&(!after||!before||after<=before)&&!/[\/\\\x00-\x1f\x7f]/.test(query);
  const start=async()=>{
    if(!supported||!folder||!filterValid||busy||choosing)return;
    const grant=consent.take();if(!grant)return;setFolder("");setReport(null);setError("");setStatus("");
    const id=typeof crypto.randomUUID==="function"?crypto.randomUUID():Date.now().toString(36)+Math.random().toString(36).slice(2);
    setBusy(id);
    try{
      const {invoke}=await import("@tauri-apps/api/core");
      setReport(await invoke<Report>("search_local_files",{scanId:id,token:grant,filters:{query,mode,minBytes:min||null,maxBytes:max||null,modifiedAfter:epoch(after),modifiedBefore:epoch(before,true),limit}}));
    }catch(e){if(consent.isLive())setError((sv?"Sökningen kunde inte genomföras: ":"Search could not finish: ")+String(e))}
    finally{setBusy(null);consent.revoke(grant)}
  };
  const cancel=async()=>{
    if(!busy)return;
    try{const {invoke}=await import("@tauri-apps/api/core");const accepted=await invoke<boolean>("cancel_search_scan",{scanId:busy});setStatus(accepted?(sv?"Avbryter…":"Cancelling…"):(sv?"Sökningen avslutas eller har inte startat.":"Search is finishing or has not started."))}
    catch{setStatus(sv?"Avbrott kunde inte bekräftas.":"Cancellation could not be confirmed.")}
  };
  const disabled=Boolean(busy)||choosing;
  return <dialog className="file-dialog advanced-search-dialog" aria-label={sv?"Avancerad filsökning":"Advanced file search"} ref={el=>{if(el&&!el.open)el.showModal()}} onCancel={e=>{e.preventDefault();if(busy)void cancel();else if(!choosing)close()}}>
    <header className="advanced-search-header"><h2>{sv?"Avancerad filsökning":"Advanced file search"}</h2><button className="btn ghost" type="button" disabled={disabled} onClick={close}>{sv?"Stäng":"Close"}</button></header>
    <p>{sv?"Sök i en uttryckligen vald lokal mapp. Läser bara filnamn och metadata efter separat godkännande. Inget filinnehåll, ingen indexering eller uppladdning. Åtkomsttid för mappar kan ändras.":"Search an explicitly selected local folder. Reads filenames and metadata only after separate authorization. No file contents, indexing or uploads. Directory access times may change."}</p>
    {!supported?<p role="status">{sv?"Säker sökning finns för närvarande endast i Linux.":"Safe search is currently available only on Linux."}</p>:<>
      <div className="advanced-search-folder"><button type="button" className="btn secondary" disabled={disabled} onClick={()=>void choose()}>{sv?"Välj mapp":"Choose folder"}</button><code>{folder||(sv?"Ingen mapp vald":"No folder selected")}</code></div>
      <form className="advanced-search-form" onSubmit={e=>{e.preventDefault();void start()}}>
        <label>{sv?"Filnamn":"Filename"}<input aria-label={sv?"Filnamn":"Filename"} value={query} maxLength={128} disabled={disabled} onChange={e=>setQuery(e.target.value)} placeholder={mode==="glob"?"*.pdf":sv?"rapport":"report"}/></label>
        <label>{sv?"Matchning":"Match mode"}<select value={mode} disabled={disabled} onChange={e=>setMode(e.target.value as "text"|"glob")}><option value="text">{sv?"Innehåller text":"Contains text"}</option><option value="glob">{sv?"Jokertecken (*, ?)":"Wildcards (*, ?)"}</option></select></label>
        <label>{sv?"Minsta storlek (byte)":"Minimum size (bytes)"}<input inputMode="numeric" pattern="[0-9]*" maxLength={20} disabled={disabled} value={min} onChange={e=>setMin(e.target.value)}/></label>
        <label>{sv?"Största storlek (byte)":"Maximum size (bytes)"}<input inputMode="numeric" pattern="[0-9]*" maxLength={20} disabled={disabled} value={max} onChange={e=>setMax(e.target.value)}/></label>
        <label>{sv?"Ändrad tidigast (UTC)":"Modified from (UTC)"}<input type="date" disabled={disabled} value={after} onChange={e=>setAfter(e.target.value)}/></label>
        <label>{sv?"Ändrad senast (UTC)":"Modified through (UTC)"}<input type="date" disabled={disabled} value={before} onChange={e=>setBefore(e.target.value)}/></label>
        <label>{sv?"Max antal sökresultat":"Maximum results"}<select disabled={disabled} value={limit} onChange={e=>setLimit(Number(e.target.value))}>{[50,100,250,500,1000].map(n=><option key={n}>{n}</option>)}</select></label>
        <button type="submit" className="btn primary" disabled={!folder||!filterValid||disabled}>{sv?"Sök i mappen":"Search folder"}</button>
      </form>
      <small>{sv?"Sökningen är skiftlägesokänslig och matchar bara filens namn. Sökning utan filnamn kräver storlek eller datum. Max 10 000 poster, 24 nivåer och cirka 10 sekunders arbete mellan filsystemanrop.":"Case-insensitive basename matching; a blank filename requires a size or date filter. Maximum 10,000 entries, 24 levels and about 10 seconds of work between filesystem calls."}</small>
      {busy&&<div className="advanced-search-progress"><progress aria-label={sv?"Söker":"Searching"}/><button type="button" className="btn ghost" onClick={()=>void cancel()}>{sv?"Avbryt":"Cancel"}</button></div>}
    </>}
    {error&&<p role="alert" className="error-text">{error}</p>}{status&&<p role="status">{status}</p>}
    {report&&<>
      <p className="advanced-search-folder"><strong>{report.hits.length} {sv?"träffar":"matches"}</strong><code>{report.folder}</code></p>
      {report.partial&&<p role="status">{report.cancelled?(sv?"Avbruten sökning":"Cancelled search"):(sv?"Ofullständig sökning":"Incomplete search")} · {report.reason}</p>}
      <p>{sv?"Kontrollerade objekt":"Items examined"}: {report.examined} · {sv?"Skyddade":"Protected"}: {report.skipped.protected} · {sv?"Länkar/monteringar":"Links/mounts"}: {report.skipped.linksOrMounts} · {sv?"Ändrade/ej åtkomliga":"Changed/inaccessible"}: {report.skipped.changedOrUnreadable} · {sv?"Övriga":"Other"}: {report.skipped.other}</p>
      <div className="advanced-search-results">{report.hits.length?<table><thead><tr><th>{sv?"Relativ sökväg":"Relative path"}</th><th>{sv?"Storlek":"Size"}</th><th>{sv?"Ändrad":"Modified"}</th></tr></thead><tbody>{report.hits.map(hit=><tr key={hit.relativePath}><td><code>{hit.relativePath}</code></td><td>{size(hit.logicalBytes)}</td><td>{date(hit.modifiedSeconds)}</td></tr>)}</tbody></table>:<p>{sv?"Inga verifierade träffar i denna sökning.":"No verified matches in this search."}</p>}</div>
      <small>{sv?"Resultatet är en ögonblicksbild av metadata, inte bevis på att filen fortfarande finns. Välj mappen igen för en ny sökning.":"Results are a metadata snapshot, not proof the file still exists. Choose the folder again for a new search."}</small>
    </>}
  </dialog>
}
