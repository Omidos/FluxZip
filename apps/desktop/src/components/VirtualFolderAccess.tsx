import { useEffect,useRef,useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Icon } from "./Icon";
import { formatBytes } from "../format";
type Alias={id:string;name:string;active:boolean};
type AliasList={aliases:Alias[];canAttach:boolean;warning:string|null};
type FolderRow={index:number;name:string;directory:boolean;sizeBytes:number|null};
type FolderView={token:string;aliasId:string;depth:number;current:string;rows:FolderRow[];partial:boolean};

/** In-app read-only metadata browser; native picker holds all folder paths. */
export function VirtualFolderAccess({sv}:{sv:boolean}){
 const [open,setOpen]=useState(false),[busy,setBusy]=useState(false),[name,setName]=useState("");
 const [list,setList]=useState<AliasList|null>(null),[view,setView]=useState<FolderView|null>(null),[error,setError]=useState("");
 const held=useRef(false),alive=useRef(false),dialog=useRef<HTMLDialogElement|null>(null);
 useEffect(()=>{alive.current=true;return()=>{alive.current=false;dialog.current?.close();}},[]);
 const label=sv?"Virtuella mappar":"Virtual folders";
 const request=async<T,>(cmd:string,args:Record<string,unknown>,apply:(result:T)=>void)=>{
   if(held.current)return;held.current=true;setBusy(true);setError("");
   try{const result=await invoke<T>(cmd,args);if(alive.current)apply(result);}
   catch(e){if(alive.current){setList(null);setView(null);setError(e&&typeof e==="object"&&"message" in e?String(e.message):String(e));}}
   finally{held.current=false;if(alive.current)setBusy(false);}
 };
 const refresh=()=>request<AliasList>("virtual_folder_list",{},result=>{setList(result);setView(null);});
 const launch=()=>{setOpen(true);setName("");setList(null);setView(null);void refresh();};
 const close=()=>{if(!held.current){setOpen(false);setList(null);setView(null);setName("");setError("");}};
 const attach=()=>list?.canAttach===true&&request<AliasList|null>("virtual_folder_attach",{name,sv},result=>{if(result){setList(result);setView(null);setName("");}});
 const reconnect=(id:string)=>request<AliasList|null>("virtual_folder_reconnect",{aliasId:id,sv},result=>{if(result){setList(result);setView(null);}});
 const detach=(id:string)=>request<AliasList|null>("virtual_folder_detach",{aliasId:id,sv},result=>{if(result){setList(result);setView(old=>old?.aliasId===id?null:old);}});
 const root=(id:string)=>request<FolderView>("virtual_folder_root",{aliasId:id},setView);
 const child=(row:FolderRow)=>{if(view&&row.directory)void request<FolderView>("virtual_folder_child",{viewToken:view.token,rowIndex:row.index},setView);};
 const up=()=>{if(view&&view.depth>0)void request<FolderView>("virtual_folder_up",{viewToken:view.token},setView);};
 return <>
 <button className="native-place" type="button" onClick={launch}><Icon name="folder" size={18}/><span>{label}</span></button>
 {open&&<dialog className="workflow-dialog native-batch-rename" aria-label={label} ref={node=>{dialog.current=node;if(node&&!node.open)node.showModal();}} onCancel={event=>{event.preventDefault();event.stopPropagation();close();}} onKeyDown={event=>{event.stopPropagation();}}>
  <header className="file-head"><h2>{label}</h2><button className="icon-btn" disabled={busy} onClick={close} aria-label={sv?"Stäng":"Close"}><Icon name="x"/></button></header>
  <p>{sv?"Skrivskyddade mappalias i FluxFiles. Ingen riktig enhetsmontering. Efter omstart måste varje alias bekräftas via systemväljaren igen. Högst 512 privata registerversioner sparas, med tidigare aliasnamn och valda mappsökvägar. Ingen automatisk radering.":"Read-only folder aliases inside FluxFiles. No real drive mount. After restart each alias requires native folder reconfirmation. Up to 512 private registry revisions retain earlier alias names and selected folder paths. No automatic deletion."}</p>
  <div className="batch-fields"><label>{sv?"Aliasnamn":"Alias name"}<input className="text-input" value={name} onChange={event=>setName(event.target.value)} maxLength={64} disabled={busy} placeholder={sv?"Min mapp":"My folder"}/></label>
   <button className="btn secondary" disabled={busy||list?.canAttach!==true||!name.trim()} onClick={()=>void attach()}>{sv?"Välj mapp och lägg till…":"Choose folder and add…"}</button>
   <button className="btn ghost" disabled={busy} onClick={()=>void refresh()}>{sv?"Uppdatera":"Refresh"}</button></div>
  {list?.warning&&<p role="status">{list.warning}</p>}
  {list&&list.canAttach!==true&&<p role="status">{sv?"Gränsen för nya alias är nådd. Plats reserveras för att koppla från befintliga alias. Tidigare registerversioner raderas inte.":"New alias limit reached. Space is reserved to detach existing aliases. Earlier registry revisions are not deleted."}</p>}
  {list&&!list.aliases.length&&<p>{sv?"Inga virtuella mappar än.":"No virtual folders yet."}</p>}
  {list&&<div className="batch-preview" style={{maxHeight:"10rem",overflowY:"auto"}}>{list.aliases.map(alias=><div key={alias.id}><span>{alias.name}<br/><small>{alias.active?(sv?"Ansluten · skrivskyddad":"Connected · read only"):(sv?"Bekräfta mapp igen":"Reconfirm folder")}</small></span><span>
    {alias.active?<button className="btn small secondary" disabled={busy} onClick={()=>void root(alias.id)}>{sv?"Visa":"Browse"}</button>:<button className="btn small secondary" disabled={busy} onClick={()=>void reconnect(alias.id)}>{sv?"Återanslut":"Reconnect"}</button>}
    <button className="btn small ghost" disabled={busy} onClick={()=>void detach(alias.id)}>{sv?"Ta bort alias":"Detach alias"}</button>
  </span></div>)}</div>}
  {view&&<section aria-label={sv?"Skrivskyddad mappvy":"Read-only folder view"}>
   <header className="file-head"><strong>{view.current}</strong><button className="btn small ghost" disabled={busy||view.depth===0} onClick={()=>void up()}>{sv?"Upp en nivå":"Up"}</button></header>
   {view.partial&&<p role="status">{sv?"Begränsad lista, högst 256 synliga poster.":"Bounded listing, up to 256 visible entries."}</p>}
   {!view.rows.length&&<p>{sv?"Inga synliga poster.":"No visible entries."}</p>}
   <div className="batch-preview" style={{maxHeight:"16rem",overflowY:"auto"}}>{view.rows.map(row=><div key={row.index}><span>{row.directory?<button className="btn small ghost" disabled={busy} onClick={()=>child(row)}><Icon name="folder" size={16}/>{row.name}</button>:<span><Icon name="file" size={16}/>{row.name}</span>}</span><small>{row.directory?(sv?"Mapp":"Folder"):row.sizeBytes===null?"":formatBytes(row.sizeBytes)}</small></div>)}</div>
   <p><small>{sv?"Endast filnamn, mappar och storlek. Inga skrivåtgärder eller filöppning via aliaset.":"Names, folders and sizes only. No write actions or file opening through the alias."}</small></p>
  </section>}
  {busy&&<progress aria-label={sv?"Arbetar…":"Working…"}/>}
  {error&&<p role="alert" className="error-text">{error}</p>}
  <footer className="op-actions"><button className="btn ghost" disabled={busy} onClick={close}>{sv?"Stäng":"Close"}</button></footer>
 </dialog>}
 </>;
}
