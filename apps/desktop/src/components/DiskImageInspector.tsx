import {useState} from "react";
import {formatBytes} from "../format";
import {IsoViewerLauncher} from "./IsoViewer";
type Partition={number:number;startLba:number;lastLba:number;sizeBytes:number;partitionType:string;name:string|null;uniqueGuid:string|null};
type Report={imageFormat:string;imageBytes:number;virtualBytes:number;sectorBytes:number;partitionTable:string;partitions:Partition[];notes:string[]};
const PAGE=32;
export function DiskImageInspectorLauncher({sv}:{sv:boolean}){
 const [open,setOpen]=useState(false);
 const t=(s:string,e:string)=>sv?s:e;
 return <section className="copy-queue" aria-label={t("Diskavbildningar","Disk images")}><button type="button" className="copy-queue-toggle" onClick={()=>setOpen(true)}>{t("Granska diskavbildning","Inspect disk image")}</button><IsoViewerLauncher sv={sv}/>{open&&<DiskImageInspector sv={sv} close={()=>setOpen(false)}/>}</section>
}
function DiskImageInspector({sv,close}:{sv:boolean;close:()=>void}){
 const [busy,setBusy]=useState(false),[report,setReport]=useState<Report|null>(null),[error,setError]=useState(""),[page,setPage]=useState(0);
 const t=(s:string,e:string)=>sv?s:e;
 async function choose(){
  if(busy)return;
  setBusy(true);setError("");setReport(null);setPage(0);
  try{
   const {invoke}=await import("@tauri-apps/api/core");
   const value=await invoke<Report|null>("inspect_selected_disk_image",{swedish:sv});
   if(value!==null)setReport(value);
  }catch{setError(t("Avbildningen kunde inte granskas säkert. Kontrollera filtyp, lokal åtkomst och partitionsmetadata.","Could not inspect image safely. Check file type, local access and partition metadata."))}
  finally{setBusy(false)}
 }
 const pages=report?Math.max(1,Math.ceil(report.partitions.length/PAGE)):1;
 const note=(v:string)=>!sv?v:v.startsWith("Extended MBR")?"Utökade MBR-behållare visas utan att söka logiska EBR-partitioner.":v.startsWith("No supported")?"Ingen stödd partitionstabell hittades. Filsystemet är inte verifierat.":v.startsWith("512-byte")?"Endast logiska sektorer på 512 byte.":"Skrivskyddad metadata; inga partitioner öppnas eller monteras.";
 return <dialog className="file-dialog" aria-label={t("Granska diskavbildning","Inspect disk image")} ref={el=>{if(el&&!el.open)el.showModal()}} onCancel={e=>{e.preventDefault();if(!busy)close()}}>
  <header><h2>{t("Diskavbildning","Disk image")}</h2><button className="btn ghost" type="button" disabled={busy} onClick={close}>{t("Stäng","Close")}</button></header>
  <p>{t("Linuxpilot: granska partitionsmetadata i en vald RAW/IMG eller fast VHD-fil, enbart läsning. Inga fysiska enheter, ändringar, montering eller extrahering.","Linux pilot: read partition metadata of one selected RAW/IMG or fixed VHD file only. No device access, editing, mounting or extraction.")}</p>
  <button className="btn primary" type="button" disabled={busy} onClick={()=>void choose()}>{t("Välj avbildning…","Choose image…")}</button>
  {busy&&<progress aria-label={t("Väntar på val/granskar metadata","Waiting for selection/reading metadata")}/>}
  {error&&<p role="alert">{error}</p>}
  {report&&<>
   <div className="copy-queue-summary"><strong>{report.imageFormat} · {report.partitionTable}</strong><span>{formatBytes(report.virtualBytes)} · {report.sectorBytes} B/{t("sektor","sector")}</span><span>{report.partitions.length} {t("partitioner","partitions")}</span></div>
   {report.imageBytes!==report.virtualBytes&&<p>{t("Filstorlek","Image file size")}: {formatBytes(report.imageBytes)}</p>}
   {report.notes.map((v,i)=><small key={i} style={{display:"block"}}>{note(v)}</small>)}
   {report.partitions.slice(page*PAGE,(page+1)*PAGE).map(p=><article className="copy-queue-row" key={p.number}>
    <strong>#{p.number} {p.name??p.partitionType}</strong><span>{formatBytes(p.sizeBytes)} · LBA {p.startLba}–{p.lastLba}</span>{p.name&&<small>{p.partitionType}</small>}
   </article>)}
   {pages>1&&<div className="copy-queue-actions"><button type="button" disabled={page===0} onClick={()=>setPage(v=>v-1)}>{t("Föregående","Previous")}</button><span>{page+1}/{pages}</span><button type="button" disabled={page+1>=pages} onClick={()=>setPage(v=>v+1)}>{t("Nästa","Next")}</button></div>}
  </>}
 </dialog>
}
