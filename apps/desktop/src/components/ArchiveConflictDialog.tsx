import {useEffect,useRef,useState} from "react";
import {android,type CompressDestinationCheck} from "../api";
import type {CompressRequest} from "../types";
import {archiveSuffix,baseName,nameWithExtension,validLeaf} from "../compressDraft";
import {Icon} from "./Icon";
export interface ArchiveConflict {request:CompressRequest; check:CompressDestinationCheck}
export function ArchiveConflictDialog({sv,conflict,onCancel,onRename,onKeepBoth,onReplace}:{sv:boolean;conflict:ArchiveConflict;onCancel:()=>void;onRename:(name:string)=>void;onKeepBoth:()=>void;onReplace:()=>void}){
 const ref=useRef<HTMLDialogElement>(null);const [rename,setRename]=useState("");const [replace,setReplace]=useState(false);
 useEffect(()=>{const el=ref.current!;el.showModal();el.querySelector<HTMLElement>('h2')?.focus();return()=>{el.close();}},[]);
 const original=baseName(conflict.request.output),suggested=baseName(conflict.check.suggestedOutput),suffix=archiveSuffix(original);
 const newName=validLeaf(rename)?nameWithExtension(rename.trim(),suffix):"";
 const acceptRename=()=>{if(newName&&newName!==original)onRename(newName);};
 return <dialog ref={ref} className={`file-dialog destination flux-conflict ${android?"md-dialog":""}`} aria-labelledby="collision-title" onCancel={e=>{e.preventDefault();onCancel();}}>
  <div className="md-field-icon"><Icon name={replace?"alert":"archive"} size={28}/></div>
  <h2 id="collision-title" tabIndex={-1}>{replace?(sv?"Ersätta arkivet?":"Replace archive?"):(sv?"Arkivet finns redan":"Archive already exists")}</h2>
  <p className="conflicting-name">{original}</p>
  {replace?<><p>{sv?"Det tidigare arkivet ersätts först när den nya komprimeringen är klar. Den tidigare versionen kan inte återställas efteråt.":"The existing archive is replaced only after compression succeeds. The previous version cannot be recovered afterwards."}</p><div className="op-actions"><button className="btn ghost" onClick={()=>setReplace(false)}>{sv?"Tillbaka":"Back"}</button><button className="btn danger" onClick={onReplace}>{sv?"Ersätt arkiv":"Replace archive"}</button></div></>:<>
   <p>{sv?"Välj hur du vill fortsätta. Ditt filval och dina inställningar finns kvar.":"Choose how to continue. Your selected files and settings are preserved."}</p>
   <div className="field"><label htmlFor="conflict-name">{sv?"Nytt namn (valfritt)":"New name (optional)"}</label><input id="conflict-name" className="text-input" value={rename} placeholder={suggested!==original?suggested:original} onChange={e=>setRename(e.target.value)}/></div>
   <div className="md-conflict-actions">
    {<button className="btn primary" onClick={onKeepBoth}>{sv?"Behåll båda":"Keep both"}{suggested!==original?` · ${suggested}`:""}</button>}
    <button className="btn secondary" disabled={!newName||newName===original} onClick={acceptRename}>{sv?"Byt namn":"Rename"}</button>
    {conflict.check.canReplace&&<button className="btn danger ghost" onClick={()=>setReplace(true)}>{sv?"Ersätt…":"Replace…"}</button>}
    {!conflict.check.canReplace&&<small>{sv?"Ersättning är inte tillgänglig för den här lagringsplatsen. Välj ett nytt namn eller en annan plats.":"Replacement isn't available for this storage location. Choose another name or location."}</small>}
   </div>
   <button className="btn ghost" onClick={onCancel}>{sv?"Avbryt":"Cancel"}</button>
  </>}
 </dialog>;
}
