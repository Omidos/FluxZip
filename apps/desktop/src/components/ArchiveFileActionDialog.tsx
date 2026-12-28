import {useEffect,useRef,useState} from "react";
import {android,deleteArchive,renameArchive} from "../api";
import {archiveSuffix,validLeaf} from "../compressDraft";
import type {InputSummary} from "../types";
import {Icon} from "./Icon";
export type ArchiveFileAction={kind:"rename"|"delete";file:InputSummary};
export function ArchiveFileActionDialog({sv,action,onClose,onDone}:{sv:boolean;action:ArchiveFileAction;onClose:()=>void;onDone:(path?:string)=>Promise<void>|void}){
 const ref=useRef<HTMLDialogElement>(null);const [name,setName]=useState(action.file.name),[error,setError]=useState(""),[busy,setBusy]=useState(false);
 useEffect(()=>{const el=ref.current!;el.showModal();el.querySelector<HTMLElement>("h2")?.focus();return()=>{el.close();}},[]);
 const suffix=archiveSuffix(action.file.name),typed=name.trim();const next=archiveSuffix(typed)?typed:typed+suffix;
 const valid=validLeaf(typed)&&next!==action.file.name;
 const confirm=async()=>{if(busy||action.kind==="rename"&&!valid)return;setBusy(true);setError("");try{if(action.kind==="rename")await onDone(await renameArchive(action.file.path,next));else{await deleteArchive(action.file.path);await onDone();}}catch(e){const code=typeof e==="object"&&e&&"code" in e?String(e.code):"";setError(code==="already_exists"?(sv?"Namnet används redan. Välj ett annat.":"That name is already in use."):e&&typeof e==="object"&&"message" in e?String(e.message):String(e));}finally{setBusy(false);}};
 return <dialog ref={ref} className={`file-dialog destination flux-conflict ${android?"md-dialog":""}`} aria-labelledby="archive-action-title" onCancel={e=>{e.preventDefault();e.stopPropagation();if(!busy)onClose();}}>
   <div className="md-field-icon"><Icon name={action.kind==="rename"?"edit":"trash"} size={28}/></div>
   <h2 id="archive-action-title" tabIndex={-1}>{action.kind==="rename"?(sv?"Byt namn":"Rename"):(sv?"Ta bort arkiv?":"Delete archive?")}</h2>
   {action.kind==="rename"?<form onSubmit={e=>{e.preventDefault();void confirm();}}><div className="field"><label htmlFor="archive-new-name">{sv?"Filnamn":"File name"}</label><input id="archive-new-name" className="text-input" value={name} onChange={e=>setName(e.target.value)} disabled={busy}/></div><small>{sv?"Arkivformatet behålls.":"The archive format is preserved."}</small>{error&&<p role="alert" className="error-text">{error}</p>}<div className="op-actions"><button type="button" className="btn ghost" disabled={busy} onClick={onClose}>{sv?"Avbryt":"Cancel"}</button><button type="submit" className="btn primary" disabled={!valid||busy}>{sv?"Spara":"Save"}</button></div></form>:<><p className="conflicting-name">{action.file.name}</p><p>{sv?"Arkivet tas bort permanent. Innehållet i originalmapparna påverkas inte.":"The archive will be permanently deleted. Original source folders are not affected."}</p>{error&&<p role="alert" className="error-text">{error}</p>}<div className="op-actions"><button className="btn ghost" disabled={busy} onClick={onClose}>{sv?"Avbryt":"Cancel"}</button><button className="btn danger" disabled={busy} onClick={()=>void confirm()}>{sv?"Ta bort":"Delete"}</button></div></>}
 </dialog>;
}
