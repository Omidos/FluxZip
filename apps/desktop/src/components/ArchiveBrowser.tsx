import {useEffect,useMemo,useRef,useState} from "react";
import {listArchive,isTauri} from "../api";
import type {ArchiveEntry,ArchiveListing} from "../types";
import {formatBytes} from "../format";
import {Icon} from "./Icon";
import {QuickLook,previewRequestId} from "./QuickLook";
type Row={name:string;path:string;isDir:boolean;entry?:ArchiveEntry;sizeBytes?:number};
type VfsIndex={entries:Array<{path:string;name:string;parent:string;isDir:boolean;sizeBytes:number;modified?:string;encrypted:boolean}>,encrypted:boolean,format:string};
function portable(raw:string):string|null {
 const path=raw.replaceAll("\\","/");
 const parts=path.split("/").filter(Boolean);
 if(!parts.length||path.startsWith("/")||parts.some(part=>part===".."||part==="."||part.includes(":")||part.includes("\0")||/[. ]$/.test(part)))return null;
 return parts.join("/");
}
export function archiveRows(listing:ArchiveListing,prefix:string):Row[]{
 const map=new Map<string,Row>();
 for(const entry of listing.entries){
   const path=portable(entry.path);
   if(!path||!path.startsWith(prefix))continue;
   const tail=path.slice(prefix.length);
   if(!tail)continue;
   const [name,...rest]=tail.split("/");
   const key=prefix+name;
   const isDir=rest.length>0||entry.is_dir;
   if(isDir)map.set(key,{name,path:key,isDir:true});
   else if(!map.has(key))map.set(key,{name,path:key,isDir:false,entry});
 }
 return [...map.values()].sort((a,b)=>a.isDir===b.isDir?a.name.localeCompare(b.name,undefined,{numeric:true}):a.isDir?-1:1);
}
export function ArchiveBrowser({sv,path,onClose,onDetails,onIndexed}:{onIndexed?:(path:string)=>void;sv:boolean;path:string;onClose:()=>void;onDetails:()=>void}){
 const ref=useRef<HTMLDialogElement>(null);
 const [listing,setListing]=useState<ArchiveListing|null>(null);
 const [index,setIndex]=useState<VfsIndex|null>(null);
 const [error,setError]=useState("");
 const [prefix,setPrefix]=useState("");
 const [filter,setFilter]=useState("");
 const [selected,setSelected]=useState<Row|null>(null);
 const [preview,setPreview]=useState<Row|null>(null);
 const [password,setPassword]=useState("");
 const [pending,setPending]=useState(false);
 const token=useRef(0);
 const request=useRef<string|null>(null);
 async function read(pw?:string){
  const n=++token.current;const requestId=previewRequestId();request.current=requestId;setPending(true);setError("");setListing(null);setIndex(null);
  try{if(isTauri()){const {invoke}=await import("@tauri-apps/api/core");const data=await invoke<VfsIndex>("archive_vfs_index",{path,password:pw||null,requestId});if(token.current!==n)return;setIndex(data);onIndexed?.(path);}else{const data=await listArchive(path,pw);if(token.current!==n)return;setListing(data);}}
  catch(e){if(token.current===n)setError((e as {message?:string})?.message??String(e))}
  finally{if(token.current===n)setPending(false);}
 }
 useEffect(()=>{const dialog=ref.current!;dialog.showModal();void read();return()=>{token.current++;dialog.close();const requestId=request.current;if(isTauri()&&requestId)void import("@tauri-apps/api/core").then(({invoke})=>invoke("cancel_preview",{requestId})).catch(()=>{});};},[path]);
 const rows=useMemo<Row[]>(()=>(index?index.entries.filter(e=>e.parent===prefix.replace(/\/$/,"")).map(e=>({path:e.path,name:e.name,isDir:e.isDir,sizeBytes:e.sizeBytes})):listing?archiveRows(listing,prefix):[]).filter(e=>e.name.toLocaleLowerCase().includes(filter.toLocaleLowerCase())),[listing,index,prefix,filter]);
 function activate(row:Row){setSelected(row);if(row.isDir){setPrefix(row.path+"/");setFilter("");setSelected(null);}else setPreview(row);}
 function up(){const parts=prefix.split("/").filter(Boolean);parts.pop();setPrefix(parts.length?parts.join("/")+"/":"");setSelected(null);setFilter("");}
 return <dialog ref={ref} className="native-archive-browser" aria-label={sv?"Arkiv som mapp":"Archive folder"} onCancel={e=>{e.preventDefault();e.stopPropagation();if(preview)setPreview(null);else if(filter)setFilter("");else onClose();}}>
  <header className="native-toolbar"><Icon name="archive" size={20}/><strong>{path.split(/[\\/]/).pop()}</strong><span className="archive-read-only">{sv?"Skrivskyddat":"Read only"}</span><button className="native-tool" aria-label={sv?"Stäng":"Close"} onClick={onClose}><Icon name="x"/></button></header>
  <div className="native-archive-path"><button className="native-tool" disabled={!prefix} onClick={up} aria-label={sv?"Upp en nivå":"Up"}><Icon name="chevronUp"/></button><button onClick={()=>{setPrefix("");setFilter("");setSelected(null);}}>{sv?"Arkiv":"Archive"}</button>{prefix.split("/").filter(Boolean).map((part,i)=><span key={i}><Icon name="chevronRight" size={12}/><button onClick={()=>{setPrefix(prefix.split("/").slice(0,i+1).join("/")+"/");setFilter("");setSelected(null);}}>{part}</button></span>)}<input type="search" className="text-input" value={filter} onChange={e=>setFilter(e.target.value)} placeholder={sv?"Filtrera":"Filter"}/></div>
  {pending&&<progress aria-label={sv?"Läser metadata":"Reading metadata"}/>}
  {error&&<div className="archive-browser-error"><p role="alert">{error}</p><label>{sv?"Lösenord (vid behov)":"Password (if needed)"}<input type="password" className="text-input" value={password} onChange={e=>setPassword(e.target.value)}/></label><button className="btn primary" onClick={()=>void read(password)}>{sv?"Försök igen":"Retry"}</button></div>}
  {(listing||index)&&<div className="native-archive-rows" tabIndex={0} aria-label={sv?"Arkivinnehåll":"Archive contents"} onKeyDown={e=>{if(e.target instanceof HTMLInputElement)return;if((e.key==="Enter"||e.key===" ")&&selected){e.preventDefault();e.stopPropagation();}else if(e.key.length===1&&!e.ctrlKey&&!e.metaKey&&!e.altKey&&e.key!==" "){e.preventDefault();setFilter(filter+e.key);}}} onKeyUp={e=>{if(e.target instanceof HTMLInputElement||!selected)return;if(e.key==="Enter"||(e.key===" "&&!selected.isDir)){e.preventDefault();e.stopPropagation();activate(selected);}}}>
    {rows.length===0&&<p className="empty-inline">{sv?"Mappen är tom":"Folder is empty"}</p>}
    {rows.map(row=><button type="button" className={`native-archive-row ${selected?.path===row.path?"selected":""}`} key={row.path} onClick={e=>{e.currentTarget.focus({preventScroll:true});setSelected(row);}} onDoubleClick={()=>activate(row)} aria-pressed={selected?.path===row.path}><Icon name={row.isDir?"folder":"file"} size={21}/><span>{row.name}</span><small>{row.isDir?"—":formatBytes(row.sizeBytes??row.entry?.uncompressed_size??0)}</small></button>)}
  </div>}
  <footer className="native-footer"><span>{rows.length} {sv?"objekt":"items"}</span>{selected&&<button className="native-footer-action" onClick={()=>activate(selected)}><Icon name={selected.isDir?"folder":"file"} size={17}/>{selected.isDir?(sv?"Öppna mapp":"Open folder"):(sv?"Förhandsvisa":"Preview")}</button>}<button className="native-footer-action" onClick={onDetails}><Icon name="archive"/>{sv?"Arkivåtgärder / packa upp":"Archive actions / extract"}</button></footer>
  {preview&&<QuickLook sv={sv} path={path} entry={preview.entry?.path??preview.path} name={preview.name} password={password} onClose={()=>setPreview(null)} onNavigate={direction=>{const files=rows.filter(r=>!r.isDir);const index=files.findIndex(r=>r.path===preview.path);if(files[index+direction])setPreview(files[index+direction]);}}/>}
 </dialog>;
}
